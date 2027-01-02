//! The pictures of a round video played with its sound: whoever shows them asks for the
//! picture of a moment of the sound (`tdr_audio::Player::position`), a thread decodes a
//! few ahead. A jump of the sound is seen by itself.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use gpui::RenderImage;

use crate::stream::StreamFile;

/// Decoded ahead.
const AHEAD: usize = 4;
/// The sound this far before the picture shown, or after the last one decoded, jumped
/// (milliseconds). Less after it is caught up with by dropping pictures.
const JUMP_BACK: u64 = 100;
const JUMP_ON: u64 = 1_000;
/// So much before the moment wanted the pictures aren't worth making.
const SKIP: u64 = 100;

pub(super) type Shown = (Arc<RenderImage>, (u32, u32));

struct Picture {
    shown: Shown,
    time: u64,
}

#[derive(Default)]
struct Queue {
    pictures: VecDeque<Picture>,
    /// The moment to go to.
    wanted: Option<u64>,
    /// The thread goes to this one now.
    from: u64,
    over: bool,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    changed: Condvar,
    stop: AtomicBool,
    waiting: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct Reading {
    file: Arc<StreamFile>,
    shared: Arc<Shared>,
}

impl tdr_webm::Source for Reading {
    fn size(&self) -> u64 {
        self.file.size() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Option<usize> {
        let (stop, waiting) = (&self.shared.stop, &self.shared.waiting);
        self.file.read(offset as usize, buf, stop, waiting)
    }
}

pub(super) struct Pictures {
    shared: Arc<Shared>,
    current: Option<Picture>,
}

impl Pictures {
    /// At most `side` device pixels big.
    pub fn new(file: Arc<StreamFile>, side: u32) -> Self {
        let shared = Arc::new(Shared::default());
        let reading = Reading {
            file,
            shared: shared.clone(),
        };
        let decoding = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("round video".into())
            .spawn(move || decode(Arc::new(reading), side, &decoding));
        if let Err(e) = spawned {
            tracing::warn!("round video: {e}");
        }
        Self {
            shared,
            current: None,
        }
    }

    /// The picture of this moment (milliseconds), and how long until the next one.
    pub fn at(&mut self, now: u64) -> (Option<Shown>, Option<u64>) {
        let mut queue = self.shared.lock();
        while queue.pictures.front().is_some_and(|p| p.time <= now)
            || (self.current.is_none() && !queue.pictures.is_empty())
        {
            if let Some(old) = std::mem::replace(&mut self.current, queue.pictures.pop_front()) {
                crate::video::replaced(old.shown.0);
            }
        }
        let shown = self.current.as_ref().map(|p| p.time);
        if jumped(shown, queue.from, queue.over, now) && queue.wanted.is_none() {
            queue.pictures.clear();
            queue.wanted = Some(now);
            // (The one shown stays until the next comes, whatever its time is.)
            if let Some(current) = &mut self.current {
                current.time = now;
            }
        }
        // (After the last one nothing comes until the sound jumps.)
        let next = (queue.pictures.front().map(|p| p.time.saturating_sub(now)))
            .or((queue.over && queue.wanted.is_none()).then_some(u64::from(u32::MAX)));
        self.shared.changed.notify_all();
        (self.current.as_ref().map(|p| p.shown.clone()), next)
    }

    /// The one shown last.
    pub fn last(&self) -> Option<Shown> {
        self.current.as_ref().map(|p| p.shown.clone())
    }
}

/// Whether the sound went elsewhere: `shown` is the time of the picture shown, `from`
/// where the thread began.
fn jumped(shown: Option<u64>, from: u64, over: bool, now: u64) -> bool {
    match shown {
        Some(shown) => now + JUMP_BACK < shown || (!over && shown + JUMP_ON < now),
        None => from + JUMP_ON < now,
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.changed.notify_all();
        if let Some(current) = self.current.take() {
            crate::video::replaced(current.shown.0);
        }
    }
}

#[cfg(windows)]
fn decode(reading: Arc<Reading>, side: u32, shared: &Shared) {
    let stopped = || shared.stop.load(Ordering::Relaxed);
    let mut reader = match tdr_webm::Reader::open_source(reading, side) {
        Ok(reader) => reader,
        Err(e) => {
            tracing::debug!("round video: {e}");
            return;
        }
    };
    // Of the last one read.
    let mut last = 0u64;
    while !stopped() {
        let from = {
            let mut queue = shared.lock();
            if let Some(wanted) = queue.wanted.take() {
                queue.pictures.clear();
                queue.from = wanted;
                queue.over = false;
                if wanted < last {
                    drop(queue);
                    if reader.rewind().is_err() {
                        return;
                    }
                    last = 0;
                    queue = shared.lock();
                }
            }
            if queue.over || queue.pictures.len() >= AHEAD {
                let waited =
                    (shared.changed).wait_timeout(queue, std::time::Duration::from_millis(200));
                drop(waited);
                continue;
            }
            queue.from
        };
        match reader.next_frame() {
            Ok(Some(frame)) => {
                last = frame.time_ms;
                if last + SKIP < from {
                    continue;
                }
                let size = (frame.width, frame.height);
                let Some(image) = image::RgbaImage::from_raw(size.0, size.1, frame.bgra) else {
                    continue;
                };
                let image = RenderImage::new(smallvec::smallvec![image::Frame::new(image)]);
                let mut queue = shared.lock();
                if queue.wanted.is_none() {
                    queue.pictures.push_back(Picture {
                        shown: (Arc::new(image), size),
                        time: last,
                    });
                }
            }
            Ok(None) => shared.lock().over = true,
            Err(e) => {
                if !stopped() {
                    tracing::debug!("round video: {e}");
                }
                return;
            }
        }
    }
}

#[cfg(not(windows))]
fn decode(_: Arc<Reading>, _: u32, _: &Shared) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jump_of_the_sound() {
        // The next pictures are a little late, or the clock a little behind.
        assert!(!jumped(Some(1_000), 0, false, 1_400));
        assert!(!jumped(Some(1_000), 0, false, 950));
        assert!(jumped(Some(5_000), 0, false, 200));
        assert!(jumped(Some(1_000), 0, false, 4_000));
        // The last picture stays to the end of a longer sound.
        assert!(!jumped(Some(1_000), 0, true, 4_000));
        assert!(jumped(None, 0, false, 3_000));
        assert!(!jumped(None, 3_000, false, 3_200));
    }
}
