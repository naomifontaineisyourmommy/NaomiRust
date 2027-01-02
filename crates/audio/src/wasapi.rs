//! Speakers through WASAPI's shared mode. The stream has the sound's own rate:
//! the system converts it (and mixes it with the others).

use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::*;
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;
use windows::core::{HSTRING, w};

use crate::device::{BUFFER, Device};
use crate::{DEFAULT_ID, Frame};

pub struct Speakers {
    client: IAudioClient,
    render: IAudioRenderClient,
    clock: IAudioClock,
    volume: IAudioStreamVolume,
    channels: u32,
    size: usize,
    written: u64,
    running: bool,
    /// It has nothing left since then.
    empty: Option<Instant>,
    /// The clock's units and the counter's ticks per second, frames a second.
    units: f64,
    ticks: f64,
    rate: f64,
}

fn text(e: windows::core::Error) -> String {
    format!("speakers: {e}")
}

/// Prepares the thread that plays: COM, and a priority that keeps the sound
/// whole while the computer is busy.
pub fn prepare_thread() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let mut task = 0;
        let _ = AvSetMmThreadCharacteristicsW(w!("Audio"), &mut task);
    }
}

fn endpoint(id: &str) -> windows::core::Result<IMMDevice> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        if id != DEFAULT_ID
            && let Ok(device) = all.GetDevice(&HSTRING::from(id))
            && device.GetState().is_ok_and(|s| s == DEVICE_STATE_ACTIVE)
        {
            return Ok(device);
        }
        all.GetDefaultAudioEndpoint(eRender, eConsole)
    }
}

impl Speakers {
    pub fn open(id: &str, rate: u32) -> Result<Speakers, String> {
        unsafe {
            let client: IAudioClient = endpoint(id)
                .and_then(|d| d.Activate(CLSCTX_ALL, None))
                .map_err(text)?;
            let block = size_of::<Frame>() as u16;
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
                nChannels: 2,
                nSamplesPerSec: rate,
                nAvgBytesPerSec: rate * u32::from(block),
                nBlockAlign: block,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                    (BUFFER * 1e7) as i64,
                    0,
                    &format,
                    None,
                )
                .map_err(text)?;
            let clock: IAudioClock = client.GetService().map_err(text)?;
            let volume: IAudioStreamVolume = client.GetService().map_err(text)?;
            let mut ticks = 0;
            QueryPerformanceFrequency(&mut ticks).map_err(text)?;
            Ok(Speakers {
                render: client.GetService().map_err(text)?,
                size: client.GetBufferSize().map_err(text)? as usize,
                units: clock.GetFrequency().map_err(text)? as f64,
                channels: volume.GetChannelCount().map_err(text)?,
                client,
                clock,
                volume,
                written: 0,
                running: false,
                empty: None,
                ticks: ticks as f64,
                rate: f64::from(rate),
            })
        }
    }
}

impl Device for Speakers {
    fn free(&mut self) -> Result<usize, String> {
        let held = unsafe { self.client.GetCurrentPadding() }.map_err(text)?;
        Ok(self.size.saturating_sub(held as usize))
    }

    fn write(&mut self, frames: &[Frame]) -> Result<(), String> {
        let n = frames.len() as u32;
        if n == 0 {
            return Ok(());
        }
        unsafe {
            let to = self.render.GetBuffer(n).map_err(text)?;
            std::ptr::copy_nonoverlapping(frames.as_ptr().cast::<u8>(), to, size_of_val(frames));
            self.render.ReleaseBuffer(n, 0).map_err(text)?;
        }
        self.empty = None;
        self.written += u64::from(n);
        Ok(())
    }

    fn start(&mut self) -> Result<(), String> {
        unsafe { self.client.Start() }.map_err(text)?;
        self.running = true;
        Ok(())
    }

    fn stop(&mut self) -> Result<(), String> {
        self.running = false;
        unsafe { self.client.Stop() }.map_err(text)
    }

    fn flush(&mut self) -> Result<(), String> {
        self.running = false;
        unsafe {
            self.client.Stop().map_err(text)?;
            self.client.Reset().map_err(text)?;
        }
        self.written = 0;
        Ok(())
    }

    fn played(&mut self) -> Result<f64, String> {
        let (mut position, mut at, mut now) = (0, 0, 0);
        unsafe {
            self.clock
                .GetPosition(&mut position, Some(&mut at))
                .map_err(text)?;
            QueryPerformanceCounter(&mut now).map_err(text)?;
        }
        let mut seconds = position as f64 / self.units;
        // The position is the one of a moment ago (in 100 ns units).
        let ago = now as f64 / self.ticks - at as f64 / 1e7;
        if self.running && position > 0 && (0. ..0.05).contains(&ago) {
            seconds += ago;
        }
        Ok((seconds * self.rate).min(self.written as f64))
    }

    fn dry(&mut self) -> Result<bool, String> {
        if self.free()? < self.size {
            return Ok(false);
        }
        // The system still plays what it took; its clock may stop a little short.
        let since = *self.empty.get_or_insert_with(Instant::now);
        Ok(self.played()? >= self.written as f64 || since.elapsed() > Duration::from_millis(60))
    }

    fn set_gain(&mut self, gain: f32) {
        let all = vec![gain.clamp(0., 1.); self.channels as usize];
        let _ = unsafe { self.volume.SetAllVolumes(&all) };
    }
}
