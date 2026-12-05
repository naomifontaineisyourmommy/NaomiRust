//! Media devices as lib_webrtc's `Webrtc::Environment` sees them on Windows:
//! speakers and microphones are MMDevice endpoints (their friendly names, the
//! inactive ones marked), cameras are DirectShow video inputs (the first one is
//! the default, as webrtc's `DefaultId`). Plus the microphone test
//! (`AudioInputTester`: the loudest sample since the last look) and a camera's
//! frames for the preview.
//!
//! Devices come and go at any moment (a loose camera cable, a headset pulled
//! out): every call here may fail, and then a list just lacks the device, a
//! tester hears nothing until the device is back, a camera's frames stop.
//! Nothing here panics on a device's error. The calls are slow (COM, driver
//! queries): never make them on the UI thread.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
mod win;

/// `kDefaultDeviceId`: the system's default device, whichever it is now.
pub const DEFAULT_ID: &str = "default";
/// The rate of recorded and played samples (`Player::kDefaultFrequency`).
pub const PLAY_RATE: u32 = 48_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Speakers and headphones.
    Playback,
    /// Microphones.
    Capture,
    Camera,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// Known but not usable now (unplugged, disabled): kept out of the
    /// choice lists, shown as unavailable when it is the chosen one.
    pub inactive: bool,
}

/// Every device of a kind (empty when the system can't list them).
pub fn devices(kind: Kind) -> Vec<Device> {
    #[cfg(windows)]
    {
        win::devices(kind)
    }
    #[cfg(not(windows))]
    {
        let _ = kind;
        Vec::new()
    }
}

/// The id of the system's default device of a kind, if there is one.
pub fn default_id(kind: Kind) -> Option<String> {
    #[cfg(windows)]
    {
        win::default_id(kind)
    }
    #[cfg(not(windows))]
    {
        let _ = kind;
        None
    }
}

/// `AudioInputTester`: hears a microphone (`DEFAULT_ID` follows the
/// system's default) on its own thread until dropped. A device that goes away
/// is opened again when it is back (or the default one meanwhile).
pub struct LevelTester {
    stop: Arc<AtomicBool>,
    max_sample: Arc<AtomicI32>,
}

impl LevelTester {
    pub fn start(id: &str) -> LevelTester {
        let stop = Arc::new(AtomicBool::new(false));
        let max_sample = Arc::new(AtomicI32::new(0));
        #[cfg(windows)]
        {
            let (stop, max_sample, id) = (stop.clone(), max_sample.clone(), id.to_string());
            let _ = std::thread::Builder::new()
                .name("mic test".into())
                .spawn(move || win::test_input(&id, &stop, &max_sample));
        }
        #[cfg(not(windows))]
        let _ = id;
        LevelTester { stop, max_sample }
    }

    /// `getAndResetLevel`: the loudest sample since the last call, 0..1.
    pub fn take_level(&self) -> f32 {
        self.max_sample.swap(0, Ordering::Relaxed) as f32 / f32::from(i16::MAX)
    }
}

