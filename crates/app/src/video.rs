//! Videos, GIFs and round video messages playing in the chat, muted and in a
//! loop (tdesktop's inline playback of what `AutoDownload::ShouldAutoPlay`
//! allows: up to 50 MB by default).
//!
//! A player decodes on a thread of its own (`tdr_webm::Reader`: Media
//! Foundation) a few frames ahead, already scaled to about the size shown,
//! reading its file while it downloads (`stream`): when it reaches bytes not
//! there yet, its clock waits and the window shows the radial.
//! The window takes the frame due by its clock when it paints and asks to be
//! painted again when the next one is due (`repaint::at`), never every vsync.
//! The clock stands still while the window is inactive (`repaint::paused`), as
//! tdesktop pauses its GIFs then. A frame shown before is dropped from GPUI's
//! atlas when the next one replaces it.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use gpui::{RenderImage, Window};

thread_local! {
    /// Frames replaced since the last paint: they leave the atlas then.
    static SHOWN_BEFORE: std::cell::RefCell<Vec<Arc<RenderImage>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Drops the frames shown before from GPUI's atlas (called once per paint).
pub fn drop_replaced(window: &mut Window) {
    for image in SHOWN_BEFORE.with(|s| std::mem::take(&mut *s.borrow_mut())) {
        let _ = window.drop_image(image);
    }
}

pub(crate) fn replaced(image: Arc<RenderImage>) {
    SHOWN_BEFORE.with(|s| s.borrow_mut().push(image));
}

/// Frames decoded ahead.
const AHEAD: usize = 3;
/// The clock never jumps more than this at once (a long frame, a stall).
const MAX_STEP_MS: u64 = 100;

struct Decoded {
    image: Arc<RenderImage>,
    size: (u32, u32),
    /// From the first loop's start (later loops continue the count).
    time_ms: u64,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<VecDeque<Decoded>>,
    space: Condvar,
    stop: AtomicBool,
    failed: AtomicBool,
    /// The decoder waits for the download.
    waiting: AtomicBool,
}

/// The player's reads of its file (stopped with the player).
struct Reading {
    file: Arc<crate::stream::StreamFile>,
    shared: Arc<Shared>,
}

impl tdr_webm::Source for Reading {
    fn size(&self) -> u64 {
        self.file.size() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Option<usize> {
        self.file.read(
            offset as usize,
            buf,
            &self.shared.stop,
            &self.shared.waiting,
        )
    }
}

/// One video playing.
pub struct Player {
    shared: Arc<Shared>,
    /// The playback clock, milliseconds, and when it was moved last.
    clock: u64,
    moved: Option<Instant>,
    current: Option<(Arc<RenderImage>, (u32, u32))>,
    /// The video's length (for the time left), milliseconds.
    duration_ms: Arc<Mutex<u64>>,
}

impl Player {
    /// Starts decoding `file` at most `max_side` device pixels on the longer side.
    pub fn start(file: Arc<crate::stream::StreamFile>, max_side: u32) -> Player {
        let shared = Arc::new(Shared::default());
        let duration_ms = Arc::new(Mutex::new(0));
        let (thread_shared, thread_duration) = (shared.clone(), duration_ms.clone());
        let reading = Arc::new(Reading {
            file,
            shared: shared.clone(),
        });
        let spawned = std::thread::Builder::new()
            .name("video".into())
            .spawn(move || decode(reading, max_side, &thread_shared, &thread_duration));
        if spawned.is_err() {
            shared.failed.store(true, Ordering::Relaxed);
        }
        Player {
            shared,
            clock: 0,
            moved: None,
            current: None,
            duration_ms,
        }
    }

    /// The video can't be played (no decoder, a broken file): its thumbnail stays.
    pub fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Relaxed) && self.current.is_none()
    }

    /// The frame to show now (and the repaint for the next one); `None` until
    /// the first one is decoded.
    pub fn frame(&mut self) -> Option<(Arc<RenderImage>, (u32, u32))> {
        let (next, old) = self.advance(crate::repaint::paused());
        old.into_iter().for_each(replaced);
        if let Some(wait) = next {
            crate::repaint::at(Instant::now() + wait);
        }
        self.shown()
    }

    /// The frame taken last.
    pub fn shown(&self) -> Option<(Arc<RenderImage>, (u32, u32))> {
        self.current.clone()
    }

    /// Goes on to the frame of this moment. Returns when to look again, and the frames
    /// shown before: the window that painted them takes them out of its atlas.
    pub fn advance(&mut self, paused: bool) -> (Option<Duration>, Vec<Arc<RenderImage>>) {
        let now = Instant::now();
        let mut old_frames = Vec::new();
        let mut queue = self.shared.queue.lock().unwrap();
        // Waiting for the next frame (the download, the decoder) stops the clock.
        if !paused
            && !queue.is_empty()
            && let Some(moved) = self.moved
        {
            let step = now.duration_since(moved).as_millis() as u64;
            self.clock += step.min(MAX_STEP_MS);
        }
        self.moved = Some(now);
        let mut took = false;
        while let Some(front) = queue.front() {
            // The first frame shows at once; later ones when they are due.
            if self.current.is_some() && front.time_ms > self.clock {
                break;
            }
            let next = queue.pop_front().unwrap();
            if self.current.is_none() {
                self.clock = next.time_ms;
            }
            if let Some((old, _)) = self.current.replace((next.image, next.size)) {
                old_frames.push(old);
            }
            took = true;
        }
        if took {
            self.shared.space.notify_one();
        }
        let wait = match queue.front() {
            Some(next) => Some(next.time_ms.saturating_sub(self.clock).max(1)),
            // Decoding is behind: look again soon.
            None if !self.shared.failed.load(Ordering::Relaxed) => Some(16),
            None => None,
        };
        (wait.map(Duration::from_millis), old_frames)
    }

    /// It waits for bytes not downloaded yet, nothing left to show (the
    /// radial shows).
    pub fn buffering(&self) -> bool {
        self.shared.waiting.load(Ordering::Relaxed) && self.shared.queue.lock().unwrap().is_empty()
    }

    /// Where it plays in its loop and the loop's length, milliseconds
    /// (`Gif::paintTimestampMark`).
    pub fn position_ms(&self) -> Option<(u64, u64)> {
        let duration = *self.duration_ms.lock().unwrap();
        (duration > 0 && self.current.is_some()).then(|| (self.clock % duration, duration))
    }

    /// Milliseconds left until the loop's end (`Gif::drawCornerStatus`).
    pub fn left_ms(&self) -> Option<u64> {
        let duration = *self.duration_ms.lock().unwrap();
        (duration > 0 && self.current.is_some()).then(|| duration - self.clock % duration)
    }

    /// Stops it; its last frame leaves the atlas.
    pub fn stop(mut self) {
        if let Some((image, _)) = self.current.take() {
            replaced(image);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.space.notify_all();
    }
}

#[cfg(windows)]
fn decode(reading: Arc<Reading>, max_side: u32, shared: &Shared, duration: &Mutex<u64>) {
    let mut reader = match tdr_webm::Reader::open_source(reading, max_side) {
        Ok(reader) => reader,
        Err(e) => {
            tracing::debug!("video: {e}");
            shared.failed.store(true, Ordering::Relaxed);
            return;
        }
    };
    *duration.lock().unwrap() = reader.duration_ms();
    let mut base = 0u64;
    let mut last = 0u64;
    let mut in_loop = 0usize;
    loop {
        if shared.stop.load(Ordering::Relaxed) {
            return;
        }
        match reader.next_frame() {
            Ok(Some(frame)) => {
                in_loop += 1;
                let time_ms = base + frame.time_ms;
                last = time_ms;
                let Some(img) = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra)
                else {
                    continue;
                };
                let decoded = Decoded {
                    image: Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
                        img
                    )])),
                    size: (frame.width, frame.height),
                    time_ms,
                };
                let mut queue = shared.queue.lock().unwrap();
                while queue.len() >= AHEAD && !shared.stop.load(Ordering::Relaxed) {
                    queue = shared.space.wait(queue).unwrap();
                }
                queue.push_back(decoded);
            }
            Ok(None) => {
                // Around again, the count going on; a video without frames stops.
                if in_loop == 0 {
                    shared.failed.store(true, Ordering::Relaxed);
                    return;
                }
                in_loop = 0;
                let total = *duration.lock().unwrap();
                base = if total > 0 && base + total > last {
                    base + total
                } else {
                    last + 33
                };
                if reader.rewind().is_err() {
                    shared.failed.store(true, Ordering::Relaxed);
                    return;
                }
            }
            // (Stopped while it waited for the download: nothing to tell.)
            Err(e) => {
                if !shared.stop.load(Ordering::Relaxed) {
                    tracing::debug!("video: {e}");
                    shared.failed.store(true, Ordering::Relaxed);
                }
                return;
            }
        }
    }
}

#[cfg(not(windows))]
fn decode(_: Arc<Reading>, _: u32, shared: &Shared, _: &Mutex<u64>) {
    shared.failed.store(true, Ordering::Relaxed);
}
