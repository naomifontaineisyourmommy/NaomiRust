//! The middle button's autoscroll over the messages (`MiddleClickAutoscroll`):
//! a click starts it, the farther the mouse goes from that place the faster the
//! list moves; held for longer than a click it lasts while the button is down.
//! The cursor shows where it goes.

use std::time::{Duration, Instant};

use gpui::{
    Context, Div, InteractiveElement, IntoElement, ListOffset, MouseButton, ParentElement, Styled,
    Window, canvas, px,
};

use super::{Area, LOAD_OLDER_THRESHOLD, MainView};

/// `kDelay`, `kHoldToToggleThreshold`.
const STEP: Duration = Duration::from_millis(15);
const HOLD: Duration = Duration::from_millis(220);
/// `Deadzone`.
const DEADZONE: f32 = 6.;
/// `middleClickAutoscrollSpeedScale`, `middleClickAutoscrollMaxSpeed`.
const SPEED_SCALE: f32 = 30.;
const MAX_SPEED: f32 = 7200.;
/// The cursor's side.
const CURSOR: f32 = 27.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Neutral,
    Up,
    Down,
}

pub(super) struct Autoscroll {
    /// Where it started, in device pixels.
    start: f32,
    last: Instant,
    /// The button is still down since then.
    pressed: Option<Instant>,
    mode: Option<Mode>,
    /// The timer of an earlier one does not count.
    serial: u64,
}

fn mode_of(delta: f32, deadzone: f32) -> Mode {
    if delta.abs() <= deadzone {
        Mode::Neutral
    } else if delta < 0. {
        Mode::Up
    } else {
        Mode::Down
    }
}

/// How far the list goes in `elapsed`, in device pixels like `delta`.
fn step_of(delta: f32, elapsed: Duration, scale: f32) -> f32 {
    let style = |v: f32| (v * scale).round();
    let away = delta.abs() - style(DEADZONE).max(1.);
    if away <= 0. {
        return 0.;
    }
    let speed = (away * style(SPEED_SCALE)).min(style(MAX_SPEED));
    let step = (speed * elapsed.as_secs_f32()).round().max(1.);
    step.copysign(delta)
}

impl MainView {
    /// The mouse's height in device pixels, outside the window too.
    fn autoscroll_mouse(window: &Window) -> f32 {
        #[cfg(windows)]
        {
            use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
            let mut at = windows::Win32::Foundation::POINT::default();
            // SAFETY: fills the point given to it.
            if unsafe { GetCursorPos(&mut at) }.is_ok() {
                return at.y as f32;
            }
        }
        f32::from(window.mouse_position().y) * window.scale_factor()
    }

