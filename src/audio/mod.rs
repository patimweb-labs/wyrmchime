// Device callbacks only exchange bounded sample blocks. Network, codec, echo
// cancellation and UI never block an audio callback.
pub mod deck;
/// Two seconds of post-filter, pre-gain levels, plus filter warmup.
pub const MEASURE_BLOCKS: usize = 250;
mod filter;
use anyhow::{anyhow, Result};
use crossbeam_channel::{bounded, Receiver, Sender};
use filter::{Block, Filter};
use opus::{Application, Bitrate, Channels, Decoder, Encoder};
use sdl2::audio::{AudioCallback, AudioDevice, AudioSpecDesired};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub input: String,
    pub output: String,
    pub reference: String,
    pub gain: f32,
    pub volume: f32,
    pub gate_db: f32,
    pub ptt: bool,
    /// Number from `keys`, 0 is F8.
    pub ptt_key: u16,
    /// What is printed on that key.
    pub ptt_name: String,
    pub aec: bool,
    pub denoise: bool,
    pub delay_ms: i32,
    pub bitrate: i32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            input: String::new(),
            output: String::new(),
            reference: String::new(),
            gain: 1.,
            volume: 0.8,
            gate_db: -48.,
            ptt: false,
            ptt_key: 0,
            ptt_name: "F8".into(),
            aec: true,
            denoise: true,
            delay_ms: 40,
            bitrate: 32000,
        }
    }
}
#[derive(Default, Clone)]
pub struct Devices {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}
pub fn devices(sys: &sdl2::AudioSubsystem) -> Devices {
    Devices {
        inputs: (0..sys.num_audio_capture_devices().unwrap_or(0))
            .filter_map(|i| sys.audio_capture_device_name(i).ok())
            .collect(),
        outputs: (0..sys.num_audio_playback_devices().unwrap_or(0))
            .filter_map(|i| sys.audio_playback_device_name(i).ok())
            .collect(),
    }
}
struct Collector {
    tx: Sender<Block>,
    pcm: Block,
    pos: usize,
}
impl Collector {
    fn new(tx: Sender<Block>) -> Self {
        Self {
            tx,
            pcm: [0.; 480],
            pos: 0,
        }
    }
    fn feed(&mut self, samples: &[f32]) {
        for &x in samples {
            self.pcm[self.pos] = x;
            self.pos += 1;
            if self.pos == 480 {
                let _ = self.tx.try_send(self.pcm);
                self.pos = 0;
            }
        }
    }
}
impl AudioCallback for Collector {
    type Channel = f32;
    fn callback(&mut self, data: &mut [f32]) {
        self.feed(data)
    }
}
struct Playback {
    rx: Receiver<Block>,
    reference: Collector,
    block: Block,
    pos: usize,
}
impl AudioCallback for Playback {
    type Channel = f32;
    fn callback(&mut self, data: &mut [f32]) {
        for x in data.iter_mut() {
            if self.pos == 480 {
                self.block = self.rx.try_recv().unwrap_or([0.; 480]);
                self.pos = 0;
            }
            *x = self.block[self.pos];
            self.pos += 1;
        }
        // The actual post-mix, post-volume signal, including underrun silence.
        self.reference.feed(data)
    }
}
pub fn encoder(rate: i32, loss: u8) -> Result<Encoder> {
    let mut e = Encoder::new(48000, Channels::Mono, Application::Voip)?;
    configure(&mut e, rate, loss)?;
    e.set_dtx(true)?;
    Ok(e)
}
/// Voice settings would tear music apart.
fn music_encoder() -> Result<Encoder> {
    let mut e = Encoder::new(48000, Channels::Mono, Application::Audio)?;
    e.set_bitrate(Bitrate::Bits(96000))?;
    e.set_inband_fec(true)?;
    e.set_packet_loss_perc(3)?;
    Ok(e)
}
fn configure(e: &mut Encoder, rate: i32, loss: u8) -> Result<()> {
    e.set_bitrate(Bitrate::Bits(rate.clamp(12000, 64000)))?;
    e.set_inband_fec(loss > 0)?;
    e.set_packet_loss_perc(loss.min(30) as i32)?;
    Ok(())
}
pub struct Track {
    decoder: Decoder,
    queue: HashMap<u16, Vec<u8>>,
    next: u16,
    due: Instant,
    last: Instant,
    misses: u8,
    delay: u64,
    good: u16,
}
impl Track {
    pub fn new() -> Result<Self> {
        Ok(Self {
            decoder: Decoder::new(48000, Channels::Mono)?,
            queue: HashMap::new(),
            next: 0,
            due: Instant::now(),
            last: Instant::now(),
            misses: 3,
            delay: 40,
            good: 0,
        })
    }
    pub fn packet(&mut self, seq: u16, data: &[u8], now: Instant) {
        let delta = seq.wrapping_sub(self.next);
        if self.misses < 3
            && now.duration_since(self.last) < Duration::from_millis(300)
            && delta >= 32768
        {
            self.delay = (self.delay + 10).min(100);
            self.good = 0;
            return;
        }
        if self.misses >= 3
            || delta >= 16
            || now.duration_since(self.last) > Duration::from_millis(300)
        {
            self.queue.clear();
            self.next = seq;
            self.due = now + Duration::from_millis(self.delay);
            self.misses = 0;
        }
        self.last = now;
        self.queue.insert(seq, data.to_vec());
    }
    pub fn render(&mut self, now: Instant) -> [f32; 960] {
        let mut pcm = [0.; 960];
        if self.misses >= 3 || now < self.due {
            return pcm;
        }
        let packet = self.queue.remove(&self.next);
        self.next = self.next.wrapping_add(1);
        self.due += Duration::from_millis(20);
        let result = if let Some(d) = packet {
            self.misses = 0;
            self.good += 1;
            if self.good >= 250 {
                self.good = 0;
                self.delay = self.delay.saturating_sub(10).max(30)
            }
            self.decoder.decode_float(&d, &mut pcm, false)
        } else {
            self.misses += 1;
            if let Some(d) = self.queue.get(&self.next) {
                self.decoder.decode_float(d, &mut pcm, true)
            } else {
                self.decoder.decode_float(&[], &mut pcm, false)
            }
        };
        if result.is_err() {
            pcm.fill(0.)
        }
        pcm
    }
}

