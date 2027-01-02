//! The round video played now in a corner of the chat, when its message isn't on the
//! screen (`Media::Player::Float`, `FloatController`).

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, CursorStyle, DispatchPhase, HitboxBehavior, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Pixels, Styled, Window, canvas, div, point, px,
};

use super::pictures::{Pictures, Shown};
use super::round::{DRAG, LINE, Ring};
use super::{Kind, MainView};
use crate::anim::{self, Simple};
use crate::player::settings;
use crate::scale::lg;
use crate::ui::{TITLE_HEIGHT, c};

/// `mediaPlayerFloatSize`, `mediaPlayerFloatMargin`.
const SIZE: f32 = 128.;
const MARGIN: f32 = 12.;
/// `slideDuration`.
const SLIDE: f32 = 240.;
/// The shadow: it goes out so far, and is so soft.
const SHADOW_OUT: f32 = 2.;
const SHADOW_BLUR: f32 = 6.;

type At = (f32, f32);

/// Where it slides in from and out to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Side {
    Left,
    Top,
    #[default]
    Right,
    Bottom,
}

/// The window's place for it, logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
struct Area {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

#[derive(Default)]
pub(super) struct Float {
    visible: bool,
    slide: Option<Simple>,
    side: Side,
    /// Left of the one shown last: it is there while it goes away.
    pictures: Option<Rc<RefCell<Pictures>>>,
    progress: f32,
    /// The mouse pressed it there, from its corner.
    down: Option<At>,
    /// It is held by this place of it, and is there.
    drag: Option<(At, At)>,
    /// It goes from where it was let go.
    back: Option<(At, Simple)>,
}

/// Its side with the margins.
fn outer() -> f32 {
    lg(SIZE) + 2. * lg(MARGIN)
}

/// The corner of `area` (right, bottom).
fn corner_of(area: Area, (right, bottom): (bool, bool), side: f32) -> At {
    (
        area.left + if right { area.width - side } else { 0. },
        area.top + if bottom { area.height - side } else { 0. },
    )
}

/// `updateColumnCorner`: the one closest to where its middle is.
fn closest(area: Area, middle: At, side: f32) -> (bool, bool) {
    let corners = [(false, false), (true, false), (false, true), (true, true)];
    let far = |corner| {
        let (x, y) = corner_of(area, corner, side);
        (x + side / 2. - middle.0).abs() + (y + side / 2. - middle.1).abs()
    };
    (corners.into_iter())
        .min_by(|a, b| far(*a).total_cmp(&far(*b)))
        .unwrap_or((true, false))
}

/// `getSide`.
fn side_of((x, y): At, (w, h): At) -> Side {
    let (left, right, top, bottom) = (x.abs(), (w - x).abs(), y.abs(), (h - y).abs());
    if left < right && left < top && left < bottom {
        Side::Left
    } else if right < top && right < bottom {
        Side::Right
    } else if top < bottom {
        Side::Top
    } else {
        Side::Bottom
    }
}

fn hidden((x, y): At, (w, h): At, side: Side, own: f32) -> At {
    match side {
        Side::Left => (-own, y),
        Side::Top => (x, -own),
        Side::Right => (w, y),
        Side::Bottom => (x, h),
    }
}

/// `outRatio`: how much of it is in the window.
fn inside((x, y): At, (w, h): At, own: f32) -> f32 {
    let out = (-x).max(-y).max(x + own - w).max(y + own - h).max(0.);
    (1. - out / own).clamp(0., 1.)
}

fn between(from: At, to: At, t: f32) -> At {
    (anim::mix(from.0, to.0, t), anim::mix(from.1, to.1, t))
}

impl Float {
    fn show(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.down = None;
        self.drag = None;
        self.slide = Some(if visible {
            Simple::new(0., 1., SLIDE, anim::ease_out_circ)
        } else {
            Simple::new(1., 0., SLIDE, anim::linear)
        });
    }

    fn amount(&self) -> f32 {
        anim::value(&self.slide, if self.visible { 1. } else { 0. })
    }