impl Drop for LevelTester {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Records a microphone (`DEFAULT_ID` follows the system's default) as
/// 48 kHz mono on its own thread until dropped; `on_samples` gets every
/// packet there. A device that goes away is opened again when it is back
/// (or the default one meanwhile).
pub struct Recorder {
    stop: Arc<AtomicBool>,
}

/// Gets recorded samples on the recording thread.
pub type OnSamples = Box<dyn FnMut(&[f32]) + Send>;

impl Recorder {
    pub fn start(id: &str, on_samples: OnSamples) -> Recorder {
        let stop = Arc::new(AtomicBool::new(false));
        #[cfg(windows)]
        {
            let (stop, id) = (stop.clone(), id.to_string());
            let mut on_samples = on_samples;
            let _ = std::thread::Builder::new()
                .name("recorder".into())
                .spawn(move || win::record(&id, &stop, &mut *on_samples));
        }
        #[cfg(not(windows))]
        let _ = (id, on_samples);
        Recorder { stop }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct PlayerShared {
    position: AtomicUsize,
    paused: AtomicBool,
    ended: AtomicBool,
}

/// Plays 48 kHz mono samples on speakers (`DEFAULT_ID`: the system's
/// default) on its own thread until the end or until dropped.
pub struct Player {
    stop: Arc<AtomicBool>,
    shared: Arc<PlayerShared>,
    len: usize,
}

impl Player {
    pub fn start(id: &str, audio: Arc<Vec<f32>>, from: usize) -> Player {
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(PlayerShared::default());
        shared
            .position
            .store(from.min(audio.len()), Ordering::Relaxed);
        let len = audio.len();
        #[cfg(windows)]
        {
            let (stop, played, id) = (stop.clone(), shared.clone(), id.to_string());
            let spawned = std::thread::Builder::new()
                .name("player".into())
                .spawn(move || {
                    if let Err(e) = win::play(&id, &audio, &played.position, &played.paused, &stop)
                    {
                        tracing::info!("player: {e}");
                    }
                    played.ended.store(true, Ordering::Relaxed);
                });
            if spawned.is_err() {
                shared.ended.store(true, Ordering::Relaxed);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (id, audio);
            shared.ended.store(true, Ordering::Relaxed);
        }
        Player { stop, shared, len }
    }

    /// The sample being played.
    pub fn position(&self) -> usize {
        self.shared.position.load(Ordering::Relaxed)
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn seek(&self, position: usize) {
        self.shared
            .position
            .store(position.min(self.len), Ordering::Relaxed);
    }

    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, Ordering::Relaxed);
    }

    pub fn paused(&self) -> bool {
        self.shared.paused.load(Ordering::Relaxed)
    }

    /// Played to the end (or failed).
    pub fn ended(&self) -> bool {
        self.shared.ended.load(Ordering::Relaxed)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A camera frame: `width` x `height`, BGRA rows without gaps, opaque.
#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Frame {
    /// Flips the frame left to right.
    pub fn mirror(&mut self) {
        let row = self.width as usize * 4;
        if row == 0 {
            return;
        }
        for line in self.bgra.chunks_exact_mut(row) {
            let (mut l, mut r) = (0, row - 4);
            while l < r {
                for k in 0..4 {
                    line.swap(l + k, r + k);
                }
                l += 4;
                r -= 4;
            }
        }
    }
}

/// A camera filming on its own thread until dropped; `on_frame` is called
/// (on that thread) when a new frame is ready.
pub struct Camera {
    stop: Arc<AtomicBool>,
    shared: Arc<CameraShared>,
}

#[derive(Default)]
struct CameraShared {
    frame: Mutex<Option<Frame>>,
    /// The camera stopped giving frames (gone, busy or failed).
    ended: AtomicBool,
}

impl Camera {
    /// `id` is a camera's id or `DEFAULT_ID` (the first camera); `mirrored`
    /// flips the frames left to right (a preview of oneself).
    pub fn start(id: &str, mirrored: bool, on_frame: Box<dyn Fn() + Send>) -> Camera {
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(CameraShared::default());
        #[cfg(windows)]
        {
            let (stop, filmed, id) = (stop.clone(), shared.clone(), id.to_string());
            let spawned = std::thread::Builder::new()
                .name("camera".into())
                .spawn(move || {
                    let result = win::film(&id, &stop, &mut |mut frame| {
                        if mirrored {
                            frame.mirror();
                        }
                        if let Ok(mut slot) = filmed.frame.lock() {
                            *slot = Some(frame);
                        }
                        on_frame();
                    });
                    if let Err(e) = result {
                        tracing::info!("camera: {e}");
                    }
                    filmed.ended.store(true, Ordering::Relaxed);
                    on_frame();
                });
            if spawned.is_err() {
                shared.ended.store(true, Ordering::Relaxed);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (id, mirrored, on_frame);
            shared.ended.store(true, Ordering::Relaxed);
        }
        Camera { stop, shared }
    }

    /// The newest frame since the last call.
    pub fn take_frame(&self) -> Option<Frame> {
        self.shared.frame.lock().ok()?.take()
    }

    /// The camera gave its last frame.
    pub fn ended(&self) -> bool {
        self.shared.ended.load(Ordering::Relaxed)
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::Frame;

    #[test]
    fn mirror_flips_rows() {
        let mut frame = Frame {
            width: 3,
            height: 2,
            bgra: (0..24).collect(),
        };
        frame.mirror();
        assert_eq!(&frame.bgra[..12], &[8, 9, 10, 11, 4, 5, 6, 7, 0, 1, 2, 3]);
        assert_eq!(
            &frame.bgra[12..],
            &[20, 21, 22, 23, 16, 17, 18, 19, 12, 13, 14, 15]
        );
    }
}
