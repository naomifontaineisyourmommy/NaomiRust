//! Recording round video messages (tdesktop's `RoundVideoRecorder`): the
//! chosen camera's frames are cut to their middle square, scaled to 400 x 400
//! and encoded with the recording's sound into an MP4 (H.264 at 1 Mbps, AAC)
//! by `tdr_webm::Mp4Writer` on a worker. The sound comes from
//! `record::Capture`'s tap and is the clock: each frame takes the time of the
//! sound heard when it came, so a pause (no sound, frames ignored) leaves no
//! gap. The frames are mirrored (as tdesktop's `mirrorYUV420P`), and the
//! newest one is kept for the preview.
//!
//! Outside the circle every encoded frame gets tdesktop's overlay
//! (`round_overlay`, `drawLogoOnYUV420P`) with our name added. Ours: AAC at
//! 96 kbps (the lowest Media Foundation's encoder takes). The demo films a
//! made-up picture (it never films the user).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tdr_devices::Kind;

/// `kSide`.
pub const SIDE: u32 = 400;
const FPS: u32 = 30;
/// `kVideoBitRate`.
const VIDEO_BITRATE: u32 = 1024 * 1024;
/// `kMaxDuration`.
pub const MAX_MS: u64 = 60_000;
/// `kMinDuration`.
const MIN_MS: u64 = 200;
/// `kSkipFrames`: the camera's first frames are often dark.
const SKIP_FRAMES: usize = 8;
const RATE: u32 = tdr_voice::RATE;

enum Job {
    Audio(Vec<f32>),
    Frame,
    Finish(mpsc::Sender<Option<Vec<u8>>>),
    /// Dropped without sending: the file goes.
    Stop,
}

/// The newest frame for the preview.
#[derive(Default)]
struct Preview {
    bgra: Option<Arc<Vec<u8>>>,
    serial: u64,
    /// The camera stopped (missing, busy or failed).
    failed: bool,
}

pub struct RoundRecorder {
    tx: mpsc::Sender<Job>,
    preview: Arc<Mutex<Preview>>,
    paused: Arc<AtomicBool>,
    /// Sound written so far (samples): the recording's time.
    heard: Arc<AtomicU64>,
}

static SERIAL: AtomicU64 = AtomicU64::new(1);

