//! Windows: MMDevice endpoints (`EnvironmentWin`), DirectShow video inputs
//! (webrtc's `DeviceInfoDS`), WASAPI capture for the microphone test and a
//! Media Foundation source reader for camera frames.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE, DEVICE_STATE_ACTIVE,
    DEVICE_STATEMASK_ALL, EDataFlow, ERole, IAudioCaptureClient, IAudioClient, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eCapture, eCommunications, eConsole,
    eRender,
};
use windows::Win32::Media::DirectShow::ICreateDevEnum;
use windows::Win32::Media::MediaFoundation::{
    CLSID_SystemDeviceEnum, CLSID_VideoInputDeviceCategory, IMF2DBuffer, IMFActivate,
    IMFAttributes, IMFMediaSource, IMFMediaType, IMFSample, IMFSourceReader,
    MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_ERROR, MF_VERSION, MFCreateAttributes, MFCreateMediaType,
    MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources, MFMediaType_Video,
    MFSTARTUP_NOSOCKET, MFStartup, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::StructuredStorage::{
    IPropertyBag, PropVariantClear, PropVariantToStringAlloc,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, IBindCtx, IEnumMoniker, IErrorLog, IMoniker, STGM_READ,
};
use windows::Win32::System::Variant::{VARIANT, VariantClear, VariantToStringAlloc};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use crate::{DEFAULT_ID, Device, Frame, Kind};

fn com() {
    // Already initialized on this thread is fine; failing leaves the calls
    // below to fail (and report nothing).
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

/// A COM-allocated string, freed.
fn take_string(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let s = unsafe { p.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn flow(kind: Kind) -> EDataFlow {
    if kind == Kind::Playback {
        eRender
    } else {
        eCapture
    }
}

/// `RoleForType`.
fn role(kind: Kind) -> ERole {
    if kind == Kind::Playback {
        eConsole
    } else {
        eCommunications
    }
}

fn audio_device(device: &IMMDevice) -> Option<Device> {
    unsafe {
        let id = take_string(device.GetId().ok()?)?;
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let mut value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let name = PropVariantToStringAlloc(&value).ok().and_then(take_string);
        let _ = PropVariantClear(&mut value);
        let name = name.filter(|n| !n.is_empty())?;
        let state = device.GetState().ok()?;
        Some(Device {
            id,
            name,
            inactive: state != DEVICE_STATE_ACTIVE,
        })
    }
}

pub fn devices(kind: Kind) -> Vec<Device> {
    com();
    if kind == Kind::Camera {
        return cameras();
    }
    let Ok(enumerator) = enumerator() else {
        return Vec::new();
    };
    unsafe {
        let Ok(collection) =
            enumerator.EnumAudioEndpoints(flow(kind), DEVICE_STATE(DEVICE_STATEMASK_ALL))
        else {
            return Vec::new();
        };
        let count = collection.GetCount().unwrap_or(0);
        (0..count)
            .filter_map(|i| collection.Item(i).ok())
            .filter_map(|d| audio_device(&d))
            .collect()
    }
}

pub fn default_id(kind: Kind) -> Option<String> {
    com();
    if kind == Kind::Camera {
        return cameras().into_iter().next().map(|d| d.id);
    }
    unsafe {
        let device = enumerator()
            .ok()?
            .GetDefaultAudioEndpoint(flow(kind), role(kind))
            .ok()?;
        take_string(device.GetId().ok()?)
    }
}

fn read_bag(bag: &IPropertyBag, key: PCWSTR) -> Option<String> {
    unsafe {
        let mut value = VARIANT::default();
        bag.Read(key, &mut value, None::<&IErrorLog>).ok()?;
        let s = VariantToStringAlloc(&value).ok().and_then(take_string);
        let _ = VariantClear(&mut value);
        s
    }
}

/// DirectShow's video inputs in their order (`DeviceInfoDS::GetDeviceInfo`:
/// the id is the device path, or the name when it has none).
fn cameras() -> Vec<Device> {
    let mut out = Vec::new();
    unsafe {
        let Ok(dev_enum) = CoCreateInstance::<_, ICreateDevEnum>(
            &CLSID_SystemDeviceEnum,
            None,
            CLSCTX_INPROC_SERVER,
        ) else {
            return out;
        };
        let mut monikers: Option<IEnumMoniker> = None;
        if dev_enum
            .CreateClassEnumerator(&CLSID_VideoInputDeviceCategory, &mut monikers, 0)
            .is_err()
        {
            return out;
        }
        // No cameras at all: S_FALSE and no enumerator.
        let Some(monikers) = monikers else {
            return out;
        };
        for _ in 0..64 {
            let mut item: [Option<IMoniker>; 1] = [None];
            let mut fetched = 0u32;
            if monikers.Next(&mut item, Some(&mut fetched)) != S_OK || fetched == 0 {
                break;
            }
            let Some(moniker) = item[0].take() else {
                break;
            };
            let Ok(bag) =
                moniker.BindToStorage::<_, _, IPropertyBag>(None::<&IBindCtx>, None::<&IMoniker>)
            else {
                continue;
            };
            // `Description` first, as `DeviceInfoDS` ("HP Webcam" rather
            // than the driver's "USB Camera").
            let Some(name) = read_bag(&bag, w!("Description"))
                .filter(|n| !n.is_empty())
                .or_else(|| read_bag(&bag, w!("FriendlyName")).filter(|n| !n.is_empty()))
            else {
                continue;
            };
            if name.contains("Google Camera Adapter") {
                continue;
            }
            let id = read_bag(&bag, w!("DevicePath"))
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| name.clone());
            out.push(Device {
                id,
                name,
                inactive: false,
            });
        }
    }
    out
}

/// How the mix format keeps its samples.
#[derive(Clone, Copy)]
enum Samples {
    F32,
    I16,
    I24,
    I32,
}

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

/// The sample layout of a format (`WAVEFORMATEXTENSIBLE`'s sub-format GUID
/// starts with the plain format tag).
unsafe fn samples_of(format: *const WAVEFORMATEX) -> Option<Samples> {
    let f = unsafe { std::ptr::read_unaligned(format) };
    let tag = if f.wFormatTag == WAVE_FORMAT_EXTENSIBLE && f.cbSize >= 22 {
        let sub = unsafe { std::ptr::read_unaligned(format.cast::<u8>().add(24).cast::<u32>()) };
        sub as u16
    } else {
        f.wFormatTag
    };
    match (tag, f.wBitsPerSample) {
        (WAVE_FORMAT_IEEE_FLOAT, 32) => Some(Samples::F32),
        (WAVE_FORMAT_PCM, 16) => Some(Samples::I16),
        (WAVE_FORMAT_PCM, 24) => Some(Samples::I24),
        (WAVE_FORMAT_PCM, 32) => Some(Samples::I32),
        _ => None,
    }
}

/// The largest sample in `bytes`, on the 16-bit scale (as `AudioInputTester`:
/// the largest value, not the largest magnitude).
fn peak(samples: Samples, bytes: &[u8]) -> i32 {
    let max = match samples {
        Samples::F32 => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| (f32::from_le_bytes(*c) * 32767.) as i32)
            .max(),
        Samples::I16 => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i32::from(i16::from_le_bytes(*c)))
            .max(),
        Samples::I24 => bytes
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 16)
            .max(),
        Samples::I32 => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| i32::from_le_bytes(*c) >> 16)
            .max(),
    };
    max.unwrap_or(0).clamp(0, i32::from(i16::MAX))
}

