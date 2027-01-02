//! A playing sound. Two threads serve it: one reads and decodes ahead into a
//! buffer, the other hands the buffer to the device (stretched to the speed)
//! and keeps the clock by what the device has really played.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use crate::device::{Capture, Device, Silent};
use crate::stretch::{Input, Stretch};
use crate::{DEFAULT_ID, Decoder, Frame, Output, SPEED_MAX, SPEED_MIN, Sound, Source};

/// Decoded ahead of what is handed to the device, seconds.
const AHEAD: f64 = 1.5;
/// As much is there before it starts, or goes on after it ran dry.
const ENOUGH: f64 = 0.2;
/// A larger hole between a file's packets is filled with silence; smaller
/// ones are its timestamps' rounding.
const HOLE: f64 = 0.05;
/// A stated hole this long is a broken file's.
const BROKEN_HOLE: f64 = 600.;
/// The fades around a pause and a seek, which would click.
const FADE_IN: f64 = 0.04;
const FADE_OUT: Duration = Duration::from_millis(12);
/// The device thread looks around this often while it plays.
const TICK: Duration = Duration::from_millis(10);
/// A paused player gives the device back after this.
const KEEP_DEVICE: Duration = Duration::from_secs(5);
/// A pause before another device is opened instead of a failed one.
const AFTER_FAILURE: Duration = Duration::from_millis(200);
/// How often the system's default device is looked at, and a missing device tried.
const LOOK_AT_DEVICE: Duration = Duration::from_secs(1);

/// How to start a sound.
pub struct Options {
    /// Where it starts.
    pub from: Duration,
    /// It waits for `play`.
    pub paused: bool,
    /// 0..1 as the user sees it (`set_volume`).
    pub volume: f64,
    pub speed: f64,
    /// Plays on in silence up to this moment when the sound is shorter: the
    /// length of a video, whose pictures go by this clock.
    pub at_least: Option<Duration>,
    /// Starting it pauses the other exclusive player, and the reverse.
    pub exclusive: bool,
    /// Exclusive players of the same group (but 0) don't pause each other.
    pub group: u32,
    /// Instead of what `set_output` chose.
    pub output: Option<Output>,
    /// Called when something but the position changed by itself (loaded,
    /// waiting for the download, interrupted, ended, failed), on any thread:
    /// wake the UI, don't call the player from it.
    pub on_change: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            from: Duration::ZERO,
            paused: false,
            volume: 1.,
            speed: 1.,
            at_least: None,
            exclusive: true,
            group: 0,
            output: None,
            on_change: None,
        }
    }
}

/// Decoded frames by their number from the sound's start. Those handed to the
/// device stay until they are heard: another device plays them again.
#[derive(Default)]
struct Buffer {
    start: i64,
    frames: VecDeque<Frame>,
}

impl Buffer {
    fn end(&self) -> i64 {
        self.start + self.frames.len() as i64
    }

    fn restart(&mut self, at: i64) {
        self.frames.clear();
        self.start = at;
    }

    fn forget_before(&mut self, at: i64) {
        let n = (at - self.start).clamp(0, self.frames.len() as i64);
        self.frames.drain(..n as usize);
        self.start += n;
    }
}

impl Input for Buffer {
    fn frame(&self, at: i64) -> Frame {
        usize::try_from(at - self.start)
            .ok()
            .and_then(|i| self.frames.get(i).copied())
            .unwrap_or_default()
    }
}

/// The position at a moment and how it goes on from there.
#[derive(Clone, Copy)]
struct Clock {
    at: f64,
    when: Instant,
    /// Seconds of the sound a second, zero while nothing is heard.
    speed: f64,
    /// It never runs past what the device was given.
    limit: f64,
}

impl Clock {
    fn still(at: f64) -> Clock {
        Clock {
            at,
            when: Instant::now(),
            speed: 0.,
            limit: at,
        }
    }

    fn now(&self) -> f64 {
        let on = self.when.elapsed().as_secs_f64() * self.speed;
        (self.at + on).min(self.limit.max(self.at))
    }
}

