//! A round video played with its sound, in its message (`HistoryView::Gif` with the
//! player's video): it grows while it is the one played (`VideoMessageLayout`), the ring
//! around it shows what is played and seeks (`VideoMessageSeek`).

use std::cell::RefCell;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, Bounds, Context, CursorStyle, DispatchPhase, HitboxBehavior, IntoElement,
    MouseButton, Pixels, Styled, Window, canvas,
};
use resvg::tiny_skia::{
    FillRule, GradientStop, LineCap, Paint, PathBuilder, Pixmap, Point, RadialGradient, SpreadMode,
    Stroke, Transform,
};
use tdr_data::media::{DocKind, DocRef};
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;

use super::pictures::{Pictures, Shown};
use super::{Kind, MainView, Playing, Sound};
use crate::anim::{self, Simple};
use crate::scale::lg;
use crate::stream::StreamFile;
use crate::ui::record_bar::sk_color;
use crate::ui::scrolling::Area;

/// `maxVideoMessageSize`, `playingVideoMessageSize`, `minPhotoSize`.
const SIDE: f32 = 240.;
pub(super) const PLAYING_SIDE: f32 = 320.;
const MIN_SIDE: f32 = 100.;
/// `historyPaddingBottom` and `msgMargin`'s bottom.
const ROOM_BELOW: f32 = 8. + 2.;
/// `kResizeDuration`, `kShowDuration`, `kHideDuration`, `kGrabDuration`,
/// `kGhostDuration` (milliseconds).
const RESIZE: f32 = 220.;
const SHOW: f32 = 220.;
const HIDE: f32 = 150.;
const GRAB: f32 = 150.;
const GHOST: f32 = 150.;
/// `kGhostJump`.
const GHOST_JUMP: f32 = 0.9;
/// `radialLine`, `historyVideoMessageSeek*`, `historyVideoMessageProgressOpacity`.
pub(super) const LINE: f32 = 3.;
const SEEK_LINE: f32 = 5.;
const SEEK_INSET: f32 = 18.;
const DOT: f32 = 16.;
const DOT_MIN: f32 = 6.;
const DOT_GRABBED: f32 = 22.;
const GRAB_BAND: f32 = 40.;
const SHADOW_OPACITY: f32 = 0.16;
const SHADOW_FROM: f32 = 0.7;
const TRACK_OPACITY: f32 = 0.2;
const OPACITY: f32 = 0.72;
/// `QApplication::startDragDistance`.
pub(super) const DRAG: f32 = 10.;
/// Drawn again this often while the next picture isn't there yet.
const WAIT_MS: u64 = 33;

type Key = (PeerKey, i32);

/// `anim::easeOutBack`.
fn ease_out_back(t: f32) -> f32 {
    const S: f32 = 1.70158;
    let t = t - 1.;
    t * t * ((S + 1.) * t + S) + 1.
}

/// One that grows, is big, or shrinks.
struct Size {
    key: Key,
    /// 0 is its usual size, 1 the one it plays in.
    amount: Simple,
    /// Its last height was measured.
    settled: bool,
}

/// How the ring looks: of the message that is played.
#[derive(Default)]
struct Look {
    /// The wide ring with its dot: while it is paused or held.
    seek: bool,
    shown: Option<Simple>,
    grabbed: Option<Simple>,
    /// Where the ring was before a jump over its top.
    ghost: Option<(f32, Simple)>,
}

/// The mouse pressed it: where, from its middle.
struct Press {
    at: (f32, f32),
    /// Half of its side.
    half: f32,
}

#[derive(Default)]
pub(super) struct Rounds {
    active: Option<Key>,
    sizes: Vec<Size>,
    /// The side one may have (`SideLimit`).
    limit: f32,
    /// Grown: scrolled to if it doesn't fit.
    reveal: Option<i32>,
    look: RefCell<Look>,
    press: Option<Press>,
}

impl Rounds {
    /// What the mouse held is out of sight.
    pub fn press_gone(&mut self) {
        self.press = None;
    }

    fn amount(&self, key: Key) -> f32 {
        let size = self.sizes.iter().find(|s| s.key == key);
        size.map_or(0., |s| s.amount.value())
    }

