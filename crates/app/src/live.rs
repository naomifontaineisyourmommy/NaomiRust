//! Live text while recording a voice message (tdesktop's `Speech::Recognizer`):
//! the recording's samples (48 kHz, from `record::Capture`'s tap) are brought
//! to 16 kHz and kept from the start; once the recording is locked a worker
//! runs tinyasr's streaming session over them, from where the current piece
//! started (`resume` after a pause starts a new piece). Words are published
//! as units (committed first, then the partial ones); the UI reads them each
//! frame. A pause finishes the piece: every
//! word becomes final.
//!
//! Ours: the language isn't identified while speaking (tdesktop's tinylid
//! checks every 700 ms); with several languages the session itself picks
//! among them. The demo makes its words up (it never hears the user).

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use tdr_speech::{LiveEvent, Word};

/// `kFrequency`.
const RATE: usize = 16_000;
/// `kMaxSamples`: ten minutes.
const MAX_SAMPLES: usize = 600 * RATE;
/// `kMaxPush`: 320 ms at a time.
const MAX_PUSH: usize = RATE * 320 / 1000;
/// `kIdleWait`.
const IDLE_WAIT: Duration = Duration::from_millis(40);
/// The capture's rate over ours.
const DOWN: usize = tdr_voice::RATE as usize / RATE;

/// `Recognizer::Unit`.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    pub text: String,
    pub start: f64,
    pub end: f64,
    pub join: bool,
}

