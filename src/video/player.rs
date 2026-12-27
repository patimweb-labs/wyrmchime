//! Plays videos from the chat: MP4 with H.264 and AAC, the format of phones,
//! screen recorders and messengers. Everything else is left to other players.
use super::frame;
use crate::audio::Source;
use anyhow::{bail, ensure, Context, Result};
use eframe::egui::{Color32, ColorImage};
use openh264::{
    decoder::{DecodeOptions, Decoder, DecoderConfig, Flush},
    formats::YUVSource,
    OpenH264API,
};
use re_mp4::{Mp4, Sample, StsdBoxContent, TrackKind};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use symphonia_core::{
    audio::{AudioBufferRef, Signal},
    codecs::{CodecParameters, Decoder as _, DecoderOptions, CODEC_TYPE_AAC},
    formats::Packet,
};

const RATE: f64 = 48_000.;
/// Sound that is ready ahead of time.
const AHEAD: f64 = 0.6;
#[derive(Clone, Copy)]
struct Clock {
    base: f64,
    since: Option<Instant>,
    /// Counts jumps, so that both threads notice each one.
    jump: u32,
}
impl Clock {
    fn now(&self) -> f64 {
        self.base + self.since.map_or(0., |t| t.elapsed().as_secs_f64())
    }
}
#[derive(Default)]
struct Queue {
    pcm: VecDeque<f32>,
    /// Position of the first sample in samples.
    start: i64,
    jump: u32,
}
pub struct Player {
    clock: Mutex<Clock>,
    sound: Mutex<Queue>,
    picture: Mutex<(u64, Option<Arc<ColorImage>>)>,
    /// Bits of an f32 in seconds, 0 until known.
    length: AtomicU32,
    volume: AtomicU32,
    failed: AtomicBool,
    stop: AtomicBool,
}
impl Player {
    pub fn start(data: Vec<u8>) -> Arc<Self> {
        let p = Arc::new(Self {
            clock: Mutex::new(Clock {
                base: 0.,
                since: None,
                jump: 0,
            }),
            sound: Mutex::default(),
            picture: Mutex::default(),
            length: AtomicU32::new(0),
            volume: AtomicU32::new(1f32.to_bits()),
            failed: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        });
        let shared = p.clone();
        std::thread::spawn(move || {
            // The file comes from someone else: a crash in here is a file that
            // does not play, nothing more.
            let run = std::panic::AssertUnwindSafe(|| play(&shared, data));
            let end = std::panic::catch_unwind(run);
            if let Ok(Err(e)) = &end {
                eprintln!("Video: {e:#}")
            }
            if !matches!(end, Ok(Ok(()))) {
                shared.failed.store(true, Ordering::Relaxed)
            }
        });
        p
    }
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
    pub fn length(&self) -> f32 {
        f32::from_bits(self.length.load(Ordering::Relaxed))
    }
    pub fn position(&self) -> f32 {
        (self.clock.lock().unwrap().now() as f32).min(self.length())
    }
    pub fn playing(&self) -> bool {
        self.clock.lock().unwrap().since.is_some()
    }
    pub fn pause(&self, on: bool) {
        let mut c = self.clock.lock().unwrap();
        if on {
            c.base = c.now();
            c.since = None
        } else if c.since.is_none() {
            if c.base as f32 >= self.length() - 0.05 {
                c.base = 0.;
                c.jump += 1
            }
            c.since = Some(Instant::now())
        }
    }
    pub fn seek(&self, to: f32) {
        let mut c = self.clock.lock().unwrap();
        c.base = to.clamp(0., self.length()) as f64;
        c.since = c.since.map(|_| Instant::now());
        c.jump += 1;
    }
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }
    pub fn set_volume(&self, v: f32) {
        self.volume.store(v.to_bits(), Ordering::Relaxed)
    }
    pub fn picture(&self) -> (u64, Option<Arc<ColorImage>>) {
        self.picture.lock().unwrap().clone()
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed)
    }
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    fn clock(&self) -> Clock {
        *self.clock.lock().unwrap()
    }
}
impl Source for Player {
    fn mix(&self, out: &mut [f32]) {
        let c = self.clock();
        if c.since.is_none() || self.stopped() {
            return;
        }
        let mut q = self.sound.lock().unwrap();
        if q.jump != c.jump {
            return;
        }
        // The clock leads. Small differences are left alone, larger ones cut.
        let off = (c.now() * RATE) as i64 - q.start;
        if off > 4800 {
            let n = (off as usize).min(q.pcm.len());
            q.pcm.drain(..n);
            q.start += n as i64;
        } else if off < -4800 {
            return;
        }
        let n = out.len().min(q.pcm.len());
        let volume = self.volume();
        for (x, s) in out.iter_mut().zip(q.pcm.drain(..n)) {
            *x += s * volume
        }
        q.start += n as i64;
    }
}
fn seconds(s: &Sample) -> f64 {
    s.composition_timestamp as f64 / s.timescale.max(1) as f64
}
fn bytes<'a>(data: &'a [u8], s: &Sample) -> Result<&'a [u8]> {
    let end = s.offset.checked_add(s.size).context("sample")?;
    data.get(s.offset as usize..end as usize).context("sample")
}
fn play(p: &Player, data: Vec<u8>) -> Result<()> {
    let mp4 = Mp4::read_bytes(&data)?;
    let find = |kind| mp4.tracks().values().find(|t| t.kind == Some(kind));
    let video = find(TrackKind::Video).context("video")?;
    let StsdBoxContent::Avc1(avc) = &video.trak(&mp4).mdia.minf.stbl.stsd.contents else {
        bail!("codec")
    };
    ensure!(video.width <= 4096 && video.height <= 2304 && !video.samples.is_empty());
    let length = video.duration as f64 / video.timescale.max(1) as f64;
    ensure!(length.is_finite() && length > 0.);
    p.length.store((length as f32).to_bits(), Ordering::Relaxed);

    let mut start = vec![];
    let sets = avc.avcc.sequence_parameter_sets.iter();
    for nal in sets.chain(&avc.avcc.picture_parameter_sets) {
        start.extend([0, 0, 0, 1]);
        start.extend(&nal.bytes);
    }
    let prefix = avc.avcc.length_size_minus_one as usize % 4 + 1;
    let audio = find(TrackKind::Audio).and_then(|t| {
        let StsdBoxContent::Mp4a(a) = &t.trak(&mp4).mdia.minf.stbl.stsd.contents else {
            return None;
        };
        let d = &a.esds.as_ref()?.es_desc.dec_config.dec_specific;
        Some((&t.samples, d.profile, d.freq_index, d.chan_conf))
    });
    std::thread::scope(|s| {
        if let Some((samples, profile, freq, channels)) = audio {
            let data = &data;
            s.spawn(move || {
                // Without sound the pictures still run.
                let run = std::panic::AssertUnwindSafe(|| {
                    listen(p, data, samples, profile, freq, channels)
                });
                let _ = std::panic::catch_unwind(run);
            });
        }
        let end = std::panic::AssertUnwindSafe(|| watch(p, &data, &video.samples, &start, prefix));
        let end = std::panic::catch_unwind(end);
        // Also ends the sound, if the pictures failed.
        p.stop();
        end.unwrap_or_else(|_| bail!("decoder"))
    })
}
fn show(yuv: &impl YUVSource, y: &[u8], u: &[u8], v: &[u8]) -> Result<ColorImage> {
    let (w, h) = yuv.dimensions();
    let (sy, su, _) = yuv.strides();
    ensure!(w * h <= 4096 * 2304);
    // Larger than any window shows it: every second pixel is enough.
    let mut px = vec![Color32::BLACK; w * h];
    frame::rgb([y, u, v], [sy, su], w, h, &mut |i, [r, g, b]| {
        px[i] = Color32::from_rgb(r, g, b)
    });
    Ok(ColorImage::new([w, h], px))
}
fn watch(p: &Player, data: &[u8], samples: &[Sample], sets: &[u8], prefix: usize) -> Result<()> {
    let config = || DecoderConfig::new().flush_after_decode(Flush::NoFlush);
    let options = || DecodeOptions::new().flush_after_decode(Flush::NoFlush);
    let mut jump = u32::MAX;
    let mut decoder = Decoder::with_api_config(OpenH264API::from_source(), config())?;
    let mut next = 0;
    // Pictures come out in the order they are shown, not as they went in.
    let mut times = BinaryHeap::new();
    let mut broken = 0;
    // Waits for the moment of a picture. False: do not show it.
    let wait = |at: f64, jump: u32, first: bool| loop {
        let c = p.clock();
        if c.jump != jump || p.stopped() {
            return false;
        }
        let ahead = at - c.now();
        if ahead <= 0.004 || first {
            return ahead > -0.12 || first;
        }
        std::thread::sleep(Duration::from_secs_f64(ahead.min(0.01)));
    };
    let put = |img| {
        let mut s = p.picture.lock().unwrap();
        s.0 += 1;
        s.1 = Some(Arc::new(img));
    };
    let mut first = true;
    while !p.stopped() {
        let c = p.clock();
        if c.jump != jump {
            jump = c.jump;
            let to = c.now();
            // The last key frame that is shown before the wanted moment.
            next = samples
                .iter()
                .enumerate()
                .filter(|(_, s)| s.is_sync && seconds(s) <= to + 0.001)
                .map(|(i, _)| i)
                .next_back()
                .unwrap_or(0);
            decoder = Decoder::with_api_config(OpenH264API::from_source(), config())?;
            times.clear();
            first = true;
        }
        let Some(s) = samples.get(next) else {
            if !times.is_empty() {
                for yuv in decoder.flush_remaining()? {
                    let Some(Reverse(at)) = times.pop() else {
                        break;
                    };
                    let at = at as f64 / 1e6;
                    if at >= p.clock().now() - 0.05 && wait(at, jump, false) {
                        put(show(&yuv, yuv.y(), yuv.u(), yuv.v())?)
                    }
                }
                times.clear();
            }
            if p.playing() && p.clock().now() as f32 >= p.length() {
                p.pause(true)
            }
            std::thread::sleep(Duration::from_millis(15));
            continue;
        };
        next += 1;
        let mut raw = bytes(data, s)?;
        let mut nal = if s.is_sync { sets.to_vec() } else { vec![] };
        while raw.len() > prefix {
            let len = raw[..prefix]
                .iter()
                .fold(0usize, |n, b| n << 8 | *b as usize);
            raw = &raw[prefix..];
            let part = raw.get(..len).context("nal")?;
            nal.extend([0, 0, 0, 1]);
            nal.extend(part);
            raw = &raw[len..];
        }
        times.push(Reverse((seconds(s) * 1e6) as i64));
        match decoder.decode_with_options(&nal, options()) {
            Ok(Some(yuv)) => {
                broken = 0;
                let Some(Reverse(at)) = times.pop() else {
                    continue;
                };
                let at = at as f64 / 1e6;
                // On the way from the key frame to the wanted moment.
                if first && at + 0.02 < p.clock().base {
                    continue;
                }
                if wait(at, jump, first) {
                    put(show(&yuv, yuv.y(), yuv.u(), yuv.v())?);
                    first = false;
                }
            }
            Ok(None) => (),
            Err(e) => {
                broken += 1;
                if broken > 20 {
                    return Err(e.into());
                }
            }
        }
    }
    Ok(())
}
fn listen(
    p: &Player,
    data: &[u8],
    samples: &[Sample],
    profile: u8,
    freq: u8,
    channels: u8,
) -> Result<()> {
    let mut params = CodecParameters::new();
    let config = [profile << 3 | freq >> 1, (freq & 1) << 7 | channels << 3];
    let rates = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    let rate = *rates.get(freq as usize).context("rate")?;
    params
        .for_codec(CODEC_TYPE_AAC)
        .with_sample_rate(rate)
        .with_extra_data(config.into());
    let mut decoder =
        symphonia_codec_aac::AacDecoder::try_new(&params, &DecoderOptions::default())?;
    let mut jump = u32::MAX;
    let mut next = 0;
    let mut mono: Vec<f32> = vec![];
    // Where the next output sample lies in `mono`, whose first is the last one before.
    let mut at = 0f64;
    let mut before = 0f32;
    while !p.stopped() {
        let c = p.clock();
        if c.jump != jump {
            jump = c.jump;
            let to = c.now();
            next = samples.partition_point(|s| seconds(s) < to);
            decoder.reset();
            (at, before) = (0., 0.);
            let start = samples.get(next).map_or(0., seconds);
            let mut q = p.sound.lock().unwrap();
            q.pcm.clear();
            q.start = (start * RATE) as i64;
            q.jump = jump;
        }
        let ready = p.sound.lock().unwrap().pcm.len() as f64 / RATE;
        let Some(s) = samples.get(next).filter(|_| ready < AHEAD) else {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        next += 1;
        mono.clear();
        let packet = Packet::new_from_slice(0, 0, s.duration, bytes(data, s)?);
        if let Ok(AudioBufferRef::F32(b)) = decoder.decode(&packet) {
            let n = b.spec().channels.count();
            for i in 0..b.frames() {
                mono.push((0..n).map(|c| b.chan(c)[i]).sum::<f32>() / n.max(1) as f32)
            }
        } else {
            // Keep the time, even if a piece is damaged.
            mono.resize(1024, 0.)
        }
        let step = rate as f64 / RATE;
        let mut out = Vec::with_capacity((mono.len() as f64 / step) as usize + 2);
        while at < mono.len() as f64 {
            let i = at as usize;
            let a = if i == 0 { before } else { mono[i - 1] };
            out.push(a + (mono[i] - a) * at.fract() as f32);
            at += step;
        }
        at -= mono.len() as f64;
        before = mono.last().copied().unwrap_or(0.);
        let mut q = p.sound.lock().unwrap();
        if p.clock().jump == q.jump {
            q.pcm.extend(out)
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn other_files_fail_quietly() {
        for data in [
            vec![],
            vec![0; 5000],
            b"\0\0\0\x18ftypmp42\0\0\0\0".to_vec(),
        ] {
            let p = Player::start(data);
            let start = Instant::now();
            while !p.failed() {
                assert!(start.elapsed() < Duration::from_secs(3));
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
    /// `WYRMCHIME_VIDEO`: MP4 of at least 3 seconds with sound.
    #[test]
    #[ignore = "Needs a video"]
    fn plays_and_jumps() {
        let p = Player::start(std::fs::read(std::env::var("WYRMCHIME_VIDEO").unwrap()).unwrap());
        std::thread::sleep(Duration::from_millis(400));
        assert!(!p.failed());
        // The first picture stands still.
        assert_eq!(p.picture().0, 1);
        let mut loud = 0;
        let mut run = |ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < end {
                let mut pcm = [0.; 960];
                p.mix(&mut pcm);
                loud += pcm.iter().any(|x| x.abs() > 0.01) as usize;
                std::thread::sleep(Duration::from_millis(20));
            }
            (p.picture().0, loud)
        };
        p.pause(false);
        let (shown, sound) = run(1000);
        println!("{} s, {shown} pictures, {sound} blocks", p.length());
        assert!(shown > 18 && sound > 25);
        p.seek(p.length() - 0.8);
        let (after, more) = run(600);
        assert!(after > shown + 8 && more > sound + 12, "{after} {more}");
        run(900);
        assert!(!p.playing() && !p.failed());
        p.stop();
    }
}
