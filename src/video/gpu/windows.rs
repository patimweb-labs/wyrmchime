//! Media Foundation: the encoders of AMD, Intel, NVIDIA and Qualcomm all
//! look the same from here.
use anyhow::{ensure, Context, Result};
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};
use windows::core::{Interface, GUID};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;

pub struct Coder {
    mft: IMFTransform,
    api: ICodecAPI,
    /// Hardware works on its own and reports back with events.
    events: Option<IMFMediaEventGenerator>,
    /// So many pictures it wants to have.
    wants: u32,
    own_samples: bool,
    out_size: u32,
    w: usize,
    h: usize,
    fps: f32,
    /// Declared last, so that it is dropped last.
    _system: System,
}
struct System;
impl System {
    fn start() -> Result<Self> {
        // SAFETY: both calls are counted and undone in `drop`.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(e.into());
            }
        }
        Ok(Self)
    }
}
impl Drop for System {
    fn drop(&mut self) {
        // SAFETY: matches `start`.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}
fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}
impl Coder {
    /// `any` also takes the encoder of Windows itself, for tests.
    pub fn open(w: usize, h: usize, fps: f32, bps: u32, any: bool) -> Result<Self> {
        let system = System::start()?;
        // SAFETY: plain COM calls with pointers to locals that outlive them.
        unsafe {
            let from = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_NV12,
            };
            let to = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_H264,
            };
            let kind = if any {
                MFT_ENUM_FLAG_SYNCMFT
            } else {
                MFT_ENUM_FLAG_HARDWARE
            };
            let (mut list, mut n) = (std::ptr::null_mut(), 0);
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                kind | MFT_ENUM_FLAG_SORTANDFILTER,
                Some(&from),
                Some(&to),
                &mut list,
                &mut n,
            )?;
            let mut found = vec![];
            for i in 0..n as usize {
                found.extend(list.add(i).read());
            }
            CoTaskMemFree(Some(list as *const _));
            let first = found.first().context("keine Grafikkarte mit H.264")?;
            let mft: IMFTransform = first.ActivateObject()?;
            let mut events = None;
            if let Ok(a) = mft.GetAttributes() {
                if a.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                    a.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
                    events = Some(mft.cast()?);
                }
                let _ = a.SetUINT32(&MF_LOW_LATENCY, 1);
            }
            let api: ICodecAPI = mft.cast()?;
            let mode = eAVEncCommonRateControlMode_CBR.0 as u32;
            let set = |key: &GUID, v: VARIANT| api.SetValue(key, &v).is_ok();
            set(&CODECAPI_AVEncCommonRateControlMode, mode.into());
            set(&CODECAPI_AVEncCommonMeanBitRate, bps.into());
            set(&CODECAPI_AVLowLatencyMode, true.into());
            set(&CODECAPI_AVEncMPVDefaultBPictureCount, 0u32.into());

            let video = |format: &GUID| -> Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, format)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, pair(w as u32, h as u32))?;
                t.SetUINT64(&MF_MT_FRAME_RATE, pair(fps as u32, 1))?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                Ok(t)
            };
            let t = video(&MFVideoFormat_H264)?;
            t.SetUINT32(&MF_MT_AVG_BITRATE, bps)?;
            t.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32)?;
            mft.SetOutputType(0, &t, 0)?;
            mft.SetInputType(0, &video(&MFVideoFormat_NV12)?, 0)?;
            // Key frames only on demand, as far as the card allows it.
            set(&CODECAPI_AVEncMPVGOPSize, 100_000u32.into());

            let info = mft.GetOutputStreamInfo(0)?;
            let own =
                MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self {
                own_samples: info.dwFlags & own as u32 != 0,
                out_size: info.cbSize.max((w * h) as u32),
                mft,
                api,
                events,
                wants: 0,
                w,
                h,
                fps,
                _system: system,
            })
        }
    }
    pub fn set_rate(&mut self, bps: u32) {
        // SAFETY: the value outlives the call.
        let _ = unsafe {
            self.api
                .SetValue(&CODECAPI_AVEncCommonMeanBitRate, &bps.into())
        };
    }
    fn input(&self, [y, u, v]: [&[u8]; 3], ms: u64) -> Result<IMFSample> {
        let len = self.w * self.h * 3 / 2;
        ensure!(y.len() + u.len() + v.len() == len);
        // SAFETY: the buffer has room for `len` bytes and stays locked meanwhile.
        unsafe {
            let buffer = MFCreateMemoryBuffer(len as u32)?;
            let mut at = std::ptr::null_mut();
            buffer.Lock(&mut at, None, None)?;
            let out = std::slice::from_raw_parts_mut(at, len);
            super::nv12(out, self.w, self.w, [y, u, v]);
            buffer.Unlock()?;
            buffer.SetCurrentLength(len as u32)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&buffer)?;
            s.SetSampleTime(ms as i64 * 10_000)?;
            s.SetSampleDuration((10_000_000. / self.fps) as i64)?;
            Ok(s)
        }
    }
    /// One finished picture, or None if there is none yet.
    fn output(&mut self) -> Result<Option<Vec<u8>>> {
        // SAFETY: the sample is taken out of the struct exactly once.
        unsafe {
            for _ in 0..3 {
                let sample = if self.own_samples {
                    None
                } else {
                    let s = MFCreateSample()?;
                    s.AddBuffer(&MFCreateMemoryBuffer(self.out_size)?)?;
                    Some(s)
                };
                let mut out = [MFT_OUTPUT_DATA_BUFFER {
                    pSample: ManuallyDrop::new(sample),
                    ..Default::default()
                }];
                let mut status = 0;
                let result = self.mft.ProcessOutput(0, &mut out, &mut status);
                let sample = ManuallyDrop::take(&mut out[0].pSample);
                drop(ManuallyDrop::take(&mut out[0].pEvents));
                match result {
                    Ok(()) => (),
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        let t = self.mft.GetOutputAvailableType(0, 0)?;
                        self.mft.SetOutputType(0, &t, 0)?;
                        continue;
                    }
                    Err(e) => return Err(e.into()),
                }
                let buffer = sample.context("sample")?.ConvertToContiguousBuffer()?;
                let (mut at, mut len) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut at, None, Some(&mut len))?;
                let mut data = std::slice::from_raw_parts(at, len as usize).to_vec();
                buffer.Unlock()?;
                if super::has(&data, 5) && !super::has(&data, 7) {
                    // Some cards hand out the parameters only once, apart.
                    let t = self.mft.GetOutputCurrentType(0)?;
                    let n = t.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER)?;
                    let mut head = vec![0; n as usize];
                    t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut head, None)?;
                    head.extend(data);
                    data = head;
                }
                return Ok(Some(data));
            }
        }
        anyhow::bail!("format")
    }
    /// Looks after the events. Returns finished pictures.
    fn listen(&mut self, out: &mut Vec<Vec<u8>>) -> Result<()> {
        let Some(events) = self.events.clone() else {
            return Ok(());
        };
        loop {
            // SAFETY: plain COM calls.
            let kind = unsafe {
                match events.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                    Ok(e) => MF_EVENT_TYPE(e.GetType()? as i32),
                    Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => return Ok(()),
                    Err(e) => return Err(e.into()),
                }
            };
            if kind == METransformNeedInput {
                self.wants += 1
            } else if kind == METransformHaveOutput {
                out.extend(self.output()?)
            }
        }
    }
    pub fn encode(&mut self, planes: [&[u8]; 3], key: bool, ms: u64) -> Result<Vec<Vec<u8>>> {
        let mut out = vec![];
        let sample = self.input(planes, ms)?;
        if key {
            let on: VARIANT = 1u32.into();
            // SAFETY: the value outlives the call.
            unsafe { self.api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &on)? };
        }
        if self.events.is_none() {
            // SAFETY: plain COM call.
            unsafe { self.mft.ProcessInput(0, &sample, 0)? };
            while let Some(d) = self.output()? {
                out.push(d)
            }
            return Ok(out);
        }
        let start = Instant::now();
        loop {
            self.listen(&mut out)?;
            if self.wants > 0 {
                break;
            }
            ensure!(start.elapsed() < Duration::from_millis(500), "busy");
            std::thread::sleep(Duration::from_millis(1));
        }
        self.wants -= 1;
        // SAFETY: plain COM call.
        unsafe { self.mft.ProcessInput(0, &sample, 0)? };
        // Usually done within a few milliseconds. If not, it comes along
        // with the next picture.
        let start = Instant::now();
        while out.is_empty() && start.elapsed() < Duration::from_millis(25) {
            std::thread::sleep(Duration::from_millis(1));
            self.listen(&mut out)?;
        }
        Ok(out)
    }
}
impl Drop for Coder {
    fn drop(&mut self) {
        // SAFETY: plain COM calls.
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if let Ok(s) = self.mft.cast::<IMFShutdown>() {
                let _ = s.Shutdown();
            }
        }
    }
}