    fn autoscroll_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let serial = self.autoscroll_serial.wrapping_add(1);
        self.autoscroll_serial = serial;
        self.stop_scroll_anim(Area::History);
        self.autoscroll = Some(Autoscroll {
            start: Self::autoscroll_mouse(window),
            last: Instant::now(),
            pressed: Some(Instant::now()),
            mode: None,
            serial,
        });
        self.autoscroll_step(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(STEP).await;
                let goes_on = this.update_in(cx, |this, window, cx| {
                    (this.autoscroll.as_ref()).is_some_and(|a| a.serial == serial)
                        && this.autoscroll_step(window, cx)
                });
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Stops it, if it goes.
    pub(super) fn autoscroll_stop(&mut self) -> bool {
        let was = self.autoscroll.take().is_some();
        if was {
            cursor::restore();
        }
        was
    }

    /// `MiddleClickAutoscroll::onTimer`; false once it stopped.
    fn autoscroll_step(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !window.is_window_active() || self.selected.is_none() || self.layers.any() {
            self.autoscroll_stop();
            cx.notify();
            return false;
        }
        let palette = self.palette();
        let Some(a) = &mut self.autoscroll else {
            return false;
        };
        let scale = window.scale_factor();
        let delta = Self::autoscroll_mouse(window) - a.start;
        let elapsed = a.last.elapsed().max(Duration::from_millis(1));
        a.last = Instant::now();
        let mode = mode_of(delta, (DEADZONE * scale).round().max(1.));
        if a.mode != Some(mode) {
            a.mode = Some(mode);
            cursor::show(mode, scale, palette);
        }
        let step = step_of(delta, elapsed, scale) / scale;
        if step == 0. {
            return true;
        }
        let (viewport, max, offset) = self.scroll_metrics(Area::History);
        let to = (offset + step).clamp(0., max.max(0.));
        if to == offset {
            return true;
        }
        if to >= max {
            self.messages_state.scroll_to(ListOffset {
                item_ix: self.messages_state.item_count(),
                offset_in_item: px(0.),
            });
        } else {
            // A list at its end says it stands past its last item, a whole
            // viewport further than what is on screen.
            let past = self.messages_state.logical_scroll_top().item_ix
                >= self.messages_state.item_count();
            let from = if past { max + viewport } else { offset };
            self.messages_state.scroll_by(px(to - from));
        }
        self.stick_to_bottom = to >= max && !self.newer_available;
        let top = self.messages_state.logical_scroll_top().item_ix;
        if top <= LOAD_OLDER_THRESHOLD {
            self.load_older();
        }
        if to >= max {
            self.load_newer();
        }
        self.scrolled(Area::History, cx);
        true
    }

    /// The messages' list with the middle button's handling.
    pub(super) fn with_autoscroll<E: ParentElement + InteractiveElement>(
        &self,
        feed: E,
        cx: &mut Context<Self>,
    ) -> E {
        let view = cx.entity().downgrade();
        let active = self.autoscroll.is_some();
        feed.on_mouse_down(
            MouseButton::Middle,
            cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.autoscroll_start(window, cx);
            }),
        )
        // While it goes nothing under the mouse answers, any press ends it.
        .children(active.then(|| -> Div {
            gpui::div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .block_mouse_except_scroll()
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let pressed = view.clone();
                            window.on_mouse_event(
                                move |e: &gpui::MouseDownEvent, phase, window, cx| {
                                    if phase == gpui::DispatchPhase::Capture
                                        && bounds.contains(&e.position)
                                    {
                                        let _ = pressed.update(cx, |this, cx| {
                                            if this.autoscroll_stop() {
                                                window.prevent_default();
                                                cx.stop_propagation();
                                                cx.notify();
                                            }
                                        });
                                    }
                                },
                            );
                            let released = view.clone();
                            window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _, cx| {
                                if phase == gpui::DispatchPhase::Capture
                                    && e.button == MouseButton::Middle
                                {
                                    let _ = released.update(cx, |this, cx| {
                                        // `finishHold`.
                                        let held = (this.autoscroll.as_mut())
                                            .and_then(|a| a.pressed.take())
                                            .is_some_and(|at| at.elapsed() >= HOLD);
                                        if held {
                                            this.autoscroll_stop();
                                            cx.notify();
                                        }
                                    });
                                }
                            });
                        },
                    )
                    .size_full()
                    .into_any_element(),
                )
        }))
    }
}

/// The mouse cursor with the arrows, a real one: it follows the mouse without
/// painting the window.
#[cfg(windows)]
mod cursor {
    use std::cell::RefCell;

