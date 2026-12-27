//! Camera capture. The device is open only while somebody needs its picture.
use super::{effects::Effects, frame::Frame, Live, Shape, Slot};
use anyhow::{Context, Result};
use crossbeam_channel::{bounded, Receiver};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

pub const FPS: u32 = 25;
#[derive(Default)]
struct Control {
    stop: AtomicBool,
    /// Capture process on Linux.
    child: Mutex<Option<std::process::Child>>,
}
pub struct Camera {
    pub failed: Receiver<String>,
    slot: Arc<Slot>,
    control: Arc<Control>,
}
impl Camera {
    pub fn start(live: Live, slot: Arc<Slot>) -> Self {
        let (tx, failed) = bounded(1);
        let control = Arc::new(Control::default());
        let (c, out) = (control.clone(), slot.clone());
        std::thread::Builder::new()
            .name("camera".into())
            .spawn(move || {
                let mut effects = Effects::default();
                let (name, hd) = {
                    let s = live.lock().unwrap();
                    (s.camera.clone(), s.hd)
                };
                let size = if hd { (1280, 720) } else { (640, 360) };
                let result = capture(&name, size, &c, &mut |frame| {
                    let s = live.lock().unwrap().clone();
                    let cutout = s.overlay.on && s.overlay.shape == Shape::Cutout;
                    // Never falls back to the plain picture: if the effect
                    // fails, the camera stops.
                    let shot = effects.apply(frame, &s.background, cutout)?;
                    if !c.stop.load(Ordering::Relaxed) {
                        out.put(shot);
                    }
                    Ok(())
                });
                if let (Err(e), false) = (result, c.stop.load(Ordering::Relaxed)) {
                    let _ = tx.try_send(format!("{e:#}"));
                }
            })
            .unwrap();
        Self {
            failed,
            slot,
            control,
        }
    }
}
impl Drop for Camera {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Relaxed);
        if let Some(c) = self.control.child.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
        self.slot.clear();
    }
}
/// Test picture instead of a camera: WYRMCHIME_TESTBILD is an image file or 1.
fn test_picture() -> Option<String> {
    std::env::var("WYRMCHIME_TESTBILD")
        .ok()
        .filter(|v| !v.is_empty())
}
fn play_test(
    what: &str,
    (w, h): (usize, usize),
    control: &Control,
    each: &mut dyn FnMut(Frame) -> Result<()>,
) -> Result<()> {
    let still = match image::open(what) {
        Ok(i) => {
            let i = i.to_rgb8();
            Frame::from_pixels::<3>(&i, i.width() as _, i.height() as _).cover(w, h)?
        }
        Err(_) => Frame::new(w, h),
    };
    let mut n = 0;
    while !control.stop.load(Ordering::Relaxed) {
        let mut f = still.clone();
        // A bar that moves shows that the picture is live.
        let at = n * 4 % w;
        for row in f.planes_mut()[0].chunks_mut(w).skip(h - 6) {
            row[at..(at + 60).min(w)].fill(210);
        }
        n += 1;
        each(f)?;
        std::thread::sleep(Duration::from_millis(1000 / FPS as u64));
    }
    Ok(())
}
pub fn devices() -> Vec<String> {
    if test_picture().is_some() {
        return vec!["Testbild".into()];
    }
    list().into_iter().map(|d| d.0).collect()
}
#[cfg(target_os = "linux")]
fn list() -> Vec<(String, String)> {
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let mut found: Vec<_> = std::fs::read_dir("/sys/class/video4linux")
        .into_iter()
        .flatten()
        .flatten()
        // Further nodes of the same camera carry metadata only.
        .filter(|e| read(e.path().join("index")).trim() == "0")
        .filter_map(|e| {
            let node = e.file_name().into_string().ok()?;
            let name = read(e.path().join("name"));
            Some((format!("{} ({node})", name.trim()), format!("/dev/{node}")))
        })
        .collect();
    found.sort_by(|a, b| a.1.cmp(&b.1));
    found
}
#[cfg(target_os = "linux")]
fn capture(
    name: &str,
    (w, h): (usize, usize),
    control: &Control,
    each: &mut dyn FnMut(Frame) -> Result<()>,
) -> Result<()> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    if let Some(what) = test_picture() {
        return play_test(&what, (w, h), control, each);
    }
    let all = list();
    let device = if name.is_empty() {
        all.first()
    } else {
        all.iter().find(|d| d.0 == name)
    }
    .context("Keine Kamera gefunden")?
    .1
    .clone();
    let most = if w > 640 { 1280 } else { 960 };
    let range = format!("width=(int)[160,{most}],framerate=(fraction)[15/1,60/1]");
    // Some cameras know no size in this range, so the second try is open.
    for filter in [
        Some(format!("video/x-raw,{range};image/jpeg,{range}")),
        None,
    ] {
        let mut cmd = Command::new("gst-launch-1.0");
        cmd.args(["-q", "v4l2src", &format!("device={device}"), "!"]);
        if let Some(f) = filter {
            cmd.args([&f, "!"]);
        }
        cmd.args(["decodebin", "!", "videorate", "drop-only=true"]);
        cmd.args([&format!("max-rate={FPS}"), "!", "videoconvert", "!"]);
        cmd.args([
            "aspectratiocrop",
            "aspect-ratio=16/9",
            "!",
            "videoscale",
            "!",
        ]);
        cmd.args([
            &format!(
                "video/x-raw,format=I420,width={w},height={h},pixel-aspect-ratio=1/1,colorimetry=bt601"
            ),
            "!",
            "queue",
            "leaky=downstream",
            "max-size-buffers=1",
            "!",
            "fdsink",
            "fd=1",
            "sync=false",
        ]);
        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("GStreamer fehlt (gst-launch-1.0)")?;
        let mut out = child.stdout.take().unwrap();
        *control.child.lock().unwrap() = Some(child);
        let mut any = false;
        while !control.stop.load(Ordering::Relaxed) {
            let mut f = Frame::new(w, h);
            if out.read_exact(&mut f.data).is_err() {
                break;
            }
            any = true;
            each(f)?;
        }
        if let Some(mut c) = control.child.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if any || control.stop.load(Ordering::Relaxed) {
            break;
        }
    }
    anyhow::bail!("Die Kamera liefert kein Bild. Benutzt sie gerade ein anderes Programm?")
}
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn list() -> Vec<(String, String)> {
    nokhwa::query(nokhwa::utils::ApiBackend::Auto)
        .unwrap_or_default()
        .into_iter()
        .map(|c| (c.human_name(), c.index().as_string()))
        .collect()
}
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn capture(
    name: &str,
    (w, h): (usize, usize),
    control: &Control,
    each: &mut dyn FnMut(Frame) -> Result<()>,
) -> Result<()> {
    use nokhwa::{pixel_format::RgbFormat, utils::*, Camera};
    if let Some(what) = test_picture() {
        return play_test(&what, (w, h), control, each);
    }
    #[cfg(target_os = "macos")]
    {
        let (tx, rx) = bounded(1);
        nokhwa::nokhwa_initialize(move |ok| {
            let _ = tx.try_send(ok);
        });
        let allowed = rx.recv_timeout(Duration::from_secs(60)).unwrap_or(false);
        anyhow::ensure!(allowed, "macOS erlaubt den Zugriff auf die Kamera nicht");
    }
    let all = nokhwa::query(ApiBackend::Auto)?;
    let index = if name.is_empty() {
        all.first()
    } else {
        all.iter().find(|c| c.human_name() == name)
    }
    .context("Keine Kamera gefunden")?
    .index()
    .clone();
    let want = CameraFormat::new(
        Resolution::new(w as u32, h as u32),
        FrameFormat::MJPEG,
        FPS + 5,
    );
    let formats = &[FrameFormat::NV12, FrameFormat::YUYV, FrameFormat::MJPEG];
    let request = RequestedFormat::with_formats(RequestedFormatType::Closest(want), formats);
    let mut cam = Camera::new(index, request)?;
    cam.open_stream()?;
    while !control.stop.load(Ordering::Relaxed) {
        let raw = cam.frame()?;
        let img = if raw.source_frame_format() == FrameFormat::MJPEG {
            image::load_from_memory_with_format(raw.buffer(), image::ImageFormat::Jpeg)?.to_rgb8()
        } else {
            let decoded = raw.decode_image::<RgbFormat>()?;
            image::RgbImage::from_raw(decoded.width(), decoded.height(), decoded.into_raw())
                .context("Bildformat")?
        };
        let f = Frame::from_pixels::<3>(&img, img.width() as _, img.height() as _);
        each(f.cover(w, h)?)?;
    }
    Ok(())
}
