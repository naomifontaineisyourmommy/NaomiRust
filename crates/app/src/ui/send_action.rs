//! What others do in a chat now: "typing", "recording a voice message" and so on
//! with their small animations (`HistoryView::SendActionPainter`,
//! `Ui::SendActionAnimation`), in the chat list in place of the last message and
//! in the chat's header in place of the status.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, IntoElement, ParentElement, Pixels, Styled, Window, canvas, div, point,
    prelude::FluentBuilder, size,
};
use tdr_data::SendAction;
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;

use super::{DialogItem, MainView, c};
use crate::anim::{ease_in_circ, ease_out_circ, ease_out_quint};
use crate::one_line::one_line;
use crate::scale::{self, device, lg};
use crate::vector::{Cap, Join, Stroke, paint_strokes};

/// `kStatusShowClientside...`: how long an action shows without news of it.
const SHOW: Duration = Duration::from_secs(6);
const SHOW_GAME: Duration = Duration::from_secs(10);
/// Between two frames of an animation.
const FRAME_MS: u64 = 33;

struct Doing {
    user: PeerKey,
    /// The first name.
    name: String,
    action: SendAction,
    until: Instant,
}

/// Who does what in one chat (or thread).
pub(super) struct SendActions {
    list: Vec<Doing>,
    /// The animation going on and its start: it goes on while its kind stays.
    animation: Option<(Animation, Instant)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Animation {
    Typing,
    Record,
    Upload,
    Round,
    ChooseSticker,
}

fn animation_of(action: SendAction) -> Animation {
    use SendAction as A;
    match action {
        A::RecordVideo | A::RecordVoice => Animation::Record,
        A::UploadVideo | A::UploadVoice | A::UploadPhoto | A::UploadFile => Animation::Upload,
        A::RecordRound | A::UploadRound => Animation::Round,
        A::ChooseSticker => Animation::ChooseSticker,
        _ => Animation::Typing,
    }
}

impl SendActions {
    fn new() -> Self {
        Self {
            list: Vec::new(),
            animation: None,
        }
    }

    /// `updateNeedsAnimating` with an action.
    fn set(&mut self, user: PeerKey, name: String, action: Option<SendAction>, now: Instant) {
        let Some(action) = action else {
            self.list.retain(|d| d.user != user);
            return self.restart(now);
        };
        let typing = action == SendAction::Typing;
        // Typing and the rest are kept apart; a game doesn't replace what is
        // still going on.
        let was = (self.list.iter())
            .position(|d| d.user == user && (d.action == SendAction::Typing) == typing);
        if action == SendAction::PlayGame
            && was.is_some_and(|i| {
                self.list[i].action != SendAction::PlayGame && self.list[i].until > now
            })
        {
            return;
        }
        let until = now
            + if action == SendAction::PlayGame {
                SHOW_GAME
            } else {
                SHOW
            };
        let doing = Doing {
            user,
            name,
            action,
            until,
        };
        match was {
            Some(i) => self.list[i] = doing,
            None => self.list.push(doing),
        }
        self.restart(now);
    }

    /// Drops what is over; true when something was.
    fn expire(&mut self, now: Instant) -> bool {
        let count = self.list.len();
        self.list.retain(|d| d.until > now);
        let changed = self.list.len() != count;
        if changed {
            self.restart(now);
        }
        changed
    }

    fn restart(&mut self, now: Instant) {
        let kind = self.shown().map(|d| animation_of(d.action));
        if kind != self.animation.map(|(k, _)| k) {
            self.animation = kind.map(|k| (k, now));
        }
    }

    /// Whose action gives the animation: someone typing first, then any
    /// action but a game.
    fn shown(&self) -> Option<&Doing> {
        (self.list.iter().find(|d| d.action == SendAction::Typing))
            .or_else(|| self.list.iter().find(|d| d.action != SendAction::PlayGame))
            .or(self.list.first())
    }