impl RoundRecorder {
    pub fn start() -> RoundRecorder {
        let (tx, rx) = mpsc::channel();
        let preview = Arc::new(Mutex::new(Preview::default()));
        let paused = Arc::new(AtomicBool::new(false));
        let heard = Arc::new(AtomicU64::new(0));
        let path = std::env::temp_dir().join(format!(
            "naomirust-round-{}-{}.mp4",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        let worker = Worker {
            rx,
            tx: tx.clone(),
            preview: preview.clone(),
            paused: paused.clone(),
            heard: heard.clone(),
            path,
            scale: crate::scale::get(),
        };
        let _ = std::thread::Builder::new()
            .name("round video".into())
            .spawn(move || worker.run());
        RoundRecorder {
            tx,
            preview,
            paused,
            heard,
        }
    }

    /// What the capture feeds (48 kHz mono).
    pub fn tap(&self) -> crate::record::Tap {
        let tx = self.tx.clone();
        Box::new(move |samples: &[f32]| {
            let _ = tx.send(Job::Audio(samples.to_vec()));
        })
    }

    /// Paused frames are not recorded (the preview stays).
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    /// The newest frame (BGRA, `SIDE` x `SIDE`, mirrored) and its serial.
    pub fn frame(&self) -> Option<(u64, Arc<Vec<u8>>)> {
        let p = self.preview.lock().ok()?;
        p.bgra.clone().map(|b| (p.serial, b))
    }

    pub fn camera_failed(&self) -> bool {
        self.preview.lock().is_ok_and(|p| p.failed)
    }

    /// The recording's length (ms).
    pub fn duration_ms(&self) -> u64 {
        self.heard.load(Ordering::Relaxed) * 1000 / u64::from(RATE)
    }

    /// The file, once written (`None` when too short or failed); `done`
    /// is called on another thread.
    pub fn finish(self, done: impl FnOnce(Option<Vec<u8>>) + Send + 'static) {
        let (back, answer) = mpsc::channel();
        let _ = self.tx.send(Job::Finish(back));
        std::thread::spawn(move || {
            let bytes = answer.recv_timeout(Duration::from_secs(20)).ok().flatten();
            done(bytes);
        });
    }
}

impl Drop for RoundRecorder {
    fn drop(&mut self) {
        let _ = self.tx.send(Job::Stop);
    }
}

struct Worker {
    rx: mpsc::Receiver<Job>,
    tx: mpsc::Sender<Job>,
    preview: Arc<Mutex<Preview>>,
    paused: Arc<AtomicBool>,
    heard: Arc<AtomicU64>,
    path: PathBuf,
    /// The interface scale (the corner text's size).
    scale: f32,
}

/// The camera, or the demo's made-up one.
enum Camera {
    Device(tdr_devices::Camera),
    Demo { started: Instant, next: Instant },
}

impl Worker {
    fn run(self) {
        let demo = crate::device_settings::demo();
        let mut camera = if demo {
            let now = Instant::now();
            Camera::Demo {
                started: now,
                next: now,
            }
        } else {
            let tx = self.tx.clone();
            Camera::Device(tdr_devices::Camera::start(
                &crate::device_settings::id(Kind::Camera),
                true,
                Box::new(move || {
                    let _ = tx.send(Job::Frame);
                }),
            ))
        };
        let options = tdr_webm::WriterOptions {
            side: SIDE,
            fps: FPS,
            video_bitrate: VIDEO_BITRATE,
            audio_rate: RATE,
            audio_bytes_per_second: 12_000,
        };
        let mut writer = match tdr_webm::Mp4Writer::create(&self.path, &options) {
            Ok(w) => Some(w),
            Err(e) => {
                tracing::error!("round video: {e}");
                None
            }
        };
        let mut overlay = crate::round_overlay::Overlay::new(self.scale);
        let mut skipped = 0;
        let mut last_video: Option<i64> = None;
        let frame_us = 1_000_000 / i64::from(FPS);
        loop {
            let wait = match &camera {
                Camera::Demo { next, .. } => next.saturating_duration_since(Instant::now()),
                Camera::Device(_) => Duration::from_millis(500),
            };
            let job = match self.rx.recv_timeout(wait) {
                Ok(job) => Some(job),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            let mut frame = match (&mut camera, job) {
                (_, Some(Job::Audio(samples))) => {
                    let at = self.heard.load(Ordering::Relaxed);
                    if let Some(w) = &mut writer {
                        let pcm: Vec<i16> = samples
                            .iter()
                            .map(|s| (s * 32767.).clamp(-32768., 32767.) as i16)
                            .collect();
                        let time = (at * 1_000_000 / u64::from(RATE)) as i64;
                        if let Err(e) = w.audio(&pcm, time, RATE) {
                            tracing::error!("round video: {e}");
                            writer = None;
                        }
                    }
                    self.heard
                        .fetch_add(samples.len() as u64, Ordering::Relaxed);
                    None
                }
                (_, Some(Job::Stop)) => break,
                (_, Some(Job::Finish(back))) => {
                    drop(camera);
                    let ms = self.heard.load(Ordering::Relaxed) * 1000 / u64::from(RATE);
                    let bytes = writer
                        .take()
                        .filter(|_| last_video.is_some() && ms >= MIN_MS)
                        .and_then(|w| match w.finish() {
                            Ok(()) => std::fs::read(&self.path).ok(),
                            Err(e) => {
                                tracing::error!("round video: {e}");
                                None
                            }
                        });
                    let _ = std::fs::remove_file(&self.path);
                    let _ = back.send(bytes);
                    return;
                }
                (Camera::Device(c), Some(Job::Frame)) => {
                    if c.ended() {
                        if let Ok(mut p) = self.preview.lock() {
                            p.failed = true;
                        }
                        crate::repaint::after_ms(0);
                    }
                    c.take_frame().map(square)
                }
                (_, _) => None,
            };
            if let Camera::Demo { started, next } = &mut camera
                && Instant::now() >= *next
            {
                *next += Duration::from_millis(1000 / u64::from(FPS));
                frame = Some(demo_frame(started.elapsed().as_secs_f32()));
            }
            let Some(mut bgra) = frame else {
                continue;
            };
            if self.paused.load(Ordering::Relaxed) {
                continue;
            }
            if skipped < SKIP_FRAMES && !demo {
                skipped += 1;
                continue;
            }
            // Frames wait for the sound (`_firstAudioChunkFinished`).
            let heard = self.heard.load(Ordering::Relaxed);
            if heard == 0 {
                continue;
            }
            let time = (heard * 1_000_000 / u64::from(RATE)) as i64;
            if last_video.is_some_and(|t| time < t + frame_us / 2) {
                continue;
            }
            if time >= (MAX_MS * 1000) as i64 {
                continue;
            }
            // The preview is a circle: the overlay never shows there.
            overlay.apply(&mut bgra);
            if let Some(w) = &mut writer
                && let Err(e) = w.video(&bgra, time)
            {
                tracing::error!("round video: {e}");
                writer = None;
            }
            last_video = Some(time);
            if let Ok(mut p) = self.preview.lock() {
                p.bgra = Some(Arc::new(bgra));
                p.serial += 1;
            }
            crate::repaint::after_ms(0);
        }
        drop(writer);
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The frame's middle square scaled to `SIDE` (`encodeVideoFrame`'s crop).
fn square(frame: tdr_devices::Frame) -> Vec<u8> {
    let (w, h) = (frame.width, frame.height);
    let side = w.min(h).max(1);
    let (fx, fy) = ((w - side) / 2, (h - side) / 2);
    let mut out = vec![0u8; (SIDE * SIDE * 4) as usize];
    // A box filter over each output pixel's source area.
    let step = side as f32 / SIDE as f32;
    for y in 0..SIDE {
        let sy0 = (y as f32 * step) as u32;
        let sy1 = (((y + 1) as f32 * step) as u32).max(sy0 + 1).min(side);
        for x in 0..SIDE {
            let sx0 = (x as f32 * step) as u32;
            let sx1 = (((x + 1) as f32 * step) as u32).max(sx0 + 1).min(side);
            let mut acc = [0u32; 3];
            let mut n = 0u32;
            for sy in sy0..sy1 {
                let row = ((fy + sy) * w) as usize * 4;
                for sx in sx0..sx1 {
                    let i = row + (fx + sx) as usize * 4;
                    if let Some(px) = frame.bgra.get(i..i + 3) {
                        acc[0] += u32::from(px[0]);
                        acc[1] += u32::from(px[1]);
                        acc[2] += u32::from(px[2]);
                        n += 1;
                    }
                }
            }
            let o = ((y * SIDE + x) * 4) as usize;
            let n = n.max(1);
            out[o] = (acc[0] / n) as u8;
            out[o + 1] = (acc[1] / n) as u8;
            out[o + 2] = (acc[2] / n) as u8;
            out[o + 3] = 255;
        }
    }
    out
}

/// The demo's picture: a soft gradient with a slowly moving light.
fn demo_frame(t: f32) -> Vec<u8> {
    let mut out = vec![0u8; (SIDE * SIDE * 4) as usize];
    let s = SIDE as f32;
    let (lx, ly) = (
        s * (0.5 + 0.18 * (t * 0.9).sin()),
        s * (0.42 + 0.1 * (t * 1.3).cos()),
    );
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (fx, fy) = (x as f32, y as f32);
            let d = ((fx - lx).powi(2) + (fy - ly).powi(2)).sqrt() / s;
            let light = (1. - d * 1.6).clamp(0., 1.);
            let r = 60. + 90. * (fy / s) + 120. * light;
            let g = 90. + 60. * (fx / s) + 110. * light;
            let b = 150. + 70. * (1. - fy / s) + 60. * light;
            let o = ((y * SIDE + x) * 4) as usize;
            out[o] = b.min(255.) as u8;
            out[o + 1] = g.min(255.) as u8;
            out[o + 2] = r.min(255.) as u8;
            out[o + 3] = 255;
        }
    }
    out
}
