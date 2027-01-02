//! A video playing in the viewer: its pictures are decoded on a thread of their own and
//! shown by the clock of its sound (`tdr_audio::Player`, silence for a video without any).
//! It can be paused, sought in and stepped through picture by picture, also while its
//! file downloads.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use gpui::RenderImage;

use crate::stream::StreamFile;

/// Pictures decoded ahead.
const AHEAD: usize = 4;
/// The clock waits once the picture shown is this late.
const LATE: Duration = Duration::from_millis(250);

#[derive(Clone)]
struct Picture {
    image: Arc<RenderImage>,
    size: (u32, u32),
    at: Duration,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Picture>,
    /// Go there: the picture of this moment comes first.
    seek: Option<Duration>,
    /// Nothing more comes until a seek.
    ended: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    stop: AtomicBool,
    /// A waiting read gives up: a seek, or the end of it all.
    cancel: AtomicBool,
    failed: AtomicBool,
    /// Milliseconds, once the file is open.
    length: AtomicU64,
}

pub struct Movie {
    shared: Arc<Shared>,
    clock: tdr_audio::Player,
    /// Without a sound track.
    silent: bool,
    /// It and the music or a voice message pause each other.
    exclusive: bool,
    length: Duration,
    current: Option<Picture>,
    /// The first picture after a seek is awaited: it shows at once.
    fresh: bool,
    /// The user wants it to play.
    playing: bool,
    /// The clock waits for pictures.
    held: bool,
    finished: bool,
    /// A step back: the clock goes to the picture that comes.
    back: bool,
}

impl Movie {
    pub fn start(
        file: Arc<StreamFile>,
        length: Duration,
        max_side: u32,
        from: Duration,
        exclusive: bool,
    ) -> Movie {
        let shared = Arc::new(Shared::default());
        if !from.is_zero() {
            shared.state.lock().unwrap().seek = Some(from);
        }
        let (thread, source) = (shared.clone(), file.clone());
        let spawned = std::thread::Builder::new()
            .name("movie".into())
            .spawn(move || decode(&source, max_side, &thread));
        if spawned.is_err() {
            shared.failed.store(true, Ordering::Relaxed);
        }
        let options = tdr_audio::Options {
            from,
            paused: true,
            at_least: Some(length),
            exclusive,
            ..Default::default()
        };
        Movie {
            shared,
            clock: tdr_audio::Player::file(file, options),
            silent: false,
            exclusive,
            length,
            current: None,
            fresh: true,
            playing: true,
            held: true,
            finished: false,
            back: false,
        }
    }

    /// A file without a sound track goes by a silent clock.
    fn without_sound(&mut self) {
        if self.silent || self.length.is_zero() || self.clock.error().is_none() {
            return;
        }
        let options = tdr_audio::Options {
            from: self.clock.position(),
            paused: true,
            volume: self.clock.volume(),
            speed: self.clock.speed(),
            exclusive: self.exclusive,
            ..Default::default()
        };
        self.silent = true;
        self.held = true;
        self.clock = tdr_audio::Player::sound(tdr_audio::Silence::new(self.length), options);
    }

    pub fn set_exclusive(&mut self, exclusive: bool) {
        if self.exclusive != exclusive {
            self.exclusive = exclusive;
            self.clock.set_exclusive(exclusive);
        }
    }

    /// The picture of this moment. Returns when to look again and the pictures shown
    /// before, to be taken out of the window's atlas.
    pub fn advance(&mut self) -> (Option<Duration>, Vec<Arc<RenderImage>>) {
        let known = Duration::from_millis(self.shared.length.load(Ordering::Relaxed));
        if !known.is_zero() {
            self.length = known;
        }
        self.without_sound();
        let now = self.clock.position();
        let mut old = Vec::new();
        let (next, ready, ended) = {
            let mut state = self.shared.state.lock().unwrap();
            while let Some(front) = state.queue.front() {
                if !self.fresh && front.at > now {
                    break;
                }
                self.fresh = false;
                let front = state.queue.pop_front();
                old.extend(std::mem::replace(&mut self.current, front).map(|p| p.image));
                self.shared.changed.notify_all();
            }
            (
                state.queue.front().map(|p| p.at),
                state.queue.len(),
                state.ended,
            )
        };
        if self.back
            && !self.fresh
            && let Some(picture) = &self.current
        {
            self.back = false;
            self.clock.seek(picture.at);
        }
        if self.clock.interrupted() {
            // Another sound began.
            self.playing = false;
        }
        if self.playing && self.clock.ended() && self.clock.error().is_none() {
            self.playing = false;
            self.finished = true;
        }
        // The sound's clock may know a longer length.
        if self.playing && ended && ready == 0 && !self.length.is_zero() && now >= self.length {
            self.playing = false;
            self.finished = true;
        }
        let late = self.current.as_ref().is_none_or(|p| now > p.at + LATE);
        let dry = ready == 0 && !ended;
        self.held = !self.failed() && (self.fresh || (dry && (late || self.held)));
        let run = self.playing && !self.held;
        if run && self.clock.paused() {
            self.clock.play();
        } else if !run && !self.clock.paused() && !self.clock.ended() {
            self.clock.pause();
        }
        let wait = if self.held {
            Some(Duration::from_millis(16))
        } else if run {
            let speed = self.clock.speed().max(0.1);
            let due = next.map_or(Duration::from_millis(50), |at| at.saturating_sub(now));
            Some(
                due.div_f64(speed)
                    .clamp(Duration::from_millis(1), Duration::from_millis(50)),
            )
        } else {
            None
        };
        (wait, old)
    }