    /// The text (`lng_typing` and the rest); `named` in groups.
    fn text(&self, named: bool) -> String {
        let of = |typing: bool| {
            (self.list.iter())
                .filter(move |d| (d.action == SendAction::Typing) == typing)
                .collect::<Vec<_>>()
        };
        let several = |list: &[&Doing], what: &str| match list {
            [] => String::new(),
            [_] if !named => what.to_string(),
            [one] => format!("{} is {what}", one.name),
            [first, last] => format!("{} and {} are {what}", first.name, last.name),
            _ => format!("{} people are {what}", list.len()),
        };
        let typing = of(true);
        if !typing.is_empty() {
            return several(&typing, "typing");
        }
        let others = of(false);
        if let Some(one) = others.iter().find(|d| d.action != SendAction::PlayGame) {
            return several(&[one], what(one.action));
        }
        several(&others, "playing a game")
    }
}

/// `lng_send_action_...`.
fn what(action: SendAction) -> &'static str {
    use SendAction as A;
    match action {
        A::Typing | A::ChooseLocation | A::ChooseContact => "typing",
        A::RecordVideo => "recording a video",
        A::UploadVideo => "sending a video",
        A::RecordVoice => "recording a voice message",
        A::UploadVoice => "sending a voice message",
        A::RecordRound => "recording a video message",
        A::UploadRound => "sending a video message",
        A::UploadPhoto => "sending a photo",
        A::UploadFile => "sending a file",
        A::ChooseSticker => "choosing a sticker",
        A::PlayGame => "playing a game",
    }
}

impl MainView {
    /// `Updates::handleSendActionUpdate`.
    pub(super) fn send_action_came(
        &mut self,
        peer: PeerKey,
        root: i32,
        user: PeerKey,
        name: String,
        action: Option<SendAction>,
        cx: &mut gpui::Context<Self>,
    ) {
        let now = Instant::now();
        match action {
            Some(SendAction::PlayGame) => Self::wake_after(SHOW_GAME, cx),
            Some(_) => Self::wake_after(SHOW, cx),
            None => {}
        }
        if action.is_none() && root == 0 {
            // A message came: gone from the chat and its threads.
            for ((p, _), actions) in &mut self.send_actions {
                if *p == peer {
                    actions.set(user, String::new(), None, now);
                }
            }
        } else {
            self.send_actions
                .entry((peer, root))
                .or_insert_with(SendActions::new)
                .set(user, name, action, now);
        }
        self.step_send_actions();
        cx.notify();
    }

    /// What is over goes away.
    pub(super) fn step_send_actions(&mut self) {
        let now = Instant::now();
        self.send_actions.retain(|_, a| {
            a.expire(now);
            !a.list.is_empty()
        });
    }

    /// `ShowSendActionInDialogs` and the row's text.
    pub(super) fn render_row_action(
        &self,
        item: &DialogItem,
        color: Color,
        window: &Window,
    ) -> Option<AnyElement> {
        use tdr_data::describe::Lastseen;
        let person = !item.is_group() && item.kind != tdr_data::describe::PeerKind::Channel;
        // `LastseenStatus::isHidden`: who hides the time doesn't type here.
        let hidden = !matches!(
            item.lastseen,
            Some(Lastseen::Online { .. } | Lastseen::Offline { .. })
        );
        if item.is_saved || item.rights.forum || (person && hidden) {
            return None;
        }
        self.render_send_action(item.peer, 0, !person, color, window)
    }

    /// `SendActionPainter::paint`: the animation, then the text.
    pub(super) fn render_send_action(
        &self,
        peer: PeerKey,
        root: i32,
        named: bool,
        color: Color,
        window: &Window,
    ) -> Option<AnyElement> {
        let actions = self.send_actions.get(&(peer, root))?;
        let (animation, start) = actions.animation?;
        let text = actions.text(named);
        let font = scale::font(super::FONT_SIZE);
        let paint = move |width: f32| {
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    let at = (
                        f32::from(bounds.left()),
                        f32::from(bounds.top()) + font.ascent,
                    );
                    paint(animation, at, start.elapsed(), color, window);
                    crate::repaint::after_ms(FRAME_MS);
                },
            )
            .flex_none()
            .w(gpui::px(width))
            .h(gpui::px(font.height))
        };
        let line = div()
            .flex()
            .w_full()
            .min_w(gpui::px(0.))
            .text_color(c(color));
        // "ch👀sing": the eyes stand for the two letters
        // (`supportChoosingStickerReplacement`).
        if animation == Animation::ChooseSticker
            && let Some(at) = text.rfind("choosing").map(|at| at + 2)
        {
            let (before, after) = (text[..at].to_string(), text[at + 2..].to_string());
            let w = super::text_width_emoji(
                window,
                &before,
                super::FONT_SIZE,
                gpui::FontWeight::NORMAL,
            );
            let step = lg(2.);
            return Some(
                line.child(
                    div()
                        .flex_none()
                        .w(gpui::px(w.ceil()))
                        .child(one_line(before)),
                )
                .child(paint(lg(1.) + 2. * (lg(7.) + step) + step))
                .child(div().flex_1().min_w(gpui::px(0.)).child(one_line(after)))
                .into_any_element(),
            );
        }
        let width = match animation {
            Animation::Typing => lg(4.) + 3. * lg(6.),
            Animation::Record => lg(1.) + 5. * lg(4.),
            Animation::Upload => 4. * lg(5.),
            Animation::Round => 2. * lg(3.) + 2. * lg(4.) + 2. * lg(1.),
            Animation::ChooseSticker => lg(1.) + 2. * (lg(7.) + lg(2.)) + 3. * lg(2.),
        };
        Some(
            line.child(paint(width))
                .when(!text.is_empty(), |d| {
                    d.child(div().flex_1().min_w(gpui::px(0.)).child(one_line(text)))
                })
                .into_any_element(),
        )
    }
}