struct State {
    stop: bool,
    paused: bool,
    interrupted: bool,
    volume: f64,
    speed: f64,
    /// A seek for the decoding thread, and how many there were.
    seek: Option<f64>,
    seeks: u64,
    /// Zero until the file is opened.
    rate: u32,
    duration: Option<f64>,
    buffer: Buffer,
    /// The device thread reads from here on: the buffer is filled by it.
    taken: i64,
    /// Everything up to the end is in the buffer.
    whole: bool,
    buffering: bool,
    ended: bool,
    error: Option<String>,
    clock: Clock,
    /// Counts what the device thread has to look at.
    news: u64,
    /// The last position told: it never goes back by itself.
    told: f64,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    /// Reads of the file give up.
    cancel: Arc<AtomicBool>,
    exclusive: AtomicBool,
    group: u32,
    on_change: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>, most: Duration) -> MutexGuard<'a, State> {
        let waited = self.changed.wait_timeout(state, most);
        waited.unwrap_or_else(|e| e.into_inner()).0
    }

    /// Something changed that the device thread must see.
    fn poke(&self) {
        self.lock().news += 1;
        self.changed.notify_all();
    }

    fn tell(&self) {
        if let Some(on_change) = &self.on_change {
            on_change();
        }
    }

    fn fail(&self, error: String) {
        tracing::info!("sound: {error}");
        {
            let mut state = self.lock();
            state.error = Some(error);
            state.ended = true;
            state.buffering = false;
            state.clock = Clock::still(state.clock.now());
        }
        self.poke();
        self.tell();
    }
}

/// The exclusive players that sound: one, or those of one group.
static ACTIVE: Mutex<Vec<Weak<Shared>>> = Mutex::new(Vec::new());

/// How many times an exclusive player outside of any group began to sound.
static LONE_STARTS: AtomicU64 = AtomicU64::new(0);

/// Changes when an exclusive player outside of any group begins to sound: whoever waits
/// for a file to play learns by it that another sound began meanwhile.
pub fn lone_starts() -> u64 {
    LONE_STARTS.load(Ordering::Relaxed)
}

/// Pauses the other exclusive players.
fn take_over(shared: &Arc<Shared>) {
    if !shared.exclusive.load(Ordering::Relaxed) {
        return;
    }
    if shared.group == 0 {
        LONE_STARTS.fetch_add(1, Ordering::Relaxed);
    }
    let mut others = Vec::new();
    {
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        for other in active.drain(..).filter_map(|w| w.upgrade()) {
            if !Arc::ptr_eq(&other, shared) {
                others.push(other);
            }
        }
        let (stay, go) = (others.into_iter())
            .partition(|o: &Arc<Shared>| shared.group != 0 && o.group == shared.group);
        others = go;
        let stay: Vec<Arc<Shared>> = stay;
        active.extend(stay.iter().map(Arc::downgrade));
        active.push(Arc::downgrade(shared));
    }
    for other in others {
        {
            let mut state = other.lock();
            // (It may have stopped being exclusive meanwhile.)
            let exclusive = other.exclusive.load(Ordering::Relaxed);
            if !exclusive || state.paused || state.ended || state.stop {
                continue;
            }
            state.paused = true;
            state.interrupted = true;
        }
        other.poke();
        other.tell();
    }
}

/// Plays a sound until it ends or is dropped.
pub struct Player {
    shared: Arc<Shared>,
}

/// Opens the sound on the decoding thread; reads are to give up once the flag is set.
type Open = Box<dyn FnOnce(Arc<AtomicBool>) -> Result<Box<dyn Sound>, String> + Send>;

impl Player {
    /// Plays a file, which may still be downloading.
    pub fn file(source: Arc<dyn Source>, options: Options) -> Player {
        let open = |cancel| Ok(Box::new(Decoder::open(source, cancel)?) as Box<dyn Sound>);
        Self::start(Box::new(open), options, None)
    }

    /// Plays a sound of one's own.
    pub fn sound(sound: impl Sound + 'static, options: Options) -> Player {
        Self::start(Box::new(|_| Ok(Box::new(sound))), options, None)
    }