    /// Where it is and how opaque.
    fn place(&self, area: Area, view: At) -> (At, f32) {
        let own = outer();
        if let Some((_, at)) = self.drag {
            return (at, inside(at, view, own));
        }
        let amount = self.amount();
        let rest = corner_of(area, settings::float_corner(), own);
        let mut at = between(hidden(rest, view, self.side, own), rest, amount);
        if let Some((from, back)) = &self.back {
            at = between(*from, at, back.value());
        }
        (at, amount * amount)
    }
}

impl MainView {
    /// Before a frame.
    pub(super) fn float_tick(&mut self, window: &Window) {
        let voice = self.player.voice.as_ref().filter(|v| v.shown_round());
        let now = voice.and_then(|v| {
            let here = v.origin.account == self.player.account;
            let key = (v.origin.list.peer(), v.track.id);
            let seen = here && self.round_in_sight(key).is_some();
            let pictures = v.pictures.clone()?;
            (!seen).then(|| (pictures, v.progress()))
        });
        let float = &mut self.player.float;
        if let Some((pictures, progress)) = now {
            // Nothing to show yet: the picture is asked for here.
            let ready = pictures.borrow().last().is_some();
            if !ready && let Some(voice) = &self.player.voice {
                voice.picture();
            }
            if ready {
                float.pictures = Some(pictures);
                float.progress = progress;
            }
            float.show(ready);
        } else {
            float.show(false);
        }
        let moving = (float.slide.as_ref()).is_some_and(Simple::animating)
            || (float.back.as_ref()).is_some_and(|(_, b)| b.animating());
        if moving {
            window.request_animation_frame();
        } else {
            float.back = None;
            if !float.visible {
                float.pictures = None;
            }
        }
    }

    fn float_area(&self, window: &Window) -> Area {
        let chat = self.messages_state.viewport_bounds();
        if self.selected.is_some() && chat.size.height > px(0.) {
            return Area {
                left: f32::from(chat.left()),
                top: f32::from(chat.top()),
                width: f32::from(chat.size.width),
                height: f32::from(chat.size.height),
            };
        }
        let view = window.viewport_size();
        let width = self.chat_width(window);
        let left = if self.one_column() {
            self.filters_width()
        } else {
            self.filters_width() + self.dialogs_width(window)
        };
        let top = lg(TITLE_HEIGHT) + lg(self.player_bar_height());
        Area {
            left,
            top,
            width,
            height: f32::from(view.height) - top,
        }
    }