/// The microphone `id` while it is usable, else the default one.
fn open_input(id: &str) -> windows::core::Result<IMMDevice> {
    let enumerator = enumerator()?;
    unsafe {
        if id != DEFAULT_ID
            && let Ok(device) = enumerator.GetDevice(&HSTRING::from(id))
            && device.GetState().is_ok_and(|s| s == DEVICE_STATE_ACTIVE)
        {
            return Ok(device);
        }
        enumerator.GetDefaultAudioEndpoint(eCapture, eCommunications)
    }
}

/// Hears the microphone until `stop`, opening it again after it fails.
pub fn test_input(id: &str, stop: &AtomicBool, max_sample: &AtomicI32) {
    com();
    while !stop.load(Ordering::Relaxed) {
        if let Err(e) = hear(id, stop, max_sample) {
            tracing::debug!("microphone test: {e}");
        }
        for _ in 0..10 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// One session with a device: returns when it fails, when the default one
/// changes (for `DEFAULT_ID` and a chosen device that is not there) or on
/// `stop`.
fn hear(id: &str, stop: &AtomicBool, max_sample: &AtomicI32) -> windows::core::Result<()> {
    unsafe {
        let device = open_input(id)?;
        let opened = take_string(device.GetId()?);
        let follows_default = id == DEFAULT_ID || opened.as_deref() != Some(id);
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = client.GetMixFormat()?;
        if format.is_null() {
            return Ok(());
        }
        let samples = samples_of(format);
        let block = usize::from(std::ptr::read_unaligned(format).nBlockAlign);
        let init = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, format, None);
        CoTaskMemFree(Some(format as *const _));
        init?;
        let Some(samples) = samples else {
            return Ok(());
        };
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let mut checked = Instant::now();
        let result = loop {
            if stop.load(Ordering::Relaxed) {
                break Ok(());
            }
            if follows_default && checked.elapsed() > Duration::from_secs(2) {
                checked = Instant::now();
                let now = default_id(Kind::Capture);
                let back = id != DEFAULT_ID
                    && devices(Kind::Capture)
                        .iter()
                        .any(|d| d.id == id && !d.inactive);
                if now != opened || back {
                    break Ok(());
                }
            }
            let mut packet = match capture.GetNextPacketSize() {
                Ok(n) => n,
                Err(e) => break Err(e),
            };
            while packet > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 && !data.is_null() {
                    let bytes = std::slice::from_raw_parts(data, frames as usize * block);
                    max_sample.fetch_max(peak(samples, bytes), Ordering::Relaxed);
                }
                capture.ReleaseBuffer(frames)?;
                packet = capture.GetNextPacketSize()?;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let _ = client.Stop();
        result
    }
}

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
/// Preview frames: the largest native size within this area (a settings
/// preview is about 450 x 340 logical pixels).
const MAX_AREA: u64 = 960 * 540;

fn string_of(a: &IMFActivate, key: &windows::core::GUID) -> Option<String> {
    let mut p = PWSTR::null();
    let mut len = 0u32;
    unsafe { a.GetAllocatedString(key, &mut p, &mut len) }.ok()?;
    take_string(p)
}

/// Media Foundation's source of a DirectShow camera: the same device path
/// (symbolic link), else the same name.
fn source_of(camera: &Device) -> Result<IMFActivate, String> {
    unsafe {
        let mut attributes: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attributes, 1).map_err(|e| e.to_string())?;
        let attributes = attributes.ok_or("no attributes")?;
        attributes
            .SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )
            .map_err(|e| e.to_string())?;
        let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        MFEnumDeviceSources(&attributes, &mut list, &mut count).map_err(|e| e.to_string())?;
        let mut sources = Vec::new();
        if !list.is_null() {
            for i in 0..count as usize {
                sources.extend((*list.add(i)).take());
            }
            CoTaskMemFree(Some(list as *const _));
        }
        let by = |key, want: &str| {
            sources
                .iter()
                .position(|s| string_of(s, key).is_some_and(|v| v.eq_ignore_ascii_case(want)))
        };
        let at = by(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
            &camera.id,
        )
        .or_else(|| by(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &camera.name))
        .ok_or("not a Media Foundation camera")?;
        Ok(sources.swap_remove(at))
    }
}

