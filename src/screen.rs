//! Screen capture on a thread of its own. Only the newest picture is kept,
//! and none ever touches the disk.
use crate::video::{frame::Frame, Shot, Slot};
use anyhow::{Context, Result};
use crossbeam_channel::{bounded, Receiver};
use std::sync::Arc;

pub struct Capture {
    pub failed: Receiver<String>,
    slot: Arc<Slot>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}
/// Largest picture, and how many per second are worth capturing.
fn limits(motion: bool) -> (usize, usize, u32) {
    if motion {
        (1280, 720, 30)
    } else {
        (1920, 1080, 15)
    }
}
/// Fits the shape of the source into the limits without distorting it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn fit(source: Option<(i32, i32)>, (w, h): (usize, usize)) -> (usize, usize) {
    let Some((sw, sh)) = source.filter(|s| s.0 >= 16 && s.1 >= 16) else {
        return (w, h);
    };
    let scale = (w as f64 / sw as f64).min(h as f64 / sh as f64).min(1.);
    let even = |v: i32| ((v as f64 * scale).round() as usize).max(64) & !1;
    (even(sw), even(sh))
}
impl Capture {
    pub fn start(slot: Arc<Slot>, motion: bool) -> Self {
        let (tx, failed) = bounded(1);
        let (stop, rx) = tokio::sync::oneshot::channel();
        let out = slot.clone();
        std::thread::Builder::new()
            .name("screen".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                let result = rt.block_on(async {
                    tokio::select! {
                        _ = rx => Ok(()),
                        r = capture(&out, limits(motion)) => r,
                    }
                });
                if let Err(e) = result {
                    let _ = tx.try_send(format!("{e:#}"));
                }
            })
            .unwrap();
        Self {
            failed,
            slot,
            stop: Some(stop),
        }
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
        self.slot.clear();
    }
}

#[cfg(target_os = "linux")]
async fn capture(out: &Slot, (w, h, fps): (usize, usize, u32)) -> Result<()> {
    use ashpd::desktop::{
        screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
        PersistMode,
    };
    use std::process::Stdio;
    use tokio::{io::AsyncReadExt, process::Command};
    let mut cmd = Command::new("gst-launch-1.0");
    cmd.arg("-q");
    let mut portal = None;
    let mut size = None;
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        let proxy = Screencast::new().await?;
        let session = proxy.create_session(Default::default()).await?;
        proxy
            .select_sources(
                &session,
                SelectSourcesOptions::default()
                    .set_cursor_mode(CursorMode::EMBEDDED)
                    .set_sources(SourceType::MONITOR | SourceType::WINDOW)
                    .set_persist_mode(PersistMode::DoNot),
            )
            .await?
            .response()?;
        let response = proxy
            .start(&session, None, Default::default())
            .await?
            .response()?;
        let stream = response.streams().first().context("Keine Quelle")?;
        let node = stream.pipe_wire_node_id();
        size = stream.size();
        let fd = proxy
            .open_pipe_wire_remote(&session, Default::default())
            .await?;
        cmd.stdin(Stdio::from(fd)).args([
            "pipewiresrc",
            "fd=0",
            &format!("path={node}"),
            "do-timestamp=true",
        ]);
        portal = Some((proxy, session));
    } else {
        cmd.args(["ximagesrc", "use-damage=false", "show-pointer=true"]);
    }
    let (w, h) = fit(size, (w, h));
    // Only drops pictures, never repeats them: a still screen costs nothing.
    cmd.args([
        "!",
        "videorate",
        "drop-only=true",
        &format!("max-rate={fps}"),
    ])
    .args([
        "!",
        "videoconvert",
        "!",
        "videoscale",
        "add-borders=true",
        "!",
    ])
    .arg(format!(
        "video/x-raw,format=I420,width={w},height={h},pixel-aspect-ratio=1/1,colorimetry=bt601"
    ))
    .args(["!", "queue", "leaky=downstream", "max-size-buffers=1"])
    .args(["!", "fdsink", "fd=1", "sync=false"])
    .stdout(Stdio::piped())
    .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .context("GStreamer mit PipeWire oder X11 erforderlich")?;
    let mut stream = child.stdout.take().unwrap();
    loop {
        let mut frame = Frame::new(w, h);
        if stream.read_exact(&mut frame.data).await.is_err() {
            break;
        }
        out.put(Shot { frame, mask: None });
    }
    drop(portal);
    anyhow::bail!("Freigabe beendet oder Aufnahme nicht verfügbar")
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
async fn capture(out: &Slot, (w, h, fps): (usize, usize, u32)) -> Result<()> {
    let display = xcap::Monitor::all()?
        .into_iter()
        .find(|m| m.is_primary().unwrap_or(false))
        .context("Kein Hauptbildschirm")?;
    let period = std::time::Duration::from_secs_f32(1. / fps as f32);
    let mut before = Vec::new();
    loop {
        let start = std::time::Instant::now();
        let img = display.capture_image()?;
        // A still screen costs no bandwidth.
        if *img.as_raw() != before {
            let (iw, ih) = (img.width() as usize, img.height() as usize);
            let (tw, th) = fit(Some((iw as i32, ih as i32)), (w, h));
            let frame = Frame::from_pixels::<4>(img.as_raw(), iw, ih).cover(tw, th)?;
            out.put(Shot { frame, mask: None });
            before = img.into_raw();
        }
        tokio::time::sleep(period.saturating_sub(start.elapsed())).await;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shape_of_the_source_is_kept() {
        assert_eq!(fit(None, (1920, 1080)), (1920, 1080));
        assert_eq!(fit(Some((3840, 2160)), (1920, 1080)), (1920, 1080));
        assert_eq!(fit(Some((3440, 1440)), (1920, 1080)), (1920, 804));
        assert_eq!(fit(Some((801, 601)), (1920, 1080)), (800, 600));
        assert_eq!(fit(Some((1080, 1920)), (1280, 720)), (404, 720));
    }
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "Run inside an isolated Xvfb display only"]
    fn virtual_display() -> Result<()> {
        let slot = Arc::new(Slot::default());
        let cap = Capture::start(slot.clone(), true);
        for _ in 0..80 {
            if let Some(shot) = slot.get().1 {
                assert_eq!((shot.frame.w, shot.frame.h), (1280, 720));
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        anyhow::bail!("{:?}", cap.failed.try_recv())
    }
}