/// Other sound for the speakers, 48 kHz mono, such as a video in the chat.
/// As part of the mix it does not come back through the microphone.
pub trait Source: Send + Sync {
    fn mix(&self, out: &mut [f32]);
}
pub struct Engine {
    pub extra: Option<std::sync::Arc<dyn Source>>,
    /// Own sounds for the room. While they play, a clock sets the pace
    /// instead of the microphone, which may be closed.
    pub deck: std::sync::Arc<deck::Deck>,
    music: Encoder,
    beat: Option<Instant>,
    voices: VecDeque<[f32; 960]>,
    heard: VecDeque<f32>,
    mic: Option<AudioDevice<Collector>>,
    speakers: AudioDevice<Playback>,
    monitor: Option<AudioDevice<Collector>>,
    input: Receiver<Block>,
    output: Sender<Block>,
    reference: Receiver<Block>,
    filter: Option<Filter>,
    pub tracks: HashMap<u8, Track>,
    pub gains: HashMap<u8, f32>,
    pub settings: Settings,
    enc: Encoder,
    pub rate: i32,
    loss: u8,
    capturing: bool,
    pair: Option<Block>,
    hang: u8,
    pub level: f32,
    measurement: Option<Vec<(f32, f32)>>,
    pub played: f32,
    pub speaking: bool,
    tone: usize,
}
fn spec() -> AudioSpecDesired {
    AudioSpecDesired {
        freq: Some(48000),
        channels: Some(1),
        samples: Some(512),
    }
}
fn selected(s: &str) -> Option<&str> {
    (!s.is_empty()).then_some(s)
}
fn capture(
    sys: &sdl2::AudioSubsystem,
    name: &str,
    tx: Sender<Block>,
) -> Result<AudioDevice<Collector>> {
    sys.open_capture(selected(name), &spec(), |_| Collector::new(tx))
        .map_err(|e| anyhow!("Eingabe: {name} · {e}"))
}
impl Engine {
    pub fn new(sys: &sdl2::AudioSubsystem, settings: Settings) -> Result<Self> {
        let (out, rx) = bounded(6);
        let (to_ref, mut reference) = bounded(16);
        let speakers = sys
            .open_playback(selected(&settings.output), &spec(), |_| Playback {
                rx,
                reference: Collector::new(to_ref),
                block: [0.; 480],
                pos: 480,
            })
            .map_err(|e| anyhow!("Ausgabe: {e}"))?;
        let monitor = if settings.aec && !settings.reference.is_empty() {
            anyhow::ensure!(
                settings.reference != settings.input,
                "Echo-Referenz und Mikrofon müssen verschieden sein."
            );
            let (tx, recv) = bounded(16);
            reference = recv;
            Some(capture(sys, &settings.reference, tx)?)
        } else {
            None
        };
        let filter = if settings.aec {
            Some(Filter::new(settings.delay_ms, settings.denoise)?)
        } else {
            None
        };
        let rate = settings.bitrate.clamp(16000, 64000);
        let enc = encoder(rate, 0)?;
        speakers.resume();
        Ok(Self {
            extra: None,
            deck: Default::default(),
            music: music_encoder()?,
            beat: None,
            voices: VecDeque::new(),
            heard: VecDeque::new(),
            mic: None,
            speakers,
            monitor,
            input: crossbeam_channel::never(),
            output: out,
            reference,
            filter,
            tracks: HashMap::new(),
            gains: HashMap::new(),
            settings,
            enc,
            rate,
            loss: 0,
            capturing: false,
            pair: None,
            hang: 0,
            level: 0.,
            measurement: None,
            played: 0.,
            speaking: false,
            tone: 0,
        })
    }
    pub fn tone(&mut self) {
        self.tone = 28800;
    }
    pub fn adapt(&mut self, loss: u8) -> Result<()> {
        self.loss = loss;
        self.rate = match loss {
            8.. => 16000,
            3..=7 => self.rate.min(22000),
            0 => (self.rate + 2000).min(self.settings.bitrate),
            _ => self.rate,
        };
        configure(&mut self.enc, self.rate, loss)
    }
    pub fn forget(&mut self, id: u8) {
        self.tracks.remove(&id);
        self.gains.remove(&id);
    }
    pub fn clear(&mut self) {
        self.tracks.clear();
        self.gains.clear();
        self.hang = 0;
        self.pair = None;
        self.speaking = false;
    }
    pub fn receive(&mut self, id: u8, seq: u16, d: &[u8]) -> Result<()> {
        if let std::collections::hash_map::Entry::Vacant(e) = self.tracks.entry(id) {
            e.insert(Track::new()?);
        }
        self.tracks
            .get_mut(&id)
            .unwrap()
            .packet(seq, d, Instant::now());
        Ok(())
    }
    pub fn begin_measurement(&mut self) {
        self.measurement = Some(Vec::with_capacity(MEASURE_BLOCKS));
    }
    pub fn measurement(&self) -> &[(f32, f32)] {
        self.measurement.as_deref().unwrap_or_default()
    }
    pub fn step(
        &mut self,
        sys: &sdl2::AudioSubsystem,
        listen: bool,
        talk: bool,
        testing: bool,
        play: bool,
    ) -> Result<Vec<Vec<u8>>> {
        let mut packets = Vec::new();
        let active = talk || testing;
        if active != self.capturing {
            if active {
                let (tx, rx) = bounded(12);
                let device = capture(sys, &self.settings.input, tx)?;
                self.input = rx;
                if let Some(m) = &self.monitor {
                    m.resume()
                }
                device.resume();
                self.mic = Some(device);
            } else {
                self.mic = None;
                if let Some(m) = &self.monitor {
                    m.pause()
                }
                self.level = 0.;
                self.hang = 0;
                self.speaking = false;
            }
            self.pair = None;
            self.capturing = active;
        }
        if self.speakers.status() == sdl2::audio::AudioStatus::Stopped {
            anyhow::bail!("Ausgabe getrennt")
        }
        if self.output.len() < 2 {
            let mut mix = [0f32; 960];
            let now = Instant::now();
            for (id, t) in &mut self.tracks {
                let gain = self.gains.get(id).copied().unwrap_or(1.);
                let part = t.render(now);
                if listen {
                    for (x, s) in mix.iter_mut().zip(part) {
                        *x += s * gain;
                    }
                }
            }
            if let Some(e) = &self.extra {
                e.mix(&mut mix)
            }
            let n = self.heard.len().min(960);
            for (x, s) in mix.iter_mut().zip(self.heard.drain(..n)) {
                *x += s
            }
            for x in &mut mix {
                if self.tone > 0 {
                    let t = (28800 - self.tone) as f32 / 48000.;
                    *x += 0.18
                        * (t * std::f32::consts::TAU * if t < 0.3 { 440. } else { 660. }).sin()
                        * (std::f32::consts::PI * t / 0.6).sin();
                    self.tone -= 1;
                }
                *x = (*x * self.settings.volume).clamp(-1., 1.);
            }
            self.played = rms(&mix);
            for block in mix.as_chunks::<480>().0 {
                let _ = self.output.try_send(*block);
            }
        }
        while let Ok(block) = self.reference.try_recv() {
            if let Some(f) = &mut self.filter {
                f.render(&block)?
            }
        }
        let music = play && !testing && self.deck.active();
        if !active {
            if music {
                self.speaking = false;
            }
            self.play(music, &mut packets)?;
            return Ok(packets);
        }
        if self
            .mic
            .as_ref()
            .is_some_and(|m| m.status() == sdl2::audio::AudioStatus::Stopped)
        {
            anyhow::bail!("Eingabe getrennt")
        }
        while let Ok(input) = self.input.try_recv() {
            let filtered = if let Some(f) = &mut self.filter {
                f.clean(&input)?
            } else {
                input
            };
            if testing {
                if let Some(samples) = &mut self.measurement {
                    if samples.len() < MEASURE_BLOCKS {
                        samples.push((
                            rms(&filtered),
                            filtered.iter().map(|x| x.abs()).fold(0., f32::max),
                        ));
                    }
                }
            }
            let block = filtered.map(|v| (v * self.settings.gain).clamp(-1., 1.));
            self.level = rms(&block).max(self.level * 0.85);
            if testing {
                self.pair = None;
                self.speaking = false;
                continue;
            }
            let Some(first) = self.pair.take() else {
                self.pair = Some(block);
                continue;
            };
            let mut frame = [0.; 960];
            frame[..480].copy_from_slice(&first);
            frame[480..].copy_from_slice(&block);
            if self.settings.ptt
                || self.settings.gate_db <= -80.
                || rms(&frame) > 10f32.powf(self.settings.gate_db / 20.)
            {
                self.hang = 13
            }
            self.speaking = self.hang > 0;
            if self.speaking {
                self.hang -= 1;
                if music {
                    if self.voices.len() > 3 {
                        self.voices.pop_front();
                    }
                    self.voices.push_back(frame);
                    continue;
                }
                let mut data = vec![0; 400];
                let n = self.enc.encode_float(&frame, &mut data)?;
                data.truncate(n);
                packets.push(data);
            }
        }
        self.play(music, &mut packets)?;
        Ok(packets)
    }
    /// Sends own sounds together with the own voice, 20 ms at a time.
    fn play(&mut self, on: bool, packets: &mut Vec<Vec<u8>>) -> Result<()> {
        if !on {
            self.beat = None;
            self.voices.clear();
            return Ok(());
        }
        let now = Instant::now();
        let mut beat = self.beat.unwrap_or(now);
        if now.duration_since(beat) > Duration::from_millis(200) {
            beat = now;
        }
        while beat <= now {
            beat += Duration::from_millis(20);
            let mut frame = self.deck.pull();
            // Not more than a short delay for the own ears.
            if self.heard.len() < 4800 {
                self.heard.extend(frame);
            }
            if let Some(voice) = self.voices.pop_front() {
                for (x, v) in frame.iter_mut().zip(voice) {
                    // The voice stays on top of the music.
                    *x = *x * 0.5 + v
                }
            }
            let frame = frame.map(|x| x.clamp(-1., 1.));
            let mut data = vec![0; 400];
            let n = self.music.encode_float(&frame, &mut data)?;
            data.truncate(n);
            packets.push(data);
        }
        self.beat = Some(beat);
        Ok(())
    }
}
fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt()
}
#[test]
fn sequence_wrap_reordering_and_concealment() -> Result<()> {
    let mut e = encoder(32000, 5)?;
    let data = std::array::from_fn::<_, 960, _>(|i| 0.2 * (i as f32 / 16.).sin());
    let mut buf = [0; 400];
    let n = e.encode_float(&data, &mut buf)?;
    let mut t = Track::new()?;
    let now = Instant::now();
    for seq in [65534, 0, 65535, 2] {
        t.packet(seq, &buf[..n], now)
    }
    for i in 0..5 {
        let pcm = t.render(now + Duration::from_millis(50 + i * 20));
        assert!(rms(&pcm) > 0.001);
    }
    assert_eq!(t.next, 3);
    Ok(())
}