    /// (It is asked while the list lays its messages out: only what is known already.)
    fn side(&self, key: Key, max: f32) -> f32 {
        let usual = lg(SIDE).min(max);
        let amount = self.amount(key);
        if amount <= 0. {
            return usual;
        }
        let limit = if self.limit > 0. {
            self.limit
        } else {
            lg(PLAYING_SIDE)
        };
        (usual + (limit.min(max) - usual) * amount).round()
    }

    fn resize(&mut self, key: Key, to: f32, animate: bool) {
        let from = self.amount(key);
        self.sizes.retain(|s| s.key != key);
        let amount = if animate {
            Simple::new(from, to, RESIZE, anim::ease_out_cubic)
        } else {
            Simple::new(to, to, 0., anim::linear)
        };
        self.sizes.push(Size {
            key,
            amount,
            settled: false,
        });
    }
}

/// How one looks while it is played.
pub(in crate::ui) struct RoundHeard {
    pub frame: Option<Shown>,
    /// Seconds left (`Gif::updateStatusText`).
    pub left: i64,
    pub ring: AnyElement,
}

/// The ring around a round video.
pub(super) struct Ring {
    /// The played part.
    pub value: f32,
    /// How much of the look for seeking there is (it may pass 1 a little).
    pub seek: f32,
    pub grabbed: f32,
    /// A part shown before and how much of it is left.
    pub ghost: (f32, f32),
    /// The line's middle from the edge (style pixels).
    pub inset: f32,
    /// What is left, the other way round (`inTTLViewer`).
    pub burns: bool,
}

impl Ring {
    pub fn plain(value: f32, inset: f32) -> Self {
        Self {
            value,
            seek: 0.,
            grabbed: 0.,
            ghost: (0., 0.),
            inset,
            burns: false,
        }
    }

    pub fn element(self, key: &'static str, color: Color) -> AnyElement {
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| self.paint(key, bounds, color, window),
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }

    fn paint(&self, key: &'static str, bounds: Bounds<Pixels>, color: Color, window: &mut Window) {
        let k = window.scale_factor();
        let side = (f32::from(bounds.size.width) * k).round().max(1.);
        let Some(pixmap) = self.draw(side, k, color) else {
            return;
        };
        let origin = (
            (f32::from(bounds.left()) * k).round(),
            (f32::from(bounds.top()) * k).round(),
        );
        crate::vector::paint_animated(key, origin, &pixmap, window);
    }

    /// `side` device pixels wide, `k` of them in a logical one.
    fn draw(&self, side: f32, k: f32, color: Color) -> Option<Pixmap> {
        let opacity = self.seek.clamp(0., 1.);
        if self.value <= 0. && opacity <= 0. {
            return None;
        }
        let mut pixmap = Pixmap::new(side as u32, side as u32)?;
        let half = side / 2.;
        let same = Transform::identity();
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        if opacity > 0. {
            let black = |a: f32| resvg::tiny_skia::Color::from_rgba(0., 0., 0., a);
            let middle = Point::from_xy(half, half);
            let stops = vec![
                GradientStop::new(SHADOW_FROM, black(0.)?),
                GradientStop::new(1., black(SHADOW_OPACITY * opacity)?),
            ];
            let shadow = RadialGradient::new(middle, middle, half, stops, SpreadMode::Pad, same);
            if let (Some(shader), Some(circle)) =
                (shadow, PathBuilder::from_circle(half, half, half))
            {
                paint.shader = shader;
                pixmap.fill_path(&circle, &paint, FillRule::Winding, same, None);
            }
        }
        let dev = |v: f32| lg(v) * k;
        let radius = half - (dev(self.inset) + (dev(SEEK_INSET) - dev(self.inset)) * self.seek);
        if radius <= 0. {
            return Some(pixmap);
        }
        let stroke = Stroke {
            width: dev(LINE) + (dev(SEEK_LINE) - dev(LINE)) * opacity,
            line_cap: LineCap::Round,
            ..Default::default()
        };
        // Clockwise from the top.
        let point = |turns: f32| {
            let (s, c) = (turns * TAU).sin_cos();
            (half + radius * s, half - radius * c)
        };
        if opacity > 0.
            && let Some(track) = PathBuilder::from_circle(half, half, radius)
        {
            paint.set_color(sk_color(color, TRACK_OPACITY * opacity));
            pixmap.stroke_path(&track, &paint, &stroke, same, None);
        }
        let mut arc = |part: f32, alpha: f32| {
            let turns = if self.burns { part - 1. } else { part };
            if turns == 0. || alpha <= 0. {
                return;
            }
            let steps = ((turns.abs() * 180.).ceil() as usize).max(1);
            let mut path = PathBuilder::new();
            for i in 0..=steps {
                let (x, y) = point(turns * i as f32 / steps as f32);
                if i == 0 {
                    path.move_to(x, y);
                } else {
                    path.line_to(x, y);
                }
            }
            if let Some(path) = path.finish() {
                paint.set_color(sk_color(color, OPACITY * alpha));
                pixmap.stroke_path(&path, &paint, &stroke, same, None);
            }
        };
        let (before, ghost) = self.ghost;
        arc(self.value, 1. - ghost);
        arc(before, ghost);
        if opacity > 0. {
            let across = DOT_MIN + (DOT - DOT_MIN) * self.seek + (DOT_GRABBED - DOT) * self.grabbed;
            let (x, y) = point(self.value);
            if let Some(dot) = PathBuilder::from_circle(x, y, (dev(across) / 2.).max(0.5)) {
                paint.set_color(sk_color(color, opacity));
                pixmap.fill_path(&dot, &paint, FillRule::Winding, same, None);
            }
        }
        Some(pixmap)
    }
}

