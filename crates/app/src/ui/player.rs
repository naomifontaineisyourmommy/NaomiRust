//! Playing voice messages and music (`Media::Player::Instance`, the playing part of
//! `HistoryView::Document`): play and pause in the bubble and in the lists, the waveform
//! with seeking by it, the blobs around the button, "listened", what plays next. A message
//! to be played once plays in its own layer (`once`); the bar over the chat is in `bar`,
//! what opens from it in `drops`, the songs' list in `panel`, round videos in `round` and
//! `float`, their pictures in `pictures`.
//!
//! What plays outlives the window's view: another account's view takes it over
//! (`player_take`, `player_adopt`), with the account it is from.

mod bar;
mod drops;
mod float;
mod once;
mod panel;
mod pictures;
mod round;
mod system;

pub(super) use once::{burning, flame};

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, CursorStyle, DispatchPhase, HitboxBehavior, InteractiveElement,
    IntoElement, MouseButton, Pixels, StatefulInteractiveElement, Styled, Window, canvas, div,
};
use resvg::tiny_skia::{FillRule, Paint, Pixmap, Transform};
use tdr_audio::{Options, Player};
use tdr_data::media::{DocKind, DocRef};
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;
use tokio::sync::mpsc;

use super::layers::LayerBox;
use super::media_list::MediaRow;
use super::record_bar::{Blob, Blobs, sk_color};
use super::scrolling::Area;
use super::{Fade, MainView};
use crate::bridge::player::{Answer, Page, Place, Request};
use crate::bridge::{Command, MessageItem, Update};
use crate::player::both::{Both, State};
use crate::player::{
    Go, Kind, Queue, Repeat, Track, document, played_text, positions, settings, speed_changes,
};
use crate::scale;
use crate::stream::StreamFile;

/// The bubble is drawn again this often while it plays (milliseconds): in an active
/// window the blobs move too.
const FRAME_MS: u64 = 33;
const INACTIVE_FRAME_MS: u64 = 200;
/// `kVoiceBlob*`, `msgVoicePlayback*Blob*Radius`.
const BLOB_ALPHA: f32 = 0.25;
const BLOB_MAX_SPEED: f32 = 2.5;
const BLOB_IDLE: f32 = 0.45;
const BLOB_MAX_RADIUS: f32 = 29.;
/// `kSuppressRatioSong`, `kFadeDuration`.
const BESIDE: f32 = 0.05;
const BESIDE_FADE: Duration = Duration::from_millis(500);
/// A song and a voice message pause what else sounds, but not each other.
const PLAYER_GROUP: u32 = 1;
/// The place in a long track is kept this often.
const KEEP_EVERY: Duration = Duration::from_secs(10);
/// `kScrollToVoiceAfterScrolledMs`.
const AFTER_SCROLLED: Duration = Duration::from_secs(1);

/// What the player shows over everything.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PlayerLayer {
    /// A message that can be played once (`ChatHelpers::ShowTTLMediaLayerWidget`).
    Once,
}

type Wake = Arc<Mutex<Option<mpsc::UnboundedSender<()>>>>;

#[derive(Default)]
pub(crate) struct PlayerUi {
    /// The account of the view.
    account: u32,
    voice: Option<Playing>,
    song: Option<Playing>,
    /// The song goes on when the voice message ends (`resumeOnVoiceEnd`).
    resume_song: bool,
    /// The one that sounded last.
    last: Option<Kind>,
    /// How loud a song is beside a voice message (`_suppressVolumeSong`).
    beside: Option<Fade>,
    beside_heard: f32,
    /// The layer of a message played once stays while it fades out.
    once: Option<once::Once>,
    bar: bar::Bar,
    rounds: round::Rounds,
    float: float::Float,
    system: system::System,
    /// When the places of long tracks were kept last.
    kept: Option<Instant>,
    /// Wakes the view the player is in now.
    wake: Wake,
}

impl PlayerUi {
    fn beside(&self) -> f32 {
        self.beside.as_ref().map_or(1., Fade::value)
    }
}

/// Where a row of songs or voice messages is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum List {
    Chat {
        peer: PeerKey,
        root: Option<i32>,
    },
    /// The songs kept in a profile.
    Profile(PeerKey),
}

impl List {
    fn peer(self) -> PeerKey {
        match self {
            List::Chat { peer, .. } | List::Profile(peer) => peer,
        }
    }
}

/// Whose the played is. The account may go while it plays: its thread isn't held.
#[derive(Clone)]
struct Origin {
    account: u32,
    commands: mpsc::WeakUnboundedSender<Command>,
    list: List,
}

impl Origin {
    fn send(&self, command: Command) {
        if let Some(commands) = self.commands.upgrade() {
            let _ = commands.send(command);
        }
    }
}

/// The song or the voice message played now (`Instance::Data`).
struct Playing {
    origin: Origin,
    kind: Kind,
    track: Track,
    queue: Queue,
    sound: Sound,
    /// Of a round video.
    pictures: Option<Rc<RefCell<pictures::Pictures>>>,
    /// The place in the waveform under the mouse, and the one it holds, 0..1.
    hover: Option<f32>,
    seeking: Option<f32>,
    /// The waveform was painted since the last frame began.
    painted: Rc<Cell<bool>>,
    blobs: Rc<RefCell<VoiceBlobs>>,
    /// Its end was seen.
    finished: bool,
    /// Faster while the speed's button is held (`SpeedController::startSpeedBoost`).
    boost: Option<f64>,
    /// The one to go to isn't known yet: whether it is the next one.
    waiting: Option<bool>,
}