    use tdr_lottie::tiny_skia::{
        FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform,
    };
    use tdr_theme::Palette;
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyCursor, HCURSOR, IDC_ARROW, LoadCursorW, SetCursor,
    };

    use super::{CURSOR, Mode};

    thread_local! {
        static SHOWN: RefCell<Option<HCURSOR>> = const { RefCell::new(None) };
    }

    pub(super) fn show(mode: Mode, scale: f32, p: &Palette) {
        let Some(image) = paint(mode, scale, p) else {
            return;
        };
        let size = image.width();
        let mut rgba = Vec::with_capacity(image.data().len());
        for pixel in image.pixels() {
            let c = pixel.demultiply();
            rgba.extend([c.red(), c.green(), c.blue(), c.alpha()]);
        }
        // SAFETY: the pixels are `size` squared; the cursor lives until the
        // next one is set.
        let Some(icon) = (unsafe { crate::tray::create_icon(&rgba, size, Some(size / 2)) }) else {
            return;
        };
        set(Some(HCURSOR(icon.0)));
    }

    pub(super) fn restore() {
        set(None);
    }

    fn set(cursor: Option<HCURSOR>) {
        gpui::override_cursor(cursor.map_or(0, |c| c.0 as isize));
        // SAFETY: plain calls of the window's thread; the old cursor is not
        // shown any more when it goes.
        unsafe {
            SetCursor(cursor.or_else(|| LoadCursorW(None, IDC_ARROW).ok()));
            if let Some(old) = SHOWN.replace(cursor) {
                let _ = DestroyCursor(old);
            }
        }
    }

    /// `PaintCursorImage`.
    fn paint(mode: Mode, scale: f32, p: &Palette) -> Option<Pixmap> {
        let size = (CURSOR * scale).round().max(1.);
        let mut image = Pixmap::new(size as u32, size as u32)?;
        let neutral = mode == Mode::Neutral;
        let paint = |color: tdr_theme::Color, alpha: u8| {
            let mut paint = Paint::default();
            let c = super::super::c(color);
            let byte = |v: f32| (v * 255.).round() as u8;
            paint.set_color_rgba8(byte(c.r), byte(c.g), byte(c.b), alpha);
            paint.anti_alias = true;
            paint
        };
        let indicator = paint(
            if neutral {
                p.window_sub_text_fg
            } else {
                p.window_fg
            },
            210,
        );
        let oval = |inset: f32| {
            let side = size - 1. - 2. * inset;
            PathBuilder::from_oval(Rect::from_xywh(0.5 + inset, 0.5 + inset, side, side)?)
        };
        let id = Transform::identity();
        if neutral {
            let width = (1.5 * scale).max(1.);
            let circle = oval(width * 0.5)?;
            image.fill_path(
                &circle,
                &paint(p.window_bg, 240),
                FillRule::Winding,
                id,
                None,
            );
            let stroke = Stroke {
                width,
                ..Default::default()
            };
            image.stroke_path(&circle, &indicator, &stroke, id, None);
        }
        image.fill_path(
            &oval(10.5 * scale)?,
            &indicator,
            FillRule::Winding,
            id,
            None,
        );
        let stroke = Stroke {
            width: (2. * scale).max(1.),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        let middle = size * 0.5;
        for (dir, skip) in [(-1., Mode::Down), (1., Mode::Up)] {
            if mode == skip {
                continue;
            }
            let neck = middle + dir * 5. * scale;
            let tip = neck + dir * 3.5 * scale;
            let half = 4.5 * scale;
            let mut arrow = PathBuilder::new();
            arrow.move_to(middle - half, neck);
            arrow.line_to(middle, tip);
            arrow.line_to(middle + half, neck);
            image.stroke_path(&arrow.finish()?, &indicator, &stroke, id, None);
        }
        Some(image)
    }
}

#[cfg(not(windows))]
mod cursor {
    pub(super) fn show(_: super::Mode, _: f32, _: &tdr_theme::Palette) {}
    pub(super) fn restore() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn farther_is_faster() {
        let ms = Duration::from_millis(100);
        assert_eq!(step_of(6., ms, 1.), 0.);
        assert_eq!(step_of(-5., ms, 1.), 0.);
        // 10 pixels past the dead zone: 300 pixels a second.
        assert_eq!(step_of(16., ms, 1.), 30.);
        assert_eq!(step_of(-26., ms, 1.), -60.);
        assert_eq!(step_of(4000., ms, 1.), 720.);
        // Never slower than a pixel a step.
        assert_eq!(step_of(7., Duration::from_millis(1), 1.), 1.);
        assert_eq!(mode_of(-7., 6.), Mode::Up);
        assert_eq!(mode_of(6., 6.), Mode::Neutral);
    }
}
