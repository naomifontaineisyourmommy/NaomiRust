//! MP4 videos, GIFs and round video messages (H.264, also whatever else the
//! system decodes) for playing in the chat: Media Foundation's source reader
//! over the file's bytes, frames in BGRA scaled down by its video processor
//! (tdesktop streams them through FFmpeg).
//!
//! A video can be read while it downloads ([`Source`]): the reader asks for
//! bytes at any offset and waits until they come.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::{E_FAIL, E_NOTIMPL, HGLOBAL, S_FALSE, S_OK, STG_E_ACCESSDENIED};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, PROPVARIANT};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE,
    STATFLAG, STATSTG, STGC, STGTY_STREAM, STREAM_SEEK, STREAM_SEEK_CUR, STREAM_SEEK_END,
    STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::VT_I8;
use windows::core::{Interface, implement};

use crate::Error;

fn err(e: windows::core::Error) -> Error {
    Error::Decode(e.message())
}

/// A file that may still be downloading.
pub trait Source: Send + Sync {
    /// The whole file's length.
    fn size(&self) -> u64;
    /// Reads at `offset`, waiting for bytes not there yet; fewer bytes only at
    /// the end, `None` when the file is gone (the reading stops).
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Option<usize>;
}

/// A [`Source`] as a COM stream for Media Foundation.
#[implement(IStream)]
struct SourceStream {
    source: Arc<dyn Source>,
    position: AtomicU64,
}

impl ISequentialStream_Impl for SourceStream_Impl {
    fn Read(
        &self,
        pv: *mut core::ffi::c_void,
        cb: u32,
        pcbread: *mut u32,
    ) -> windows::core::HRESULT {
        let at = self.position.load(Ordering::Relaxed);
        let buf = unsafe { std::slice::from_raw_parts_mut(pv.cast::<u8>(), cb as usize) };
        let mut done = 0;
        while done < buf.len() {
            match self.source.read_at(at + done as u64, &mut buf[done..]) {
                Some(0) => break,
                Some(n) => done += n,
                None => return E_FAIL,
            }
        }
        self.position.store(at + done as u64, Ordering::Relaxed);
        if !pcbread.is_null() {
            unsafe { *pcbread = done as u32 };
        }
        if done < cb as usize { S_FALSE } else { S_OK }
    }

    fn Write(&self, _: *const core::ffi::c_void, _: u32, _: *mut u32) -> windows::core::HRESULT {
        STG_E_ACCESSDENIED
    }
}

impl IStream_Impl for SourceStream_Impl {
    fn Seek(&self, by: i64, origin: STREAM_SEEK, new: *mut u64) -> windows::core::Result<()> {
        let base = match origin {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => self.position.load(Ordering::Relaxed) as i64,
            STREAM_SEEK_END => self.source.size() as i64,
            _ => return Err(E_FAIL.into()),
        };
        let to = (base + by).max(0) as u64;
        self.position.store(to, Ordering::Relaxed);
        if !new.is_null() {
            unsafe { *new = to };
        }
        Ok(())
    }