    pub fn shown(&self) -> Option<(Arc<RenderImage>, (u32, u32))> {
        self.current.as_ref().map(|p| (p.image.clone(), p.size))
    }

    /// It can't be played: no decoder, a broken file.
    pub fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Relaxed)
    }

    /// It should play, but waits for the download or the decoder.
    pub fn waits(&self) -> bool {
        self.held || self.clock.buffering()
    }

    /// Shows the pause button.
    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn position(&self) -> Duration {
        if self.finished {
            self.length
        } else {
            self.clock.position().min(self.length)
        }
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    pub fn set_volume(&self, volume: f64) {
        self.clock.set_volume(volume);
    }

    pub fn set_speed(&self, speed: f64) {
        if self.clock.speed() != speed {
            self.clock.set_speed(speed);
        }
    }

    pub fn length(&self) -> Duration {
        self.length
    }

    /// `playbackPauseResume`.
    pub fn toggle(&mut self) {
        if self.finished {
            self.seek(Duration::ZERO);
            self.playing = true;
        } else {
            self.playing = !self.playing;
        }
    }

    pub fn pause(&mut self) {
        self.playing = false;
    }

    pub fn play(&mut self) {
        self.playing = true;
    }

    pub fn seek(&mut self, to: Duration) {
        let to = to.min(self.length);
        self.finished = false;
        self.without_sound();
        self.clock.seek(to);
        self.go(to);
    }

    /// The pictures alone: the one of the moment `to` comes first.
    fn go(&mut self, to: Duration) {
        self.fresh = true;
        self.back = false;
        let mut state = self.shared.state.lock().unwrap();
        state.queue.clear();
        state.ended = false;
        state.seek = Some(to);
        self.shared.cancel.store(true, Ordering::Relaxed);
        self.shared.changed.notify_all();
    }

    /// The next or the previous picture of a paused one (`flushPendingFrameStep`).
    pub fn step(&mut self, forward: bool) {
        if self.playing || self.fresh {
            return;
        }
        let Some(at) = self.current.as_ref().map(|p| p.at) else {
            return;
        };
        if forward {
            let state = self.shared.state.lock().unwrap();
            let next = state.queue.front().map(|p| p.at);
            drop(state);
            if let Some(next) = next {
                self.clock.seek(next);
            }
        } else if !at.is_zero() {
            let to = at - Duration::from_millis(1);
            self.finished = false;
            self.clock.seek(to);
            self.go(to);
            self.back = true;
        }
    }
}

impl Drop for Movie {
    fn drop(&mut self) {
        let _state = self.shared.state.lock();
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.cancel.store(true, Ordering::Relaxed);
        self.shared.changed.notify_all();
    }
}

/// The decoder's reads of the file.
#[cfg(windows)]
struct Reading {
    file: Arc<StreamFile>,
    shared: Arc<Shared>,
}

#[cfg(windows)]
impl tdr_webm::Source for Reading {
    fn size(&self) -> u64 {
        self.file.size() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Option<usize> {
        let (cancel, waiting) = (&self.shared.cancel, AtomicBool::new(false));
        self.file.read(offset as usize, buf, cancel, &waiting)
    }
}

#[cfg(windows)]
fn decode(file: &Arc<StreamFile>, max_side: u32, shared: &Arc<Shared>) {
    let mut reader: Option<tdr_webm::Reader> = None;
    // Pictures before it are passed over, but the last of them.
    let mut target: Option<Duration> = None;
    let mut before: Option<Picture> = None;
    loop {
        {
            let mut state = shared.state.lock().unwrap();
            loop {
                if shared.stop.load(Ordering::Relaxed) {
                    return;
                }
                if state.seek.is_some() || (!state.ended && state.queue.len() < AHEAD) {
                    break;
                }
                state = shared.changed.wait(state).unwrap();
            }
            if let Some(to) = state.seek {
                shared.cancel.store(false, Ordering::Relaxed);
                target = Some(to);
                before = None;
            }
        }
        // (A seek that comes meanwhile cancels the reads, and is seen above.)
        let result = (|| {
            let reader = match &mut reader {
                Some(reader) => reader,
                none => {
                    let source = Arc::new(Reading {
                        file: file.clone(),
                        shared: shared.clone(),
                    });
                    let opened = tdr_webm::Reader::open_source(source, max_side)?;
                    shared.length.store(opened.duration_ms(), Ordering::Relaxed);
                    none.insert(opened)
                }
            };
            let seek = shared.state.lock().unwrap().seek;
            if let Some(to) = seek.filter(|to| Some(*to) == target) {
                reader.seek(to.as_millis() as u64)?;
                let mut state = shared.state.lock().unwrap();
                if state.seek == Some(to) {
                    state.seek = None;
                }
            }
            reader.next_frame()
        })();
        let frame = match result {
            Ok(frame) => frame,
            Err(e) => {
                let state = shared.state.lock().unwrap();
                if shared.stop.load(Ordering::Relaxed) {
                    return;
                }
                if state.seek.is_some() {
                    // Given up for a seek: the reader is of no use anymore.
                    reader = None;
                    continue;
                }
                tracing::debug!("video: {e}");
                shared.failed.store(true, Ordering::Relaxed);
                return;
            }
        };
        let picture = frame.and_then(|frame| {
            let pixels = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra)?;
            Some(Picture {
                image: Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
                    pixels
                )])),
                size: (frame.width, frame.height),
                at: Duration::from_millis(frame.time_ms),
            })
        });
        let mut state = shared.state.lock().unwrap();
        if state.seek.is_some() {
            continue;
        }
        match picture {
            Some(picture) if target.is_some_and(|t| picture.at <= t) => before = Some(picture),
            Some(picture) => {
                target = None;
                state.queue.extend(before.take());
                state.queue.push_back(picture);
            }
            None => {
                target = None;
                state.queue.extend(before.take());
                state.ended = true;
            }
        }
    }
}