enum Sound {
    /// Its file was asked for.
    Asked {
        from: f64,
        paused: bool,
        /// `tdr_audio::lone_starts` of then: a video that began meanwhile isn't interrupted.
        since: u64,
    },
    Playing {
        player: Player,
        file: Arc<StreamFile>,
    },
}

impl Playing {
    fn is(&self, account: u32, (peer, id): (PeerKey, i32), doc: i64) -> bool {
        self.origin.account == account
            && self.origin.list.peer() == peer
            && self.track.id == id
            && self.track.doc.id == doc
    }

    fn paused(&self) -> bool {
        match &self.sound {
            Sound::Asked { paused, .. } => *paused,
            Sound::Playing { player, .. } => player.paused(),
        }
    }

    /// Played to the end (`IsStopped`).
    fn stopped(&self) -> bool {
        matches!(&self.sound, Sound::Playing { player, .. } if player.ended())
    }

    fn runs(&self) -> bool {
        !self.paused() && !self.stopped()
    }

    /// The position and the length, seconds.
    fn times(&self) -> (f64, f64) {
        let stated = self.track.doc.duration.max(0.);
        match &self.sound {
            Sound::Asked { from, .. } => (*from, stated),
            Sound::Playing { player, .. } => {
                let length = player.duration().map_or(stated, |d| d.as_secs_f64());
                (player.position().as_secs_f64().min(length), length)
            }
        }
    }

    /// The played part, 0..1.
    fn progress(&self) -> f32 {
        let (position, length) = self.times();
        self.seeking.unwrap_or(if length > 0. {
            (position / length).clamp(0., 1.) as f32
        } else {
            0.
        })
    }

    fn set_paused(&mut self, pause: bool) {
        if !pause {
            self.finished = false;
            self.waiting = None;
        }
        match &mut self.sound {
            Sound::Asked { paused, since, .. } => {
                *paused = pause;
                *since = tdr_audio::lone_starts();
            }
            Sound::Playing { player, .. } if pause => player.pause(),
            Sound::Playing { player, .. } => player.play(),
        }
    }

    fn seek(&mut self, part: f32) {
        let target = f64::from(part) * self.times().1;
        self.finished = false;
        match &mut self.sound {
            Sound::Asked { from, .. } => *from = target,
            Sound::Playing { player, .. } => player.seek(Duration::from_secs_f64(target)),
        }
    }

    fn state(&self) -> State {
        if self.stopped() {
            State::Stopped
        } else if self.paused() {
            State::Paused
        } else {
            State::Runs
        }
    }

    /// (`ComputeVolume`: voice messages go by the same volume.)
    fn volume(&self, beside: f32) -> f64 {
        let volume = settings::volume();
        f64::from(match self.kind {
            Kind::Song => volume * beside,
            Kind::Voice => volume,
        })
    }

    fn speed(&self) -> f64 {
        if speed_changes(&self.track.doc) {
            (self.boost).unwrap_or_else(|| settings::speed(self.kind))
        } else {
            1.
        }
    }

    /// The player's threads wake the view it is in by then.
    fn options(&self, (from, paused): (f64, bool), wake: Wake, beside: f32) -> Options {
        Options {
            from: Duration::from_secs_f64(from.max(0.)),
            paused,
            volume: self.volume(beside),
            group: PLAYER_GROUP,
            speed: self.speed(),
            on_change: Some(Box::new(move || {
                let view = wake.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(view) = &*view {
                    let _ = view.send(());
                }
            })),
            ..Options::default()
        }
    }

    /// A long track goes on from here when it is played again.
    fn keep_position(&self) {
        let key = (self.origin.account, self.track.doc.id);
        positions::keep(key, self.times(), self.stopped());
    }

    fn ask_file(&self) {
        let (doc, id) = (&self.track.doc, self.track.id);
        self.origin.send(Command::StreamVideo {
            loc: doc.file(),
            origin: (id > 0).then(|| (self.origin.list.peer(), id)),
            size: doc.size.max(0) as usize,
        });
    }

    /// Until something of a song's look changes: its time, or the line of the bar
    /// `width` device pixels wide.
    fn next_change(&self, width: f32) -> u64 {
        let (position, length) = self.times();
        let speed = self.speed();
        let second = (1. - position.fract()).max(0.) / speed;
        let step = length / f64::from(width.max(1.)) / speed;
        ((second.min(step) * 1000.) as u64 + 5).clamp(FRAME_MS, 1000)
    }
}

/// How the bubble of the message played now looks.
pub(super) struct Heard {
    /// The played part, 0..1.
    pub progress: f32,
    pub hover: Option<f32>,
    /// `ShowPauseIcon`.
    pub pause: bool,
    /// "0:03 / 0:12".
    pub status: String,
}

/// The blobs around the button (`VoicePlaybackBlobs`).
struct VoiceBlobs {
    blobs: Blobs,
    at: Instant,
}

