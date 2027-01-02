//! A video file read while it downloads (tdesktop's `Media::Streaming`
//! loader): its parts come in any order, the part the player waits for first,
//! then the ones after it. The player reads through `tdr_webm::Source` and
//! waits for what isn't there yet; the window shows the radial meanwhile.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use tdr_data::media::DOWNLOAD_PART as PART;

/// A file being streamed.
pub struct StreamFile {
    size: usize,
    state: Mutex<State>,
    came: Condvar,
    /// Nobody plays it anymore, or the download failed: reads give up.
    gone: AtomicBool,
    failed: AtomicBool,
    /// The player waits for bytes not downloaded yet.
    waiting: AtomicBool,
}

struct State {
    data: Vec<u8>,
    have: Vec<bool>,
    /// Parts a downloader is fetching now.
    asked: Vec<bool>,
    loaded: usize,
    /// The part a read waits for, and the last part read.
    wanted: Option<usize>,
    reading: usize,
}

impl std::fmt::Debug for StreamFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "StreamFile({} of {} bytes)", self.loaded(), self.size)
    }
}

impl StreamFile {
    /// An empty file of `size` bytes (its parts come with `put`).
    pub fn new(size: usize) -> Arc<StreamFile> {
        let parts = size.div_ceil(PART).max(1);
        Arc::new(StreamFile {
            size,
            state: Mutex::new(State {
                data: vec![0; size],
                have: vec![false; parts],
                asked: vec![false; parts],
                loaded: 0,
                wanted: None,
                reading: 0,
            }),
            came: Condvar::new(),
            gone: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            waiting: AtomicBool::new(false),
        })
    }

    /// A file already downloaded.
    pub fn complete(bytes: Vec<u8>) -> Arc<StreamFile> {
        let size = bytes.len();
        let parts = size.div_ceil(PART).max(1);
        Arc::new(StreamFile {
            size,
            state: Mutex::new(State {
                data: bytes,
                have: vec![true; parts],
                asked: vec![false; parts],
                loaded: size,
                wanted: None,
                reading: 0,
            }),
            came: Condvar::new(),
            gone: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            waiting: AtomicBool::new(false),
        })
    }

    pub fn size(&self) -> usize {
        self.size
    }

    /// Bytes downloaded so far.
    pub fn loaded(&self) -> usize {
        self.state.lock().unwrap().loaded
    }

    pub fn is_complete(&self) -> bool {
        self.loaded() >= self.size
    }

    /// A read waits for the download.
    #[cfg(test)]
    pub fn waiting(&self) -> bool {
        self.waiting.load(Ordering::Relaxed)
    }

    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    /// The part to download next: the one a read waits for, then the next
    /// missing one from where the player reads, then any missing one, which
    /// no other downloader is fetching; marked as fetched (`release` gives
    /// it back). `None` when nothing is left to ask for.
    pub fn take_part(&self) -> Option<usize> {
        if self.stopped() {
            return None;
        }
        let mut state = self.state.lock().unwrap();
        let free = |s: &State, p: usize| !s.have[p] && !s.asked[p];
        let n = state.have.len();
        let part = state.wanted.filter(|&p| free(&state, p)).or_else(|| {
            (state.reading..n)
                .chain(0..state.reading)
                .find(|&p| free(&state, p))
        })?;
        state.asked[part] = true;
        Some(part)
    }

    /// How many bytes are here without a gap from where it is read, and whether they are
    /// all till the end.
    pub fn ahead(&self) -> (usize, bool) {
        let state = self.state.lock().unwrap();
        let from = state.reading.min(state.have.len());
        let parts = state.have[from..].iter().take_while(|&&have| have).count();
        let till = ((from + parts) * PART).min(self.size);
        (till.saturating_sub(from * PART), till >= self.size)
    }

    /// A part whose download failed is free again.
    pub fn release(&self, part: usize) {
        if let Some(asked) = self.state.lock().unwrap().asked.get_mut(part) {
            *asked = false;
        }
    }

    /// The byte offset of a part.
    pub fn part_offset(part: usize) -> usize {
        part * PART
    }