/// The place on the ring of a point, from the middle.
fn place((dx, dy): (f32, f32)) -> f32 {
    let angle = (-dy).atan2(dx);
    ((FRAC_PI_2 - angle) / TAU + 1.)
        .rem_euclid(1.)
        .clamp(0., 1.)
}

/// Whether a press there takes the ring (`VideoMessageSeek::grabPoint`).
fn grabs((dx, dy): (f32, f32), half: f32, band: f32) -> bool {
    let distance = dx.hypot(dy);
    half > band && distance >= half - band && distance <= half
}

impl Playing {
    fn round(&self) -> bool {
        self.track.doc.kind == DocKind::Round
    }

    /// The round video to be shown in its message and beside it.
    pub(super) fn shown_round(&self) -> bool {
        self.round() && !self.track.doc.once
    }

    /// Its file came: the pictures are decoded as the sound goes.
    pub(super) fn show_pictures(&mut self, file: &std::sync::Arc<StreamFile>) {
        if self.round() {
            let side = (lg(PLAYING_SIDE) * crate::scale::get()).ceil().max(2.) as u32;
            self.pictures = Some(Rc::new(RefCell::new(Pictures::new(file.clone(), side))));
        }
    }

    /// The picture of this moment; it is drawn again in time for the next one.
    pub(super) fn picture(&self) -> Option<Shown> {
        let (position, length) = self.times();
        let at = (self.seeking).map_or(position, |part| f64::from(part) * length);
        let pictures = self.pictures.as_ref()?;
        let (shown, next) = pictures.borrow_mut().at((at * 1000.) as u64);
        if self.runs() {
            let speed = self.speed().max(0.1);
            let next = next.map_or(WAIT_MS, |ms| (ms as f64 / speed) as u64 + 1);
            crate::repaint::always_after_ms(next.clamp(5, 200));
        } else if next.is_none() {
            crate::repaint::always_after_ms(WAIT_MS);
        }
        shown
    }
}

impl MainView {
    /// How wide a round video of the open chat is, in a place `max` wide.
    pub(in crate::ui) fn round_side(&self, key: Key, max: f32) -> f32 {
        self.player.rounds.side(key, max)
    }

    /// `SideLimit`. Never while a message is drawn: the list is borrowed then.
    fn round_limit(&self) -> f32 {
        let height = f32::from(self.messages_state.viewport_bounds().size.height);
        if height > 0. {
            (height - lg(ROOM_BELOW)).clamp(lg(MIN_SIDE), lg(PLAYING_SIDE))
        } else {
            lg(PLAYING_SIDE)
        }
    }

