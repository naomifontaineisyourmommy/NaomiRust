//! A video file read while it downloads (tdesktop's `Media::Streaming`
//! loader): its parts come in any order, the part the player waits for first,
//! then the ones after it. The player reads through `tdr_webm::Source` and
//! waits for what isn't there yet; the window shows the radial meanwhile.
//! A file saved on the disk is read from there, piece by piece.

use std::collections::HashSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

use tdr_data::media::DOWNLOAD_PART as PART;

/// Told when a saved file fails while it plays.
pub const LOST: &str = "The file can't be read: it was changed or deleted.";

/// A saved file and when it was changed last.
type Version = (PathBuf, Option<SystemTime>);

/// Those that failed: not opened again.
static BROKEN: Mutex<Option<HashSet<Version>>> = Mutex::new(None);

struct OnDisk {
    file: File,
    path: PathBuf,
}

/// A file being streamed.
pub struct StreamFile {
    size: usize,
    /// Read from here; `State::data` is empty then.
    disk: Option<OnDisk>,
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
        Self::with(size, vec![0; size], None, false)
    }

    /// A file already downloaded.
    pub fn complete(bytes: Vec<u8>) -> Arc<StreamFile> {
        Self::with(bytes.len(), bytes, None, true)
    }

    /// A file saved on the disk: only what is read is taken into memory. It stays open,
    /// and may be renamed or deleted meanwhile (`File::open` shares both on Windows).
    pub fn open(path: &Path) -> std::io::Result<Arc<StreamFile>> {
        let file = File::open(path)?;
        let about = file.metadata()?;
        let broken = (path.to_path_buf(), about.modified().ok());
        if lock(&BROKEN).as_ref().is_some_and(|b| b.contains(&broken)) {
            return Err(std::io::Error::other("it failed before"));
        }
        let size = usize::try_from(about.len()).map_err(std::io::Error::other)?;
        let path = path.to_path_buf();
        Ok(Self::with(
            size,
            Vec::new(),
            Some(OnDisk { file, path }),
            true,
        ))
    }

    fn with(size: usize, data: Vec<u8>, disk: Option<OnDisk>, whole: bool) -> Arc<StreamFile> {
        let parts = size.div_ceil(PART).max(1);
        Arc::new(StreamFile {
            size,
            disk,
            state: Mutex::new(State {
                data,
                have: vec![whole; parts],
                asked: vec![false; parts],
                loaded: if whole { size } else { 0 },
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

    /// It was saved on the disk and can't be read from there anymore.
    pub fn lost(&self) -> bool {
        self.disk.is_some() && self.failed()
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

    /// The whole file, once it is downloaded (not one saved on the disk).
    pub fn bytes(&self) -> Option<Vec<u8>> {
        if self.disk.is_some() {
            return None;
        }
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
        if let Some(disk) = &self.disk {
            return self.read_disk(disk, offset, buf);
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

    fn read_disk(&self, disk: &OnDisk, offset: usize, buf: &mut [u8]) -> Option<usize> {
        if self.stopped() {
            return None;
        }
        let n = buf.len().min(self.size - offset);
        let error = loop {
            match read_at(&disk.file, &mut buf[..n], offset as u64) {
                Ok(0) => break std::io::Error::other("it became shorter"),
                Ok(n) => return Some(n),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => break e,
            }
        };
        tracing::warn!("a saved file that plays: {error}");
        let changed = disk.file.metadata().and_then(|m| m.modified()).ok();
        lock(&BROKEN)
            .get_or_insert_default()
            .insert((disk.path.clone(), changed));
        self.stop(true);
        None
    }
}

fn lock<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(windows)]
fn read_at(file: &File, buf: &mut [u8], at: u64) -> std::io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buf, at)
}

#[cfg(unix)]
fn read_at(file: &File, buf: &mut [u8], at: u64) -> std::io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buf, at)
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

    /// A file of the temporary folder, gone with the test.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str, bytes: &[u8]) -> Temp {
            let name = format!("tdr-stream-{}-{name}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, bytes).unwrap();
            Temp(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn a_saved_file_is_read_from_the_disk() {
        let bytes: Vec<u8> = (0..PART + 1000).map(|i| (i % 251) as u8).collect();
        let mut saved = Temp::new("read", &bytes);
        let file = StreamFile::open(&saved.0).unwrap();
        assert!(file.is_complete() && file.state.lock().unwrap().data.is_empty());
        assert_eq!(file.ahead(), (bytes.len(), true));
        let whole = |file: &StreamFile| {
            let (mut out, mut buf) = (Vec::<u8>::new(), [0u8; 70_000]);
            while let Some(n @ 1..) = file.read_at(out.len() as u64, &mut buf) {
                out.extend(&buf[..n]);
            }
            out
        };
        assert!(whole(&file) == bytes);
        // Renamed while it is open.
        let other = saved.0.with_extension("renamed");
        std::fs::rename(&saved.0, &other).unwrap();
        let old = std::mem::replace(&mut saved.0, other);
        assert!(whole(&file) == bytes && !file.failed());
        assert!(StreamFile::open(&old).is_err());
        // Cut while it is open: an error, and it isn't opened so again.
        let cut = File::options().write(true).open(&saved.0).unwrap();
        cut.set_len(100).unwrap();
        drop(cut);
        assert_eq!(file.read_at(0, &mut [0u8; 200]), Some(100));
        assert_eq!(file.read_at(100, &mut [0u8; 4]), None);
        assert!(file.lost() && file.stopped());
    }

    #[test]
    fn a_song_on_the_disk_plays_to_its_end() {
        let bytes = include_bytes!("../../audio/tests/data/tone.flac");
        let saved = Temp::new("song", bytes);
        let file = StreamFile::open(&saved.0).unwrap();
        let options = tdr_audio::Options {
            output: Some(tdr_audio::Output::Silent),
            exclusive: false,
            from: Duration::from_millis(1_500),
            ..Default::default()
        };
        let player = tdr_audio::Player::file(file.clone(), options);
        let start = std::time::Instant::now();
        while !player.ended() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(player.error(), None);
        assert!(!file.failed() && player.position() > Duration::from_secs(2));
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