#[cfg(not(windows))]
fn decode(_: &Arc<StreamFile>, _: u32, shared: &Arc<Shared>) {
    shared.failed.store(true, Ordering::Relaxed);
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn wait_for(movie: &mut Movie, what: impl Fn(&Movie) -> bool) {
        for _ in 0..500 {
            movie.advance();
            if what(movie) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it did not come");
    }

    #[test]
    fn pictures_go_by_the_sound_at_any_speed() {
        tdr_audio::set_output(tdr_audio::Output::Silent);
        let bytes = include_bytes!("../../../../webm/tests/data/sound.mp4").to_vec();
        let file = StreamFile::complete(bytes);
        let length = Duration::from_secs(20);
        // From the middle, as another quality goes on.
        let mut movie = Movie::start(file, length, 320, length / 2, false);
        movie.set_speed(2.);
        wait_for(&mut movie, |m| m.position() > length / 2 && !m.held);
        assert!(!movie.silent, "{:?}", movie.clock.error());
        let (began, from) = (std::time::Instant::now(), movie.position());
        wait_for(&mut movie, |m| m.position() > from + Duration::from_secs(3));
        let passed = (movie.position() - from).as_secs_f64();
        let pace = passed / began.elapsed().as_secs_f64();
        assert!((1.5..2.5).contains(&pace), "{pace}");
        let shown = movie.current.as_ref().unwrap().at;
        let late = movie.position().abs_diff(shown);
        assert!(late < Duration::from_millis(400), "{late:?}");
        assert!(!movie.silent);
    }

    #[test]
    fn a_saved_file_cut_short_fails() {
        let bytes = include_bytes!("../../../../webm/tests/data/sound.mp4");
        let name = format!("tdr-movie-{}.mp4", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, bytes).unwrap();
        let length = Duration::from_secs(20);
        let whole = StreamFile::open(&path).unwrap();
        let mut movie = Movie::start(whole.clone(), length, 320, Duration::ZERO, false);
        wait_for(&mut movie, |m| m.position() > Duration::from_millis(200));
        assert!(!whole.failed());
        drop(movie);
        let cut = std::fs::File::options().write(true).open(&path).unwrap();
        cut.set_len(1000).unwrap();
        let mut movie = Movie::start(whole.clone(), length, 320, Duration::ZERO, false);
        wait_for(&mut movie, |m| m.failed());
        assert!(whole.lost());
        drop(cut);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_video_is_sought_and_stepped_through() {
        let bytes = include_bytes!("../../../../webm/tests/data/test.mp4").to_vec();
        let file = StreamFile::complete(bytes);
        let mut movie = Movie::start(file, Duration::from_secs(1), 320, Duration::ZERO, false);
        movie.pause();
        wait_for(&mut movie, |m| m.shown().is_some());
        let half = movie.length() / 2;
        movie.seek(half);
        wait_for(&mut movie, |m| !m.fresh);
        let at = |m: &Movie| m.current.as_ref().unwrap().at;
        let middle = at(&movie);
        assert!(middle <= half && half - middle < Duration::from_millis(200));
        movie.step(false);
        wait_for(&mut movie, |m| !m.fresh);
        let before = at(&movie);
        assert!(before < middle);
        wait_for(&mut movie, |m| !m.held);
        movie.step(true);
        wait_for(&mut movie, |m| at(m) > before);
        assert_eq!(at(&movie), middle);
        movie.play();
        wait_for(&mut movie, |m| m.finished);
        assert_eq!(movie.position(), movie.length());
        movie.toggle();
        assert!(movie.playing());
        wait_for(&mut movie, |m| !m.fresh);
        assert!(at(&movie) < middle);
    }
}