    fn start(open: Open, options: Options, capture: Option<Capture>) -> Player {
        let from = options.from.as_secs_f64();
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                stop: false,
                paused: options.paused,
                interrupted: false,
                volume: options.volume.clamp(0., 1.),
                speed: options.speed.clamp(SPEED_MIN, SPEED_MAX),
                seek: (from > 0.).then_some(from),
                seeks: 0,
                rate: 0,
                duration: None,
                buffer: Buffer::default(),
                taken: 0,
                whole: false,
                buffering: true,
                ended: false,
                error: None,
                clock: Clock::still(from),
                news: 0,
                told: from,
            }),
            changed: Condvar::new(),
            cancel: Arc::default(),
            exclusive: options.exclusive.into(),
            group: options.group,
            on_change: options.on_change,
        });
        if !options.paused {
            take_over(&shared);
        }
        let (at_least, output) = (options.at_least, options.output);
        let decoding = shared.clone();
        let playing = shared.clone();
        let spawned = spawn("sound decoder", &shared, move || {
            decode(&decoding, open, at_least.map(|d| d.as_secs_f64()))
        }) && spawn("sound output", &shared, move || {
            Playing::new(playing, output, capture).run()
        });
        if !spawned {
            shared.fail("no thread".into());
        }
        Player { shared }
    }

    /// Goes on, from the start if it had ended.
    pub fn play(&self) {
        let again = {
            let mut state = self.shared.lock();
            state.paused = false;
            state.interrupted = false;
            state.ended && state.error.is_none()
        };
        if again {
            self.seek(Duration::ZERO);
        }
        take_over(&self.shared);
        self.shared.poke();
    }

    pub fn pause(&self) {
        let mut state = self.shared.lock();
        state.paused = true;
        state.interrupted = false;
        drop(state);
        self.shared.poke();
    }

    /// Changes `Options::exclusive`, the sound goes on. One that sounds pauses the
    /// others at once, a paused one when it plays.
    pub fn set_exclusive(&self, exclusive: bool) {
        if self.shared.exclusive.swap(exclusive, Ordering::Relaxed) == exclusive {
            return;
        }
        if !exclusive {
            let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
            active.retain(|w| !std::ptr::eq(w.as_ptr(), Arc::as_ptr(&self.shared)));
            return;
        }
        let sounds = {
            let state = self.shared.lock();
            !state.paused && !state.ended
        };
        if sounds {
            take_over(&self.shared);
        }
    }

    pub fn seek(&self, to: Duration) {
        let mut state = self.shared.lock();
        if state.error.is_some() {
            return;
        }
        let to = to.as_secs_f64();
        let to = state.duration.map_or(to, |d| to.min(d));
        state.seek = Some(to);
        state.seeks += 1;
        state.ended = false;
        state.whole = false;
        state.clock = Clock::still(to);
        state.told = to;
        // (A file still being opened goes there once it is.)
        if state.rate != 0 {
            self.shared.cancel.store(true, Ordering::Relaxed);
        }
        drop(state);
        self.shared.poke();
    }

    /// The volume as the user sees it, 0..1. What is heard is its cube, as in tdesktop.
    pub fn set_volume(&self, volume: f64) {
        self.shared.lock().volume = volume.clamp(0., 1.);
        self.shared.poke();
    }

    /// The speed, `SPEED_MIN..=SPEED_MAX`; the pitch stays.
    pub fn set_speed(&self, speed: f64) {
        self.shared.lock().speed = speed.clamp(SPEED_MIN, SPEED_MAX);
        self.shared.poke();
    }

    pub fn volume(&self) -> f64 {
        self.shared.lock().volume
    }

    pub fn speed(&self) -> f64 {
        self.shared.lock().speed
    }

    /// The moment of the sound heard now. Smooth between the device's reports,
    /// stands still while paused or waiting, goes back only after a seek.
    pub fn position(&self) -> Duration {
        let mut state = self.shared.lock();
        state.told = state.told.max(state.clock.now());
        Duration::from_secs_f64(state.told.max(0.))
    }

    /// Unknown until the file's header is read; an estimate for some MP3.
    pub fn duration(&self) -> Option<Duration> {
        self.shared.lock().duration.map(Duration::from_secs_f64)
    }

    /// Paused by `pause`, or by another player ([`Player::interrupted`]).
    pub fn paused(&self) -> bool {
        self.shared.lock().paused
    }

    /// Another exclusive player started and paused this one.
    pub fn interrupted(&self) -> bool {
        self.shared.lock().interrupted
    }

    /// Not paused, but nothing is heard yet: the file is being opened, sought
    /// in or downloaded.
    pub fn buffering(&self) -> bool {
        let state = self.shared.lock();
        state.buffering && !state.ended && !state.paused
    }

    /// Played to the end, or failed.
    pub fn ended(&self) -> bool {
        self.shared.lock().ended
    }

    pub fn error(&self) -> Option<String> {
        self.shared.lock().error.clone()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.cancel.store(true, Ordering::Relaxed);
        self.shared.poke();
    }
}