impl VoiceBlobs {
    fn new() -> Self {
        let blob = |n, min_scale, min_r, max_r| {
            let mut blob = Blob::new(n, min_scale, min_r, max_r);
            blob.max_speed = BLOB_MAX_SPEED;
            blob
        };
        let blobs = [blob(6, 0.88, 25., 28.), blob(8, 0.85, 26., BLOB_MAX_RADIUS)];
        Self {
            blobs: Blobs::of(1., blobs),
            at: Instant::now(),
        }
    }

    fn step(&mut self, level: f32, moving: bool) {
        let passed = self.at.elapsed();
        self.at = Instant::now();
        self.blobs.set_level(level);
        if moving {
            self.blobs.update(passed.as_secs_f32() * 1000.);
        }
    }

    /// Around the middle of `bounds`.
    fn paint(&self, bounds: Bounds<Pixels>, color: Color, window: &mut Window) {
        let radius = BLOB_MAX_RADIUS + 1.;
        let side = scale::device(radius * 2.).max(1.) as u32;
        let Some(mut pixmap) = Pixmap::new(side, side) else {
            return;
        };
        let s = scale::get();
        let middle = Transform::from_scale(s, s).post_translate(side as f32 / 2., side as f32 / 2.);
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        paint.set_color(sk_color(color, BLOB_ALPHA));
        for blob in &self.blobs.blobs {
            if let Some(path) = blob.path(1.) {
                pixmap.fill_path(&path, &paint, FillRule::Winding, middle, None);
            }
        }
        let factor = window.scale_factor();
        let center = bounds.center();
        let corner = |v: Pixels| (f32::from(v) * factor - side as f32 / 2.).round();
        let origin = (corner(center.x), corner(center.y));
        crate::vector::paint_animated("voice-blobs", origin, &pixmap, window);
    }
}

/// How loud the waveform is around the place played (`paintPlaybackBlobs`).
fn blobs_level(waveform: &[u8], progress: f32) -> f32 {
    let max = waveform.iter().copied().max().unwrap_or(0).max(1);
    let loudness = waveform.len().checked_sub(1).map_or(0., |last| {
        let center = ((progress.clamp(0., 1.) * waveform.len() as f32) as usize).min(last);
        let around = &waveform[center.saturating_sub(1)..=(center + 1).min(last)];
        let peak = around.iter().copied().max().unwrap_or(0);
        (f32::from(peak) / f32::from(max)).sqrt()
    });
    BLOB_IDLE + (1. - BLOB_IDLE) * loudness
}

impl MainView {
    /// The song or the voice message, when it is the one played now.
    fn playing_of(&self, key: (PeerKey, i32), doc: i64) -> Option<&Playing> {
        let player = &self.player;
        [&player.voice, &player.song]
            .into_iter()
            .flatten()
            .find(|p| p.is(player.account, key, doc))
    }

    fn slot(&mut self, kind: Kind) -> &mut Option<Playing> {
        match kind {
            Kind::Voice => &mut self.player.voice,
            Kind::Song => &mut self.player.song,
        }
    }

    /// It is the one played now: how it looks. It is drawn again in time.
    pub(super) fn heard(&self, key: (PeerKey, i32), doc: i64) -> Option<Heard> {
        self.heard_in(self.playing_of(key, doc)?)
    }

    fn heard_in(&self, playing: &Playing) -> Option<Heard> {
        // A song that ended looks as any other.
        if playing.stopped() && playing.waiting.is_none() {
            return None;
        }
        let (position, length) = playing.times();
        // The time under the mouse stands in place of the one played.
        let held = playing.seeking.or(playing.hover);
        let shown = held.map_or(position, |at| f64::from(at) * length);
        if playing.runs() {
            crate::repaint::always_after_ms(match playing.kind {
                Kind::Song => playing.next_change(1.),
                Kind::Voice if self.window_active => FRAME_MS,
                Kind::Voice => INACTIVE_FRAME_MS,
            });
        }
        Some(Heard {
            progress: playing.progress(),
            hover: playing.hover.filter(|_| playing.seeking.is_none()),
            pause: playing.runs() || playing.seeking.is_some(),
            status: played_text(shown, length),
        })
    }

