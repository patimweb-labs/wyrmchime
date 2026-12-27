//! H.264 through OpenH264, built from source. Only changes travel; a complete
//! picture (key frame) follows when somebody needs one.
use super::frame::{self, Frame};
use anyhow::{ensure, Result};
use openh264::{
    decoder::{self, DecodeOptions, Flush},
    encoder::{self, BitRate, EncoderConfig, FrameRate, IntraFramePeriod, RateControlMode},
    formats::YUVSource,
    OpenH264API, Timestamp,
};
use openh264_sys2 as sys;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

impl YUVSource for Frame {
    fn dimensions(&self) -> (usize, usize) {
        (self.w, self.h)
    }
    fn strides(&self) -> (usize, usize, usize) {
        (self.w, self.w / 2, self.w / 2)
    }
    fn y(&self) -> &[u8] {
        self.planes()[0]
    }
    fn u(&self) -> &[u8] {
        self.planes()[1]
    }
    fn v(&self) -> &[u8] {
        self.planes()[2]
    }
}
pub struct Encoder {
    inner: encoder::Encoder,
    size: (usize, usize),
    screen: bool,
    fps: f32,
    bps: u32,
}
fn open(screen: bool, w: usize, h: usize, fps: f32, bps: u32) -> Result<encoder::Encoder> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads = if w * h > 1280 * 720 {
        cores.div_ceil(2).min(4)
    } else {
        1
    };
    let usage = if screen {
        encoder::UsageType::ScreenContentRealTime
    } else {
        encoder::UsageType::CameraVideoRealTime
    };
    let config = EncoderConfig::new()
        .usage_type(usage)
        .bitrate(BitRate::from_bps(bps))
        .max_frame_rate(FrameRate::from_hz(fps))
        .rate_control_mode(RateControlMode::Bitrate)
        .skip_frames(true)
        .adaptive_quantization(!screen)
        .background_detection(!screen)
        .scene_change_detect(false)
        .intra_frame_period(IntraFramePeriod::from_num_frames(0))
        .num_threads(threads as u16);
    let mut e = encoder::Encoder::with_api_config(OpenH264API::from_source(), config)?;
    let mut level = sys::WELS_LOG_QUIET;
    // SAFETY: the option takes a pointer to an int that is only read here.
    unsafe {
        e.raw_api().set_option(
            sys::ENCODER_OPTION_TRACE_LEVEL,
            std::ptr::from_mut(&mut level).cast(),
        );
    }
    Ok(e)
}
impl Encoder {
    pub fn new(screen: bool, fps: f32, bps: u32) -> Result<Self> {
        Ok(Self {
            inner: open(screen, 640, 360, fps, bps)?,
            size: (0, 0),
            screen,
            fps,
            bps,
        })
    }
    pub fn set_rate(&mut self, bps: u32) {
        if bps == self.bps {
            return;
        }
        self.bps = bps;
        if self.size == (0, 0) {
            return;
        }
        let mut info = sys::SBitrateInfo {
            iLayer: sys::SPATIAL_LAYER_ALL,
            iBitrate: bps as i32,
        };
        // SAFETY: the encoder is initialised and copies the struct it expects.
        unsafe {
            self.inner.raw_api().set_option(
                sys::ENCODER_OPTION_BITRATE,
                std::ptr::from_mut(&mut info).cast(),
            );
        }
    }
    /// None if the encoder left this picture out to keep its bit rate.
    pub fn encode(&mut self, f: &Frame, key: bool, ms: u64) -> Result<Option<(bool, Vec<u8>)>> {
        if self.size != (f.w, f.h) {
            self.inner = open(self.screen, f.w, f.h, self.fps, self.bps)?;
            self.size = (f.w, f.h);
        } else if key {
            self.inner.force_intra_frame();
        }
        let out = self.inner.encode_at(f, Timestamp::from_millis(ms))?;
        let kind = out.frame_type();
        let data = out.to_vec();
        let key = matches!(kind, encoder::FrameType::IDR);
        Ok((!data.is_empty()).then_some((key, data)))
    }
}

