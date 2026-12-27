//! Video Toolbox, the encoder in every Mac.
use anyhow::{ensure, Context, Result};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_media::{
    kCMVideoCodecType_H264, CMSampleBuffer, CMTime,
    CMVideoFormatDescriptionGetH264ParameterSetAtIndex,
};
use objc2_core_video::*;
use objc2_video_toolbox::*;
use std::ffi::c_void;
use std::ptr::{null_mut, NonNull};
use std::sync::Mutex;

type Finished = Mutex<Vec<Result<Vec<u8>>>>;
pub struct Coder {
    session: CFRetained<VTCompressionSession>,
    /// Filled by the system on a thread of its own.
    done: Box<Finished>,
    w: usize,
    h: usize,
}
fn check(status: i32, what: &'static str) -> Result<()> {
    ensure!(status == 0, "{what}: {status}");
    Ok(())
}
unsafe extern "C-unwind" fn finished(
    done: *mut c_void,
    _: *mut c_void,
    status: i32,
    _: VTEncodeInfoFlags,
    sample: *mut CMSampleBuffer,
) {
    // SAFETY: `done` belongs to the coder, which ends the session first.
    let done = unsafe { &*(done as *const Finished) };
    let result = match (status, unsafe { sample.as_ref() }) {
        // The picture was left out to keep the bit rate.
        (0, None) => return,
        (0, Some(s)) => unsafe { read(s) },
        _ => Err(anyhow::anyhow!("encode: {status}")),
    };
    done.lock().unwrap().push(result)
}
/// From lengths in front of every part to start codes.
unsafe fn read(s: &CMSampleBuffer) -> Result<Vec<u8>> {
    // SAFETY: the buffer is copied into a vector of exactly that length.
    let raw = unsafe {
        let block = s.data_buffer().context("data")?;
        let mut raw = vec![0u8; block.data_length()];
        let to = NonNull::new(raw.as_mut_ptr().cast()).context("data")?;
        check(block.copy_data_bytes(0, raw.len(), to), "copy")?;
        raw
    };
    let body = super::annex_b(&raw).context("nal")?;
    if !super::has(&body, 5) || super::has(&body, 7) {
        return Ok(body);
    }
    let mut out = vec![];
    // SAFETY: the pointers stay valid as long as the description.
    unsafe {
        let about = s.format_description().context("format")?;
        for i in 0..2 {
            let (mut at, mut len) = (std::ptr::null(), 0);
            let status = CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                &about,
                i,
                &mut at,
                &mut len,
                null_mut(),
                null_mut(),
            );
            check(status, "parameters")?;
            out.extend([0, 0, 0, 1]);
            out.extend(std::slice::from_raw_parts(at, len));
        }
    }
    out.extend(body);
    Ok(out)
}
impl Coder {
    /// `any` also takes an encoder on the processor, for tests.
    pub fn open(w: usize, h: usize, fps: f32, bps: u32, any: bool) -> Result<Self> {
        let done: Box<Finished> = Box::default();
        let mut raw = null_mut();
        // SAFETY: the constants are always there, `done` outlives the session.
        let session = unsafe {
            let hard = kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder;
            let spec: CFRetained<CFDictionary<CFString, CFType>> =
                CFDictionary::from_slices(&[hard], &[CFBoolean::new(!any).as_ref()]);
            let status = VTCompressionSession::create(
                None,
                w as i32,
                h as i32,
                kCMVideoCodecType_H264,
                Some(spec.as_opaque()),
                None,
                None,
                Some(finished),
                &*done as *const Finished as *mut c_void,
                NonNull::from(&mut raw),
            );
            check(status, "open")?;
            CFRetained::from_raw(NonNull::new(raw).context("session")?)
        };
        let coder = Self {
            session,
            done,
            w,
            h,
        };
        let yes = CFBoolean::new(true);
        let no = CFBoolean::new(false);
        // SAFETY: the constants are always there.
        unsafe {
            coder.set(kVTCompressionPropertyKey_RealTime, yes.as_ref())?;
            coder.set(kVTCompressionPropertyKey_AllowFrameReordering, no.as_ref())?;
            coder.set(
                kVTCompressionPropertyKey_ProfileLevel,
                kVTProfileLevel_H264_Baseline_AutoLevel.as_ref(),
            )?;
            // Key frames only on demand.
            let many = CFNumber::new_i32(1_000_000);
            let _ = coder.set(kVTCompressionPropertyKey_MaxKeyFrameInterval, many.as_ref());
            let rate = CFNumber::new_i32(fps as i32);
            let _ = coder.set(kVTCompressionPropertyKey_ExpectedFrameRate, rate.as_ref());
            coder.rate(bps)?;
            check(coder.session.prepare_to_encode_frames(), "prepare")?;
        }
        Ok(coder)
    }
    fn set(&self, key: &CFString, value: &CFType) -> Result<()> {
        // SAFETY: the session is one, and every caller passes the right type.
        let status = unsafe { VTSessionSetProperty(self.session.as_ref(), key, Some(value)) };
        check(status, "property")
    }
    fn rate(&self, bps: u32) -> Result<()> {
        let n = CFNumber::new_i32(bps as i32);
        // SAFETY: the constant is always there.
        self.set(
            unsafe { kVTCompressionPropertyKey_AverageBitRate },
            n.as_ref(),
        )
    }
    pub fn set_rate(&mut self, bps: u32) {
        let _ = self.rate(bps);
    }
    fn picture(&self, planes: [&[u8]; 3]) -> Result<CFRetained<CVPixelBuffer>> {
        let (w, h) = (self.w, self.h);
        ensure!(planes.iter().map(|p| p.len()).sum::<usize>() == w * h * 3 / 2);
        let mut raw = null_mut();
        // SAFETY: written only while locked and within the rows it reports.
        unsafe {
            let status = CVPixelBufferCreate(
                None,
                w,
                h,
                kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                None,
                NonNull::from(&mut raw),
            );
            check(status, "buffer")?;
            let b = CFRetained::from_raw(NonNull::new(raw).context("buffer")?);
            let flags = CVPixelBufferLockFlags(0);
            check(CVPixelBufferLockBaseAddress(&b, flags), "lock")?;
            let plane = |i, rows: usize| {
                let row = CVPixelBufferGetBytesPerRowOfPlane(&b, i);
                let at = CVPixelBufferGetBaseAddressOfPlane(&b, i) as *mut u8;
                (std::slice::from_raw_parts_mut(at, row * rows), row)
            };
            let (y, row) = plane(0, h);
            for (to, from) in y.chunks_mut(row).zip(planes[0].chunks(w)) {
                to[..w].copy_from_slice(from)
            }
            let (uv, row) = plane(1, h / 2);
            super::weave(uv, row, w / 2, planes[1], planes[2]);
            check(CVPixelBufferUnlockBaseAddress(&b, flags), "unlock")?;
            Ok(b)
        }
    }
    pub fn encode(&mut self, planes: [&[u8]; 3], key: bool, ms: u64) -> Result<Vec<Vec<u8>>> {
        let picture = self.picture(planes)?;
        // SAFETY: the constants are always there, no pointer is kept.
        unsafe {
            let force: Option<CFRetained<CFDictionary<CFString, CFType>>> = key.then(|| {
                let name = kVTEncodeFrameOptionKey_ForceKeyFrame;
                CFDictionary::from_slices(&[name], &[CFBoolean::new(true).as_ref()])
            });
            let at = CMTime::new(ms as i64, 1000);
            let status = self.session.encode_frame(
                &picture,
                at,
                kCMTimeInvalid(),
                force.as_ref().map(|d| d.as_opaque()),
                null_mut(),
                null_mut(),
            );
            check(status, "encode")?;
            // Without reordering this only waits for this one picture.
            check(self.session.complete_frames(at), "complete")?;
        }
        std::mem::take(&mut *self.done.lock().unwrap())
            .into_iter()
            .collect()
    }
}
#[allow(non_snake_case)]
fn kCMTimeInvalid() -> CMTime {
    // SAFETY: a constant of the system.
    unsafe { objc2_core_media::kCMTimeInvalid }
}
impl Drop for Coder {
    fn drop(&mut self) {
        // SAFETY: afterwards the callback is never called again.
        unsafe { self.session.invalidate() }
    }
}
