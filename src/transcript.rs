//! Transcript on the server: one model for everyone, and every voice arrives
//! separately, so each line belongs to a name without any guessing. Only the
//! voices of people who agreed get here. Audio and text stay in memory.
use anyhow::{ensure, Context, Result};
use opus::{Channels, Decoder};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const RATE: usize = 16_000;
/// Silence that ends a passage, and the longest passage in one piece.
const PAUSE: Duration = Duration::from_millis(700);
const LONGEST: usize = 18 * RATE;
const SHORTEST: usize = RATE * 3 / 10;
/// Phonon 2.5 by Fermion Research, based on NVIDIA Parakeet TDT 0.6B v3 (CC-BY-4.0).
const MODEL: &str = "https://huggingface.co/patimweb/phonon-2.5/resolve/main/onnx";
const FILES: [(&str, u64, &str); 4] = [
    (
        "encoder.int8.onnx",
        652_200_642,
        "692eb0ff18dc31491ade19d4dfd827737e60f3ab30c0f5eaaeca360e5a0c9a39",
    ),
    (
        "decoder.int8.onnx",
        11_845_274,
        "407a7dae76661907c5b2c0255816a5a792298620924b9ee08cc3b9a7e15a7d47",
    ),
    (
        "joiner.int8.onnx",
        6_352_027,
        "6bc2910d3dd37f5c587588385a22b427b652d19da4e0509cb77a25c99f231213",
    ),
    (
        "tokens.txt",
        93_939,
        "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
    ),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub room: u8,
    pub uid: i64,
    pub name: String,
    /// Seconds since 1970 at which the passage began.
    pub start: u64,
    pub text: String,
}
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
pub enum State {
    Loading = 2,
    Missing = 3,
    Ready = 0,
}
enum Job {
    Voice {
        slot: u8,
        room: u8,
        uid: i64,
        name: String,
        seq: u16,
        data: Vec<u8>,
        at: Instant,
    },
    /// This person's passage ends here, or is thrown away.
    End(u8, bool),
}
pub struct Transcriber {
    tx: SyncSender<Job>,
    state: Arc<Mutex<State>>,
}
impl Transcriber {
    /// `None` unless the operator switched the transcript on. `out` gets every
    /// finished line, `ready` is called whenever the state changes.
    pub fn from_env(
        invite: &str,
        out: impl Fn(Line) + Send + 'static,
        changed: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let on = std::env::var("WYRMCHIME_MITSCHRIFT").unwrap_or_default();
        if !matches!(on.trim(), "1" | "ja" | "on" | "true") {
            return None;
        }
        let dir = std::env::var_os("WYRMCHIME_MODELL")
            .filter(|v| !v.is_empty())
            .map_or_else(
                || {
                    let parent = Path::new(invite).parent().unwrap_or(Path::new("."));
                    parent.join("modell")
                },
                PathBuf::from,
            );
        let (tx, rx) = sync_channel(4096);
        let state = Arc::new(Mutex::new(State::Loading));
        let shared = state.clone();
        std::thread::Builder::new()
            .name("transcript".into())
            .spawn(move || {
                let loaded = fetch(&dir).and_then(|()| load(&dir));
                let next = if loaded.is_ok() {
                    State::Ready
                } else {
                    State::Missing
                };
                *shared.lock().unwrap() = next;
                changed();
                match loaded {
                    Ok(r) => {
                        eprintln!("Wyrmchime · Mitschrift bereit");
                        work(rx, &|audio| recognise(&r, audio), &out)
                    }
                    Err(e) => eprintln!("Wyrmchime · Mitschrift nicht verfügbar: {e:#}"),
                }
            })
            .ok()?;
        Some(Self { tx, state })
    }
    pub fn state(&self) -> State {
        *self.state.lock().unwrap()
    }
    pub fn voice(&self, slot: u8, room: u8, uid: i64, name: &str, d: &[u8]) {
        if d.len() < 3 {
            return;
        }
        // If recognition cannot keep up, audio is lost, never the voice chat.
        let _ = self.tx.try_send(Job::Voice {
            slot,
            room,
            uid,
            name: name.to_owned(),
            seq: u16::from_be_bytes([d[0], d[1]]),
            data: d[2..].to_vec(),
            at: Instant::now(),
        });
    }
    /// `keep`: what was said so far may still be written down.
    pub fn end(&self, slot: u8, keep: bool) {
        let _ = self.tx.try_send(Job::End(slot, keep));
    }
}
fn load(dir: &Path) -> Result<OfflineRecognizer> {
    let file = |name: &str| Some(dir.join(name).to_string_lossy().into_owned());
    let mut c = OfflineRecognizerConfig::default();
    let m = &mut c.model_config;
    m.transducer = OfflineTransducerModelConfig {
        encoder: file("encoder.int8.onnx"),
        decoder: file("decoder.int8.onnx"),
        joiner: file("joiner.int8.onnx"),
    };
    m.tokens = file("tokens.txt");
    m.model_type = Some("nemo_transducer".into());
    // Leaves cores for the voices; more than four do not help anyway.
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    m.num_threads = (cores / 2).clamp(1, 4) as i32;
    c.feat_config.sample_rate = RATE as i32;
    OfflineRecognizer::create(&c).context("Das Sprachmodell lässt sich nicht laden.")
}
fn recognise(r: &OfflineRecognizer, audio: &[f32]) -> String {
    let s = r.create_stream();
    s.accept_waveform(RATE as i32, audio);
    r.decode(&s);
    s.get_result().map(|r| r.text).unwrap_or_default()
}
fn digest(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut sum = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(hex::encode(sum.finish()));
        }
        sum.update(&buf[..n]);
    }
}
/// Loads missing model files once. Every file must match its known checksum.
fn fetch(dir: &Path) -> Result<()> {
    let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
    let missing = FILES
        .iter()
        .filter(|(n, len, _)| size(&dir.join(n)) != *len);
    for (name, len, sum) in missing {
        std::fs::create_dir_all(dir)?;
        eprintln!(
            "Wyrmchime · Mitschrift: lade {name} ({} MB)",
            len / 1_000_000
        );
        let part = dir.join(format!("{name}.part"));
        let answer = ureq::get(format!("{MODEL}/{name}"))
            .call()
            .context("Das Sprachmodell ist nicht erreichbar.")?;
        let mut body = answer.into_body().into_reader().take(len + 1);
        let mut file = std::fs::File::create(&part)?;
        std::io::copy(&mut body, &mut file)?;
        file.flush()?;
        if digest(&part)? != *sum {
            let _ = std::fs::remove_file(&part);
            anyhow::bail!("{name}: falsche Prüfsumme");
        }
        std::fs::rename(&part, dir.join(name))?;
    }
    ensure!(FILES.iter().all(|(n, len, _)| size(&dir.join(n)) == *len));
    Ok(())
}

