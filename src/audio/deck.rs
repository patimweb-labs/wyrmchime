//! Own sounds and music for the room, mixed into the own voice.
use anyhow::{Context, Result};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use symphonia::core::{
    audio::SampleBuffer, codecs::DecoderOptions, errors::Error, formats::FormatOptions,
    io::MediaSourceStream, meta::MetadataOptions, probe::Hint,
};

const RATE: f64 = 48000.;
/// Decoded ahead: half a second.
const AHEAD: usize = 24000;
const AT_ONCE: usize = 6;
pub const ENDINGS: [&str; 6] = ["mp3", "ogg", "flac", "wav", "m4a", "aac"];

#[derive(Default)]
struct Tape {
    pcm: Mutex<VecDeque<f32>>,
    stop: AtomicBool,
    /// Everything was decoded.
    done: AtomicBool,
}
struct Playing {
    name: String,
    tape: Arc<Tape>,
}
impl Drop for Playing {
    fn drop(&mut self) {
        self.tape.stop.store(true, Ordering::Relaxed)
    }
}
pub struct Deck {
    playing: Mutex<Vec<Playing>>,
    volume: AtomicU32,
}
impl Default for Deck {
    fn default() -> Self {
        Self {
            playing: Mutex::default(),
            volume: AtomicU32::new(0.5f32.to_bits()),
        }
    }
}
pub fn folder() -> PathBuf {
    crate::profile_dir().join("klaenge")
}
fn fits(path: &Path) -> bool {
    let end = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    ENDINGS.contains(&end.to_lowercase().as_str())
}
/// File names of the own sounds.
pub fn own() -> Vec<String> {
    let all = std::fs::read_dir(folder()).into_iter().flatten().flatten();
    let mut names: Vec<_> = all
        .filter(|e| fits(&e.path()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}
/// Copies a file into the folder.
pub fn add(from: &Path) -> Result<()> {
    let name = from.file_name().context("name")?;
    anyhow::ensure!(
        fits(from) && open(from).is_ok(),
        "Kein lesbarer Klang: {}",
        name.to_string_lossy()
    );
    std::fs::create_dir_all(folder())?;
    let to = folder().join(name);
    if !to.exists() {
        std::fs::copy(from, to)?;
    }
    Ok(())
}
pub fn remove(name: &str) {
    if Path::new(name).file_name().is_some_and(|n| n == name) {
        let _ = std::fs::remove_file(folder().join(name));
    }
}
impl Deck {
    pub fn play(&self, path: &Path, again: bool) {
        let name = path.file_name().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        let tape = Arc::new(Tape::default());
        let mut all = self.playing.lock().unwrap();
        if all.len() >= AT_ONCE {
            all.remove(0);
        }
        all.push(Playing {
            name,
            tape: tape.clone(),
        });
        let path = path.to_owned();
        std::thread::spawn(move || {
            while decode(&path, &tape).is_ok_and(|n| n > 0)
                && again
                && !tape.stop.load(Ordering::Relaxed)
            {}
            tape.done.store(true, Ordering::Release);
        });
    }
    pub fn stop(&self, name: &str) {
        self.playing.lock().unwrap().retain(|p| p.name != name)
    }
    pub fn clear(&self) {
        self.playing.lock().unwrap().clear()
    }
    pub fn names(&self) -> Vec<String> {
        let all = self.playing.lock().unwrap();
        all.iter().map(|p| p.name.clone()).collect()
    }
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }
    pub fn set_volume(&self, v: f32) {
        self.volume.store(v.to_bits(), Ordering::Relaxed)
    }
    pub fn active(&self) -> bool {
        !self.playing.lock().unwrap().is_empty()
    }
    /// The next 20 ms of everything that plays.
    pub fn pull(&self) -> [f32; 960] {
        let mut out = [0.; 960];
        let volume = self.volume();
        self.playing.lock().unwrap().retain(|p| {
            let done = p.tape.done.load(Ordering::Acquire);
            let mut pcm = p.tape.pcm.lock().unwrap();
            // Half a block would stutter: rather wait for the rest.
            if pcm.len() < 960 && !done {
                return true;
            }
            let n = pcm.len().min(960);
            for (o, s) in out.iter_mut().zip(pcm.drain(..n)) {
                *o += s * volume
            }
            !(done && pcm.is_empty())
        });
        out
    }
}
fn open(path: &Path) -> Result<symphonia::core::probe::ProbeResult> {
    let stream = MediaSourceStream::new(Box::new(std::fs::File::open(path)?), Default::default());
    let mut hint = Hint::new();
    if let Some(e) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let options = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };
    let meta = MetadataOptions::default();
    Ok(symphonia::default::get_probe().format(&hint, stream, &options, &meta)?)
}
/// Plays the file once into the tape. Returns the number of samples.
fn decode(path: &Path, tape: &Tape) -> Result<usize> {
    let mut format = open(path)?.format;
    let track = format.default_track().context("track")?;
    let id = track.id;
    let codecs = symphonia::default::get_codecs();
    let mut decoder = codecs.make(&track.codec_params, &DecoderOptions::default())?;
    let mut buffer: Option<SampleBuffer<f32>> = None;
    // The last samples of the piece before: the curve needs four points.
    let mut mono = vec![0f32; 3];
    let (mut at, mut made) = (0f64, 0);
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(_) | Error::ResetRequired) => return Ok(made),
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != id {
            continue;
        }
        let sound = match decoder.decode(&packet) {
            Ok(s) => s,
            Err(Error::DecodeError(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        let spec = *sound.spec();
        let channels = spec.channels.count().max(1);
        let need = sound.capacity() * channels;
        if buffer.as_ref().is_none_or(|b| b.capacity() < need) {
            buffer = Some(SampleBuffer::new(sound.capacity() as u64, spec));
        }
        let b = buffer.as_mut().unwrap();
        b.copy_interleaved_ref(sound);
        let frames = b.samples().chunks_exact(channels);
        mono.extend(frames.map(|f| f.iter().sum::<f32>() / channels as f32));
        let step = spec.rate as f64 / RATE;
        let mut out = vec![];
        while at as usize + 3 < mono.len() {
            let i = at as usize;
            let t = at.fract() as f32;
            let [a, b, c, d] = [mono[i], mono[i + 1], mono[i + 2], mono[i + 3]];
            let curve = c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a));
            out.push(b + 0.5 * t * curve);
            at += step;
        }
        let used = (at as usize).min(mono.len() - 3);
        mono.drain(..used);
        at -= used as f64;
        made += out.len();
        tape.pcm.lock().unwrap().extend(out);
        while tape.pcm.lock().unwrap().len() > AHEAD {
            if tape.stop.load(Ordering::Relaxed) {
                return Ok(made);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if tape.stop.load(Ordering::Relaxed) {
            return Ok(made);
        }
    }
}
#[test]
fn plays_a_file_at_the_right_speed() {
    // One second of 440 Hz at 44.1 kHz in stereo.
    let samples = 44100u32;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + samples * 4).to_le_bytes());
    wav.extend(b"WAVE");
    wav.extend(b"fmt \x10\0\0\0\x01\0\x02\0");
    wav.extend(44100u32.to_le_bytes());
    wav.extend((44100u32 * 4).to_le_bytes());
    wav.extend(b"\x04\0\x10\0data");
    wav.extend((samples * 4).to_le_bytes());
    for i in 0..samples {
        let s = (i as f32 / 44100. * 440. * std::f32::consts::TAU).sin() * 16000.;
        wav.extend((s as i16).to_le_bytes());
        wav.extend((s as i16).to_le_bytes());
    }
    let path = std::env::temp_dir().join(format!("wyrmchime-{}.wav", std::process::id()));
    std::fs::write(&path, wav).unwrap();
    let deck = Deck::default();
    deck.set_volume(1.);
    deck.play(&path, false);
    let (mut all, mut empty) = (vec![], 0);
    while deck.active() && empty < 500 {
        let block = deck.pull();
        if block.iter().all(|x| *x == 0.) {
            empty += 1;
            std::thread::sleep(Duration::from_millis(2));
        } else {
            all.extend(block)
        }
    }
    std::fs::remove_file(path).unwrap();
    assert!((47_000..49_500).contains(&all.len()), "{}", all.len());
    let ups = all.windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count();
    assert!((437..=442).contains(&ups), "{ups}");
    let peak = all.iter().fold(0f32, |m, x| m.max(x.abs()));
    assert!((0.47..0.51).contains(&peak), "{peak}");
}