fn spawn(name: &str, shared: &Arc<Shared>, run: impl FnOnce() + Send + 'static) -> bool {
    let shared = shared.clone();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            // A damaged file may bring a decoder to panic.
            let run = std::panic::AssertUnwindSafe(run);
            if std::panic::catch_unwind(run).is_err() {
                shared.fail("a panic".into());
            }
        })
        .is_ok()
}

/// The decoding thread.
fn decode(shared: &Shared, open: Open, at_least: Option<f64>) {
    let mut sound = match open(shared.cancel.clone()) {
        Ok(sound) => sound,
        Err(_) if shared.lock().stop => return,
        Err(e) => return shared.fail(e),
    };
    let rate = f64::from(sound.rate().max(1));
    let least = at_least.map_or(0, |s| (s * rate) as i64);
    {
        let mut state = shared.lock();
        state.rate = sound.rate().max(1);
        let length = sound.duration().map(|d| d.as_secs_f64());
        state.duration = length.map(|d| d.max(at_least.unwrap_or(0.))).or(at_least);
    }
    shared.poke();
    shared.tell();

    // Frames decoded and not yet in the buffer, silence before them.
    let mut chunk: Vec<Frame> = Vec::new();
    let mut silence = 0i64;
    // The next chunk is put exactly to its moment.
    let mut exact = true;
    let mut over = false;
    loop {
        let mut state = shared.lock();
        let seek = loop {
            if state.stop {
                return;
            }
            if let Some(to) = state.seek.take() {
                shared.cancel.store(false, Ordering::Relaxed);
                let at = (to * rate).round() as i64;
                state.buffer.restart(at);
                state.taken = at;
                state.whole = false;
                break Some(to);
            }
            let ahead = (state.buffer.end() - state.taken) as f64;
            if !state.whole && state.error.is_none() && ahead < AHEAD * rate {
                break None;
            }
            state = shared.wait(state, Duration::from_secs(60));
        };
        if let Some(to) = seek {
            drop(state);
            chunk.clear();
            (silence, exact, over) = (0, true, false);
            if let Err(e) = sound.seek(to)
                && !gave_way(shared)
            {
                return shared.fail(e);
            }
            continue;
        }
        if silence > 0 || !chunk.is_empty() {
            let n = silence.min(rate as i64 / 10);
            let buffer = &mut state.buffer.frames;
            buffer.extend(std::iter::repeat_n([0.; 2], n as usize));
            silence -= n;
            if silence == 0 {
                buffer.extend(chunk.drain(..));
            }
            drop(state);
            shared.poke();
            continue;
        }
        let end = state.buffer.end();
        if over {
            state.whole = true;
            state.duration = Some(end as f64 / rate);
            drop(state);
            shared.poke();
            continue;
        }
        drop(state);
        match sound.read(&mut chunk) {
            Ok(Some(at)) => {
                let at = (at * rate).round() as i64;
                let hole = (at - end) as f64 / rate;
                if exact && at < end {
                    let early = ((end - at) as usize).min(chunk.len());
                    chunk.drain(..early);
                    exact = chunk.is_empty();
                } else if (exact || hole > HOLE) && hole < BROKEN_HOLE {
                    silence = at - end;
                    exact = false;
                } else {
                    exact = false;
                }
            }
            Ok(None) => {
                over = true;
                silence = (least - end).max(0);
            }
            Err(_) if gave_way(shared) => chunk.clear(),
            Err(e) => return shared.fail(e),
        }
    }
}

/// A read failed because a seek or the end of the player wanted it to.
fn gave_way(shared: &Shared) -> bool {
    let state = shared.lock();
    state.stop || state.seek.is_some()
}

/// A run of frames given to the device: which of the sound they are.
struct Run {
    /// The device's count at its start.
    from: f64,
    /// The sound's frame there, and frames of it per frame of the device.
    at: f64,
    speed: f64,
}