    /// The blobs under the round button `side` wide at `(x, y)` of the bubble.
    pub(super) fn voice_blobs(
        &self,
        key: (PeerKey, i32),
        doc: &DocRef,
        (x, y, side): (f32, f32, f32),
        color: Color,
    ) -> Option<AnyElement> {
        let voice = self.playing_of(key, doc.id)?;
        let level = blobs_level(&doc.waveform, voice.progress());
        let moving = voice.runs() && self.window_active;
        let blobs = voice.blobs.clone();
        Some(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let mut blobs = blobs.borrow_mut();
                    blobs.step(level, moving);
                    blobs.paint(bounds, color, window);
                },
            )
            .absolute()
            .left(gpui::px(x))
            .top(gpui::px(y))
            .size(gpui::px(side))
            .into_any_element(),
        )
    }

    /// A click plays a song or a voice message (`_openl`): over `(w, h)` of its bubble.
    pub(super) fn voice_click(
        &self,
        key: (PeerKey, i32),
        doc: &DocRef,
        (w, h): (f32, f32),
    ) -> Option<AnyElement> {
        if key.1 <= 0 {
            return None;
        }
        let (me, doc) = (self.me.clone(), Arc::new(doc.clone()));
        Some(
            div()
                .id(gpui::SharedString::from(format!(
                    "voice-{}-{}",
                    key.1, doc.id
                )))
                .absolute()
                .top_0()
                .left_0()
                .w(gpui::px(w))
                .h(gpui::px(h))
                .cursor_pointer()
                .on_click(move |e, _, cx| {
                    // A drag over it selects messages.
                    if let gpui::ClickEvent::Mouse(m) = e
                        && (m.down.position - m.up.position).magnitude() > 4.
                    {
                        return;
                    }
                    let _ = me.update(cx, |this, cx| {
                        if !this.select.any() {
                            this.play_clicked(key, &doc, cx);
                        }
                    });
                })
                .into_any_element(),
        )
    }

    /// The waveform of the message played now: the mouse over it shows the time there,
    /// a press seeks (`VoiceSeekClickHandler`).
    pub(super) fn voice_seek_zone(
        &self,
        key: (PeerKey, i32),
        doc: &DocRef,
        (x, y, w, h): (f32, f32, f32, f32),
    ) -> Option<AnyElement> {
        let voice = self.playing_of(key, doc.id)?;
        if doc.once || self.select.any() {
            return None;
        }
        let (me, painted) = (self.me.clone(), voice.painted.clone());
        Some(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |bounds, hitbox, window, _| {
                    painted.set(true);
                    window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
                    let part = move |at: gpui::Point<Pixels>| {
                        ((at.x - bounds.left()) / bounds.size.width).clamp(0., 1.)
                    };
                    let (view, over) = (me.clone(), hitbox.clone());
                    window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture {
                            let at = over.is_hovered(window).then(|| part(e.position));
                            let held = part(e.position);
                            let _ = view.update(cx, |this, cx| this.voice_mouse(at, held, cx));
                        }
                    });
                    let (view, over) = (me.clone(), hitbox);
                    window.on_mouse_event(move |e: &gpui::MouseDownEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble
                            && e.button == MouseButton::Left
                            && over.is_hovered(window)
                        {
                            cx.stop_propagation();
                            let at = part(e.position);
                            let _ =
                                view.update(cx, |this, cx| this.seek_start(Kind::Voice, at, cx));
                        }
                    });
                    let view = me;
                    window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                            let _ = view.update(cx, |this, cx| this.seek_end(Kind::Voice, cx));
                        }
                    });
                },
            )
            .absolute()
            .left(gpui::px(x))
            .top(gpui::px(y))
            .w(gpui::px(w))
            .h(gpui::px(h))
            .into_any_element(),
        )
    }

    fn voice_mouse(&mut self, over: Option<f32>, held: f32, cx: &mut Context<Self>) {
        let Some(voice) = &mut self.player.voice else {
            return;
        };
        let seeking = voice.seeking.map(|_| held);
        if voice.hover != over || voice.seeking != seeking {
            voice.hover = over;
            voice.seeking = seeking;
            cx.notify();
        }
    }

    /// `Instance::startSeeking`: silent while the mouse holds it.
    fn seek_start(&mut self, kind: Kind, at: f32, cx: &mut Context<Self>) {
        self.pause(kind, true);
        if let Some(playing) = self.slot(kind) {
            playing.seeking = Some(at);
            cx.notify();
        }
    }

    /// `Instance::finishSeeking`: it plays from there, even when it was paused.
    fn seek_end(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let Some(playing) = self.slot(kind) else {
            return;
        };
        let Some(at) = playing.seeking.take() else {
            return;
        };
        playing.seek(at);
        self.pause(kind, false);
        cx.notify();
    }

    /// The song and the voice message as they are now.
    fn both(&self) -> Both {
        let state = |p: &Option<Playing>| p.as_ref().map_or(State::Gone, Playing::state);
        Both {
            separate: crate::app_settings::separate_players(),
            voice: state(&self.player.voice),
            song: state(&self.player.song),
            resume: self.player.resume_song,
            last: self.player.last.unwrap_or(Kind::Song),
        }
    }

    /// Changes who sounds. What starts anew is left to `start`.
    fn turn(&mut self, starts: Option<Kind>, change: impl FnOnce(&mut Both)) {
        let was = self.both();
        let mut both = was;
        change(&mut both);
        for kind in [Kind::Voice, Kind::Song] {
            let (from, to) = (was.of(kind), both.of(kind));
            if from == to || starts == Some(kind) {
                continue;
            }
            let slot = self.slot(kind);
            if let (State::Gone | State::Paused, Some(playing)) = (to, &*slot) {
                playing.keep_position();
            }
            match to {
                State::Gone => *slot = None,
                State::Paused | State::Runs => {
                    if let Some(playing) = slot {
                        playing.set_paused(to == State::Paused);
                    }
                }
                State::Stopped => {}
            }
        }
        self.player.resume_song = both.resume;
        self.player.last = Some(both.last);
        if was.song != State::Gone && both.song == State::Gone {
            self.panel_changed();
        }
    }

    fn pause(&mut self, kind: Kind, pause: bool) {
        self.turn(None, |both| {
            if pause {
                both.pause(kind);
            } else {
                both.play(kind);
            }
        });
    }

    /// `Instance::playPause(type)`.
    fn play_pause(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let runs = self.slot(kind).as_ref().is_some_and(Playing::runs);
        self.pause(kind, runs);
        cx.notify();
    }

    /// The voice message is over: the song may go on.
    fn voice_stopped(&mut self) {
        self.turn(None, |both| both.over(Kind::Voice));
    }

    /// The bar with `kind` in it is closed.
    fn player_close(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.turn(None, |both| both.close(kind));
        cx.notify();
    }

    /// Our setting was changed.
    pub(super) fn separate_players(&mut self, separate: bool) {
        self.turn(None, |both| both.switch(separate));
        crate::app_settings::set_separate_players(separate);
        self.player.bar.switched();
    }

    /// Whose voice message it is (`FormatVoiceName`).
    fn voice_from(&self, peer: PeerKey, item: &MessageItem) -> Option<String> {
        if let Some(forwarded) = &item.forwarded {
            return Some(forwarded.name.clone());
        }
        if item.out && item.post.is_none() {
            return Some("You".into());
        }
        let sender = item.sender.as_ref().map(|(name, _)| name.clone());
        sender.or_else(|| self.chat_item(peer).map(|c| c.name.clone()))
    }

    fn track(&self, peer: PeerKey, item: &Arc<MessageItem>, kind: Kind) -> Option<Track> {
        let doc = document(item).filter(|d| Kind::of(d) == Some(kind))?;
        Some(Track {
            id: item.id,
            doc: Arc::new(doc.clone()),
            item: Some(item.clone()),
            from: self.voice_from(peer, item).unwrap_or_default(),
        })
    }

    fn origin(&self, list: List) -> Origin {
        Origin {
            account: self.player.account,
            commands: self.commands.downgrade(),
            list,
        }
    }

    /// What of the row the open chat has.
    fn loaded_tracks(&self, origin: &Origin, kind: Kind) -> Vec<Track> {
        let root = self.thread.as_ref().and_then(|t| t.root);
        let List::Chat { peer, root: of } = origin.list else {
            return Vec::new();
        };
        if origin.account != self.player.account || self.selected != Some(peer) || root != of {
            return Vec::new();
        }
        let items = (self.messages.iter())
            .filter(|m| m.id > 0)
            .filter(|m| document(m).is_some_and(|d| Kind::of(d) == Some(kind)));
        items
            .filter_map(|m| self.track(peer, &Arc::new(m.clone()), kind))
            .collect()
    }

    /// A song or a voice message in the open chat (`Instance::playPause(audioId)`).
    pub(super) fn play_clicked(
        &mut self,
        key: (PeerKey, i32),
        doc: &Arc<DocRef>,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        if self.play_again(self.player.account, key, doc.id, cx) {
            return;
        }
        let (peer, id) = key;
        let item = self.messages.iter().find(|m| m.id == id).cloned();
        let root = self.thread.as_ref().and_then(|t| t.root);
        let item = item.map(Arc::new);
        let from = (item.as_ref()).and_then(|item| self.voice_from(peer, item));
        let track = Track {
            id,
            doc: doc.clone(),
            item,
            from: from.unwrap_or_default(),
        };
        self.start(
            self.origin(List::Chat { peer, root }),
            track,
            Queue::default(),
        );
    }

    /// The one played now is paused or goes on.
    fn play_again(
        &mut self,
        account: u32,
        key: (PeerKey, i32),
        doc: i64,
        cx: &mut Context<Self>,
    ) -> bool {
        for kind in [Kind::Voice, Kind::Song] {
            if (self.slot(kind).as_ref()).is_some_and(|p| p.is(account, key, doc)) {
                self.play_pause(kind, cx);
                return true;
            }
        }
        false
    }

    /// A song or a voice message of a list: a profile's, the search's, the player's own.
    pub(super) fn play_row(&mut self, row: &MediaRow, own: bool, cx: &mut Context<Self>) {
        cx.notify();
        let Some(doc) = row.doc.clone() else {
            return;
        };
        // The player's list may be another account's.
        let account = match &self.player.song {
            Some(song) if own => song.origin.account,
            _ => self.player.account,
        };
        if self.play_again(account, row.key, doc.id, cx) {
            return;
        }
        let (peer, id) = row.key;
        // Another song of the row played now.
        if let Some(song) = &self.player.song
            && song.origin.account == account
            && song.origin.list.peer() == peer
            && let Some(track) = song.queue.get(id).filter(|t| t.doc.id == doc.id)
        {
            let (origin, track) = (song.origin.clone(), track.clone());
            let queue = song.queue.clone();
            self.start(origin, track, queue);
            return;
        }
        if id < 0 {
            let origin = self.origin(List::Profile(peer));
            let mut queue = Queue::default();
            let (tracks, more) = self.profile_tracks(peer);
            queue.set_profile(tracks, more);
            if let Some(track) = queue.get(id).cloned() {
                self.start(origin, track, queue);
            }
            return;
        }
        let item = row.message.clone();
        let from = (item.as_ref()).and_then(|item| self.voice_from(peer, item));
        let track = Track {
            id,
            doc,
            item,
            from: from.unwrap_or_default(),
        };
        let origin = self.origin(List::Chat { peer, root: None });
        self.start(origin, track, Queue::default());
    }

    /// The songs of a profile as they are listed, and whether there are more.
    fn profile_tracks(&self, peer: PeerKey) -> (Vec<Track>, bool) {
        let (rows, more) = self.profile_songs(peer);
        let tracks = rows.into_iter().filter_map(|row| {
            Some(Track {
                id: row.key.1,
                doc: row.doc?,
                item: None,
                from: String::new(),
            })
        });
        (tracks.collect(), more)
    }

    /// More songs of a profile came.
    pub(super) fn player_profile_came(&mut self, peer: PeerKey, cx: &mut Context<Self>) {
        let account = self.player.account;
        let here = (self.player.song.as_ref())
            .is_some_and(|p| p.origin.account == account && p.origin.list == List::Profile(peer));
        if !here {
            return;
        }
        let (tracks, more) = self.profile_tracks(peer);
        let Some(song) = &mut self.player.song else {
            return;
        };
        // The places are by the order: the song may have moved.
        if let Some(track) = tracks.iter().find(|t| t.doc.id == song.track.doc.id) {
            song.track.id = track.id;
        }
        song.queue.set_profile(tracks, more);
        self.queue_grew(Kind::Song, cx);
    }

    fn start(&mut self, origin: Origin, track: Track, mut queue: Queue) {
        let Some(kind) = Kind::of(&track.doc) else {
            return;
        };
        self.turn(Some(kind), |both| both.start(kind));
        if let List::Chat { .. } = origin.list {
            queue.merge(self.loaded_tracks(&origin, kind));
            queue.merge([track.clone()]);
        }
        let (peer, id) = (origin.list.peer(), track.id);
        // `markMediaRead`.
        if kind == Kind::Voice
            && let Some(item) = &track.item
            && !item.out
            && item.media_unread
        {
            origin.send(Command::ReadContents {
                peer,
                ids: vec![id],
            });
            if origin.account == self.player.account
                && self.selected == Some(peer)
                && let Some(m) = self.messages.iter_mut().find(|m| m.id == id)
            {
                m.media_unread = false;
            }
        }
        if let Some(before) = self.slot(kind) {
            before.keep_position();
        }
        let from = positions::of((origin.account, track.doc.id));
        let once = track.item.clone().filter(|_| track.doc.once);
        let playing = Playing {
            origin,
            kind,
            track,
            queue,
            sound: Sound::Asked {
                from,
                paused: false,
                since: tdr_audio::lone_starts(),
            },
            pictures: None,
            hover: None,
            seeking: None,
            painted: Default::default(),
            blobs: Rc::new(RefCell::new(VoiceBlobs::new())),
            finished: false,
            boost: None,
            waiting: None,
        };
        playing.ask_file();
        *self.slot(kind) = Some(playing);
        if let Some(item) = once {
            let place = Place {
                peer,
                root: None,
                id,
            };
            self.player.once = Some(once::Once::new(place, item));
            self.layers.show_layer(LayerBox::Player(PlayerLayer::Once));
        } else {
            self.ask_more(kind);
        }
        self.panel_changed();
    }

    /// `Instance::validatePlaylist`.
    fn ask_more(&mut self, kind: Kind) {
        let account = self.player.account;
        let Some(playing) = self.slot(kind) else {
            return;
        };
        let wants = playing.queue.wants(playing.track.id, settings::rules(kind));
        let origin = playing.origin.clone();
        for (side, id) in wants {
            match origin.list {
                List::Chat { peer, root } => {
                    let place = Place { peer, root, id };
                    let page = Page { place, kind, side };
                    origin.send(Command::Player(Request::More(page)));
                }
                List::Profile(peer) if origin.account == account => {
                    self.ask_more_songs(peer);
                }
                List::Profile(_) => {}
            }
        }
    }

    fn player_answered(&mut self, account: u32, answer: Answer, cx: &mut Context<Self>) {
        let Answer::More(page, list) = answer;
        let Place { peer, root, .. } = page.place;
        let of = List::Chat { peer, root };
        let here = (self.slot(page.kind).as_ref())
            .filter(|p| p.origin.account == account && p.origin.list == of);
        let Some(from) = here.map(|p| p.track.from.clone()) else {
            return;
        };
        let tracks = (list.into_iter().map(Arc::new))
            .filter_map(|item| {
                let mut track = self.track(peer, &item, page.kind)?;
                if track.from.is_empty() {
                    track.from = from.clone();
                }
                Some(track)
            })
            .collect();
        if let Some(playing) = self.slot(page.kind) {
            playing.queue.came(page.side, tracks);
        }
        self.queue_grew(page.kind, cx);
    }

    fn queue_grew(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let waiting = (self.slot(kind).as_mut()).and_then(|p| p.waiting.take());
        if let Some(forward) = waiting {
            self.step(kind, forward, cx);
        }
        self.ask_more(kind);
        self.panel_changed();
        cx.notify();
    }

    /// `Instance::moveInPlaylist`. Nowhere to go: a voice message that ended is over, a
    /// song stays as it is.
    fn step(&mut self, kind: Kind, forward: bool, cx: &mut Context<Self>) {
        cx.notify();
        let Some(mut playing) = self.slot(kind).take() else {
            return;
        };
        // Newer messages may have come since.
        let loaded = self.loaded_tracks(&playing.origin, kind);
        playing.queue.merge(loaded);
        let id = playing.track.id;
        let random = super::record_bar::random().abs();
        let go = (playing.queue).go(id, forward, settings::rules(kind), random);
        let next = match &go {
            Go::To(next) => playing.queue.get(*next).cloned(),
            _ => None,
        };
        if let Some(track) = next {
            playing.keep_position();
            let (peer, to) = (playing.origin.list.peer(), track.id);
            if kind == Kind::Voice && playing.origin.account == self.player.account {
                self.scroll_to_voice((peer, id), to, cx);
            }
            self.start(playing.origin, track, playing.queue);
            return;
        }
        let over = go == Go::End && playing.stopped();
        playing.waiting = (go == Go::Wait).then_some(forward);
        *self.slot(kind) = Some(playing);
        if over {
            self.turn(None, |both| match kind {
                Kind::Voice => both.over(kind),
                Kind::Song => both.songs_ended(),
            });
        } else if go == Go::Wait {
            self.ask_more(kind);
        }
    }

    /// Messages were deleted.
    pub(super) fn player_deleted(&mut self, peer: PeerKey, ids: &[i32]) {
        let account = self.player.account;
        for playing in [&mut self.player.voice, &mut self.player.song]
            .into_iter()
            .flatten()
        {
            if playing.origin.account == account
                && matches!(playing.origin.list, List::Chat { peer: of, .. } if of == peer)
            {
                playing.queue.remove(ids);
            }
        }
        self.panel_changed();
    }

    /// The updates the player waits for, of its own account.
    pub(super) fn player_update(&mut self, update: &Update, cx: &mut Context<Self>) {
        self.player_account_update(self.player.account, update, cx);
    }

    /// The same of any account: also of one that isn't shown.
    pub(crate) fn player_account_update(
        &mut self,
        account: u32,
        update: &Update,
        cx: &mut Context<Self>,
    ) {
        match update {
            Update::Player(answer) => self.player_answered(account, answer.clone(), cx),
            Update::VideoStream { key, file } => self.player_file_came(account, key, file, cx),
            // The file was downloaded another way.
            Update::DocumentState {
                key, loaded: true, ..
            } => {
                for playing in self.players_of(account, key) {
                    if matches!(playing.sound, Sound::Asked { .. }) {
                        playing.ask_file();
                    }
                }
            }
            Update::MediaFailed(key) => {
                let failed: Vec<Kind> =
                    (self.players_of(account, key).iter().map(|p| p.kind)).collect();
                for kind in failed {
                    self.player_failed(kind);
                }
            }
            _ => {}
        }
    }

    fn player_failed(&mut self, kind: Kind) {
        match kind {
            Kind::Voice => self.voice_stopped(),
            Kind::Song => self.turn(None, |both| both.over(Kind::Song)),
        }
    }

    fn players_of(&mut self, account: u32, key: &str) -> Vec<&mut Playing> {
        [&mut self.player.voice, &mut self.player.song]
            .into_iter()
            .flatten()
            .filter(|p| p.origin.account == account && p.track.doc.file().key() == key)
            .collect()
    }

    /// The file is there, or its beginning.
    fn player_file_came(
        &mut self,
        account: u32,
        key: &str,
        file: &Arc<StreamFile>,
        cx: &mut Context<Self>,
    ) {
        let (wake, beside) = (self.player.wake.clone(), self.player.beside());
        for playing in self.players_of(account, key) {
            let Sound::Asked {
                from,
                paused,
                since,
            } = playing.sound
            else {
                continue;
            };
            let paused = paused || since != tdr_audio::lone_starts();
            let options = playing.options((from, paused), wake.clone(), beside);
            playing.show_pictures(file);
            playing.sound = Sound::Playing {
                player: Player::file(file.clone(), options),
                file: file.clone(),
            };
            cx.notify();
        }
    }

    /// The volume or a speed was changed.
    fn player_tuned(&self) {
        for playing in [&self.player.voice, &self.player.song]
            .into_iter()
            .flatten()
        {
            if let Sound::Playing { player, .. } = &playing.sound {
                player.set_volume(playing.volume(self.player.beside()));
                player.set_speed(playing.speed());
            }
        }
    }

    /// For another account's view.
    pub(crate) fn player_take(&mut self) -> PlayerUi {
        std::mem::take(&mut self.player)
    }

    /// The view is made, `player` is what played in the one before it.
    pub(crate) fn player_adopt(&mut self, player: PlayerUi, account: u32, cx: &mut Context<Self>) {
        let (wake, mut woken) = mpsc::unbounded_channel();
        *player.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(wake);
        self.player = player;
        self.player.account = account;
        self.player.bar.moved();
        self.rounds_moved();
        self.panel_changed();
        if let Some(open) = self.player.bar.open_message.take() {
            self.text_ui.pending_open = Some((open.0, Some(open.1)));
        }
        cx.spawn(async move |this, cx| {
            while woken.recv().await.is_some() {
                if this.update(cx, |this, cx| this.player_changed(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn player_changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        self.system_pressed(cx);
        let (wake, beside) = (self.player.wake.clone(), self.player.beside());
        for kind in [Kind::Voice, Kind::Song] {
            let Some(playing) = self.slot(kind) else {
                continue;
            };
            let Sound::Playing { player, file } = &playing.sound else {
                continue;
            };
            if playing.finished || !player.ended() {
                continue;
            }
            if file.lost() {
                self.show_toast(crate::stream::LOST, None);
                self.player_failed(kind);
                continue;
            }
            match player.error() {
                None => {
                    playing.finished = true;
                    self.track_ended(kind, cx);
                }
                // The download failed: an expired file reference is renewed and the
                // file comes whole (`DocumentState`), else `MediaFailed`.
                Some(_) if file.failed() => {
                    playing.sound = Sound::Asked {
                        from: player.position().as_secs_f64(),
                        paused: player.paused(),
                        since: tdr_audio::lone_starts(),
                    };
                }
                Some(error) if Self::round_is_silent(playing, &error).is_some() => {
                    let length = Self::round_is_silent(playing, &error).unwrap_or_default();
                    let now = (player.position().as_secs_f64(), player.paused());
                    let options = playing.options(now, wake.clone(), beside);
                    playing.sound = Sound::Playing {
                        player: Player::sound(tdr_audio::Silence::new(length), options),
                        file: file.clone(),
                    };
                }
                Some(error) => {
                    tracing::info!("the player: {error}");
                    self.player_failed(kind);
                }
            }
        }
        self.system_sync();
    }

    /// Played to the end: the next one plays by itself.
    fn track_ended(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let Some(playing) = self.slot(kind) else {
            return;
        };
        if playing.track.doc.once {
            self.voice_stopped();
        } else if settings::rules(kind).repeat == Repeat::One {
            self.pause(kind, false);
        } else {
            self.step(kind, true, cx);
        }
    }

    /// `HistoryWidget::scrollToCurrentVoiceMessage`: when the message before is seen
    /// and the user doesn't scroll.
    fn scroll_to_voice(&mut self, (peer, from): (PeerKey, i32), to: i32, cx: &mut Context<Self>) {
        let scrolled = self.bar(Area::History).last_scroll;
        if self.selected != Some(peer) || scrolled.is_some_and(|t| t.elapsed() <= AFTER_SCROLLED) {
            return;
        }
        let place = |id: i32| {
            let ix = self.messages.iter().position(|m| m.id == id)?;
            Some((ix, self.messages_state.bounds_for_item(ix)))
        };
        let view = self.messages_state.viewport_bounds();
        let (Some((_, Some(seen))), Some((ix, next))) = (place(from), place(to)) else {
            return;
        };
        if seen.bottom() <= view.top() || seen.top() >= view.bottom() {
            return;
        }
        let hidden = next.is_none_or(|b| {
            (b.top() < view.top() && b.bottom() < view.bottom())
                || (b.top() > view.top() && b.bottom() > view.bottom())
        });
        if hidden {
            self.scroll_to_loaded(ix, cx);
        }
    }

    /// A track that plays long is kept now and then: the app may be closed at any time.
    fn positions_tick(&mut self) {
        let due = (self.player.kept).is_none_or(|at| at.elapsed() >= KEEP_EVERY);
        if !due {
            return;
        }
        self.player.kept = Some(Instant::now());
        for playing in [&self.player.voice, &self.player.song]
            .into_iter()
            .flatten()
            .filter(|p| p.runs())
        {
            playing.keep_position();
        }
    }

    /// Before a frame.
    pub(super) fn player_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        let layer = LayerBox::Player(PlayerLayer::Once);
        let shown = self.layers.shows(layer);
        let playing = (self.player.voice.as_ref()).is_some_and(|v| v.track.doc.once);
        if playing && !shown {
            // The layer was closed: it stops.
            self.voice_stopped();
        } else if shown && !playing {
            // `TTLVoiceStops`.
            self.layers.hide_layer();
        }
        // Its account was logged out of.
        let gone = |p: &Option<Playing>| {
            (p.as_ref()).is_some_and(|p| p.origin.commands.upgrade().is_none())
        };
        if gone(&self.player.song) {
            self.player.song = None;
        }
        if gone(&self.player.voice) {
            self.voice_stopped();
        }
        if let Some(voice) = &mut self.player.voice
            && !voice.painted.replace(false)
        {
            // The mouse let it go out of sight.
            voice.hover = None;
            self.player.rounds.press_gone();
            if voice.seeking.take().is_some() {
                self.pause(Kind::Voice, false);
            }
        }
        // `Fader`: a song beside a voice message is hardly heard.
        let quiet = self.both().quiet_song();
        let to = if quiet { BESIDE } else { 1. };
        let fade = (self.player.beside).get_or_insert_with(|| Fade::new(to, BESIDE_FADE));
        fade.set(to);
        let beside = fade.value();
        if beside != std::mem::replace(&mut self.player.beside_heard, beside) {
            self.player_tuned();
            crate::repaint::always_after_ms(FRAME_MS);
        }
        self.rounds_tick(window);
        self.float_tick(window);
        self.system_tick(window);
        self.positions_tick();
        self.drops_tick(window, cx);
    }
}

/// A document drawn as a voice message: a round video only once its text is shown.
pub(super) fn is_voice(doc: &DocRef) -> bool {
    matches!(doc.kind, DocKind::Voice | DocKind::Round)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blobs_follow_the_waveform() {
        assert_eq!(blobs_level(&[], 0.5), BLOB_IDLE);
        let wave = [0, 0, 0, 0, 0, 31, 0, 0, 0, 0];
        assert_eq!(blobs_level(&wave, 0.), BLOB_IDLE);
        assert_eq!(blobs_level(&wave, 0.55), 1.);
        // The neighbours count, past the end it stays at the last one.
        assert_eq!(blobs_level(&wave, 0.45), 1.);
        assert_eq!(blobs_level(&wave, 7.), BLOB_IDLE);
    }
}
