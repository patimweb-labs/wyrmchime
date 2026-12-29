//! Sends one source (camera or screen) into the room. The newest picture is
//! encoded only when the line has room for it, so nothing ever queues up.
use super::{codec::Encoder, effects, rate::Rate, Live, Slot};
use crate::net::Media;
use crate::server::{CAM, SCREEN};
use anyhow::Result;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use wyrmchime_e2e::Sealer;

#[derive(Default)]
struct Control {
    stop: AtomicBool,
    wanted: AtomicBool,
    /// 1: key frame wanted, 2: and a viewer's line is too slow.
    key: AtomicU8,
    bps: AtomicU32,
}
pub struct Publisher(Arc<Control>);
impl Drop for Publisher {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Relaxed)
    }
}
struct Plan {
    fps: f32,
    start: u32,
    min: u32,
    max: u32,
    /// Bit rate from which each width is worth it.
    widths: &'static [(u32, usize)],
}
fn plan(media: u8, hd: bool, motion: bool) -> Plan {
    match (media, hd, motion) {
        (CAM, false, _) => Plan {
            fps: 25.,
            start: 500_000,
            min: 90_000,
            max: 900_000,
            widths: &[(180_000, 640), (0, 320)],
        },
        (CAM, true, _) => Plan {
            fps: 25.,
            start: 1_200_000,
            min: 90_000,
            max: 2_200_000,
            widths: &[(700_000, 1280), (180_000, 640), (0, 320)],
        },
        (_, _, false) => Plan {
            fps: 15.,
            start: 2_500_000,
            min: 200_000,
            max: 6_000_000,
            widths: &[(900_000, 1920), (350_000, 1280), (0, 960)],
        },
        _ => Plan {
            fps: 30.,
            start: 2_500_000,
            min: 200_000,
            max: 6_000_000,
            widths: &[(900_000, 1280), (350_000, 960), (0, 640)],
        },
    }
}
impl Publisher {
    pub fn start(
        media: u8,
        room: u8,
        source: Arc<Slot>,
        cam: Arc<Slot>,
        live: Live,
        out: Media,
        sealer: Sealer,
    ) -> Self {
        let control = Arc::new(Control::default());
        let c = control.clone();
        std::thread::Builder::new()
            .name(
                if media == CAM {
                    "send-cam"
                } else {
                    "send-screen"
                }
                .into(),
            )
            .spawn(move || {
                if let Err(e) = run(media, room, &source, &cam, &live, &out, &sealer, &c) {
                    eprintln!("Wyrmchime · Video: {e:#}");
                }
            })
            .unwrap();
        Self(control)
    }
    /// Without viewers nothing is encoded at all.
    pub fn wanted(&self, on: bool) {
        self.0.wanted.store(on, Ordering::Relaxed)
    }
    pub fn key(&self, congested: bool) {
        self.0.key.fetch_max(1 + congested as u8, Ordering::Relaxed);
    }
    /// Bits per second really sent.
    pub fn bps(&self) -> u32 {
        self.0.bps.load(Ordering::Relaxed)
    }
}
#[allow(clippy::too_many_arguments)]
fn run(
    media: u8,
    room: u8,
    source: &Slot,
    cam: &Slot,
    live: &Live,
    out: &Media,
    sealer: &Sealer,
    c: &Control,
) -> Result<()> {
    let settings = || live.lock().unwrap().clone();
    let mut set = settings();
    let mut p = plan(media, set.hd, set.motion);
    let begin = Instant::now();
    let mut rate = Rate::new(p.start, p.min, p.max, begin);
    let mut enc = Encoder::new(media == SCREEN, p.fps, rate.bps, set.gpu)?;
    // Anywhere, so that a restart is not mistaken for old pictures.
    let mut seq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_micros() as u16);
    let (mut seen, mut level) = ((0, 0), 0);
    let (mut key, mut held, mut polish, mut bytes, mut size) = (true, false, 0u8, 0usize, 20_000);
    let mut counted = begin;
    let mut next = begin;
    while !c.stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if !c.wanted.load(Ordering::Relaxed) {
            key = true;
            c.bps.store(0, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        let asked = c.key.swap(0, Ordering::Relaxed);
        key |= asked > 0;
        if asked > 1 {
            // Everyone gets the same picture, so do not follow one slow
            // viewer all the way down.
            let floor = p.start / 4;
            if rate.bps > floor {
                rate.reduce(rate.bps, now);
            }
        }
        if rate.due(now) {
            let secs = now.duration_since(counted).as_secs_f32().max(0.1);
            let used = (bytes as f32 * 8. / secs) as u32;
            c.bps.store(used, Ordering::Relaxed);
            rate.update(out.health(), used, held, now);
            enc.set_rate(rate.bps);
            (counted, bytes, held) = (now, 0, false);
            let new = settings();
            if (new.motion, new.hd, new.gpu) != (set.motion, set.hd, set.gpu) {
                p = plan(media, new.hd, new.motion);
                rate = Rate::new(rate.bps.max(p.start / 2), p.min, p.max, now);
                enc = Encoder::new(media == SCREEN, p.fps, rate.bps, new.gpu)?;
                (level, key) = (0, true);
            }
            set = new;
            // Some reserve before going up again avoids switching back and forth.
            while rate.bps < p.widths[level].0 {
                level += 1;
            }
            if level > 0 && rate.bps > p.widths[level - 1].0 / 2 * 3 {
                level -= 1;
            }
        }
        if now < next {
            std::thread::sleep((next - now).min(Duration::from_millis(4)));
            continue;
        }
        let overlay = {
            let o = live.lock().unwrap().overlay;
            (media == SCREEN && o.on).then_some(o)
        };
        let (n, shot) = source.get();
        let (m, face) = if overlay.is_some() {
            cam.get()
        } else {
            (0, None)
        };
        let Some(shot) = shot else {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        if (n, m) != seen {
            polish = 6;
        } else if !key {
            // Nothing moves: sharpen a few times, then stay silent.
            if polish == 0 {
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }
            polish -= 1;
        }
        if !out.ready(size) {
            held = true;
            std::thread::sleep(Duration::from_millis(3));
            continue;
        }
        seen = (n, m);
        next = (next + Duration::from_secs_f32(1. / p.fps)).max(now);
        let w = p.widths[level].1.min(shot.frame.w);
        let h = shot.frame.h * w / shot.frame.w;
        let mut composed;
        let mut frame = &shot.frame;
        if w != frame.w || face.is_some() {
            composed = frame.cover(w, h)?;
            if let (Some(o), Some(face)) = (&overlay, &face) {
                effects::overlay(&mut composed, face, o)?;
            }
            frame = &composed;
        }
        let ms = begin.elapsed().as_millis() as u64;
        for (is_key, data) in enc.encode(frame, key, ms)? {
            key &= !is_key;
            let mut msg = Vec::with_capacity(data.len() + 6);
            msg.extend([12, room, media, is_key as u8]);
            msg.extend(seq.to_be_bytes());
            // Without keys nothing leaves. The others then need a key frame.
            let Some(sealed) = sealer.seal(&msg[1..], &data) else {
                (key, held) = (true, true);
                next = now + Duration::from_millis(100);
                break;
            };
            msg.extend(sealed);
            if !is_key {
                size = (size * 7 + msg.len()) / 8;
            }
            seq = seq.wrapping_add(1);
            bytes += msg.len();
            if !out.send(msg.into(), media == CAM) {
                // The next pictures would build on one that nobody has.
                (key, held) = (true, true);
                next = now + Duration::from_millis(100);
                break;
            }
        }
    }
    Ok(())
}