/// The device thread.
struct Playing {
    shared: Arc<Shared>,
    /// Instead of the common one.
    own_output: Option<Output>,
    capture: Option<Capture>,
    device: Option<Box<dyn Device>>,
    /// What is open: the choice, its number, the system's default device then.
    opened: (Output, u64, Option<String>),
    looked: Instant,
    /// The device isn't the wanted one (it is absent): tried again.
    makeshift: bool,
    running: bool,
    written: f64,
    runs: VecDeque<Run>,
    stretch: Option<Stretch>,
    seeks: u64,
    gain: f32,
    fade_from: Option<Instant>,
    paused_at: Option<Instant>,
    out: Vec<Frame>,
}

impl Playing {
    fn new(shared: Arc<Shared>, own_output: Option<Output>, capture: Option<Capture>) -> Playing {
        Playing {
            shared,
            own_output,
            capture,
            device: None,
            opened: (Output::Silent, 0, None),
            looked: Instant::now(),
            makeshift: false,
            running: false,
            written: 0.,
            runs: VecDeque::new(),
            stretch: None,
            seeks: 0,
            gain: -1.,
            fade_from: None,
            paused_at: None,
            out: Vec::new(),
        }
    }

    fn run(mut self) {
        #[cfg(windows)]
        crate::wasapi::prepare_thread();
        let shared = self.shared.clone();
        let mut state = shared.lock();
        loop {
            if state.stop {
                drop(state);
                self.quiet();
                return;
            }
            let news = state.news;
            let result = self.step(&shared, state);
            let wait = match result {
                Ok(wait) => wait,
                Err(e) => {
                    // The device is gone: another one goes on from what was heard.
                    tracing::info!("{e}");
                    self.drop_device(&mut shared.lock());
                    AFTER_FAILURE
                }
            };
            state = shared.lock();
            if state.news == news {
                state = shared.wait(state, wait);
            }
        }
    }

    fn device(&mut self) -> Result<&mut Box<dyn Device>, String> {
        self.device.as_mut().ok_or_else(|| "no device".into())
    }

    /// The frame heard now.
    fn heard(&mut self) -> Result<f64, String> {
        let Some(device) = &mut self.device else {
            return Ok(0.);
        };
        let played = device.played()?;
        while self.runs.len() > 1 && self.runs[1].from <= played {
            self.runs.pop_front();
        }
        let run = self.runs.front();
        Ok(run.map_or(0., |r| r.at + (played - r.from).max(0.) * r.speed))
    }

    /// Fades out and stops, to make no click.
    fn quiet(&mut self) {
        if let Some(device) = &mut self.device
            && self.running
        {
            device.set_gain(0.);
            self.gain = 0.;
            std::thread::sleep(FADE_OUT);
            let _ = device.stop();
            self.running = false;
        }
    }

    /// Closes the device; the next one starts at what was heard last.
    fn drop_device(&mut self, state: &mut State) {
        let rate = f64::from(state.rate.max(1));
        if state.seeks == self.seeks && state.seek.is_none() && !self.runs.is_empty() {
            let at = state.clock.now();
            state.clock = Clock::still(at);
            let frame = (at * rate).round() as i64;
            state.taken = frame.clamp(state.buffer.start, state.buffer.end());
        }
        self.device = None;
        self.running = false;
        self.restart();
    }

    fn restart(&mut self) {
        self.written = 0.;
        self.runs.clear();
        self.stretch = None;
        self.gain = -1.;
    }

    /// The device to play to was changed.
    fn another_device(&mut self) -> bool {
        let wanted = self.own_output.clone().unwrap_or_else(crate::output);
        let changes = crate::output_changes();
        if self.opened.1 != changes {
            self.opened.1 = changes;
            if self.opened.0 != wanted {
                return true;
            }
        }
        if self.looked.elapsed() < LOOK_AT_DEVICE {
            return false;
        }
        self.looked = Instant::now();
        let Output::Device(id) = &self.opened.0 else {
            return false;
        };
        let default = tdr_devices::default_id(tdr_devices::Kind::Playback);
        if self.makeshift {
            return default.is_some();
        }
        id == DEFAULT_ID && default.is_some() && default != self.opened.2
    }