    /// Another view: nothing grows before its eyes.
    pub(super) fn rounds_moved(&mut self) {
        self.player.rounds = Rounds::default();
    }

    /// Its place among the messages, when it is on the screen.
    pub(super) fn round_in_sight(&self, (peer, id): Key) -> Option<usize> {
        if self.selected != Some(peer) {
            return None;
        }
        let ix = self.messages.iter().position(|m| m.id == id)?;
        let item = self.messages_state.bounds_for_item(ix)?;
        let view = self.messages_state.viewport_bounds();
        (item.bottom() > view.top() && item.top() < view.bottom()).then_some(ix)
    }

    /// Before a frame: the one played grows, the one played before shrinks.
    pub(super) fn rounds_tick(&mut self, window: &Window) {
        let account = self.player.account;
        let voice = self.player.voice.as_ref();
        let active = voice
            .filter(|v| v.shown_round() && v.origin.account == account)
            .map(|v| (v.origin.list.peer(), v.track.id));
        if let Some(id) = self.player.rounds.reveal.take() {
            self.reveal_round(id);
        }
        if self.player.rounds.active != active {
            let was = std::mem::replace(&mut self.player.rounds.active, active);
            *self.player.rounds.look.borrow_mut() = Look::default();
            self.player.rounds.press = None;
            for (key, to) in [(was, 0.), (active, 1.)] {
                if let Some(key) = key {
                    let seen = self.round_in_sight(key).is_some();
                    self.player.rounds.resize(key, to, seen);
                }
            }
        }
        let limit = self.round_limit();
        if std::mem::replace(&mut self.player.rounds.limit, limit) != limit {
            for size in &mut self.player.rounds.sizes {
                size.settled = false;
            }
        }
        let mut changed = Vec::new();
        for size in &mut self.player.rounds.sizes {
            if size.settled {
                continue;
            }
            changed.push(size.key);
            if size.amount.animating() {
                window.request_animation_frame();
                continue;
            }
            size.settled = true;
            if size.amount.to() > 0. {
                self.player.rounds.reveal = Some(size.key.1);
                window.request_animation_frame();
            }
        }
        (self.player.rounds.sizes).retain(|s| !s.settled || s.amount.to() > 0.);
        for (peer, id) in changed {
            if self.selected == Some(peer)
                && let Some(ix) = self.messages.iter().position(|m| m.id == id)
            {
                self.measure_again(ix);
            }
        }
    }

    /// The message's height changes: what is at the top stays there.
    fn measure_again(&mut self, ix: usize) {
        if ix >= self.messages_state.item_count() {
            return;
        }
        let top = self.messages_state.logical_scroll_top();
        self.messages_state.splice(ix..ix + 1, 1);
        if top.item_ix == ix {
            self.messages_state.scroll_to(top);
        }
    }

    /// `Reveal`: one that grew out of the view.
    fn reveal_round(&mut self, id: i32) {
        let Some(ix) = self.messages.iter().position(|m| m.id == id) else {
            return;
        };
        let Some(item) = self.messages_state.bounds_for_item(ix) else {
            return;
        };
        let view = self.messages_state.viewport_bounds();
        if item.bottom() <= view.top() || item.top() >= view.bottom() {
            return;
        }
        let by = if item.top() < view.top() {
            f32::from(item.top() - view.top())
        } else if item.bottom() > view.bottom() {
            f32::from(item.bottom() - view.bottom())
        } else {
            return;
        };
        if by.abs() >= 1. {
            let (_, _, offset) = self.scroll_metrics(Area::History);
            self.start_scroll_anim(Area::History, offset + by);
        }
    }