/// Films the camera `id` (`DEFAULT_ID`, or a camera that is not there: the
/// first one) until `stop` or until it fails.
pub fn film(id: &str, stop: &AtomicBool, on_frame: &mut dyn FnMut(Frame)) -> Result<(), String> {
    com();
    let _ = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) };
    let list = cameras();
    let camera = list
        .iter()
        .find(|c| c.id == id)
        .or_else(|| list.first())
        .ok_or("no cameras")?;
    let activate = source_of(camera)?;
    unsafe {
        let source: IMFMediaSource = activate.ActivateObject().map_err(|e| e.to_string())?;
        let result = read_frames(&source, stop, on_frame);
        let _ = source.Shutdown();
        let _ = activate.ShutdownObject();
        result
    }
}

fn size_of(t: &IMFMediaType) -> Option<(u32, u32)> {
    let size = unsafe { t.GetUINT64(&MF_MT_FRAME_SIZE) }.ok()?;
    let (w, h) = ((size >> 32) as u32, size as u32);
    (w > 0 && h > 0).then_some((w, h))
}

fn read_frames(
    source: &IMFMediaSource,
    stop: &AtomicBool,
    on_frame: &mut dyn FnMut(Frame),
) -> Result<(), String> {
    let err = |e: windows::core::Error| e.to_string();
    unsafe {
        let mut attributes: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attributes, 1).map_err(err)?;
        let attributes = attributes.ok_or("no attributes")?;
        attributes
            .SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)
            .map_err(err)?;
        let reader: IMFSourceReader =
            MFCreateSourceReaderFromMediaSource(source, &attributes).map_err(err)?;
        // The largest native size within `MAX_AREA` (else the smallest).
        let mut best: Option<(IMFMediaType, u64)> = None;
        for i in 0..256 {
            let Ok(t) = reader.GetNativeMediaType(VIDEO, i) else {
                break;
            };
            let Some((w, h)) = size_of(&t) else {
                continue;
            };
            let area = u64::from(w) * u64::from(h);
            let better = match &best {
                None => true,
                Some((_, b)) if *b > MAX_AREA => area < *b,
                Some((_, b)) => area <= MAX_AREA && area > *b,
            };
            if better {
                best = Some((t, area));
            }
        }
        let mut size = None;
        if let Some((native, _)) = &best {
            let _ = reader.SetCurrentMediaType(VIDEO, None, native);
            size = size_of(native);
        }
        let output = |sized: bool| -> Result<IMFMediaType, String> {
            let t = MFCreateMediaType().map_err(err)?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(err)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(err)?;
            if sized && let Some((w, h)) = size {
                t.SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(w) << 32) | u64::from(h))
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
        let mut layout = current_layout(&reader)?;
        while !stop.load(Ordering::Relaxed) {
            let mut flags = 0u32;
            let mut sample: Option<IMFSample> = None;
            reader
                .ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample))
                .map_err(err)?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err("the camera failed".into());
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(());
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                layout = current_layout(&reader)?;
            }
            let Some(sample) = sample else {
                continue;
            };
            if let Some(frame) = frame_of(&sample, layout) {
                on_frame(frame);
            }
        }
        Ok(())
    }
}