    /// Over the columns, which begin under the window's title.
    pub(in crate::ui) fn render_round_float(&self, window: &Window) -> Option<AnyElement> {
        let float = &self.player.float;
        let pictures = float.pictures.as_ref()?;
        let p = self.palette();
        let view = window.viewport_size();
        let view = (f32::from(view.width), f32::from(view.height));
        let area = self.float_area(window);
        let ((x, y), opacity) = float.place(area, view);
        let playing = (self.player.voice.as_ref())
            .filter(|v| (v.pictures.as_ref()).is_some_and(|own| Rc::ptr_eq(own, pictures)));
        let frame: Option<Shown> = match playing {
            Some(voice) if float.visible => voice.picture(),
            _ => pictures.borrow().last(),
        };
        let (image, size) = frame?;
        let side = lg(SIZE);
        let me = self.me.clone();
        let mouse = canvas(
            |bounds, window, _| {
                window.insert_hitbox(bounds, HitboxBehavior::BlockMouseExceptScroll)
            },
            move |bounds: Bounds<Pixels>, hitbox, window, _| {
                window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
                let at = |p: gpui::Point<Pixels>| (f32::from(p.x), f32::from(p.y));
                let margin = lg(MARGIN);
                let corner = at(bounds.origin);
                let corner = (corner.0 - margin, corner.1 - margin);
                let (down, over) = (me.clone(), hitbox);
                window.on_mouse_event(move |e: &gpui::MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && e.button == MouseButton::Left
                        && over.is_hovered(window)
                    {
                        cx.stop_propagation();
                        let (x, y) = at(e.position);
                        let local = (x - corner.0, y - corner.1);
                        let twice = e.click_count == 2;
                        let _ = down.update(cx, |this, cx| {
                            this.float_pressed(local, twice, window, cx);
                        });
                    }
                });
                let moved = me.clone();
                window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let mouse = at(e.position);
                        let _ = moved.update(cx, |this, cx| this.float_moved(mouse, corner, cx));
                    }
                });
                window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                        let _ = me.update(cx, |this, cx| this.float_released(window, cx));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let shadow = gpui::BoxShadow {
            color: c(p.shadow_fg).into(),
            offset: point(px(0.), px(0.)),
            blur_radius: px(lg(SHADOW_BLUR)),
            spread_radius: px(lg(SHADOW_OUT)),
        };
        let picture =
            crate::ui::media::frame_canvas(image, size, gpui::Corners::all(px(side / 2.)));
        let ring = Ring::plain(float.progress, LINE / 2.);
        Some(
            div()
                .absolute()
                .left(px((x + lg(MARGIN)).round()))
                .top(px((y + lg(MARGIN) - lg(TITLE_HEIGHT)).round()))
                .size(px(side))
                .rounded_full()
                .opacity(opacity)
                .shadow(vec![shadow])
                .child(picture)
                .child(ring.element("round-float", p.history_video_message_progress_fg))
                .child(mouse)
                .into_any_element(),
        )
    }

    fn float_pressed(
        &mut self,
        local: At,
        twice: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.player.float.visible {
            return;
        }
        if !twice {
            self.player.float.down = Some(local);
            return;
        }
        // The first click paused it.
        self.play_pause(Kind::Voice, cx);
        if let Some(voice) = &self.player.voice {
            let (account, key) = (
                voice.origin.account,
                (voice.origin.list.peer(), voice.track.id),
            );
            self.show_played(account, key, window, cx);
        }
    }

    fn float_moved(&mut self, mouse: At, corner: At, cx: &mut Context<Self>) {
        let float = &mut self.player.float;
        if let Some(down) = float.down {
            let local = (mouse.0 - corner.0, mouse.1 - corner.1);
            if (local.0 - down.0).abs() + (local.1 - down.1).abs() > DRAG {
                float.down = None;
                float.back = None;
                float.drag = Some((local, corner));
            }
        } else if let Some((held, at)) = &mut float.drag {
            *at = (mouse.0 - held.0, mouse.1 - held.1);
            cx.notify();
        }
    }

    fn float_released(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.player.float.down.take().is_some() {
            self.play_pause(Kind::Voice, cx);
        }
        let Some((_, at)) = self.player.float.drag.take() else {
            return;
        };
        cx.notify();
        let own = outer();
        let view = window.viewport_size();
        let view = (f32::from(view.width), f32::from(view.height));
        let middle = (at.0 + own / 2., at.1 + own / 2.);
        let area = self.float_area(window);
        let float = &mut self.player.float;
        float.back = Some((at, Simple::new(0., 1., SLIDE, anim::sine_in_out)));
        float.side = side_of(middle, view);
        if inside(at, view, own) < 0.5 {
            // `floatPlayerClosed`.
            self.player_close(Kind::Voice, cx);
        } else {
            settings::set_float_corner(closest(area, middle, own));
            let corner = corner_of(area, settings::float_corner(), own);
            float.side = side_of((corner.0 + own / 2., corner.1 + own / 2.), view);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Area = Area {
        left: 400.,
        top: 100.,
        width: 800.,
        height: 600.,
    };

    #[test]
    fn corners() {
        assert_eq!(corner_of(AREA, (true, false), 150.), (1050., 100.));
        assert_eq!(corner_of(AREA, (false, true), 150.), (400., 550.));
        assert_eq!(closest(AREA, (1100., 200.), 150.), (true, false));
        assert_eq!(closest(AREA, (500., 690.), 150.), (false, true));
    }

    #[test]
    fn it_goes_out_at_the_closest_side() {
        let view = (1200., 800.);
        assert_eq!(side_of((1120., 170.), view), Side::Right);
        assert_eq!(side_of((600., 60.), view), Side::Top);
        assert_eq!(
            hidden((1050., 100.), view, Side::Right, 150.),
            (1200., 100.)
        );
        assert_eq!(inside((1050., 100.), view, 150.), 1.);
        assert_eq!(inside((1125., 100.), view, 150.), 0.5);
        assert_eq!(inside((-150., 100.), view, 150.), 0.);
    }
}