fn faded(color: Color, opacity: f32) -> gpui::Rgba {
    let mut color = c(color);
    color.a *= opacity.clamp(0., 1.);
    color
}

/// A filled circle; everything in device pixels.
fn circle(x: f32, y: f32, r: f32, color: gpui::Rgba, window: &mut Window) {
    let s = window.scale_factor();
    window.paint_quad(
        gpui::fill(
            Bounds::new(
                point(gpui::px((x - r) / s), gpui::px((y - r) / s)),
                size(gpui::px(2. * r / s), gpui::px(2. * r / s)),
            ),
            color,
        )
        .corner_radii(gpui::px(r / s)),
    );
}

/// The frame of an animation at `at` (the text's left and baseline).
fn paint(
    animation: Animation,
    at: (f32, f32),
    elapsed: Duration,
    color: Color,
    window: &mut Window,
) {
    let s = window.scale_factor();
    let (x, y) = ((at.0 * s).round(), (at.1 * s).round());
    let ms = elapsed.as_millis() as f32;
    let stroke = |width: f32| {
        Stroke::new(width.max(1.) / s)
            .cap(Cap::Round)
            .join(Join::Round)
    };
    let logical = |points: Vec<(f32, f32)>| -> Vec<(f32, f32)> {
        points.into_iter().map(|(x, y)| (x / s, y / s)).collect()
    };
    match animation {
        Animation::Typing => {
            const PERIOD: f32 = 800.;
            let mut frame = ms % PERIOD;
            for i in 0..3 {
                let r = typing_radius(frame, device(16.) / 12., device(28.) / 12.);
                circle(
                    x + 0.5 + device(4.) + i as f32 * device(6.),
                    y - 0.5 - device(4.),
                    r,
                    c(color),
                    window,
                );
                frame = (frame + PERIOD - 150.) % PERIOD;
            }
        }
        Animation::Record => {
            const ARCS: usize = 4;
            let progress = (ms % 500.) / 500.;
            let y = y - device(4.);
            let mut r = device(1.) + device(4.) * progress;
            for i in 0..ARCS {
                let points = (0..=12)
                    .map(|k| {
                        let angle = (-15. + 30. * k as f32 / 12.) * std::f32::consts::PI / 180.;
                        (x + r * angle.cos(), y - r * angle.sin())
                    })
                    .collect();
                paint_strokes(
                    &[&logical(points)],
                    stroke((device(16.) / 8.).floor()),
                    faded(color, edge_opacity(i, ARCS, progress)),
                    window,
                );
                r += device(4.);
            }
        }
        Animation::Upload => {
            const ARROWS: usize = 3;
            let progress = (ms % 500.) / 500.;
            let half = device(32.) / 8.;
            let y = y - device(4.);
            for i in 0..ARROWS {
                let x = x + device(5.) * (progress + i as f32);
                paint_strokes(
                    &[&logical(vec![(x, y - half), (x + half, y), (x, y + half)])],
                    stroke((device(16.) / 8.).floor()),
                    faded(color, edge_opacity(i, ARROWS, progress)),
                    window,
                );
            }
        }
        Animation::Round => {
            const MIN: f32 = 55. / 255.;
            let t = (ms % 800.) / 400.;
            let progress = if t < 1. { t } else { 2. - t };
            let r = device(4.);
            circle(
                x + device(3.) + r,
                y - device(4.),
                r,
                faded(color, MIN + (1. - MIN) * progress),
                window,
            );
        }
        Animation::ChooseSticker => {
            let eyes = Eyes::at(ms % 2000.);
            let raw = |v: f32| v * s;
            let (w, h, step) = (device(7.), device(11.), device(2.));
            let shift = raw(1.5) * eyes.out;
            let squeeze = eyes.squeeze * 1.5;
            let top = y - device(10.);
            let inner = raw(2.);
            for i in 0..2 {
                let left = x + device(1.) + shift + (w + step) * i as f32;
                let (rx, ry) = (w / 2., (h - squeeze) / 2.);
                let points = (0..=32)
                    .map(|k| {
                        let a = k as f32 / 32. * std::f32::consts::TAU;
                        (left + rx + rx * a.cos(), top + squeeze + ry + ry * a.sin())
                    })
                    .collect();
                paint_strokes(&[&logical(points)], stroke(raw(1.04)), c(color), window);
                let from = raw(1.5);
                let to = w - raw(2.5);
                let px = left + from + (to - from) * eyes.pupil;
                circle(
                    px + inner / 2.,
                    top + h / 2.,
                    (inner + raw(1.56)) / 2.,
                    c(color),
                    window,
                );
            }
        }
    }
}