struct Passage {
    decoder: Decoder,
    room: u8,
    uid: i64,
    name: String,
    next: Option<u16>,
    pcm: Vec<f32>,
    start: u64,
    last: Instant,
}
impl Passage {
    fn add(&mut self, seq: u16, data: &[u8]) {
        let mut buf = [0f32; RATE / 50];
        if let Some(next) = self.next {
            let gap = seq.wrapping_sub(next);
            if gap >= 32768 {
                return;
            }
            // Short losses are bridged like for a listener.
            for _ in 0..gap.min(5) {
                if let Ok(n) = self.decoder.decode_float(&[], &mut buf, false) {
                    self.pcm.extend(&buf[..n]);
                }
            }
        }
        self.next = Some(seq.wrapping_add(1));
        if let Ok(n) = self.decoder.decode_float(data, &mut buf, false) {
            self.pcm.extend(&buf[..n]);
        }
    }
    /// Takes the audio up to the quietest moment near the end.
    fn cut(&mut self) -> Vec<f32> {
        let window = RATE / 10;
        let from = self.pcm.len().saturating_sub(4 * RATE) / window;
        let at = (from..self.pcm.len() / window)
            .min_by(|a, b| {
                let loud = |i: usize| -> f32 {
                    self.pcm[i * window..(i + 1) * window]
                        .iter()
                        .map(|v| v * v)
                        .sum()
                };
                loud(*a).total_cmp(&loud(*b))
            })
            .map_or(self.pcm.len(), |i| i * window + window / 2);
        let rest = self.pcm.split_off(at);
        std::mem::replace(&mut self.pcm, rest)
    }
}
fn clock() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
fn work(rx: Receiver<Job>, recognise: &dyn Fn(&[f32]) -> String, out: &dyn Fn(Line)) {
    let mut open: HashMap<u8, Passage> = HashMap::new();
    let finish = |p: &Passage, pcm: Vec<f32>| {
        if pcm.len() < SHORTEST {
            return;
        }
        let text = recognise(&pcm).trim().to_owned();
        if !text.is_empty() {
            out(Line {
                room: p.room,
                uid: p.uid,
                name: p.name.clone(),
                start: p.start,
                text,
            })
        }
    };
    loop {
        let mut now = Instant::now();
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Job::Voice {
                slot,
                room,
                uid,
                name,
                seq,
                data,
                at,
            }) => {
                // While recognising, jobs wait: their own time counts.
                now = at;
                let stale = open.get(&slot).is_some_and(|p| {
                    p.uid != uid || p.room != room || at.saturating_duration_since(p.last) > PAUSE
                });
                if stale {
                    let p = open.remove(&slot).unwrap();
                    finish(&p, p.pcm.clone());
                }
                if let std::collections::hash_map::Entry::Vacant(e) = open.entry(slot) {
                    let Ok(decoder) = Decoder::new(RATE as u32, Channels::Mono) else {
                        continue;
                    };
                    e.insert(Passage {
                        decoder,
                        room,
                        uid,
                        name,
                        next: None,
                        pcm: Vec::new(),
                        start: clock().saturating_sub(at.elapsed().as_secs()),
                        last: at,
                    });
                }
                let p = open.get_mut(&slot).unwrap();
                p.last = at;
                p.add(seq, &data);
                if p.pcm.len() >= LONGEST {
                    let pcm = p.cut();
                    let secs = (pcm.len() / RATE) as u64;
                    finish(p, pcm);
                    p.start += secs;
                }
            }
            Ok(Job::End(slot, keep)) => {
                if let Some(p) = open.remove(&slot).filter(|_| keep) {
                    finish(&p, p.pcm.clone());
                }
            }
            Err(RecvTimeoutError::Timeout) => (),
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let done: Vec<u8> = open
            .iter()
            .filter(|(_, p)| now.saturating_duration_since(p.last) > PAUSE)
            .map(|(s, _)| *s)
            .collect();
        for slot in done {
            let p = open.remove(&slot).unwrap();
            finish(&p, p.pcm.clone());
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn packets(n: usize) -> Vec<Vec<u8>> {
        let mut e = opus::Encoder::new(48000, Channels::Mono, opus::Application::Voip).unwrap();
        (0..n)
            .map(|i| {
                let pcm: Vec<f32> = (0..960)
                    .map(|j| 0.3 * ((i * 960 + j) as f32 / 30.).sin())
                    .collect();
                let mut out = vec![0; 400];
                let len = e.encode_float(&pcm, &mut out).unwrap();
                out.truncate(len);
                out
            })
            .collect()
    }
    #[test]
    fn voices_become_separate_named_lines() {
        let (tx, rx) = sync_channel(4096);
        let base = Instant::now();
        let p = packets(1000);
        let say = |slot: u8, name: &str, from: u64, n: usize| {
            for (i, d) in p.iter().take(n).enumerate() {
                tx.send(Job::Voice {
                    slot,
                    room: 1,
                    uid: slot as i64,
                    name: name.into(),
                    seq: i as u16,
                    data: d.clone(),
                    at: base + Duration::from_millis(from + i as u64 * 20),
                })
                .unwrap();
            }
        };
        say(1, "Mira", 0, 50);
        say(2, "Jörg", 500, 100);
        // Too short to be speech, taken back, and longer than one passage.
        say(3, "Tom", 4000, 5);
        say(4, "Ava", 4000, 60);
        tx.send(Job::End(4, false)).unwrap();
        say(5, "Selene", 9000, 1000);
        drop(tx);
        let lines = Mutex::new(vec![]);
        work(rx, &|a| format!("{}", a.len() / 1600), &|l| {
            lines.lock().unwrap().push((l.name, l.text))
        });
        let lines = lines.into_inner().unwrap();
        assert!(lines.contains(&("Mira".into(), "10".into())), "{lines:?}");
        assert!(lines.contains(&("Jörg".into(), "20".into())), "{lines:?}");
        assert!(!lines.iter().any(|l| l.0 == "Tom" || l.0 == "Ava"));
        assert!(lines.iter().any(|l| l.0 == "Selene"));
    }
}