    fn open(&mut self, rate: u32) {
        let wanted = self.own_output.clone().unwrap_or_else(crate::output);
        let changes = crate::output_changes();
        self.makeshift = false;
        self.looked = Instant::now();
        // (Only Windows has speakers.)
        #[cfg_attr(not(windows), expect(unused_mut))]
        let mut default = None;
        #[cfg_attr(not(windows), expect(unused_mut))]
        let mut device: Option<Box<dyn Device>> = None;
        #[cfg(windows)]
        if let Output::Device(id) = &wanted {
            default = tdr_devices::default_id(tdr_devices::Kind::Playback);
            match crate::wasapi::Speakers::open(id, rate) {
                Ok(speakers) => device = Some(Box::new(speakers)),
                Err(e) => {
                    tracing::info!("{e}");
                    self.makeshift = true;
                }
            }
        }
        self.opened = (wanted, changes, default);
        let silent = || Box::new(Silent::new(rate, self.capture.clone())) as Box<dyn Device>;
        self.device = Some(device.unwrap_or_else(silent));
        self.restart();
    }

    /// Does what is due; how long to wait for the next time.
    fn step<'a>(
        &mut self,
        shared: &'a Shared,
        mut state: MutexGuard<'a, State>,
    ) -> Result<Duration, String> {
        let idle = Duration::from_secs(60);
        if state.rate == 0 || state.error.is_some() {
            drop(state);
            self.quiet();
            return Ok(idle);
        }
        let rate = f64::from(state.rate);
        if state.seeks != self.seeks {
            self.seeks = state.seeks;
            let seeks = self.seeks;
            state.buffering = true;
            drop(state);
            self.quiet();
            if let Some(device) = &mut self.device {
                device.flush()?;
            }
            self.restart();
            state = shared.lock();
            if state.seeks != seeks {
                return Ok(Duration::ZERO);
            }
        }
        if state.seek.is_some() {
            // The decoding thread hasn't got to it.
            return Ok(TICK);
        }
        if state.paused || state.ended {
            if self.running {
                drop(state);
                self.quiet();
                let heard = self.heard()?;
                state = shared.lock();
                if state.seeks == self.seeks && !state.ended {
                    state.clock = Clock::still(heard / rate);
                }
                self.paused_at = Some(Instant::now());
            }
            let since = *self.paused_at.get_or_insert_with(Instant::now);
            if self.device.is_none() {
                return Ok(idle);
            }
            if since.elapsed() >= KEEP_DEVICE {
                self.drop_device(&mut state);
                return Ok(idle);
            }
            return Ok(KEEP_DEVICE);
        }
        self.paused_at = None;

        let there = (state.buffer.end() - state.taken) as f64 / rate;
        let enough = state.whole || there >= ENOUGH * state.speed.max(1.);
        if self.device.is_none() {
            if !enough {
                return Ok(idle);
            }
            let frames = state.rate;
            drop(state);
            self.open(frames);
            return Ok(Duration::ZERO);
        }
        drop(state);
        if self.another_device() {
            self.quiet();
            let at = self.heard()? / rate;
            let mut state = shared.lock();
            if state.seeks == self.seeks && !self.runs.is_empty() {
                state.clock = Clock::still(at);
            }
            self.drop_device(&mut state);
            return Ok(Duration::ZERO);
        }

        let heard = self.heard()?;
        let dry = self.device()?.dry()?;
        let mut state = shared.lock();
        if state.seeks != self.seeks || state.stop || state.paused {
            return Ok(Duration::ZERO);
        }
        if self.running && dry {
            // Everything given is heard.
            let finished = state.whole && self.done(&state);
            if finished || !enough {
                let at = if finished {
                    state.buffer.end() as f64 / rate
                } else {
                    heard / rate
                };
                state.clock = Clock::still(at);
                state.buffering = !finished;
                state.ended = finished;
                drop(state);
                self.device()?.stop()?;
                self.running = false;
                shared.tell();
                return Ok(if finished { Duration::ZERO } else { idle });
            }
        }
        if !self.running && !enough {
            return Ok(idle);
        }

        // Fill the device.
        let free = self.device()?.free()?;
        self.out.clear();
        let first = self.written == 0.;
        self.fill(&mut state, free);
        let gain = state.volume.powi(3) as f32;
        let speed = state.speed;
        let limit = self.last_given() / rate;
        if self.runs.is_empty() && state.whole {
            // A seek to the very end.
            state.clock = Clock::still(state.buffer.end() as f64 / rate);
            state.ended = true;
            state.buffering = false;
            drop(state);
            shared.tell();
            return Ok(Duration::ZERO);
        }
        drop(state);

        // The start of a file isn't faded: nothing clicks there.
        let whole = first && self.runs.front().is_some_and(|r| r.at == 0.);
        if whole {
            self.fade_from = None;
        } else if !self.running {
            self.fade_from = Some(Instant::now());
        }
        let fade = self
            .fade_from
            .map_or(1., |from| (from.elapsed().as_secs_f64() / FADE_IN).min(1.));
        let gain = gain * fade as f32;
        if gain != self.gain {
            self.device()?.set_gain(gain);
            self.gain = gain;
        }
        let out = std::mem::take(&mut self.out);
        let device = self.device()?;
        device.write(&out)?;
        self.out = out;
        let started = !self.running;
        if started {
            self.device()?.start()?;
            self.running = true;
        }
        let heard = self.heard()?;
        let mut state = shared.lock();
        if state.seeks != self.seeks {
            return Ok(Duration::ZERO);
        }
        let here = self.runs.front().map_or(speed, |r| r.speed);
        state.clock = Clock {
            at: heard / rate,
            when: Instant::now(),
            speed: here,
            limit,
        };
        // Kept: what may be played again, and what the stretching looks back at.
        let keep = self.stretch.as_ref().map_or(state.taken, |s| s.keeps());
        state.buffer.forget_before(keep.min(heard as i64));
        let news = std::mem::replace(&mut state.buffering, false);
        drop(state);
        shared.changed.notify_all();
        if news || started {
            shared.tell();
        }
        Ok(TICK)
    }

    /// Everything in the buffer was given to the device.
    fn done(&self, state: &State) -> bool {
        let end = state.buffer.end();
        match &self.stretch {
            Some(s) => s.due() >= end as f64,
            None => state.taken >= end,
        }
    }

    /// The sound's frame after the last one given.
    fn last_given(&self) -> f64 {
        self.runs
            .back()
            .map_or(0., |r| r.at + (self.written - r.from) * r.speed)
    }

    /// Takes up to `free` frames for the device out of the buffer.
    fn fill(&mut self, state: &mut State, free: usize) {
        let end = state.buffer.end();
        if state.speed == 1. {
            if let Some(stretch) = self.stretch.take() {
                state.taken = stretch.next().min(end);
            }
            let n = free.min((end - state.taken).max(0) as usize);
            if n > 0 {
                let from = (state.taken - state.buffer.start) as usize;
                self.out.extend(state.buffer.frames.range(from..from + n));
                self.give(state.taken as f64, 1., n);
                state.taken += n as i64;
            }
            return;
        }
        let (rate, taken) = (state.rate, state.taken);
        let mut stretch = self
            .stretch
            .take()
            .unwrap_or_else(|| Stretch::new(rate, taken));
        while self.out.len() + stretch.hop() <= free
            && if state.whole {
                stretch.due() < end as f64
            } else {
                stretch.needs() <= end
            }
        {
            let (at, before) = (stretch.due(), self.out.len());
            stretch.piece(&state.buffer, state.speed, &mut self.out);
            // The last piece ends with the sound.
            let left = ((end as f64 - at) / state.speed).ceil() as usize;
            self.out.truncate(before + left.min(stretch.hop()));
            self.give(at, state.speed, self.out.len() - before);
        }
        state.taken = stretch.next().min(end);
        self.stretch = Some(stretch);
    }

    /// Notes that the device gets `n` frames more, the sound's from `at` on.
    fn give(&mut self, at: f64, speed: f64, n: usize) {
        let goes_on = self.runs.back().is_some_and(|r| {
            r.speed == speed && (r.at + (self.written - r.from) * r.speed - at).abs() < 2.
        });
        if !goes_on {
            self.runs.push_back(Run {
                from: self.written,
                at,
                speed,
            });
        }
        self.written += n as f64;
    }
}

#[cfg(test)]
mod tests;
