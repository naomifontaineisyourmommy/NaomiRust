//! Playing voice messages (`Media::Player::Instance`, the playing part of
//! `HistoryView::Document`): play and pause in the bubble, the waveform with seeking by
//! it, the blobs around the button, "listened", the next message by itself. A message to
//! be played once plays in its own layer (`once`).

mod once;

pub(super) use once::{burning, flame};

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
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

use super::MainView;
use super::layers::LayerBox;
use super::record_bar::{Blob, Blobs, sk_color};
use super::scrolling::Area;
use crate::bridge::player::{Answer, Place, Request};
use crate::bridge::{Command, MessageItem};
use crate::player::{document, next_voice, played_text};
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
/// `kScrollToVoiceAfterScrolledMs`.
const AFTER_SCROLLED: Duration = Duration::from_secs(1);

/// What the player shows over everything.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PlayerLayer {
    /// A message that can be played once (`ChatHelpers::ShowTTLMediaLayerWidget`).
    Once,
}

#[derive(Default)]
pub(super) struct PlayerUi {
    voice: Option<Voice>,
    /// A voice message ended and the next one isn't known yet.
    after: Option<Place>,
    /// The layer of a message played once stays while it fades out.
    once: Option<once::Once>,
}

/// The voice message played now.
struct Voice {
    place: Place,
    item: Arc<MessageItem>,
    sound: Sound,
    /// The place in the waveform under the mouse, and the one it holds, 0..1.
    hover: Option<f32>,
    seeking: Option<f32>,
    /// The waveform was painted since the last frame began.
    painted: Rc<Cell<bool>>,
    blobs: Rc<RefCell<VoiceBlobs>>,
    next: Next,
}

enum Sound {
    /// Its file was asked for.
    Asked { from: f64, paused: bool },
    Playing {
        player: Player,
        file: Arc<StreamFile>,
    },
}

enum Next {
    Unknown,
    Asked,
    Known(Option<Arc<MessageItem>>),
}

impl Voice {
    fn doc(&self) -> &DocRef {
        document(&self.item).expect("a voice message has a document")
    }

    fn paused(&self) -> bool {
        match &self.sound {
            Sound::Asked { paused, .. } => *paused,
            Sound::Playing { player, .. } => player.paused(),
        }
    }

    /// The position and the length, seconds.
    fn times(&self) -> (f64, f64) {
        let stated = self.doc().duration.max(0.);
        match &self.sound {
            Sound::Asked { from, .. } => (*from, stated),
            Sound::Playing { player, .. } => {
                let length = player.duration().map_or(stated, |d| d.as_secs_f64());
                (player.position().as_secs_f64().min(length), length)
            }
        }
    }