    /// The round video is the one played now: how it looks.
    pub(in crate::ui) fn round_heard(
        &self,
        key: Key,
        doc: i64,
        once_layer: bool,
        color: Color,
    ) -> Option<RoundHeard> {
        let playing = self.playing_of(key, doc).filter(|p| p.round())?;
        if playing.track.doc.once != once_layer {
            return None;
        }
        let (position, length) = playing.times();
        let value = playing.progress();
        let at = playing
            .seeking
            .map_or(position, |part| f64::from(part) * length);
        let mut look = self.player.rounds.look.borrow_mut();
        let held = playing.seeking.is_some();
        let seek = !once_layer && (held || (playing.paused() && !playing.stopped()));
        if look.seek != seek {
            look.seek = seek;
            look.shown = Some(if seek {
                Simple::new(0., 1., SHOW, ease_out_back)
            } else {
                Simple::new(1., 0., HIDE, anim::linear)
            });
        }
        let ghost = (look.ghost.as_ref()).map_or((0., 0.), |(part, a)| (*part, a.value()));
        let moving = [&look.shown, &look.grabbed]
            .into_iter()
            .flatten()
            .any(Simple::animating);
        if moving || ghost.1 > 0. {
            crate::repaint::always_after_ms(16);
        }
        let ring = Ring {
            value,
            seek: anim::value(&look.shown, if seek { 1. } else { 0. }),
            grabbed: anim::value(&look.grabbed, 0.),
            ghost,
            inset: 1.5 * LINE,
            burns: once_layer,
        };
        Some(RoundHeard {
            frame: playing.picture(),
            left: (length - at).max(0.) as i64 + 1,
            ring: ring.element("round-ring", color),
        })
    }

    /// What the mouse does with the one played: a click pauses it, the ring seeks.
    pub(in crate::ui) fn round_zone(&self, key: Key, doc: &DocRef) -> Option<AnyElement> {
        let playing = self.playing_of(key, doc.id).filter(|p| p.shown_round())?;
        if self.select.any() {
            return None;
        }
        let (me, painted) = (self.me.clone(), playing.painted.clone());
        Some(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |bounds, hitbox, window, _| {
                    painted.set(true);
                    window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
                    let middle = bounds.center();
                    let half = f32::from(bounds.size.width) / 2.;
                    let from_middle = move |at: gpui::Point<Pixels>| {
                        (f32::from(at.x - middle.x), f32::from(at.y - middle.y))
                    };
                    let (view, over) = (me.clone(), hitbox);
                    window.on_mouse_event(move |e: &gpui::MouseDownEvent, phase, window, cx| {
                        let at = from_middle(e.position);
                        if phase == DispatchPhase::Bubble
                            && e.button == MouseButton::Left
                            && over.is_hovered(window)
                            && at.0.hypot(at.1) <= half
                        {
                            cx.stop_propagation();
                            let _ = view.update(cx, |this, cx| this.round_pressed(at, half, cx));
                        }
                    });
                    let view = me.clone();
                    window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let at = from_middle(e.position);
                            let _ = view.update(cx, |this, cx| this.round_dragged(at, cx));
                        }
                    });
                    let view = me;
                    window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                            let _ = view.update(cx, |this, cx| this.round_released(cx));
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    fn round_pressed(&mut self, at: (f32, f32), half: f32, cx: &mut Context<Self>) {
        let wide = self.player.rounds.look.borrow().seek;
        self.player.rounds.press = Some(Press { at, half });
        if wide && grabs(at, half, lg(GRAB_BAND)) {
            self.round_grabbed(at, cx);
        }
    }

    fn round_grabbed(&mut self, at: (f32, f32), cx: &mut Context<Self>) {
        let was = self.player.voice.as_ref().map_or(0., Playing::progress);
        self.seek_start(Kind::Voice, was, cx);
        self.player.rounds.look.borrow_mut().grabbed =
            Some(Simple::new(0., 1., GRAB, anim::linear));
        self.round_sought(at, cx);
    }

    fn round_sought(&mut self, at: (f32, f32), cx: &mut Context<Self>) {
        let Some(voice) = &mut self.player.voice else {
            return;
        };
        let Some(was) = voice.seeking else {
            return;
        };
        let now = place(at);
        if now == was {
            return;
        }
        voice.seeking = Some(now);
        if (now - was).abs() > GHOST_JUMP {
            let fades = Simple::new(1., 0., GHOST, anim::linear);
            self.player.rounds.look.borrow_mut().ghost = Some((was, fades));
        }
        cx.notify();
    }

