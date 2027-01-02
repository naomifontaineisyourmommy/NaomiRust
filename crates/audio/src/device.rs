//! What a player plays to: the system's speakers, or a clock that only
//! pretends to (no device, the demo, other systems than Windows).

use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::Frame;

/// An opened output. Every error means it is gone and another is to be opened.
pub trait Device {
    /// Frames that fit in now.
    fn free(&mut self) -> Result<usize, String>;
    fn write(&mut self, frames: &[Frame]) -> Result<(), String>;
    fn start(&mut self) -> Result<(), String>;
    /// Holds what is written; `start` goes on with it.
    fn stop(&mut self) -> Result<(), String>;
    /// Drops what is written and counts from zero; stopped.
    fn flush(&mut self) -> Result<(), String>;
    /// Frames heard so far, of those written.
    fn played(&mut self) -> Result<f64, String>;
    /// Everything written is heard.
    fn dry(&mut self) -> Result<bool, String>;
    fn set_gain(&mut self, gain: f32);
}

/// Seconds of sound a device holds.
pub const BUFFER: f64 = 0.15;

/// What was played where nobody hears it.
pub type Capture = Arc<Mutex<Captured>>;

#[derive(Default)]
pub struct Captured {
    pub frames: Vec<Frame>,
    pub gain: f32,
}

/// Plays to nowhere in real time.
pub struct Silent {
    rate: f64,
    written: u64,
    played: f64,
    since: Option<Instant>,
    capture: Option<Capture>,
}

impl Silent {
    pub fn new(rate: u32, capture: Option<Capture>) -> Silent {
        Silent {
            rate: f64::from(rate),
            written: 0,
            played: 0.,
            since: None,
            capture,
        }
    }

    fn now(&self) -> f64 {
        let on = self.since.map_or(0., |s| s.elapsed().as_secs_f64());
        self.played + on * self.rate
    }
}

impl Device for Silent {
    fn free(&mut self) -> Result<usize, String> {
        let held = self.written as f64 - self.played()?;
        Ok((self.rate * BUFFER - held).max(0.) as usize)
    }

    fn write(&mut self, frames: &[Frame]) -> Result<(), String> {
        // Time spent with nothing to play isn't played.
        self.played = self.played()?;
        if self.since.is_some() {
            self.since = Some(Instant::now());
        }
        self.written += frames.len() as u64;
        if let Some(capture) = &self.capture
            && let Ok(mut all) = capture.lock()
        {
            all.frames.extend_from_slice(frames);
        }
        Ok(())
    }

    fn start(&mut self) -> Result<(), String> {
        self.since.get_or_insert_with(Instant::now);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), String> {
        self.played = self.played()?;
        self.since = None;
        Ok(())
    }

    fn flush(&mut self) -> Result<(), String> {
        (self.written, self.played, self.since) = (0, 0., None);
        Ok(())
    }

    fn played(&mut self) -> Result<f64, String> {
        Ok(self.now().min(self.written as f64))
    }

    fn dry(&mut self) -> Result<bool, String> {
        Ok(self.now() >= self.written as f64)
    }

    fn set_gain(&mut self, gain: f32) {
        if let Some(capture) = &self.capture
            && let Ok(mut all) = capture.lock()
        {
            all.gain = gain;
        }
    }
}