    fn set_paused(&mut self, pause: bool) {
        match &mut self.sound {
            Sound::Asked { paused, .. } => *paused = pause,
            Sound::Playing { player, .. } if pause => player.pause(),
            Sound::Playing { player, .. } => player.play(),
        }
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
    fn voice_of(&self, (peer, id): (PeerKey, i32)) -> Option<&Voice> {
        let voice = self.player.voice.as_ref()?;
        (voice.place.peer == peer && voice.place.id == id).then_some(voice)
    }

    /// The message is the one played now; it is drawn again in time.
    pub(super) fn voice_heard(&self, key: (PeerKey, i32)) -> Option<Heard> {
        let voice = self.voice_of(key)?;
        let (position, length) = voice.times();
        let progress = voice.seeking.unwrap_or(if length > 0. {
            (position / length).clamp(0., 1.) as f32
        } else {
            0.
        });
        // The time under the mouse stands in place of the one played.
        let held = voice.seeking.or(voice.hover);
        let shown = held.map_or(position, |at| f64::from(at) * length);
        if !voice.paused() {
            crate::repaint::always_after_ms(if self.window_active {
                FRAME_MS
            } else {
                INACTIVE_FRAME_MS
            });
        }
        Some(Heard {
            progress,
            hover: voice.hover.filter(|_| voice.seeking.is_none()),
            pause: !voice.paused() || voice.seeking.is_some(),
            status: played_text(shown, length),
        })
    }

    /// The blobs under the round button `side` wide at `(x, y)` of the bubble.
    pub(super) fn voice_blobs(
        &self,
        key: (PeerKey, i32),
        waveform: &[u8],
        (x, y, side): (f32, f32, f32),
        color: Color,
    ) -> Option<AnyElement> {
        let voice = self.voice_of(key)?;
        let heard = self.voice_heard(key)?;
        let level = blobs_level(waveform, heard.progress);
        let moving = !voice.paused() && self.window_active;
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

    /// The bubble of a voice message plays it by a click (`_openl`), `(w, h)` of it.
    pub(super) fn voice_click(
        &self,
        (peer, id): (PeerKey, i32),
        (w, h): (f32, f32),
    ) -> Option<AnyElement> {
        if id <= 0 {
            return None;
        }
        let me = self.me.clone();
        Some(
            div()
                .id(gpui::SharedString::from(format!("voice-{id}")))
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
                            this.voice_clicked(peer, id, cx);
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
        (x, y, w, h): (f32, f32, f32, f32),
    ) -> Option<AnyElement> {
        let voice = self.voice_of(key)?;
        if voice.item.media_view.is_none() || voice.doc().once || self.select.any() {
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
                            let _ = view.update(cx, |this, cx| this.voice_seek_start(at, cx));
                        }
                    });
                    let view = me;
                    window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                            let _ = view.update(cx, |this, cx| this.voice_seek_end(cx));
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
    fn voice_seek_start(&mut self, at: f32, cx: &mut Context<Self>) {
        if let Some(voice) = &mut self.player.voice {
            voice.set_paused(true);
            voice.seeking = Some(at);
            cx.notify();
        }
    }

    /// `Instance::finishSeeking`: it plays from there, even when it was paused.
    fn voice_seek_end(&mut self, cx: &mut Context<Self>) {
        let Some(voice) = &mut self.player.voice else {
            return;
        };
        let Some(at) = voice.seeking.take() else {
            return;
        };
        let target = f64::from(at) * voice.times().1;
        match &mut voice.sound {
            Sound::Asked { from, .. } => *from = target,
            Sound::Playing { player, .. } => player.seek(Duration::from_secs_f64(target)),
        }
        voice.set_paused(false);
        cx.notify();
    }

    /// `Instance::playPause(audioId)`.
    fn voice_clicked(&mut self, peer: PeerKey, id: i32, cx: &mut Context<Self>) {
        cx.notify();
        if self.voice_of((peer, id)).is_some() {
            if let Some(voice) = &mut self.player.voice {
                let paused = voice.paused();
                voice.set_paused(!paused);
            }
            return;
        }
        let Some(item) = self.messages.iter().find(|m| m.id == id).cloned() else {
            return;
        };
        let root = self.thread.as_ref().and_then(|t| t.root);
        self.play_voice(Place { peer, root, id }, Arc::new(item));
    }

    fn play_voice(&mut self, place: Place, item: Arc<MessageItem>) {
        self.player.after = None;
        let Some(doc) = document(&item) else {
            return;
        };
        let once = doc.once;
        let next = if once {
            Next::Known(None)
        } else {
            self.loaded_next(place)
        };
        // `markMediaRead`.
        if !item.out && item.media_unread {
            let _ = self.commands.send(Command::ReadContents {
                peer: place.peer,
                ids: vec![place.id],
            });
            if self.selected == Some(place.peer)
                && let Some(m) = self.messages.iter_mut().find(|m| m.id == place.id)
            {
                m.media_unread = false;
            }
        }
        self.player.voice = Some(Voice {
            place,
            item: item.clone(),
            sound: Sound::Asked {
                from: 0.,
                paused: false,
            },
            hover: None,
            seeking: None,
            painted: Default::default(),
            blobs: Rc::new(RefCell::new(VoiceBlobs::new())),
            next,
        });
        self.ask_voice_file();
        self.ask_next_voice();
        if once {
            self.player.once = Some(once::Once::new(place, item));
            self.layers.show_layer(LayerBox::Player(PlayerLayer::Once));
        }
    }

    fn ask_voice_file(&self) {
        if let Some(voice) = &self.player.voice {
            let doc = voice.doc();
            let _ = self.commands.send(Command::StreamVideo {
                loc: doc.file(),
                origin: Some((voice.place.peer, voice.place.id)),
                size: doc.size.max(0) as usize,
            });
        }
    }

    /// The next message as the open chat tells it.
    fn loaded_next(&self, place: Place) -> Next {
        let root = self.thread.as_ref().and_then(|t| t.root);
        let here = self.selected == Some(place.peer)
            && root == place.root
            && self.messages.iter().any(|m| m.id == place.id);
        if !here {
            return Next::Unknown;
        }
        match next_voice(&self.messages, place.id) {
            Some(item) => Next::Known(Some(Arc::new(item.clone()))),
            None if self.newer_available => Next::Unknown,
            None => Next::Known(None),
        }
    }

    fn ask_next_voice(&mut self) {
        if let Some(voice) = &mut self.player.voice
            && matches!(voice.next, Next::Unknown)
        {
            voice.next = Next::Asked;
            let _ = self
                .commands
                .send(Command::Player(Request::Next(voice.place)));
        }
    }

    pub(super) fn player_answered(&mut self, answer: Answer, cx: &mut Context<Self>) {
        let Answer::Next(place, list) = answer;
        let next = next_voice(&list, place.id).cloned().map(Arc::new);
        if self.player.after == Some(place) {
            self.player.after = None;
            if let Some(item) = next {
                self.play_next_voice(place, item, cx);
            }
            cx.notify();
        } else if let Some(voice) = &mut self.player.voice
            && voice.place == place
        {
            voice.next = Next::Known(next);
        }
    }

    /// The file is there, or its beginning.
    pub(super) fn player_file_came(
        &mut self,
        key: &str,
        file: &Arc<StreamFile>,
        cx: &mut Context<Self>,
    ) {
        let Some(voice) = &mut self.player.voice else {
            return;
        };
        let Sound::Asked { from, paused } = voice.sound else {
            return;
        };
        if voice.doc().file().key() != key {
            return;
        }
        // The player's threads wake the window.
        let (wake, mut woken) = tokio::sync::mpsc::unbounded_channel();
        cx.spawn(async move |this, cx| {
            while woken.recv().await.is_some() {
                if this.update(cx, |this, cx| this.player_changed(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let options = Options {
            from: Duration::from_secs_f64(from.max(0.)),
            paused,
            on_change: Some(Box::new(move || {
                let _ = wake.send(());
            })),
            ..Options::default()
        };
        voice.sound = Sound::Playing {
            player: Player::file(file.clone(), options),
            file: file.clone(),
        };
        cx.notify();
    }

    fn player_changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(voice) = &mut self.player.voice else {
            return;
        };
        let Sound::Playing { player, file } = &voice.sound else {
            return;
        };
        if !player.ended() {
            return;
        }
        match player.error() {
            None => self.voice_ended(cx),
            // The download failed: an expired file reference is renewed and the
            // file comes whole (`player_file_loaded`), else `player_file_failed`.
            Some(_) if file.failed() => {
                voice.sound = Sound::Asked {
                    from: player.position().as_secs_f64(),
                    paused: player.paused(),
                };
            }
            Some(error) => {
                tracing::info!("voice message: {error}");
                self.player.voice = None;
            }
        }
    }

    /// The file was downloaded another way.
    pub(super) fn player_file_loaded(&self, key: &str) {
        if let Some(voice) = &self.player.voice
            && matches!(voice.sound, Sound::Asked { .. })
            && voice.doc().file().key() == key
        {
            self.ask_voice_file();
        }
    }

    pub(super) fn player_file_failed(&mut self, key: &str) {
        if (self.player.voice.as_ref()).is_some_and(|v| v.doc().file().key() == key) {
            self.player.voice = None;
        }
    }

    /// Played to the end: the next one plays by itself (`moveInPlaylist`).
    fn voice_ended(&mut self, cx: &mut Context<Self>) {
        let Some(voice) = self.player.voice.take() else {
            return;
        };
        if voice.doc().once {
            return;
        }
        // Newer messages may have come since.
        let next = match self.loaded_next(voice.place) {
            Next::Unknown => voice.next,
            known => known,
        };
        match next {
            Next::Known(Some(item)) => self.play_next_voice(voice.place, item, cx),
            Next::Known(None) => {}
            Next::Asked => self.player.after = Some(voice.place),
            Next::Unknown => {
                self.player.after = Some(voice.place);
                let _ = self
                    .commands
                    .send(Command::Player(Request::Next(voice.place)));
            }
        }
    }

    fn play_next_voice(&mut self, from: Place, item: Arc<MessageItem>, cx: &mut Context<Self>) {
        self.scroll_to_voice(from, item.id, cx);
        // As the chat has it now: it may have been listened to elsewhere.
        let item = (self.messages.iter())
            .find(|m| self.selected == Some(from.peer) && m.id == item.id)
            .map_or(item, |m| Arc::new(m.clone()));
        let id = item.id;
        self.play_voice(Place { id, ..from }, item);
    }

    /// `HistoryWidget::scrollToCurrentVoiceMessage`: when the message before is seen
    /// and the user doesn't scroll.
    fn scroll_to_voice(&mut self, from: Place, to: i32, cx: &mut Context<Self>) {
        let scrolled = self.bar(Area::History).last_scroll;
        if self.selected != Some(from.peer)
            || scrolled.is_some_and(|t| t.elapsed() <= AFTER_SCROLLED)
        {
            return;
        }
        let place = |id: i32| {
            let ix = self.messages.iter().position(|m| m.id == id)?;
            Some((ix, self.messages_state.bounds_for_item(ix)))
        };
        let view = self.messages_state.viewport_bounds();
        let (Some((_, Some(seen))), Some((ix, next))) = (place(from.id), place(to)) else {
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

    /// Before a frame.
    pub(super) fn player_tick(&mut self) {
        let layer = LayerBox::Player(PlayerLayer::Once);
        let shown = self.layers.shows(layer);
        let playing = (self.player.voice.as_ref()).is_some_and(|v| v.doc().once);
        if playing && !shown {
            // The layer was closed: it stops.
            self.player.voice = None;
        } else if shown && !playing {
            // `TTLVoiceStops`.
            self.layers.hide_layer();
        }
        if let Some(voice) = &mut self.player.voice
            && !voice.painted.replace(false)
        {
            // The mouse let it go out of sight.
            voice.hover = None;
            if voice.seeking.take().is_some() {
                voice.set_paused(false);
            }
        }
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