    /// A part came.
    pub fn put(&self, part: usize, bytes: &[u8]) {
        let mut state = self.state.lock().unwrap();
        let at = part * PART;
        if part >= state.have.len() || state.have[part] || at >= self.size {
            return;
        }
        let n = bytes.len().min(self.size - at).min(PART);
        state.data[at..at + n].copy_from_slice(&bytes[..n]);
        state.have[part] = true;
        state.loaded += n;
        if state.wanted == Some(part) {
            state.wanted = None;
        }
        drop(state);
        self.came.notify_all();
    }

    /// The whole file, once complete.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        let state = self.state.lock().unwrap();
        (state.loaded >= self.size).then(|| state.data.clone())
    }

    /// Reads give up (the player went away or the download failed).
    pub fn stop(&self, failed: bool) {
        if failed {
            self.failed.store(true, Ordering::Relaxed);
        }
        self.gone.store(true, Ordering::Relaxed);
        self.came.notify_all();
    }

    pub fn stopped(&self) -> bool {
        self.gone.load(Ordering::Relaxed)
    }
}

impl StreamFile {
    /// Reads at `offset` (up to the end of its part), waiting for the part;
    /// `None` once `cancel` is set or the file stopped. `waiting` is set while
    /// it waits.
    pub fn read(
        &self,
        offset: usize,
        buf: &mut [u8],
        cancel: &AtomicBool,
        waiting: &AtomicBool,
    ) -> Option<usize> {
        if offset >= self.size || buf.is_empty() {
            return Some(0);
        }
        let part = offset / PART;
        let mut state = self.state.lock().unwrap();
        state.reading = part;
        while !state.have[part] {
            if self.gone.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
                waiting.store(false, Ordering::Relaxed);
                return None;
            }
            state.wanted = Some(part);
            waiting.store(true, Ordering::Relaxed);
            state = self
                .came
                .wait_timeout(state, Duration::from_millis(250))
                .unwrap()
                .0;
        }
        waiting.store(false, Ordering::Relaxed);
        let end = ((part + 1) * PART).min(self.size);
        let n = buf.len().min(end - offset);
        buf[..n].copy_from_slice(&state.data[offset..offset + n]);
        Some(n)
    }
}

impl tdr_webm::Source for StreamFile {
    fn size(&self) -> u64 {
        self.size as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Option<usize> {
        self.read(offset as usize, buf, &self.gone, &self.waiting)
    }
}

/// The sound of a file that may still be downloading. The player holds the file as long
/// as it plays: the download stops once nobody does.
impl tdr_audio::Source for StreamFile {
    fn size(&self) -> u64 {
        self.size() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8], cancel: &AtomicBool) -> Option<usize> {
        self.read(offset as usize, buf, cancel, &AtomicBool::new(false))
    }

    fn is_complete(&self) -> bool {
        self.is_complete()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tdr_webm::Source;

    #[test]
    fn parts_in_the_reading_order() {
        let file = StreamFile::new(PART * 3 + 10);
        assert_eq!(file.take_part(), Some(0));
        file.put(0, &vec![1; PART]);
        assert_eq!(file.take_part(), Some(1));
        // A read near the end waits for its part, which comes next.
        let reader = file.clone();
        let read = std::thread::spawn(move || {
            let mut buf = [0u8; 4];
            reader
                .read_at((PART * 3 + 2) as u64, &mut buf)
                .map(|n| (n, buf))
        });
        while !file.waiting() {
            std::thread::yield_now();
        }
        assert_eq!(file.take_part(), Some(3));
        file.put(3, &[7; 10]);
        assert_eq!(read.join().unwrap(), Some((4, [7; 4])));
        // Then on from where it read, past the part another downloader
        // still fetches.
        assert_eq!(file.take_part(), Some(2));
        file.put(1, &vec![2; PART]);
        file.put(2, &vec![3; PART]);
        assert_eq!(file.take_part(), None);
        assert!(file.is_complete());
        assert_eq!(file.bytes().map(|b| b.len()), Some(PART * 3 + 10));
    }

    #[test]
    fn a_stopped_file_ends_the_reads() {
        let file = StreamFile::new(PART);
        let reader = file.clone();
        let read = std::thread::spawn(move || reader.read_at(0, &mut [0u8; 4]));
        while !file.waiting() {
            std::thread::yield_now();
        }
        file.stop(true);
        assert_eq!(read.join().unwrap(), None);
        assert!(file.failed());
    }
}
