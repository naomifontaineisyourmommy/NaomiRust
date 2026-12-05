//! Recording voice messages (tdesktop's `Media::Capture::Instance`): the chosen
//! microphone (or, in the demo, a made-up voice: the demo never hears the
//! user) feeds `tdr_voice::Recording`, which encodes Opus as it goes; the level
//! is published every 100 ms (`kCaptureUpdateDelta`). Pausing stops the device
//! and keeps the recording; resuming opens it again and continues the stream.
//! Listening to a paused recording decodes it and plays it on the chosen
//! playback device.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tdr_devices::Kind;

/// `kCaptureUpdateDelta`: the level is the peak of each 100 ms.
const LEVEL_EACH: usize = tdr_voice::RATE as usize / 10;

/// Samples of the recording (48 kHz mono) for whoever listens along
/// (the live transcription).
pub type Tap = Box<dyn FnMut(&[f32]) + Send>;

struct Shared {
    recording: tdr_voice::Recording,
    /// The last published level (0..=32767) and the peak gathered since.
    level: u16,
    peak: u16,
    counted: usize,
    tap: Option<Tap>,
    /// Which opening of the device may push (a stopped device's thread may
    /// deliver a last packet after the pause).
    generation: u64,
}

impl Shared {
    fn push(&mut self, samples: &[f32]) {
        let level = self.recording.level_of(samples);
        self.peak = self.peak.max(level);
        self.counted += samples.len();
        if self.counted >= LEVEL_EACH {
            self.counted = 0;
            self.level = std::mem::take(&mut self.peak);
        }
        self.recording.push(samples);
        if let Some(tap) = &mut self.tap {
            tap(samples);
        }
    }
}

enum Source {
    /// Held for its `Drop`, which stops the device.
    #[allow(dead_code)]
    Device(tdr_devices::Recorder),
    Demo(Arc<AtomicBool>),
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Source::Demo(stop) = self {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

/// A recording in progress (or paused).
pub struct Capture {
    shared: Arc<Mutex<Shared>>,
    source: Option<Source>,
}

impl Capture {
    pub fn start(tap: Option<Tap>) -> Result<Capture, String> {
        let shared = Arc::new(Mutex::new(Shared {
            recording: tdr_voice::Recording::new()?,
            level: 0,
            peak: 0,
            counted: 0,
            tap,
            generation: 0,
        }));
        let mut capture = Capture {
            shared,
            source: None,
        };
        capture.resume();
        Ok(capture)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The level of the last 100 ms (0..=32767).
    pub fn level(&self) -> u16 {
        if self.source.is_none() {
            return 0;
        }
        self.lock().level
    }

    /// Samples heard so far (the duration shown).
    pub fn samples(&self) -> usize {
        self.lock().recording.samples()
    }

    /// Stops listening to the device; the recording so far (faded out).
    pub fn pause(&mut self) -> tdr_voice::Voice {
        self.source = None;
        let mut shared = self.lock();
        shared.generation += 1;
        shared.level = 0;
        shared.peak = 0;
        shared.recording.pause()
    }

    /// Opens the device again (or the demo's voice) and goes on.
    pub fn resume(&mut self) {
        if self.source.is_some() {
            return;
        }
        let shared = self.shared.clone();
        let generation = self.lock().generation;
        let on_samples: tdr_devices::OnSamples = Box::new(move |samples: &[f32]| {
            let mut shared = shared.lock().unwrap_or_else(|e| e.into_inner());
            if shared.generation == generation {
                shared.push(samples);
            }
        });
        self.source = Some(if crate::device_settings::demo() {
            Source::Demo(demo_voice(on_samples))
        } else {
            Source::Device(tdr_devices::Recorder::start(
                &crate::device_settings::id(Kind::Capture),
                on_samples,
            ))
        });
    }

    /// The whole recording, `None` when under a second.
    pub fn finish(mut self) -> Option<tdr_voice::Voice> {
        self.source = None;
        let mut shared = self.lock();
        shared.generation += 1;
        shared.tap = None;
        let fresh = tdr_voice::Recording::new().ok()?;
        std::mem::replace(&mut shared.recording, fresh).finish()
    }
}

/// The demo's microphone: a made-up voice (tones in syllables and pauses),
/// 10 ms at a time in real time.
fn demo_voice(mut on_samples: tdr_devices::OnSamples) -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let _ = std::thread::Builder::new()
        .name("demo voice".into())
        .spawn(move || {
            let rate = tdr_voice::RATE as f32;
            let chunk = tdr_voice::RATE as usize / 100;
            let started = std::time::Instant::now();
            let mut n = 0usize;
            let mut buf = vec![0f32; chunk];
            while !flag.load(Ordering::Relaxed) {
                for s in buf.iter_mut() {
                    let t = n as f32 / rate;
                    // Syllables four times a second, a breath every 2.5 s.
                    let syllable = (std::f32::consts::PI * 4. * t).sin().abs();
                    let phrase = if (t % 2.5) < 2. { 1. } else { 0.05 };
                    let pitch = 140. + 30. * (t * 0.7).sin();
                    let voice = (std::f32::consts::TAU * pitch * t).sin() * 0.6
                        + (std::f32::consts::TAU * pitch * 2. * t).sin() * 0.25
                        + (std::f32::consts::TAU * pitch * 3. * t).sin() * 0.1;
                    *s = voice * syllable * phrase * 0.35;
                    n += 1;
                }
                on_samples(&buf);
                let due = Duration::from_secs_f32(n as f32 / rate);
                if let Some(wait) = due.checked_sub(started.elapsed()) {
                    std::thread::sleep(wait);
                }
            }
        });
    stop
}

/// A paused recording played back on the chosen playback device
/// (`ListenWrap`'s player).
pub struct Listen {
    player: Option<tdr_devices::Player>,
    audio: Arc<Vec<f32>>,
    /// Where playing stopped (samples), kept while not playing.
    position: usize,
}

impl Listen {
    pub fn new(voice: &tdr_voice::Voice) -> Listen {
        let audio =
            tdr_speech::ogg::decode_at(&voice.ogg, tdr_devices::PLAY_RATE).unwrap_or_default();
        Listen {
            player: None,
            audio: Arc::new(audio),
            position: 0,
        }
    }

    pub fn playing(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|p| !p.paused() && !p.ended())
    }

    /// 0..=1 of the way through.
    pub fn progress(&self) -> f32 {
        let at = self.player.as_ref().map_or(self.position, |p| p.position());
        if self.audio.is_empty() {
            0.
        } else {
            (at as f32 / self.audio.len() as f32).min(1.)
        }
    }

    /// Plays or pauses (`ListenWrap::playPause`); from the start once ended.
    pub fn toggle(&mut self) {
        if let Some(p) = &self.player {
            if p.ended() {
                self.player = None;
                self.position = 0;
            } else {
                p.set_paused(!p.paused());
                return;
            }
        }
        if self.audio.is_empty() {
            return;
        }
        self.player = Some(tdr_devices::Player::start(
            &crate::device_settings::id(Kind::Playback),
            self.audio.clone(),
            self.position,
        ));
    }

    /// Played to its end: back at the start, stopped.
    pub fn check_ended(&mut self) -> bool {
        if self.player.as_ref().is_some_and(|p| p.ended()) {
            self.player = None;
            self.position = 0;
            return true;
        }
        false
    }
}