    fn SetSize(&self, _: u64) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn CopyTo(
        &self,
        _: windows::core::Ref<'_, IStream>,
        _: u64,
        _: *mut u64,
        _: *mut u64,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Commit(&self, _: &STGC) -> windows::core::Result<()> {
        Ok(())
    }

    fn Revert(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Stat(&self, stat: *mut STATSTG, _: &STATFLAG) -> windows::core::Result<()> {
        if stat.is_null() {
            return Err(E_FAIL.into());
        }
        unsafe {
            *stat = STATSTG {
                r#type: STGTY_STREAM.0 as u32,
                cbSize: self.source.size(),
                ..Default::default()
            };
        }
        Ok(())
    }

    fn Clone(&self) -> windows::core::Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}

/// A decoded picture: BGRA, opaque, `width` x `height`.
pub struct VideoFrame {
    pub bgra: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// From the video's start.
    pub time_ms: u64,
}

/// A video being read frame by frame.
pub struct Reader {
    reader: IMFSourceReader,
    width: u32,
    height: u32,
    /// Bytes per row of a locked buffer that is not two-dimensional
    /// (negative: bottom-up).
    stride: i32,
    duration_ms: u64,
}

// The reader is created and used on one thread at a time (COM's MTA).
unsafe impl Send for Reader {}

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

impl Reader {
    /// Opens a video from its bytes; frames come at most `max_side` pixels on
    /// their longer side (the native size when the system can't scale), upright.
    pub fn open(bytes: &[u8], max_side: u32) -> Result<Reader, Error> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).map_err(err)?;
            stream
                .Write(bytes.as_ptr().cast(), bytes.len() as u32, None)
                .ok()
                .map_err(err)?;
            stream.Seek(0, STREAM_SEEK_SET, None).map_err(err)?;
            Self::open_stream(&stream, max_side)
        }
    }

    /// Opens a video that may still be downloading: reads wait for its bytes.
    pub fn open_source(source: Arc<dyn Source>, max_side: u32) -> Result<Reader, Error> {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let stream: IStream = SourceStream {
            source,
            position: AtomicU64::new(0),
        }
        .into();
        Self::open_stream(&stream, max_side)
    }

    fn open_stream(stream: &IStream, max_side: u32) -> Result<Reader, Error> {
        unsafe {
            crate::mf::startup();
            let byte_stream = MFCreateMFByteStreamOnStream(stream).map_err(err)?;
            let mut attributes: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attributes, 2).map_err(err)?;
            let attributes = attributes.ok_or(Error::NoDecoder)?;
            attributes
                .SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)
                .map_err(err)?;
            let reader =
                MFCreateSourceReaderFromByteStream(&byte_stream, &attributes).map_err(err)?;
            reader
                .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
                .map_err(err)?;
            reader.SetStreamSelection(VIDEO, true).map_err(err)?;
            let native = reader.GetNativeMediaType(VIDEO, 0).map_err(err)?;
            let size = native.GetUINT64(&MF_MT_FRAME_SIZE).map_err(err)?;
            let (mut w, mut h) = ((size >> 32) as u32, size as u32);
            // The processor turns a phone's video by itself: into a picture of the stored
            // one's sides it would fit it with black stripes.
            let turned = native.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0);
            if turned % 180 != 0 {
                std::mem::swap(&mut w, &mut h);
            }
            if w == 0 || h == 0 {
                return Err(Error::Container);
            }
            // Fitted into `max_side`, even sides (the processor wants them).
            let k = (max_side as f32 / w.max(h) as f32).min(1.);
            let even = |v: f32| ((v.round() as u32) & !1).max(2);
            let (tw, th) = (even(w as f32 * k), even(h as f32 * k));
            let output = |sized: bool| -> Result<IMFMediaType, Error> {
                let t = MFCreateMediaType().map_err(err)?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                    .map_err(err)?;
                t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                    .map_err(err)?;
                if sized {
                    t.SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(tw) << 32) | u64::from(th))
                        .map_err(err)?;
                }
                Ok(t)
            };
            if reader
                .SetCurrentMediaType(VIDEO, None, &output(true)?)
                .is_err()
            {
                reader
                    .SetCurrentMediaType(VIDEO, None, &output(false)?)
                    .map_err(err)?;
            }
            let duration_ms = reader
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
                .ok()
                .map_or(0, |v| v.Anonymous.Anonymous.Anonymous.uhVal / 10_000);
            let mut result = Reader {
                reader,
                width: tw,
                height: th,
                stride: tw as i32 * 4,
                duration_ms,
            };
            result.read_type()?;
            Ok(result)
        }
    }

    /// The output's size and row stride, again after a format change.
    fn read_type(&mut self) -> Result<(), Error> {
        unsafe {
            let t = self.reader.GetCurrentMediaType(VIDEO).map_err(err)?;
            if let Ok(size) = t.GetUINT64(&MF_MT_FRAME_SIZE) {
                self.width = (size >> 32) as u32;
                self.height = size as u32;
            }
            self.stride = t
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map(|s| s as i32)
                .unwrap_or(self.width as i32 * 4);
            Ok(())
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }

    /// The next frame; `None` at the end.
    pub fn next_frame(&mut self) -> Result<Option<VideoFrame>, Error> {
        unsafe {
            loop {
                let mut flags = 0u32;
                let mut time = 0i64;
                let mut sample: Option<IMFSample> = None;
                self.reader
                    .ReadSample(
                        VIDEO,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut time),
                        Some(&mut sample),
                    )
                    .map_err(err)?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Ok(None);
                }
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    self.read_type()?;
                }
                let Some(sample) = sample else {
                    continue;
                };
                let buffer = sample.ConvertToContiguousBuffer().map_err(err)?;
                let (w, h) = (self.width as usize, self.height as usize);
                let mut bgra = vec![0u8; w * h * 4];
                let copy = |bgra: &mut Vec<u8>, first: *const u8, pitch: isize| {
                    for row in 0..h {
                        let src = first.offset(row as isize * pitch);
                        std::ptr::copy_nonoverlapping(
                            src,
                            bgra.as_mut_ptr().add(row * w * 4),
                            w * 4,
                        );
                    }
                };
                if let Ok(two_d) = buffer.cast::<IMF2DBuffer>() {
                    let mut first = std::ptr::null_mut();
                    let mut pitch = 0i32;
                    two_d.Lock2D(&mut first, &mut pitch).map_err(err)?;
                    copy(&mut bgra, first, pitch as isize);
                    two_d.Unlock2D().map_err(err)?;
                } else {
                    let mut data = std::ptr::null_mut();
                    let mut length = 0u32;
                    buffer
                        .Lock(&mut data, None, Some(&mut length))
                        .map_err(err)?;
                    let pitch = self.stride as isize;
                    if (pitch.unsigned_abs() * h) as u32 <= length {
                        let first = if pitch < 0 {
                            data.offset(-pitch * (h as isize - 1))
                        } else {
                            data
                        };
                        copy(&mut bgra, first, pitch);
                    }
                    buffer.Unlock().map_err(err)?;
                }
                // RGB32 leaves its fourth byte undefined: opaque.
                for p in bgra.as_chunks_mut::<4>().0 {
                    p[3] = 255;
                }
                return Ok(Some(VideoFrame {
                    bgra,
                    width: self.width,
                    height: self.height,
                    time_ms: (time.max(0) / 10_000) as u64,
                }));
            }
        }
    }

    /// Back to the start (a loop).
    pub fn rewind(&mut self) -> Result<(), Error> {
        self.seek(0)
    }

    /// To the keyframe at or before `ms`: the next frames may be earlier than it.
    pub fn seek(&mut self, ms: u64) -> Result<(), Error> {
        unsafe {
            let mut position = PROPVARIANT::default();
            let value = &mut position.Anonymous.Anonymous;
            value.vt = VT_I8;
            value.Anonymous.hVal = ms as i64 * 10_000;
            self.reader
                .SetCurrentPosition(&windows::core::GUID::zeroed(), &position)
                .map_err(err)
        }
    }
}

