//! Live text while recording a voice message (tdesktop's `Speech::Recognizer`):
//! the recording's samples (48 kHz, from `record::Capture`'s tap) are brought
//! to 16 kHz (`tdr_speech::Decimator`) and kept from the start; once the
//! recording is locked a worker runs tinyasr's streaming session over them,
//! from where the current piece started (`resume` after a pause starts a new
//! piece). Words are published as units (committed first, then the partial
//! ones); the UI reads them each frame. A pause finishes the piece: every
//! word becomes final.
//!
//! Without chosen languages the route starts from the remembered language
//! and the language identifier (tinylid) is asked every 700 ms while the
//! speech grows (`LiveCheckDue`); a sure answer moves recognition to that
//! language's route (the piece starts over) and is remembered. A pause asks
//! it once more (`settle`) before the piece is finished. The worker runs the
//! checks between pushes, as tdesktop's does. The demo makes its words up
//! (it never hears the user).

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tdr_speech::routing;
use tdr_speech::{Identifier, LiveEvent, Word};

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
/// `kCheckPeriod`.
const CHECK_PERIOD: Duration = Duration::from_millis(700);
/// `kCheckSamples`: half a second more to check again.
const CHECK_SAMPLES: usize = RATE / 2;
/// `kIdentifierWindowMs`: no checks after 30 s of speech answered.
const IDENTIFIER_WINDOW_MS: usize = 30 * 1000;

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
    /// 48 kHz to 16 kHz (`swr`).
    decimator: tdr_speech::Decimator,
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
    /// No language chosen: the identifier is asked.
    automatic: bool,
    /// The chosen languages count (until "Auto-Detect" is picked).
    with_enabled: bool,
    identifier: Option<Arc<Identifier>>,
    labels: Vec<String>,
    identifying: bool,
    /// A language was sure once (`_confirmed`).
    confirmed: bool,
    speech_ms: usize,
    answered_ms: usize,
    checked_size: usize,
    /// When the check timer fires next (`_checkTimer`), while it runs.
    next_tick: Option<Instant>,
    /// The final check was done (or isn't needed): the piece may finish.
    decided: bool,
}

type Pair = Arc<(Mutex<Shared>, Condvar)>;

