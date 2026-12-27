//! Backgrounds: a few painted here, and the user's own pictures.
use super::{frame::Frame, Background};
use anyhow::{Context, Result};
use image::{imageops::FilterType, RgbImage};
use std::path::{Path, PathBuf};

pub const NAMES: [&str; 5] = [
    "Drachental",
    "Nordlicht",
    "Abendrot",
    "Morgennebel",
    "Mondnacht",
];
/// Where own backgrounds are kept.
pub fn folder() -> PathBuf {
    crate::profile_dir().join("hintergruende")
}
/// File names of the own backgrounds.
pub fn own() -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(folder())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".jpg"))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}
fn open(path: &Path) -> Result<RgbImage> {
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12000);
    limits.max_image_height = Some(12000);
    limits.max_alloc = Some(400 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?.to_rgb8())
}
/// Copies a picture into the folder, no larger than ever needed.
pub fn add(path: &Path) -> Result<String> {
    let img = open(path).with_context(|| format!("Kein lesbares Bild: {}", path.display()))?;
    let img = image::DynamicImage::ImageRgb8(img);
    let img = if img.width() > 1920 {
        img.resize(1920, 1920, FilterType::CatmullRom)
    } else {
        img
    };
    std::fs::create_dir_all(folder())?;
    let stem: String = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .filter(|c| c.is_alphanumeric() || " -_".contains(*c))
        .take(60)
        .collect();
    let name = format!("{}.jpg", if stem.is_empty() { "bild" } else { &stem });
    let mut out = std::io::BufWriter::new(std::fs::File::create(folder().join(&name))?);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88)
        .encode_image(&img.to_rgb8())?;
    Ok(name)
}
/// Only plain names from the folder, never a path from the settings file.
fn plain(name: &str) -> bool {
    Path::new(name).file_name().is_some_and(|n| n == name)
}
pub fn remove(name: &str) {
    if plain(name) {
        let _ = std::fs::remove_file(folder().join(name));
    }
}
/// The picture for a background, or None if it needs none.
pub fn load(b: &Background, w: usize, h: usize) -> Result<Option<Frame>> {
    let img = match b {
        Background::None | Background::Blur(_) => return Ok(None),
        Background::Scene(0) => {
            let img = image::load_from_memory(include_bytes!("../../assets/valley.png"))?.to_rgb8();
            // The dragon stays visible beside the person.
            img
        }
        Background::Scene(n) => paint(*n, w as u32, h as u32),
        Background::File(name) => {
            anyhow::ensure!(plain(name), "Ungültiger Name");
            open(&folder().join(name))?
        }
    };
    let (iw, ih) = (img.width() as usize, img.height() as usize);
    Frame::from_pixels::<3>(&img, iw, ih).cover(w, h).map(Some)
}
type Rgb = [f32; 3];
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0., 1.);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
fn noise(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9e37_79b1);
    x ^= x >> 15;
    x = x.wrapping_mul(0x85eb_ca77);
    (x ^ x >> 13) as f32 / u32::MAX as f32
}
/// Mountain ranges under a sky.
fn paint(n: u8, w: u32, h: u32) -> RgbImage {
    struct Look {
        sky: [Rgb; 3],
        light: (f32, f32, f32, Rgb),
        far: Rgb,
        near: Rgb,
        stars: bool,
        aurora: bool,
    }
    let look = match n {
        1 => Look {
            sky: [[6., 12., 30.], [12., 34., 58.], [26., 72., 84.]],
            light: (0.5, 0.75, 0.0, [0.; 3]),
            far: [22., 56., 70.],
            near: [5., 13., 20.],
            stars: true,
            aurora: true,
        },
        2 => Look {
            sky: [[62., 52., 104.], [206., 98., 92.], [255., 190., 118.]],
            light: (0.72, 0.56, 0.05, [255., 236., 190.]),
            far: [186., 100., 104.],
            near: [38., 24., 46.],
            stars: false,
            aurora: false,
        },
        3 => Look {
            sky: [[132., 168., 184.], [186., 206., 206.], [232., 228., 210.]],
            light: (0.3, 0.42, 0.04, [255., 250., 232.]),
            far: [170., 192., 194.],
            near: [44., 72., 76.],
            stars: false,
            aurora: false,
        },
        _ => Look {
            sky: [[10., 14., 38.], [28., 38., 78.], [70., 84., 124.]],
            light: (0.24, 0.25, 0.055, [240., 240., 222.]),
            far: [52., 64., 102.],
            near: [10., 13., 28.],
            stars: true,
            aurora: false,
        },
    };
    let ratio = w as f32 / h as f32;
    let ridge = |layer: usize, x: f32| {
        let l = layer as f32;
        let f = 1.6 + l * 0.5;
        let wave = (x * f * 2.1 + l * 2.3).sin() * 0.5
            + (x * f * 4.7 + l * 5.1).sin() * 0.25
            + (x * f * 10.3 + l * 1.7).sin().abs() * 0.18
            + (x * f * 23. + l * 3.9).sin() * 0.05;
        0.56 + l * 0.1 - wave * (0.11 - l * 0.012)
    };
    RgbImage::from_fn(w, h, |px, py| {
        let (x, y) = (px as f32 / w as f32, py as f32 / h as f32);
        let mut c = if y < 0.35 {
            mix(look.sky[0], look.sky[1], y / 0.35)
        } else {
            mix(look.sky[1], look.sky[2], (y - 0.35) / 0.35)
        };
        if look.stars {
            let cell = (px * 480 / w, py * 270 / h);
            let v = noise(cell.0 * 7919 + cell.1 * 104_729);
            if v > 0.9965 {
                c = mix(c, [235., 240., 255.], (0.7 - y).max(0.) * 1.3);
            }
        }
        if look.aurora {
            for i in 0..3 {
                let i = i as f32;
                let mid = 0.2 + i * 0.1 + (x * (3. + i) + i * 2.).sin() * 0.07;
                let up = (y - mid) / if y < mid { 0.16 } else { 0.035 };
                let ray = 0.75 + 0.25 * (x * 61. + i * 9. + (x * 17.).sin() * 3.).sin();
                let glow = (-up * up).exp() * ray * 0.42;
                c = mix(
                    c,
                    mix([64., 236., 170.], [120., 110., 230.], (mid - y) * 6.),
                    glow,
                );
            }
        }
        let (lx, ly, r, light) = look.light;
        if r > 0. {
            let d = (((x - lx) * ratio).powi(2) + (y - ly).powi(2)).sqrt();
            c = mix(c, light, (-(d / 0.28)).exp() * 0.5);
            c = mix(c, light, (r - d) * h as f32 / 2.);
        }
        for layer in 0..4 {
            let top = ridge(layer, x * ratio / 1.78);
            let inside = (y - top) * h as f32 / 1.5;
            if inside > 0. {
                let base = mix(look.far, look.near, layer as f32 / 3.);
                // Haze gathers in the valleys.
                let hazy = mix(
                    base,
                    look.sky[2],
                    ((y - top) * 3.4).min(0.5) * (1. - layer as f32 / 3.),
                );
                c = mix(c, hazy, inside);
            }
        }
        // Fine grain against banding.
        let g = noise(py * w + px) * 2. - 1.;
        image::Rgb(c.map(|v| (v + g).clamp(0., 255.) as u8))
    })
}
#[test]
fn names_cannot_leave_the_folder() {
    assert!(plain("a b.jpg"));
    for bad in ["../x.jpg", "/etc/passwd", "a/b.jpg", "", ".."] {
        assert!(!plain(bad), "{bad}");
    }
}