/// The sound of a video (a round video message's AAC track) as mono float
/// samples and their rate, decoded by Media Foundation.
pub fn audio(bytes: &[u8]) -> Result<(Vec<f32>, u32), Error> {
    const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        crate::mf::startup();
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).map_err(err)?;
        stream
            .Write(bytes.as_ptr().cast(), bytes.len() as u32, None)
            .ok()
            .map_err(err)?;
        stream.Seek(0, STREAM_SEEK_SET, None).map_err(err)?;
        let byte_stream = MFCreateMFByteStreamOnStream(&stream).map_err(err)?;
        let reader = MFCreateSourceReaderFromByteStream(&byte_stream, None).map_err(err)?;
        reader
            .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
            .map_err(err)?;
        reader.SetStreamSelection(AUDIO, true).map_err(err)?;
        let t = MFCreateMediaType().map_err(err)?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(err)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)
            .map_err(err)?;
        reader.SetCurrentMediaType(AUDIO, None, &t).map_err(err)?;
        let current = reader.GetCurrentMediaType(AUDIO).map_err(err)?;
        let channels = current
            .GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)
            .map_err(err)?
            .max(1) as usize;
        let rate = current
            .GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
            .map_err(err)?;
        let mut samples = Vec::new();
        loop {
            let mut flags = 0u32;
            let mut sample: Option<IMFSample> = None;
            reader
                .ReadSample(AUDIO, 0, None, Some(&mut flags), None, Some(&mut sample))
                .map_err(err)?;
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer().map_err(err)?;
                let mut data = std::ptr::null_mut();
                let mut length = 0u32;
                buffer
                    .Lock(&mut data, None, Some(&mut length))
                    .map_err(err)?;
                let floats = std::slice::from_raw_parts(data as *const f32, length as usize / 4);
                samples.extend(
                    floats
                        .chunks_exact(channels)
                        .map(|frame| frame.iter().sum::<f32>() / channels as f32),
                );
                buffer.Unlock().map_err(err)?;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        Ok((samples, rate))
    }
}
