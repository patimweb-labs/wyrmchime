//! Decodes what the others send, away from voice and window.
use super::codec::Decoder;
use crossbeam_channel::{bounded, Receiver, Sender};
use eframe::egui::ColorImage;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Person and kind of picture (`server::SCREEN` or `server::CAM`).
pub type Source = (u8, u8);
/// Newest picture per source with a counter that changes with every picture.
pub type Pictures = Arc<Mutex<HashMap<Source, (u64, Arc<ColorImage>)>>>;
enum Job {
    Frame(Source, bool, u16, Vec<u8>),
    Forget(Source),
    Clear,
}
pub struct Viewer {
    tx: Sender<Job>,
    pub pictures: Pictures,
    /// Sources that need a key frame.
    pub lost: Receiver<Source>,
}
impl Default for Viewer {
    fn default() -> Self {
        let (tx, rx) = bounded::<Job>(128);
        let (ask, lost) = bounded(64);
        let pictures = Pictures::default();
        let shared = pictures.clone();
        std::thread::Builder::new()
            .name("watch".into())
            .spawn(move || {
                let mut all: HashMap<Source, (Decoder, Instant)> = HashMap::new();
                let mut count = 0;
                for job in rx {
                    match job {
                        Job::Forget(s) => {
                            all.remove(&s);
                            shared.lock().unwrap().remove(&s);
                        }
                        Job::Clear => {
                            all.clear();
                            shared.lock().unwrap().clear();
                        }
                        Job::Frame(s, key, seq, data) => {
                            let now = Instant::now();
                            if let std::collections::hash_map::Entry::Vacant(e) = all.entry(s) {
                                let Ok(d) = Decoder::new() else { continue };
                                e.insert((d, now - Duration::from_secs(5)));
                            }
                            let (d, asked) = all.get_mut(&s).unwrap();
                            d.push(seq, key, data, now, |img| {
                                count += 1;
                                shared.lock().unwrap().insert(s, (count, Arc::new(img)));
                            });
                            if d.broken() && now.duration_since(*asked) > Duration::from_secs(1) {
                                *asked = now;
                                let _ = ask.try_send(s);
                            }
                        }
                    }
                }
            })
            .unwrap();
        Self { tx, pictures, lost }
    }
}
impl Viewer {
    pub fn push(&self, s: Source, key: bool, seq: u16, data: &[u8]) {
        // A full queue is a gap like any other: the decoder asks for a key frame.
        let _ = self.tx.try_send(Job::Frame(s, key, seq, data.to_vec()));
    }
    pub fn forget(&self, s: Source) {
        let _ = self.tx.send(Job::Forget(s));
    }
    pub fn clear(&self) {
        let _ = self.tx.send(Job::Clear);
    }
}