/// The output's width, height and row stride.
fn current_layout(reader: &IMFSourceReader) -> Result<(u32, u32, i32), String> {
    unsafe {
        let t = reader
            .GetCurrentMediaType(VIDEO)
            .map_err(|e| e.to_string())?;
        let (w, h) = size_of(&t).ok_or("no frame size")?;
        let stride = t
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map(|s| s as i32)
            .unwrap_or(w as i32 * 4);
        Ok((w, h, stride))
    }
}

/// The sample's picture as opaque BGRA rows (`None` when its buffer is not
/// what the layout says).
fn frame_of(sample: &IMFSample, (width, height, stride): (u32, u32, i32)) -> Option<Frame> {
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer().ok()?;
        let (w, h) = (width as usize, height as usize);
        let row = w * 4;
        let mut bgra = vec![0u8; row * h];
        let copy = |bgra: &mut Vec<u8>, first: *const u8, pitch: isize| {
            for y in 0..h {
                let src = first.offset(y as isize * pitch);
                std::ptr::copy_nonoverlapping(src, bgra.as_mut_ptr().add(y * row), row);
            }
        };
        let mut copied = false;
        if let Ok(two_d) = windows::core::Interface::cast::<IMF2DBuffer>(&buffer) {
            let mut first = std::ptr::null_mut();
            let mut pitch = 0i32;
            if two_d.Lock2D(&mut first, &mut pitch).is_ok() {
                if !first.is_null() && pitch.unsigned_abs() as usize >= row {
                    copy(&mut bgra, first, pitch as isize);
                    copied = true;
                }
                let _ = two_d.Unlock2D();
            }
        } else {
            let mut data = std::ptr::null_mut();
            let mut length = 0u32;
            if buffer.Lock(&mut data, None, Some(&mut length)).is_ok() {
                let pitch = stride as isize;
                if !data.is_null()
                    && pitch.unsigned_abs() >= row
                    && pitch.unsigned_abs() * h <= length as usize
                {
                    let first = if pitch < 0 {
                        data.offset(-pitch * (h as isize - 1))
                    } else {
                        data
                    };
                    copy(&mut bgra, first, pitch);
                    copied = true;
                }
                let _ = buffer.Unlock();
            }
        }
        if !copied {
            return None;
        }
        for p in bgra.as_chunks_mut::<4>().0 {
            p[3] = 255;
        }
        Some(Frame {
            width,
            height,
            bgra,
        })
    }
}