    fn round_dragged(&mut self, at: (f32, f32), cx: &mut Context<Self>) {
        let Some(press) = &self.player.rounds.press else {
            return;
        };
        let held = (self.player.voice.as_ref()).is_some_and(|v| v.seeking.is_some());
        if held {
            self.round_sought(at, cx);
            return;
        }
        if (at.0 - press.at.0).abs() + (at.1 - press.at.1).abs() <= DRAG {
            return;
        }
        // (The angle from near the middle jumps with the smallest move.)
        if grabs(press.at, press.half, lg(GRAB_BAND)) {
            self.round_grabbed(at, cx);
        } else {
            self.player.rounds.press = None;
        }
    }

    fn round_released(&mut self, cx: &mut Context<Self>) {
        if self.player.rounds.press.take().is_none() {
            return;
        }
        let held = (self.player.voice.as_ref()).is_some_and(|v| v.seeking.is_some());
        if held {
            self.player.rounds.look.borrow_mut().grabbed =
                Some(Simple::new(1., 0., GRAB, anim::linear));
            self.seek_end(Kind::Voice, cx);
        } else {
            self.play_pause(Kind::Voice, cx);
        }
    }

    /// The round video has no sound of its own: silence is its clock.
    pub(super) fn round_is_silent(playing: &Playing, error: &str) -> Option<Duration> {
        let silent = playing.round()
            && error == "no sound"
            && matches!(&playing.sound, Sound::Playing { file, .. } if !file.failed());
        let length = playing.track.doc.duration;
        (silent && length > 0.).then(|| Duration::from_secs_f64(length))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_played_one_is_bigger() {
        let key = |id| (PeerKey::user(7), id);
        let mut rounds = Rounds::default();
        assert_eq!(rounds.side(key(1), 1_000.), lg(SIDE));
        rounds.resize(key(1), 1., false);
        // Before the first frame has found how much room there is.
        assert_eq!(rounds.side(key(1), 1_000.), lg(PLAYING_SIDE));
        rounds.limit = lg(280.);
        assert_eq!(rounds.side(key(1), 1_000.), lg(280.).round());
        assert_eq!(rounds.side(key(1), 200.), 200.);
        assert_eq!(rounds.side(key(2), 1_000.), lg(SIDE));
    }

    #[test]
    fn places_on_the_ring() {
        for (at, part) in [
            ((0., -10.), 0.),
            ((10., 0.), 0.25),
            ((0., 10.), 0.5),
            ((-10., 0.), 0.75),
        ] {
            assert!((place(at) - part).abs() < 1e-4, "{at:?}");
        }
        assert!(grabs((100., 0.), 120., 40.));
        assert!(!grabs((60., 0.), 120., 40.));
        assert!(!grabs((121., 0.), 120., 40.));
        // Too small a circle has no band.
        assert!(!grabs((30., 0.), 40., 40.));
    }

    #[test]
    fn the_ring_is_drawn() {
        let white = Color(0xffff_ffff);
        let side = 100.;
        let alpha = |ring: &Ring, x: u32, y: u32| {
            let drawn = ring.draw(side, 1., white).unwrap();
            drawn.pixel(x, y).unwrap().alpha()
        };
        // A quarter: the right side of the top is there, the left one isn't.
        let quarter = Ring::plain(0.25, 1.5 * LINE);
        assert!(alpha(&quarter, 82, 18) > 100);
        assert_eq!(alpha(&quarter, 18, 18), 0);
        // What burns down goes the other way.
        let burns = Ring {
            burns: true,
            ..Ring::plain(0.75, 1.5 * LINE)
        };
        assert_eq!(alpha(&burns, 82, 18), 0);
        assert!(alpha(&burns, 18, 18) > 100);
        assert!(Ring::plain(0., 1.5).draw(side, 1., white).is_none());
    }

    #[test]
    fn it_grows_and_shrinks() {
        let mut rounds = Rounds::default();
        let key = (PeerKey::user(1), 5);
        assert_eq!(rounds.amount(key), 0.);
        rounds.resize(key, 1., false);
        assert_eq!(rounds.amount(key), 1.);
        rounds.resize(key, 0., true);
        assert!(rounds.amount(key) > 0.5);
        assert_eq!(rounds.sizes.len(), 1);
        assert_eq!(ease_out_back(1.), 1.);
        assert!(ease_out_back(0.7) > 1.);
    }
}
