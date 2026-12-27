//! Finds the person in the camera picture (locally, on the CPU) and replaces
//! what is behind them.
use super::{
    frame::{resize, Frame},
    scenes, Background, Overlay, Shape, Shot,
};
use anyhow::{Context, Result};
use ort::{
    session::{builder::GraphOptimizationLevel, Session},
    value::Tensor,
};
use std::sync::OnceLock;
use std::time::Instant;

/// Size the model works on. Larger pictures get the mask scaled up.
const W: usize = 640;
const H: usize = 360;
/// The rough search runs on half of that, only edges on all of it.
const RATIO: f32 = 0.5;

// One runtime for the person model here and the speech model of the server.
use sherpa_onnx as _;
extern "C" {
    fn OrtGetApiBase() -> *const ort::sys::OrtApiBase;
}
fn session(model: &[u8]) -> Result<Session> {
    static READY: OnceLock<Option<ort::environment::Environment>> = OnceLock::new();
    let environment = READY
        .get_or_init(|| {
            // SAFETY: the runtime is linked into this program. It returns
            // null if it does not know the version, and a static table if it does.
            unsafe {
                let api = ((*OrtGetApiBase()).GetApi)(ort::sys::ORT_API_VERSION);
                if api.is_null() {
                    return None;
                }
                ort::set_api((*api).clone());
            }
            ort::environment::init().build().ok()
        })
        .as_ref()
        .context("ONNX Runtime passt nicht")?;
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let fail = |e: String| anyhow::anyhow!("Personenerkennung: {e}");
    Session::builder(environment)
        .map_err(|e| fail(e.to_string()))?
        .with_intra_threads(if cores > 3 { 2 } else { 1 })
        .map_err(|e| fail(e.to_string()))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| fail(e.to_string()))?
        .commit_from_memory(model)
        .map_err(|e| fail(e.to_string()))
}
/// Robust Video Matting (Lin et al., GPL-3.0). It remembers what it saw
/// before, which keeps hair and edges calm.
pub struct Segmenter {
    model: Session,
    memory: Vec<(Vec<i64>, Vec<f32>)>,
    person: Vec<u8>,
    /// Slow computers look at every other picture only.
    slow: bool,
}
impl Segmenter {
    pub fn new() -> Result<Self> {
        Ok(Self {
            model: session(include_bytes!("../../assets/person.onnx"))?,
            memory: vec![(vec![1; 4], vec![0.]); 4],
            person: Vec::new(),
            slow: false,
        })
    }
    pub fn look(&mut self, f: &Frame) -> Result<()> {
        let start = Instant::now();
        let small = f.cover(W, H)?;
        let mut input = vec![0f32; 3 * W * H];
        super::frame::rgb(small.planes(), [W, W / 2], W, H, &mut |i, px| {
            for (c, v) in px.into_iter().enumerate() {
                input[c * W * H + i] = v as f32 / 255.;
            }
        });
        let mut memory = std::mem::take(&mut self.memory).into_iter();
        let mut old = || Tensor::from_array(memory.next().unwrap_or_default());
        let out = self.model.run(ort::inputs![
            "src" => Tensor::from_array((vec![1i64, 3, H as i64, W as i64], input))?,
            "r1i" => old()?,
            "r2i" => old()?,
            "r3i" => old()?,
            "r4i" => old()?,
            "downsample_ratio" => Tensor::from_array((vec![1i64], vec![RATIO]))?,
        ])?;
        for name in ["r1o", "r2o", "r3o", "r4o"] {
            let (shape, data) = out[name].try_extract_tensor::<f32>()?;
            self.memory.push((shape.to_vec(), data.to_vec()));
        }
        let (_, alpha) = out["pha"].try_extract_tensor::<f32>()?;
        self.person = alpha
            .iter()
            // Faint shadows of the room must not shine through.
            .map(|a| (((a - 0.08) / 0.86).clamp(0., 1.) * 255.) as u8)
            .collect();
        self.slow = start.elapsed().as_millis() > 28;
        Ok(())
    }
    /// The last result at the size of the picture.
    pub fn mask(&self, w: usize, h: usize) -> Result<Vec<u8>> {
        anyhow::ensure!(
            self.person.len() == W * H,
            "Personenerkennung ohne Ergebnis"
        );
        if (w, h) == (W, H) {
            return Ok(self.person.clone());
        }
        let mut out = vec![0; w * h];
        resize(
            &self.person,
            (W, H),
            [0., 0., W as f64, H as f64],
            &mut out,
            (w, h),
        )?;
        Ok(out)
    }
}
fn blur(f: &Frame, strength: u8) -> Result<Frame> {
    // Shrinking averages, enlarging smooths: cheaper than a real wide blur.
    let by = if strength > 1 { 28 } else { 14 };
    let mut small = f.cover((f.w / by).max(8), (f.h / by).max(6))?;
    let (w, h) = (small.w, small.h);
    for (i, plane) in small.planes_mut().into_iter().enumerate() {
        let (w, h) = if i == 0 { (w, h) } else { (w / 2, h / 2) };
        let old = plane.to_vec();
        for y in 0..h {
            for x in 0..w {
                let (mut sum, mut n) = (0u32, 0);
                for yy in y.saturating_sub(1)..(y + 2).min(h) {
                    for xx in x.saturating_sub(1)..(x + 2).min(w) {
                        sum += old[yy * w + xx] as u32;
                        n += 1;
                    }
                }
                plane[y * w + x] = (sum / n) as u8;
            }
        }
    }
    let half = small.cover(f.w / 4, f.h / 4)?;
    half.cover(f.w, f.h)
}
fn over(under: &mut u8, top: u8, alpha: u32) {
    *under = ((*under as u32 * (255 - alpha) + top as u32 * alpha + 127) / 255) as u8;
}
/// Lays `top` over `under` at an even position, as far as `alpha` allows.
fn lay(under: &mut Frame, top: &Frame, alpha: &[u8], (left, up): (usize, usize)) {
    let (uw, uh) = (under.w, under.h);
    let (w, h) = (top.w.min(uw - left), top.h.min(uh - up));
    let [ty, tu, tv] = top.planes();
    let [y, u, v] = under.planes_mut();
    for r in 0..h {
        for c in 0..w {
            let i = r * top.w + c;
            over(&mut y[(r + up) * uw + c + left], ty[i], alpha[i] as u32);
        }
    }
    for r in 0..h / 2 {
        for c in 0..w / 2 {
            let i = r * 2 * top.w + c * 2;
            let a = (alpha[i] as u32
                + alpha[i + 1] as u32
                + alpha[i + top.w] as u32
                + alpha[i + top.w + 1] as u32)
                / 4;
            let from = r * top.w / 2 + c;
            let to = (r + up / 2) * uw / 2 + c + left / 2;
            over(&mut u[to], tu[from], a);
            over(&mut v[to], tv[from], a);
        }
    }
}
/// Turns raw camera pictures into what the others will see.
#[derive(Default)]
pub struct Effects {
    segmenter: Option<Segmenter>,
    scene: Option<(Background, Frame)>,
    count: u8,
}
impl Effects {
    pub fn apply(&mut self, mut frame: Frame, bg: &Background, cutout: bool) -> Result<Shot> {
        if *bg == Background::None && !cutout {
            self.segmenter = None;
            self.scene = None;
            return Ok(Shot { frame, mask: None });
        }
        if self.segmenter.is_none() {
            self.segmenter = Some(Segmenter::new()?);
            self.count = 0;
        }
        let s = self.segmenter.as_mut().unwrap();
        if !s.slow || self.count.is_multiple_of(2) {
            s.look(&frame)?;
        }
        self.count = self.count.wrapping_add(1);
        let mask = s.mask(frame.w, frame.h)?;
        let behind = match bg {
            Background::None => None,
            Background::Blur(n) => Some(blur(&frame, *n)?),
            _ => {
                let fits = |(b, f): &(Background, Frame)| b == bg && f.w == frame.w;
                if !self.scene.as_ref().is_some_and(fits) {
                    // A deleted picture must not reveal the room.
                    let f = scenes::load(bg, frame.w, frame.h)
                        .ok()
                        .flatten()
                        .map_or_else(|| blur(&frame, 2), Ok)?;
                    self.scene = Some((bg.clone(), f));
                }
                self.scene.as_ref().map(|(_, f)| f.clone())
            }
        };
        if let Some(mut out) = behind {
            lay(&mut out, &frame, &mask, (0, 0));
            frame = out;
        }
        Ok(Shot {
            frame,
            mask: Some(mask),
        })
    }
}
/// Puts the camera into a corner of the shared screen.
pub fn overlay(screen: &mut Frame, cam: &Shot, o: &Overlay) -> Result<()> {
    let part = [0.16, 0.23, 0.32][o.size.min(2) as usize];
    let cutout = o.shape == Shape::Cutout && cam.mask.is_some();
    let w = (screen.w as f32 * part) as usize;
    let (w, h) = match o.shape {
        Shape::Circle => (w * 3 / 4, w * 3 / 4),
        _ => (w, w * cam.frame.h / cam.frame.w),
    };
    let top = cam.frame.cover(w, h.min(screen.h))?;
    let (w, h) = (top.w, top.h);
    let alpha = if cutout {
        let size = (cam.frame.w, cam.frame.h);
        let mut a = vec![0; w * h];
        let whole = [0., 0., size.0 as f64, size.1 as f64];
        resize(cam.mask.as_ref().unwrap(), size, whole, &mut a, (w, h))?;
        a
    } else {
        let r = match o.shape {
            Shape::Circle => w as f32 / 2.,
            _ => w as f32 * 0.06,
        };
        let edge = |v: usize, n: usize| {
            let v = v as f32 + 0.5;
            (r - v).max(v - (n as f32 - r)).max(0.)
        };
        (0..w * h)
            .map(|i| {
                let d = (edge(i % w, w).powi(2) + edge(i / w, h).powi(2)).sqrt();
                ((r - d + 0.5).clamp(0., 1.) * 255.) as u8
            })
            .collect()
    };
    let gap = screen.w / 50;
    let x = if o.corner & 1 == 0 {
        gap
    } else {
        screen.w - w - gap
    };
    let y = if o.corner & 2 == 0 {
        gap.min(screen.h - h)
    } else if cutout {
        // Without a background the person stands on the lower edge.
        screen.h - h
    } else {
        (screen.h - h).saturating_sub(gap)
    };
    lay(screen, &top, &alpha, (x & !1, y & !1));
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Needs a photo of a person in WYRMCHIME_TESTBILD"]
    fn person_stays_and_room_goes() -> Result<()> {
        let img = image::open(std::env::var("WYRMCHIME_TESTBILD")?)?.to_rgb8();
        let f = Frame::from_pixels::<3>(&img, img.width() as _, img.height() as _);
        let f = f.cover(1280, 720)?;
        let mut fx = Effects::default();
        for (name, bg) in [
            ("blur", Background::Blur(2)),
            ("tal", Background::Scene(0)),
            ("nordlicht", Background::Scene(1)),
            ("abendrot", Background::Scene(2)),
            ("nebel", Background::Scene(3)),
            ("mond", Background::Scene(4)),
        ] {
            let start = Instant::now();
            for _ in 0..4 {
                fx.apply(f.clone(), &bg, false)?;
            }
            println!("{name}: {} ms", start.elapsed().as_millis() / 4);
            let shot = fx.apply(f.clone(), &bg, false)?;
            if let Some(dir) = std::env::var_os("WYRMCHIME_AUSGABE") {
                let c = shot.frame.image();
                let px: Vec<u8> = c.pixels.iter().flat_map(|p| p.to_array()).collect();
                image::RgbaImage::from_raw(1280, 720, px)
                    .context("Größe")?
                    .save(std::path::Path::new(&dir).join(format!("{name}.png")))?;
            }
        }
        Ok(())
    }
    #[test]
    fn overlay_sits_in_its_corner() -> Result<()> {
        let white = Frame::from_pixels::<3>(&[255; 640 * 360 * 3], 640, 360);
        let cam = Shot {
            frame: white,
            mask: Some(vec![255; 640 * 360]),
        };
        for shape in [Shape::Card, Shape::Circle, Shape::Cutout] {
            for corner in 0..4 {
                for size in 0..3 {
                    let mut s = Frame::new(1280, 720);
                    let o = Overlay {
                        on: true,
                        shape,
                        corner,
                        size,
                    };
                    overlay(&mut s, &cam, &o)?;
                    let (mut n, mut sx, mut sy) = (0, 0, 0);
                    for (i, p) in s.planes()[0].iter().enumerate() {
                        if *p > 200 {
                            n += 1;
                            sx += i % 1280;
                            sy += i / 1280;
                        }
                    }
                    assert!(n > 10_000);
                    assert_eq!(sx / n > 640, corner & 1 == 1);
                    assert_eq!(sy / n > 360, corner & 2 == 2);
                }
            }
        }
        // Wide or tiny screens must not break it either.
        overlay(
            &mut Frame::new(1920, 200),
            &cam,
            &Overlay {
                on: true,
                size: 2,
                ..Default::default()
            },
        )?;
        overlay(&mut Frame::new(64, 64), &cam, &Overlay::default())
    }
    #[test]
    fn missing_background_never_reveals_the_room() -> Result<()> {
        let f = super::super::codec::tests::moving(0, 640, 360);
        let bg = Background::File("gibt-es-nicht.jpg".into());
        let shot = Effects::default().apply(f.clone(), &bg, false)?;
        // Nobody is in the test pattern, so all of it must have changed.
        let same = f.planes()[0]
            .iter()
            .zip(shot.frame.planes()[0])
            .filter(|(a, b)| a == b)
            .count();
        assert!(same < 640 * 360 / 10, "{same}");
        assert!(shot.mask.unwrap().iter().filter(|m| **m > 128).count() < 5000);
        Ok(())
    }
}
