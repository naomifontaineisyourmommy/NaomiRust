//! Sound of voice messages, music, round videos and the viewer's videos: what
//! tdesktop's `Media::Player::Mixer` and its loaders do over OpenAL and FFmpeg.
//!
//! * [`Sound`] gives decoded stereo samples. [`Decoder`] is the one for files
//!   (Opus and Vorbis in Ogg, MP3, AAC and ALAC in MP4, AAC, FLAC, WAV) read
//!   through a [`Source`], which may still be downloading. [`Silence`] is the
//!   one for a video without sound.
//! * [`Player`] plays a sound: play, pause, seek, volume, speed without a
//!   change of pitch, and [`Player::position`], the exact moment heard now.
//!   One exclusive player sounds at a time, starting one pauses the other.
//! * [`set_output`] says where everybody plays. A change of it, or of the
//!   system's default device, moves what is playing to the new device.
//!
//! Nothing here blocks the calling thread: files are read and decoded on one
//! thread of the player, the device is fed on another.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

#[cfg(windows)]
mod aac;
mod decoder;
mod device;
mod edits;
mod player;
mod stretch;
#[cfg(windows)]
mod wasapi;

pub use decoder::Decoder;
pub use player::{Options, Player, lone_starts};
pub use tdr_devices::DEFAULT_ID;

/// The slowest and the fastest speed (`Media::kSpeedMin`, `kSpeedMax`).
pub const SPEED_MIN: f64 = 0.5;
pub const SPEED_MAX: f64 = 2.5;

/// A stereo frame: left and right, -1..1.
pub type Frame = [f32; 2];

/// A file that may still be downloading.
pub trait Source: Send + Sync {
    /// The whole file's length.
    fn size(&self) -> u64;

    /// Reads at `offset`, waiting for bytes not there yet; fewer bytes than
    /// asked are fine, none only at the end. `None` when the file is gone, or
    /// once `cancel` is set (the player was dropped or seeks elsewhere): look
    /// at it at least a few times a second while waiting.
    fn read_at(&self, offset: u64, buf: &mut [u8], cancel: &AtomicBool) -> Option<usize>;

    /// Every byte is here. Seeking in an MP3 is exact then; before, it goes by
    /// the average bitrate not to wait for everything in between.
    fn is_complete(&self) -> bool {
        true
    }
}

/// A file in memory.
impl Source for Vec<u8> {
    fn size(&self) -> u64 {
        self.len() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8], _: &AtomicBool) -> Option<usize> {
        let rest = self.get(offset as usize..).unwrap_or_default();
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Some(n)
    }
}

/// Decoded sound, used from the player's own thread.
pub trait Sound: Send {
    /// Frames a second.
    fn rate(&self) -> u32;

    fn duration(&self) -> Option<Duration>;

    /// Appends the next frames to `out` and returns the moment of the first of
    /// them in seconds (a little below zero for a codec's delay, which isn't
    /// played). `None` at the end.
    fn read(&mut self, out: &mut Vec<Frame>) -> Result<Option<f64>, String>;

    /// Goes to `seconds`; the next `read` may start a little before.
    fn seek(&mut self, seconds: f64) -> Result<(), String>;
}

/// Silence of a length: the clock of a video without sound.
pub struct Silence {
    length: Duration,
    at: f64,
}

impl Silence {
    const RATE: u32 = 48_000;

    pub fn new(length: Duration) -> Silence {
        Silence { length, at: 0. }
    }
}

impl Sound for Silence {
    fn rate(&self) -> u32 {
        Self::RATE
    }

    fn duration(&self) -> Option<Duration> {
        Some(self.length)
    }

    fn read(&mut self, out: &mut Vec<Frame>) -> Result<Option<f64>, String> {
        let left = ((self.length.as_secs_f64() - self.at) * f64::from(Self::RATE)) as usize;
        let n = left.min(Self::RATE as usize / 10);
        if n == 0 {
            return Ok(None);
        }
        out.resize(out.len() + n, [0.; 2]);
        let at = self.at;
        self.at += n as f64 / f64::from(Self::RATE);
        Ok(Some(at))
    }

    fn seek(&mut self, seconds: f64) -> Result<(), String> {
        self.at = seconds.max(0.);
        Ok(())
    }
}

/// Where sound goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    /// Speakers by their id (`DEFAULT_ID` follows the system's default). An
    /// absent device falls back to the default one, no device to silence.
    Device(String),
    /// Nowhere, at the right pace: the demo and tests.
    Silent,
}

static OUTPUT: Mutex<Option<Output>> = Mutex::new(None);
static OUTPUT_CHANGES: AtomicU64 = AtomicU64::new(0);

/// Sets where every player without its own [`Options::output`] plays, those
/// playing now included.
pub fn set_output(output: Output) {
    *OUTPUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(output);
    OUTPUT_CHANGES.fetch_add(1, Ordering::Release);
}

/// What [`set_output`] chose, the default device before it.
pub fn output() -> Output {
    OUTPUT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| Output::Device(DEFAULT_ID.to_string()))
}

fn output_changes() -> u64 {
    OUTPUT_CHANGES.load(Ordering::Acquire)
}