#[test]
fn bursts_loss_and_jitter_recover() -> Result<()> {
    for loss in [1, 5, 10, 20] {
        let mut enc = encoder(32000, loss)?;
        let mut track = Track::new()?;
        let start = Instant::now();
        let mut events = vec![];
        for i in 0..400u16 {
            let frame = std::array::from_fn::<_, 960, _>(|j| {
                0.2 * ((j + 960 * i as usize) as f32 / 17.).sin()
            });
            let mut buf = [0; 400];
            let n = enc.encode_float(&frame, &mut buf)?;
            if i < 300 && (i * 37) % 100 < u16::from(loss) {
                continue;
            }
            let delay = if (120..128).contains(&i) {
                160
            } else {
                (i * 13) % 31
            };
            events.push((20 * i + delay, i, buf[..n].to_vec()));
        }
        events.sort_by_key(|e| e.0);
        let mut events = events.into_iter().peekable();
        let mut recovered = 0;
        for ms in (0..8000).step_by(5) {
            let now = start + Duration::from_millis(ms);
            while events.peek().is_some_and(|e| u64::from(e.0) <= ms) {
                let (_, i, bytes) = events.next().unwrap();
                track.packet(i, &bytes, now);
            }
            if ms % 20 == 0 {
                let decoded = track.render(now);
                assert!(decoded.iter().all(|v| v.is_finite()));
                if ms >= 6800 && rms(&decoded) > 0.001 {
                    recovered += 1
                }
            }
        }
        assert!(
            recovered >= 55,
            "{loss}% loss, {recovered}/60 good final frames"
        );
    }
    Ok(())
}