/// Puts the pictures of one source back in order and decodes them.
pub struct Decoder {
    inner: decoder::Decoder,
    next: Option<u16>,
    early: BTreeMap<u16, (bool, Vec<u8>)>,
    gap: Option<Instant>,
}
/// Longest wait for a late picture before a new key frame is the better plan.
const PATIENCE: Duration = Duration::from_millis(350);
impl Decoder {
    pub fn new() -> Result<Self> {
        let config = decoder::DecoderConfig::new().flush_after_decode(Flush::NoFlush);
        Ok(Self {
            inner: decoder::Decoder::with_api_config(OpenH264API::from_source(), config)?,
            next: None,
            early: BTreeMap::new(),
            gap: None,
        })
    }
    /// Feeds one picture. `show` gets the newest one that became visible.
    pub fn push(
        &mut self,
        seq: u16,
        key: bool,
        data: Vec<u8>,
        now: Instant,
        mut show: impl FnMut(eframe::egui::ColorImage),
    ) {
        let ahead = |from: u16| seq.wrapping_sub(from) < 32768;
        match self.next {
            // A source that starts over begins with a key frame somewhere else.
            Some(n) if !ahead(n) && !(key && n.wrapping_sub(seq) > 64) => return,
            None if !key && self.early.len() >= 32 => return,
            _ => (),
        }
        self.early.insert(seq, (key, data));
        if key {
            // Everything older is obsolete.
            self.early.retain(|s, _| s.wrapping_sub(seq) < 32768);
            self.next = Some(seq);
        }
        let mut last = None;
        while let Some((_, data)) = self.next.and_then(|n| self.early.remove(&n)) {
            let more = self
                .next
                .is_some_and(|n| self.early.contains_key(&n.wrapping_add(1)));
            self.next = self.next.map(|n| n.wrapping_add(1));
            match self.decode(&data, !more) {
                Ok(Some(img)) => last = Some(img),
                Ok(None) => (),
                Err(_) => self.next = None,
            }
        }
        if let Some(img) = last {
            show(img)
        }
        if self.early.is_empty() {
            self.gap = None
        } else if self.next.is_some() && now.duration_since(*self.gap.get_or_insert(now)) > PATIENCE
            || self.early.len() >= 32
        {
            self.next = None;
            self.early.clear();
            self.gap = None;
        }
    }
    /// Nothing can be shown until a key frame arrives.
    pub fn broken(&self) -> bool {
        self.next.is_none()
    }
    fn decode(&mut self, data: &[u8], show: bool) -> Result<Option<eframe::egui::ColorImage>> {
        let options = DecodeOptions::new().flush_after_decode(Flush::NoFlush);
        let Some(yuv) = self.inner.decode_with_options(data, options)? else {
            return Ok(None);
        };
        let (w, h) = yuv.dimensions();
        ensure!(w * h <= 1920 * 1200 && w <= 1920, "Bild zu groß");
        if !show {
            return Ok(None);
        }
        let (sy, su, _) = yuv.strides();
        let mut px = vec![eframe::egui::Color32::BLACK; w * h];
        frame::rgb(
            [yuv.y(), yuv.u(), yuv.v()],
            [sy, su],
            w,
            h,
            &mut |i, [r, g, b]| px[i] = eframe::egui::Color32::from_rgb(r, g, b),
        );
        Ok(Some(eframe::egui::ColorImage::new([w, h], px)))
    }
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) fn moving(i: usize, w: usize, h: usize) -> Frame {
        let mut f = Frame::new(w, h);
        let [y, u, _] = f.planes_mut();
        for (j, p) in y.iter_mut().enumerate() {
            let (x, r) = (j % w + i * 3, j / w + i);
            *p = 40 + ((x / 9 * 31 + r / 7 * 17) % 180) as u8;
        }
        u.fill(100);
        f
    }
    #[test]
    fn order_loss_and_recovery() -> Result<()> {
        let mut e = Encoder::new(false, 30., 600_000)?;
        let mut packets = vec![];
        for i in 0..12 {
            packets.push(
                e.encode(&moving(i, 320, 180), i == 8, i as u64 * 33)?
                    .unwrap(),
            );
        }
        assert!(packets[0].0 && packets[8].0 && !packets[3].0);
        let mut d = Decoder::new()?;
        let now = Instant::now();
        let mut shown = 0;
        // Sequence numbers wrap; 1 and 2 arrive swapped, 4 never does.
        let start = 65534u16;
        let mut feed = |d: &mut Decoder, i: usize, at: u64| {
            let (key, data) = packets[i].clone();
            let mut n = 0;
            d.push(
                start.wrapping_add(i as u16),
                key,
                data,
                now + Duration::from_millis(at),
                |img| {
                    assert_eq!(img.size, [320, 180]);
                    n += 1
                },
            );
            shown += n;
            n
        };
        assert_eq!(feed(&mut d, 0, 0), 1);
        assert_eq!(feed(&mut d, 2, 30), 0);
        assert_eq!(feed(&mut d, 1, 40), 1);
        assert_eq!(feed(&mut d, 3, 60), 1);
        assert_eq!(feed(&mut d, 5, 100), 0);
        assert!(!d.broken());
        assert_eq!(feed(&mut d, 6, 600), 0);
        assert!(d.broken());
        assert_eq!(feed(&mut d, 7, 610), 0);
        assert_eq!(feed(&mut d, 8, 700), 1);
        assert_eq!(feed(&mut d, 9, 710), 1);
        assert!(!d.broken());
        Ok(())
    }
    #[test]
    fn garbage_from_others_does_no_harm() -> Result<()> {
        let mut d = Decoder::new()?;
        let mut e = Encoder::new(false, 30., 600_000)?;
        let good = e.encode(&moving(0, 320, 180), true, 0)?.unwrap().1;
        let mut x = 1u32;
        for i in 0..300u16 {
            let mut bad = good.clone();
            for _ in 0..1 + i % 40 {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                let at = (x >> 8) as usize % bad.len();
                bad[at] ^= x as u8;
            }
            bad.truncate(bad.len() - (x as usize % (bad.len() / 2)));
            d.push(i, true, bad, Instant::now(), |_| ());
        }
        Ok(())
    }
    #[test]
    fn bit_rate_is_kept_and_can_change() -> Result<()> {
        for screen in [false, true] {
            let mut e = Encoder::new(screen, 30., 900_000)?;
            let run = |from: usize, e: &mut Encoder| -> Result<usize> {
                let mut n = 0;
                for i in from..from + 90 {
                    if let Some((_, d)) = e.encode(&moving(i, 640, 360), false, i as u64 * 33)? {
                        n += d.len()
                    }
                }
                Ok(n * 8 / 3)
            };
            let high = run(0, &mut e)?;
            e.set_rate(250_000);
            run(90, &mut e)?;
            let low = run(180, &mut e)?;
            assert!(high < 1_300_000, "{screen} {high}");
            assert!(low < 380_000 && low < high, "{screen} {low}");
        }
        Ok(())
    }
}
