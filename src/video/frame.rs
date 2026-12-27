//! Planar YUV 4:2:0 (BT.601, limited range), the format cameras, scaling,
//! effects and the codec share, so nothing is converted back and forth.
use anyhow::{Context, Result};
use fast_image_resize as fir;

#[derive(Clone)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    /// Y plane, then U and V at half size, without padding.
    pub data: Vec<u8>,
}
fn clamp(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}
impl Frame {
    /// Black. Both sides are rounded down to even numbers.
    pub fn new(w: usize, h: usize) -> Self {
        let (w, h) = (w.max(2) & !1, h.max(2) & !1);
        let mut data = vec![128; Self::bytes(w, h)];
        data[..w * h].fill(16);
        Self { w, h, data }
    }
    pub fn bytes(w: usize, h: usize) -> usize {
        w * h * 3 / 2
    }
    pub fn planes(&self) -> [&[u8]; 3] {
        let (y, c) = self.data.split_at(self.w * self.h);
        let (u, v) = c.split_at(c.len() / 2);
        [y, u, v]
    }
    pub fn planes_mut(&mut self) -> [&mut [u8]; 3] {
        let (y, c) = self.data.split_at_mut(self.w * self.h);
        let half = c.len() / 2;
        let (u, v) = c.split_at_mut(half);
        [y, u, v]
    }
    /// `N` is 3 for RGB and 4 for RGBA input.
    pub fn from_pixels<const N: usize>(px: &[u8], w: usize, h: usize) -> Self {
        let mut f = Self::new(w, h);
        let (fw, fh) = (f.w, f.h);
        let [py, pu, pv] = f.planes_mut();
        let at = |x: usize, y: usize| {
            let i = (y * w + x) * N;
            [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32]
        };
        for y in 0..fh {
            for x in 0..fw {
                let [r, g, b] = at(x, y);
                py[y * fw + x] = clamp(((66 * r + 129 * g + 25 * b + 128) >> 8) + 16);
            }
        }
        for y in 0..fh / 2 {
            for x in 0..fw / 2 {
                let mut s = [0; 3];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let p = at(x * 2 + dx, y * 2 + dy);
                    (0..3).for_each(|i| s[i] += p[i]);
                }
                let [r, g, b] = s.map(|v| v / 4);
                let i = y * fw / 2 + x;
                pu[i] = clamp(((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128);
                pv[i] = clamp(((112 * r - 94 * g - 18 * b + 128) >> 8) + 128);
            }
        }
        f
    }
    /// Calls `put` with the index and RGB value of every pixel.
    fn each_rgb(&self, mut put: impl FnMut(usize, [u8; 3])) {
        rgb(
            self.planes(),
            [self.w, self.w / 2],
            self.w,
            self.h,
            &mut put,
        )
    }
    pub fn image(&self) -> eframe::egui::ColorImage {
        let mut px = vec![eframe::egui::Color32::BLACK; self.w * self.h];
        self.each_rgb(|i, [r, g, b]| px[i] = eframe::egui::Color32::from_rgb(r, g, b));
        eframe::egui::ColorImage::new([self.w, self.h], px)
    }
    /// Scales to the size, cutting off what does not fit the new shape.
    pub fn cover(&self, w: usize, h: usize) -> Result<Self> {
        let mut out = Self::new(w, h);
        if (out.w, out.h) == (self.w, self.h) {
            out.data.copy_from_slice(&self.data);
            return Ok(out);
        }
        let scale = (out.w as f64 / self.w as f64).max(out.h as f64 / self.h as f64);
        let (cw, ch) = (out.w as f64 / scale, out.h as f64 / scale);
        let dims = [(self.w, self.h, out.w, out.h, 1.), {
            (self.w / 2, self.h / 2, out.w / 2, out.h / 2, 2.)
        }];
        for (i, (from, to)) in self.planes().into_iter().zip(out.planes_mut()).enumerate() {
            let (sw, sh, dw, dh, div) = dims[i.min(1)];
            let (cw, ch) = ((cw / div).min(sw as f64), (ch / div).min(sh as f64));
            let crop = [(sw as f64 - cw) / 2., (sh as f64 - ch) / 2., cw, ch];
            resize(from, (sw, sh), crop, to, (dw, dh))?;
        }
        Ok(out)
    }
}
/// One plane, bilinear with proper averaging when shrinking.
pub fn resize(
    from: &[u8],
    (sw, sh): (usize, usize),
    [x, y, w, h]: [f64; 4],
    to: &mut [u8],
    (dw, dh): (usize, usize),
) -> Result<()> {
    use fir::images::{Image, ImageRef};
    let px = fir::PixelType::U8;
    let src = ImageRef::new(sw as u32, sh as u32, from, px)?;
    let mut dst = Image::from_slice_u8(dw as u32, dh as u32, to, px)?;
    let how = fir::ResizeOptions::new()
        .resize_alg(fir::ResizeAlg::Convolution(fir::FilterType::Bilinear))
        .crop(x, y, w, h);
    fir::Resizer::new()
        .resize(&src, &mut dst, &how)
        .context("Bildgröße")
}
pub fn rgb(
    [py, pu, pv]: [&[u8]; 3],
    [sy, sc]: [usize; 2],
    w: usize,
    h: usize,
    put: &mut impl FnMut(usize, [u8; 3]),
) {
    for y in 0..h {
        let row = &py[y * sy..][..w];
        let (u, v) = (&pu[y / 2 * sc..], &pv[y / 2 * sc..]);
        for (x, &l) in row.iter().enumerate() {
            let c = 298 * (l as i32 - 16) + 128;
            let (d, e) = (u[x / 2] as i32 - 128, v[x / 2] as i32 - 128);
            put(
                y * w + x,
                [
                    clamp((c + 409 * e) >> 8),
                    clamp((c - 100 * d - 208 * e) >> 8),
                    clamp((c + 516 * d) >> 8),
                ],
            )
        }
    }
}
#[test]
fn colours_survive_conversion_and_scaling() -> Result<()> {
    for c in [[200u8, 40, 30], [20, 180, 90], [250, 250, 250], [0, 0, 0]] {
        let f = Frame::from_pixels::<3>(&c.repeat(64 * 48), 64, 48).cover(32, 32)?;
        f.each_rgb(|_, out| {
            for (a, b) in c.iter().zip(out) {
                assert!(a.abs_diff(b) <= 6, "{c:?} {out:?}")
            }
        });
    }
    Ok(())
}