/// The first of several comes, the last goes.
fn edge_opacity(i: usize, count: usize, progress: f32) -> f32 {
    if i == 0 {
        progress
    } else if i + 1 == count {
        1. - progress
    } else {
        1.
    }
}

/// A dot's radius `frame` ms into its period.
fn typing_radius(frame: f32, small: f32, large: f32) -> f32 {
    const HALF: f32 = 320.;
    if frame < HALF {
        small + (large - small) * ease_out_circ(frame / HALF)
    } else if frame < 2. * HALF {
        small + (large - small) * (1. - ease_out_circ((frame - HALF) / HALF))
    } else {
        small
    }
}

/// `ChooseStickerAnimation::paint`'s numbers.
struct Eyes {
    /// 0 at the left, 1 at the right.
    pupil: f32,
    out: f32,
    squeeze: f32,
}

impl Eyes {
    fn at(ms: f32) -> Self {
        const HALF: f32 = 1000.;
        const MIN: f32 = 0.3;
        let first = ms < HALF;
        let progress = ms / (HALF / 2.) - if first { 0. } else { 2. };
        let moved = progress.min(1.);
        let p_in = ease_in_circ((moved / MIN).min(1.));
        let p_out = ease_out_circ(if moved < MIN {
            0.
        } else {
            (moved - MIN) / (1. - MIN)
        });
        Self {
            pupil: if first { 1. - p_in } else { p_in },
            out: if first {
                1. - ease_out_circ(progress / 2.)
            } else {
                ease_out_quint(progress / 2.)
            },
            squeeze: p_in - p_out,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(id: i64) -> PeerKey {
        PeerKey::user(id)
    }

    #[test]
    fn texts() {
        let now = Instant::now();
        let mut a = SendActions::new();
        a.set(user(1), "Ann".into(), Some(SendAction::RecordVoice), now);
        assert_eq!(a.text(false), "recording a voice message");
        assert_eq!(a.text(true), "Ann is recording a voice message");
        // Someone typing goes first.
        a.set(user(2), "Bob".into(), Some(SendAction::Typing), now);
        assert_eq!(a.text(true), "Bob is typing");
        assert_eq!(a.animation.unwrap().0, Animation::Typing);
        a.set(user(1), "Ann".into(), Some(SendAction::Typing), now);
        assert_eq!(a.text(true), "Bob and Ann are typing");
        a.set(user(3), "Eve".into(), Some(SendAction::Typing), now);
        assert_eq!(a.text(true), "3 people are typing");
    }

    #[test]
    fn ends() {
        let now = Instant::now();
        let mut a = SendActions::new();
        a.set(user(1), "Ann".into(), Some(SendAction::Typing), now);
        assert!(!a.expire(now + Duration::from_secs(5)));
        assert!(a.expire(now + Duration::from_secs(6)));
        assert!(a.list.is_empty() && a.animation.is_none());
        // A message of theirs ends it at once.
        a.set(user(1), "Ann".into(), Some(SendAction::UploadPhoto), now);
        a.set(user(1), String::new(), None, now);
        assert!(a.list.is_empty());
        // A game doesn't replace what is going on.
        a.set(user(1), "Ann".into(), Some(SendAction::UploadFile), now);
        a.set(user(1), "Ann".into(), Some(SendAction::PlayGame), now);
        assert_eq!(a.text(false), "sending a file");
    }
}