impl From<Word> for Unit {
    fn from(w: Word) -> Unit {
        Unit {
            text: w.text,
            start: w.start,
            end: w.end,
            join: w.join,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Listening,
    Unavailable,
}

struct Shared {
    /// 16 kHz mono, from the start of the recording.
    samples: Vec<f32>,
    /// Input samples not making a whole output sample yet.
    carry: Vec<f32>,
    locked: bool,
    /// Paused (or stopped): the piece ends once everything is pushed.
    ended: bool,
    closed: bool,
    /// Bumped on every new piece or route: the worker starts over.
    generation: u64,
    route: Option<crate::speech::LiveRoute>,
    /// Where the current piece starts (samples).
    from: usize,
    units: Vec<Unit>,
    committed: usize,
    /// The base language shown (`_shown`).
    language: String,
    state: State,
    finished: bool,
}

type Pair = Arc<(Mutex<Shared>, Condvar)>;

fn lock(pair: &Pair) -> MutexGuard<'_, Shared> {
    pair.0.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Live {
    shared: Pair,
    automatic: bool,
    worker: bool,
}

impl Live {
    /// `Recognizer::Recognizer`: the starting route chosen (none: unavailable).
    pub fn new() -> Live {
        let route = if crate::speech::demo() {
            Some(crate::speech::LiveRoute {
                key: "demo".into(),
                bases: vec!["en".into()],
                codes: vec!["en".into()],
            })
        } else {
            crate::speech::live_route(None)
        };
        let automatic = crate::speech::box_state().auto_detect;
        let state = if route.is_some() {
            State::Listening
        } else {
            State::Unavailable
        };
        let language = match &route {
            Some(r) if !automatic => r.bases.first().cloned().unwrap_or_default(),
            _ => String::new(),
        };
        Live {
            shared: Arc::new((
                Mutex::new(Shared {
                    samples: Vec::new(),
                    carry: Vec::new(),
                    locked: false,
                    ended: false,
                    closed: false,
                    generation: 1,
                    route,
                    from: 0,
                    units: Vec::new(),
                    committed: 0,
                    language,
                    state,
                    finished: false,
                }),
                Condvar::new(),
            )),
            automatic,
            worker: false,
        }
    }

    /// What the capture feeds (48 kHz mono).
    pub fn tap(&self) -> crate::record::Tap {
        let weak = Arc::downgrade(&self.shared);
        Box::new(move |samples: &[f32]| {
            let Some(pair) = weak.upgrade() else {
                return;
            };
            let mut s = lock(&pair);
            if s.closed || s.ended || s.samples.len() >= MAX_SAMPLES {
                return;
            }
            // A box average of each three: the capture is 48 kHz.
            s.carry.extend_from_slice(samples);
            let whole = s.carry.len() / DOWN * DOWN;
            let carry = std::mem::take(&mut s.carry);
            let (done, rest) = carry.split_at(whole);
            s.samples.extend(
                done.as_chunks::<DOWN>()
                    .0
                    .iter()
                    .map(|c| c.iter().sum::<f32>() / DOWN as f32),
            );
            s.carry = rest.to_vec();
            drop(s);
            pair.1.notify_one();
        })
    }

    /// `Recognizer::lock`: the recording was locked, recognition starts.
    pub fn lock(&mut self) {
        {
            let mut s = lock(&self.shared);
            if s.locked || s.ended {
                return;
            }
            s.locked = true;
        }
        if !self.worker {
            self.worker = true;
            let pair = self.shared.clone();
            let _ = std::thread::Builder::new()
                .name("live text".into())
                .spawn(move || work(pair));
        }
        self.shared.1.notify_one();
    }

    /// `Recognizer::stop`: paused, the piece is finished.
    pub fn stop(&mut self) {
        let mut s = lock(&self.shared);
        if s.ended {
            return;
        }
        s.ended = true;
        s.carry.clear();
        if !s.locked {
            s.finished = true;
        }
        drop(s);
        self.shared.1.notify_one();
    }

    /// `Recognizer::resume`: a new piece from here; the time it starts at (s).
    pub fn resume(&mut self) -> f64 {
        let mut s = lock(&self.shared);
        if s.locked && s.ended {
            s.ended = false;
            s.finished = false;
            s.from = s.samples.len();
            new_piece(&mut s);
        }
        let from = s.from;
        drop(s);
        self.shared.1.notify_one();
        from as f64 / RATE as f64
    }

    /// `Recognizer::pick`: recognize in this language from now on.
    pub fn pick(&mut self, base: &str) {
        let Some(route) = crate::speech::live_route(Some(base)) else {
            return;
        };
        self.automatic = false;
        let mut s = lock(&self.shared);
        if !s.locked || s.ended {
            return;
        }
        s.route = Some(route);
        s.language = base.to_string();
        s.state = State::Listening;
        new_piece(&mut s);
        drop(s);
        self.shared.1.notify_one();
    }

    /// `Recognizer::detect`: back to the starting route of all languages.
    pub fn detect(&mut self) {
        if self.automatic {
            return;
        }
        self.automatic = true;
        let route = crate::speech::live_route(None);
        let mut s = lock(&self.shared);
        if !s.locked || s.ended {
            return;
        }
        s.state = if route.is_some() {
            State::Listening
        } else {
            State::Unavailable
        };
        s.route = route;
        s.language.clear();
        new_piece(&mut s);
        drop(s);
        self.shared.1.notify_one();
    }

    pub fn state(&self) -> State {
        lock(&self.shared).state
    }

    /// The route's model is on disk.
    pub fn downloaded(&self) -> bool {
        lock(&self.shared)
            .route
            .as_ref()
            .is_some_and(|r| crate::speech::live_downloaded(&r.key))
    }

    pub fn units(&self) -> Vec<Unit> {
        lock(&self.shared).units.clone()
    }

    /// `Recognizer::text`: the units joined.
    pub fn text(&self) -> String {
        joined(&lock(&self.shared).units)
    }

    /// The base language shown, empty while detecting.
    pub fn language(&self) -> String {
        lock(&self.shared).language.clone()
    }

    pub fn automatic(&self) -> bool {
        self.automatic
    }

    /// `Recognizer::variant`: the shown language's variant code.
    pub fn variant(&self) -> String {
        let s = lock(&self.shared);
        s.route
            .as_ref()
            .and_then(|r| {
                let i = r.bases.iter().position(|b| *b == s.language)?;
                r.codes.get(i).cloned()
            })
            .unwrap_or_default()
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        lock(&self.shared).closed = true;
        self.shared.1.notify_all();
    }
}

/// `startRoute`: the words of the piece go, the worker starts over.
fn new_piece(s: &mut Shared) {
    s.generation += 1;
    s.units.clear();
    s.committed = 0;
}

/// The units' text (`rebuild`).
pub fn joined(units: &[Unit]) -> String {
    let mut text = String::new();
    for unit in units {
        if !text.is_empty() && !unit.join {
            text.push(' ');
        }
        text.push_str(&unit.text);
    }
    text
}

/// What a recognition piece runs on (the model's session or the demo's).
trait Recognition {
    fn push(&mut self, samples: &[f32]) -> Vec<LiveEvent>;
    fn finish(&mut self) -> Vec<LiveEvent>;
}

impl Recognition for tdr_speech::LiveSession<'_> {
    fn push(&mut self, samples: &[f32]) -> Vec<LiveEvent> {
        tdr_speech::LiveSession::push(self, samples)
    }
    fn finish(&mut self) -> Vec<LiveEvent> {
        tdr_speech::LiveSession::finish(self)
    }
}

/// `Recognizer::Work`.
fn work(pair: Pair) {
    let demo = crate::speech::demo();
    let mut engine: Option<(String, Arc<tdr_speech::Engine>)> = None;
    loop {
        let (generation, route, from) = {
            let mut s = lock(&pair);
            loop {
                if s.closed {
                    return;
                }
                if s.locked
                    && !s.finished
                    && s.state == State::Listening
                    && let Some(route) = s.route.clone()
                {
                    break (s.generation, route, s.from);
                }
                s = pair.1.wait(s).unwrap_or_else(|e| e.into_inner());
            }
        };
        if demo {
            let mut fake = DemoRecognition::default();
            run(&pair, generation, from, &mut fake);
            continue;
        }
        if engine.as_ref().is_none_or(|(key, _)| *key != route.key) {
            engine = None;
            match crate::speech::live_engine(&route.key) {
                Some(loaded) => engine = Some((route.key.clone(), loaded)),
                None => {
                    // `failed`.
                    let mut s = lock(&pair);
                    if s.generation == generation {
                        s.state = State::Unavailable;
                        crate::repaint::after_ms(0);
                    }
                    continue;
                }
            }
        }
        let Some((_, loaded)) = &engine else {
            continue;
        };
        let codes: Vec<&str> = route.codes.iter().map(String::as_str).collect();
        let mut session = loaded.live(&codes);
        run(&pair, generation, from, &mut session);
    }
}

/// One piece: pushes the samples as they come until the generation changes
/// or the recording pauses (then everything is committed).
fn run(pair: &Pair, generation: u64, from: usize, session: &mut dyn Recognition) {
    let mut cursor = from;
    let mut pcm = Vec::new();
    loop {
        let finish = {
            let mut s = lock(pair);
            loop {
                if s.closed || s.generation != generation {
                    return;
                }
                if cursor < s.samples.len() {
                    let till = s.samples.len().min(cursor + MAX_PUSH);
                    pcm.clear();
                    pcm.extend_from_slice(&s.samples[cursor..till]);
                    break false;
                }
                if s.ended {
                    break true;
                }
                s = pair
                    .1
                    .wait_timeout(s, IDLE_WAIT)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        };
        if finish {
            let events = session.finish();
            apply(pair, generation, events, true);
            return;
        }
        let events = session.push(&pcm);
        cursor += pcm.len();
        if !events.is_empty() {
            apply(pair, generation, events, false);
        }
    }
}

/// `received` + `apply` + `changed`.
fn apply(pair: &Pair, generation: u64, events: Vec<LiveEvent>, finished: bool) {
    let mut s = lock(pair);
    if s.generation != generation {
        return;
    }
    for event in events {
        match event {
            LiveEvent::Commit(words) => {
                let at = s.committed;
                let count = words.len();
                s.units.splice(at..at, words.into_iter().map(Unit::from));
                s.committed += count;
            }
            LiveEvent::Partial(words) => {
                let committed = s.committed;
                s.units.truncate(committed);
                s.units.extend(words.into_iter().map(Unit::from));
            }
            LiveEvent::Language(code) => {
                let base = tdr_speech::rules::base_language(&code);
                if !base.is_empty() {
                    s.language = base;
                }
            }
        }
    }
    if finished {
        let committed = s.committed;
        s.units.truncate(committed);
        s.finished = true;
    }
    if s.language.is_empty()
        && !s.units.is_empty()
        && let Some(first) = s.route.as_ref().and_then(|r| r.bases.first())
    {
        s.language = first.clone();
    }
    drop(s);
    crate::repaint::after_ms(0);
}

/// The demo's words: one about every 300 ms of sound, the open sentence as
/// partial words, committed at its end.
#[derive(Default)]
struct DemoRecognition {
    heard: usize,
    next: usize,
    open: Vec<Word>,
}

const DEMO_TEXT: &str = "Hi! I'm recording this voice message to check how live \
transcription works while I speak. The words appear right here, above the \
record bar, as soon as they are heard. When I pause, everything I said \
stays, and I can send it as a text message instead.";

impl DemoRecognition {
    fn word(&mut self) -> Word {
        let words: Vec<&str> = DEMO_TEXT.split_whitespace().collect();
        let text = words[self.next % words.len()].to_string();
        self.next += 1;
        let at = self.heard as f64 / RATE as f64;
        Word {
            text,
            start: at - 0.3,
            end: at,
            join: false,
        }
    }
}

impl Recognition for DemoRecognition {
    fn push(&mut self, samples: &[f32]) -> Vec<LiveEvent> {
        const EACH: usize = RATE * 3 / 10;
        let before = self.heard / EACH;
        self.heard += samples.len();
        let loud = samples.iter().any(|s| s.abs() > 0.05);
        let mut events = Vec::new();
        if !loud {
            return events;
        }
        for _ in before..self.heard / EACH {
            let word = self.word();
            let ends = word.text.ends_with(['.', '!', '?']);
            self.open.push(word);
            if ends {
                events.push(LiveEvent::Commit(std::mem::take(&mut self.open)));
            }
        }
        events.push(LiveEvent::Partial(self.open.clone()));
        events
    }

    fn finish(&mut self) -> Vec<LiveEvent> {
        vec![LiveEvent::Commit(std::mem::take(&mut self.open))]
    }
}