fn lock(pair: &Pair) -> MutexGuard<'_, Shared> {
    pair.0.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Live {
    shared: Pair,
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
        let live = Live {
            shared: Arc::new((
                Mutex::new(Shared {
                    samples: Vec::new(),
                    decimator: tdr_speech::Decimator::new(DOWN),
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
                    automatic,
                    with_enabled: true,
                    identifier: None,
                    labels: Vec::new(),
                    identifying: false,
                    confirmed: false,
                    speech_ms: 0,
                    answered_ms: 0,
                    checked_size: 0,
                    next_tick: None,
                    decided: false,
                }),
                Condvar::new(),
            )),
            worker: false,
        };
        if automatic && state == State::Listening {
            live.acquire_identifier();
        }
        live
    }

    /// `acquireIdentifier`: loads (or downloads) tinylid on its own thread.
    fn acquire_identifier(&self) {
        {
            let mut s = lock(&self.shared);
            if s.identifier.is_some() || s.identifying || crate::speech::demo() {
                return;
            }
            s.identifying = true;
        }
        let weak = Arc::downgrade(&self.shared);
        let _ = std::thread::Builder::new()
            .name("live language".into())
            .spawn(move || {
                let model = crate::speech::live_identifier();
                let Some(pair) = weak.upgrade() else {
                    return;
                };
                let mut s = lock(&pair);
                s.identifying = false;
                if let Some(model) = model {
                    s.labels = model.labels();
                    s.identifier = Some(model);
                }
                drop(s);
                pair.1.notify_all();
            });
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
            let converted = s.decimator.push(samples);
            let room = MAX_SAMPLES - s.samples.len();
            s.samples.extend(converted.into_iter().take(room));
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
            if s.automatic {
                s.next_tick = Some(Instant::now() + CHECK_PERIOD);
            }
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
        // `seal`: the resampler's last samples.
        if !s.closed {
            let converted = s.decimator.flush();
            let room = MAX_SAMPLES.saturating_sub(s.samples.len());
            s.samples.extend(converted.into_iter().take(room));
        }
        s.ended = true;
        s.next_tick = None;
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
            s.decimator = tdr_speech::Decimator::new(DOWN);
            s.ended = false;
            s.decided = false;
            s.finished = false;
            s.from = s.samples.len();
            if s.automatic {
                s.next_tick = Some(Instant::now() + CHECK_PERIOD);
            }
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
        let mut s = lock(&self.shared);
        if !s.locked || s.ended {
            return;
        }
        s.automatic = false;
        s.next_tick = None;
        s.route = Some(route);
        s.language = base.to_string();
        s.state = State::Listening;
        new_piece(&mut s);
        drop(s);
        self.shared.1.notify_one();
    }

    /// `Recognizer::detect`: the identifier picks the language from now on
    /// (the route stays until it is sure of another).
    pub fn detect(&mut self) {
        {
            let mut s = lock(&self.shared);
            if !s.locked || s.ended || s.automatic {
                return;
            }
            s.automatic = true;
            s.with_enabled = false;
            s.confirmed = false;
            s.checked_size = 0;
            s.speech_ms = 0;
            s.answered_ms = 0;
            s.next_tick = Some(Instant::now() + CHECK_PERIOD);
        }
        self.acquire_identifier();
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
        lock(&self.shared).automatic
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

/// A language check asked for (`Check`).
struct CheckRequest {
    model: Arc<Identifier>,
    labels: Vec<String>,
    route: crate::speech::LiveRoute,
    with_enabled: bool,
    speech_ms: usize,
    answered_ms: usize,
    final_check: bool,
    snapshot: Vec<f32>,
}

/// What the worker does next.
enum Step {
    Push,
    Check(Box<CheckRequest>),
    Finish,
}

/// `tick`: time for a live check with enough new samples.
fn tick_due(s: &mut Shared) -> bool {
    let Some(at) = s.next_tick else {
        return false;
    };
    let now = Instant::now();
    if now < at {
        return false;
    }
    s.next_tick = Some(now + CHECK_PERIOD);
    if !s.automatic
        || s.identifier.is_none()
        || s.state == State::Unavailable
        || s.answered_ms >= IDENTIFIER_WINDOW_MS
        || s.samples.len() < s.checked_size + CHECK_SAMPLES
    {
        return false;
    }
    s.checked_size = s.samples.len();
    true
}

fn check_request(s: &Shared, final_check: bool) -> Option<Box<CheckRequest>> {
    Some(Box::new(CheckRequest {
        model: s.identifier.clone()?,
        labels: s.labels.clone(),
        route: s.route.clone()?,
        with_enabled: s.with_enabled,
        speech_ms: s.speech_ms,
        answered_ms: s.answered_ms,
        final_check,
        snapshot: s.samples.clone(),
    }))
}

/// One piece: pushes the samples as they come until the generation changes
/// or the recording pauses (then everything is committed); the language
/// checks run in between.
fn run(pair: &Pair, generation: u64, from: usize, session: &mut dyn Recognition) {
    let mut cursor = from;
    let mut pcm = Vec::new();
    loop {
        let step = {
            let mut s = lock(pair);
            loop {
                if s.closed || s.generation != generation {
                    return;
                }
                if !s.ended
                    && tick_due(&mut s)
                    && let Some(request) = check_request(&s, false)
                {
                    break Step::Check(request);
                }
                if cursor < s.samples.len() {
                    let till = s.samples.len().min(cursor + MAX_PUSH);
                    pcm.clear();
                    pcm.extend_from_slice(&s.samples[cursor..till]);
                    break Step::Push;
                }
                if s.ended {
                    // `finalize`: an automatic piece asks the identifier once
                    // more, waiting for it while it loads.
                    if !s.decided {
                        if !s.automatic || s.confirmed || s.state == State::Unavailable {
                            s.decided = true;
                        } else if s.identifying {
                            s = pair.1.wait(s).unwrap_or_else(|e| e.into_inner());
                            continue;
                        } else if let Some(request) = check_request(&s, true) {
                            s.decided = true;
                            break Step::Check(request);
                        } else {
                            s.decided = true;
                        }
                    }
                    break Step::Finish;
                }
                s = pair
                    .1
                    .wait_timeout(s, IDLE_WAIT)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        };
        match step {
            Step::Push => {
                let events = session.push(&pcm);
                cursor += pcm.len();
                if !events.is_empty() {
                    apply(pair, generation, events, false);
                }
            }
            Step::Check(request) => identify(pair, generation, *request),
            Step::Finish => {
                let events = session.finish();
                apply(pair, generation, events, true);
                return;
            }
        }
    }
}

/// The check on the worker, then `identified` (`confirm` or `settle`).
fn identify(pair: &Pair, generation: u64, request: CheckRequest) {
    let ints: Vec<i16> = request
        .snapshot
        .iter()
        .map(|s| (s * 32768.).clamp(-32768., 32767.) as i16)
        .collect();
    let speech = routing::speech_only(&ints);
    let speech_ms = speech.len() / (RATE / 1000);
    let due = if request.final_check {
        routing::final_check_due(speech_ms)
    } else {
        routing::live_check_due(speech_ms, request.speech_ms, request.answered_ms)
    };
    let probabilities = if due {
        let languages =
            crate::speech::live_languages(&request.route, &request.labels, request.with_enabled);
        request.model.identify_speech(&speech, &languages)
    } else {
        Vec::new()
    };
    let labels = &request.labels;
    // The route the answer leads to, found before taking the lock.
    let (verdict, route) = if request.final_check {
        let verdict = routing::final_verdict(labels, &probabilities, speech_ms);
        let route = if verdict.sure {
            crate::speech::live_route_for(&request.route, &verdict.language, request.with_enabled)
        } else if !probabilities.is_empty() {
            crate::speech::live_route_among(
                &request.route,
                labels,
                &probabilities,
                request.with_enabled,
            )
        } else {
            None
        };
        (verdict, route)
    } else if probabilities.is_empty() {
        (routing::Verdict::default(), None)
    } else {
        let verdict = routing::live_verdict(labels, &probabilities, speech_ms);
        let route = verdict.sure.then(|| {
            crate::speech::live_route_for(&request.route, &verdict.language, request.with_enabled)
        });
        (verdict, route.flatten())
    };
    let mut remember = false;
    {
        let mut s = lock(pair);
        // A live answer after the pause is late (`final != _stopped`).
        if s.generation != generation || s.closed || s.ended != request.final_check {
            return;
        }
        if request.final_check {
            // `settle`.
            if s.state != State::Unavailable
                && let Some(route) = route
            {
                remember = verdict.sure;
                let shown = if verdict.sure {
                    verdict.language.clone()
                } else {
                    String::new()
                };
                follow(&mut s, route, shown);
            }
        } else {
            s.speech_ms = speech_ms;
            if !probabilities.is_empty() {
                s.answered_ms = speech_ms;
                // `confirm`.
                if verdict.sure
                    && s.state != State::Unavailable
                    && let Some(route) = route
                    && (same_route(&route, &request.route)
                        || routing::switch_allowed(&verdict, s.confirmed))
                {
                    s.confirmed = true;
                    remember = true;
                    follow(&mut s, route, verdict.language.clone());
                }
            }
        }
    }
    pair.1.notify_all();
    if remember {
        crate::speech::set_remembered_language(&verdict.language);
    }
    crate::repaint::after_ms(0);
}

fn same_route(a: &crate::speech::LiveRoute, b: &crate::speech::LiveRoute) -> bool {
    a.key == b.key && a.bases == b.bases
}

/// `follow`: another route starts the piece over, the same one only shows
/// the language.
fn follow(s: &mut Shared, route: crate::speech::LiveRoute, shown: String) {
    let changed = s.route.as_ref().is_none_or(|r| !same_route(r, &route));
    if changed {
        s.route = Some(route);
        s.language = shown;
        s.state = State::Listening;
        new_piece(s);
    } else if !shown.is_empty() {
        s.language = shown;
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
