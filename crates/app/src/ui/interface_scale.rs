//! "Default interface scale" (`Settings::SetupInterfaceScale`): the switch, the slider
//! (50 %..300 % in 5 % steps) and, while it is held, the preview of a message at the
//! chosen scale over it (`settings_scale_preview.cpp`), a click-through window of its
//! own that may stand out of the app's.
//!
//! tdesktop asks to restart for a new scale. Ours is taken at once: GPUI gets another
//! scale factor for its windows (`gpui::set_interface_scale`), everything is laid out
//! and drawn again for it.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, Bounds, Context, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Render, RenderImage, Styled, Window, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, div, point, prelude::FluentBuilder,
    size,
};
use tdr_theme::palette;

use super::{MainView, c, text_width};
use crate::app_settings::{SCALE_MAX, SCALE_MIN};
use crate::scale::{self, device_at, font_device, lg, px};

const STEP: u32 = 5;
/// `settingsScalePadding`, `settingsBigScalePadding`, `settingsScale.seekSize`, the
/// slider's line.
const PADDING: [f32; 4] = [60., 7., 22., 4.];
const BIG_PADDING: [f32; 4] = [21., 7., 21., 4.];
const SEEK: f32 = 15.;
const SLIDER_LINE: f32 = 3.;
/// `slideWrapDuration`.
const PREVIEW_DURATION: Duration = Duration::from_millis(150);
/// `kMinTextWidth`, `kMaxTextWidth`.
const MIN_TEXT_WIDTH: f32 = 120.;
const MAX_TEXT_WIDTH: f32 = 320.;
const NAME: &str = "Bob Harris";
const REPLY: &str = "Good morning!";
const MESSAGE: &str = "Do you know what time it is?";

#[derive(Default)]
pub(super) struct ScaleUi {
    /// The value under the mouse while the slider is held (an index in `values`).
    held: Option<usize>,
    /// The slider at the last frame (window coordinates).
    slider: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    preview: Option<WindowHandle<Preview>>,
}

/// `cScreenScale`: the display's scale in percent.
fn screen_scale(window: &Window) -> u32 {
    let percent = (window.system_scale_factor() * 20.).round() as u32 * STEP;
    percent.clamp(SCALE_MIN, SCALE_MAX)
}

/// `cEvalScale` of the setting (0 is "default").
fn eval(config: u32, screen: u32) -> u32 {
    if config == 0 { screen } else { config }
}

/// The slider's values: every step, and the setting itself when it is between two.
fn values(config: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut at = SCALE_MIN;
    while at < SCALE_MAX {
        out.push(at);
        if config > at && config < at + STEP {
            out.push(config);
        }
        at += STEP;
    }
    out.push(SCALE_MAX);
    out
}

/// `valueFromScale`: where the slider stands, 0..1.
fn position(values: &[u32], scale: u32) -> f32 {
    let last = values.len() - 1;
    let index = values.iter().position(|v| *v == scale).unwrap_or(last);
    index as f32 / last as f32
}

/// `ContinuousSlider::computeValue` with `setPseudoDiscrete`'s adjustment.
fn index_at(x: f32, width: f32, seek: f32, count: usize) -> usize {
    let value = ((x - seek / 2.) / (width - seek).max(1.)).clamp(0., 1.);
    (value * (count - 1) as f32).round() as usize
}

impl MainView {
    /// `SetupInterfaceScale`'s slider with its label.
    pub(super) fn scale_slider(
        &self,
        width: f32,
        big: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.palette();
        let config = crate::app_settings::interface_scale();
        let values = values(config);
        let current = eval(config, screen_scale(window));
        let percent = match self.scale_ui.held {
            Some(index) => values[index.min(values.len() - 1)],
            None => current,
        };
        let t = position(&values, percent);
        let label = format!("{percent}%");
        let label_font = 13.;
        let space = text_width(window, " ", label_font, FontWeight::NORMAL).max(lg(3.));
        let label_w = text_width(window, &label, label_font, FontWeight::NORMAL).max(text_width(
            window,
            "300%",
            label_font,
            FontWeight::NORMAL,
        ));
        let [pl, pt, pr, pb] = if big { BIG_PADDING } else { PADDING };
        let row_h = lg(SEEK).max(scale::font(label_font).height);
        let slider_w = (width - lg(pl) - lg(pr) - label_w - 2. * space).max(lg(SEEK));
        let seek = lg(SEEK);
        let x = seek / 2. + (slider_w - seek) * t;
        let line = lg(SLIDER_LINE);
        let line_top = ((row_h - line) / 2.).floor();
        let font = scale::font(label_font);
        let bounds = self.scale_ui.slider.clone();
        div()
            .flex_none()
            .relative()
            .h(gpui::px(lg(pt) + row_h + lg(pb)))
            .child(
                div()
                    .id("scale-slider")
                    .absolute()
                    .left(px(pl))
                    .top(px(pt))
                    .w(gpui::px(slider_w))
                    .h(gpui::px(row_h))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.scale_moved(e.position.x, true, window, cx);
                        }),
                    )
                    // (A click released before the drag layer is there.)
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.scale_released(window, cx)),
                    )
                    .child(
                        gpui::canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(gpui::px(line_top))
                            .h(gpui::px(line))
                            .rounded(gpui::px(line / 2.))
                            .bg(c(p.media_player_inactive_fg)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .w(gpui::px(x))
                            .top(gpui::px(line_top))
                            .h(gpui::px(line))
                            .rounded(gpui::px(line / 2.))
                            .bg(c(p.media_player_active_fg)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(gpui::px(x - seek / 2.))
                            .top(gpui::px(((row_h - seek) / 2.).floor()))
                            .size(gpui::px(seek))
                            .rounded_full()
                            .bg(c(p.media_player_active_fg)),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .right(px(pr))
                    .top(px(pt))
                    .h(gpui::px(row_h))
                    .flex()
                    .items_center()
                    .text_size(font.size)
                    .text_color(c(p.window_active_text_fg))
                    .child(label),
            )
    }

    pub(super) fn scale_held(&self) -> bool {
        self.scale_ui.held.is_some()
    }

    /// The slider is pressed (`start`) or dragged: the label and the preview follow.
    pub(super) fn scale_moved(
        &mut self,
        x: Pixels,
        start: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !start && self.scale_ui.held.is_none() {
            return;
        }
        let slider = self.scale_ui.slider.get();
        let values = values(crate::app_settings::interface_scale());
        let width = f32::from(slider.size.width);
        let index = index_at(
            f32::from(x - slider.origin.x),
            width,
            lg(SEEK),
            values.len(),
        );
        if !start && self.scale_ui.held == Some(index) {
            return;
        }
        self.scale_ui.held = Some(index);
        cx.notify();
        // `toggleForScale`: over the value's place in the whole slider's width.
        let along = (width * index as f32 / (values.len() - 1) as f32).floor();
        let factor = window.scale_factor();
        let origin = window.bounds().origin;
        let global = (
            f32::from(origin.x + slider.origin.x) * factor,
            f32::from(origin.y + slider.origin.y) * factor,
        );
        let percent = values[index];
        if let Some(preview) = self.scale_ui.preview {
            let updated = preview.update(cx, |view, _, cx| {
                view.set(percent, global.0 + along * factor);
                cx.notify();
            });
            if updated.is_ok() {
                return;
            }
        }
        if !start {
            return;
        }
        let content = PreviewContent {
            dark: self.dark,
            userpic: self.scale_userpic(cx),
        };
        if !self.dark {
            prepare_wallpaper(cx);
        }
        let userpic = content.userpic.is_some();
        let outer = |percent| {
            let widths = text_widths(percent, window.text_system());
            layout(percent, userpic, widths).outer
        };
        let sizes = (outer(SCALE_MIN), outer(SCALE_MAX));
        let place = window_place(global, width * factor, sizes, screen_at(global));
        let at = global.0 + along * factor;
        // Opened when this event is done: a window's creation sends messages.
        cx.spawn(async move |this, cx| {
            let opened = cx.update(|cx| open_preview(content, percent, at, place, factor, cx));
            let Ok(Some(handle)) = opened else { return };
            let _ = this.update(cx, |view, cx| {
                if view.scale_held() {
                    view.scale_ui.preview = Some(handle);
                } else {
                    let _ = handle.update(cx, |view, _, cx| view.hide(cx));
                }
            });
        })
        .detach();
    }

    /// The slider is let go: `setScale`.
    pub(super) fn scale_released(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(index) = self.scale_ui.held.take() else {
            return;
        };
        self.hide_scale_preview(cx);
        let values = values(crate::app_settings::interface_scale());
        self.set_interface_scale(values[index.min(values.len() - 1)], window, cx);
    }

    /// The preview goes (`toggleHidePreview`), also when the app loses the focus.
    pub(crate) fn hide_scale_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(preview) = self.scale_ui.preview.take() {
            let _ = preview.update(cx, |view, _, cx| view.hide(cx));
        }
    }

    /// The switch: on takes the display's scale, off keeps the current one as chosen.
    pub(super) fn toggle_default_scale(&mut self, window: &Window, cx: &mut Context<Self>) {
        let config = crate::app_settings::interface_scale();
        let next = if config == 0 { screen_scale(window) } else { 0 };
        self.set_interface_scale(next, window, cx);
    }

    /// `setScale` (0: the display's). A new size is taken when the preview is gone.
    pub(super) fn set_interface_scale(
        &mut self,
        config: u32,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let screen = screen_scale(window);
        let was = eval(crate::app_settings::interface_scale(), screen);
        crate::app_settings::set_interface_scale(config);
        cx.notify();
        if eval(config, screen) == was {
            return;
        }
        let main = window.window_handle();
        cx.spawn(async move |_, cx| {
            (cx.background_executor())
                .timer(PREVIEW_DURATION + Duration::from_millis(30))
                .await;
            let _ = cx.update(|cx| {
                crate::app_settings::apply_interface_scale();
                let _ = main.update(cx, |_, window, cx| window.update_scale_factor(cx));
            });
        })
        .detach();
    }

    /// Every size changed: what was measured once is measured again. (Pictures and
    /// texts are cached by their scale.)
    pub(super) fn scale_changed(&mut self) {
        self.reveal_heights.borrow_mut().clear();
        self.item_scroll = None;
        let count = self.messages_state.item_count();
        let top = self.messages_state.logical_scroll_top();
        self.messages_state.splice(0..count, count);
        if self.stick_to_bottom || top.item_ix >= count {
            self.messages_state.scroll_to(gpui::ListOffset {
                item_ix: count,
                offset_in_item: gpui::px(0.),
            });
        } else {
            self.messages_state.scroll_to(gpui::ListOffset {
                item_ix: top.item_ix,
                offset_in_item: gpui::px(0.),
            });
        }
    }

    /// The account's own userpic for the preview (none on the login screens).
    fn scale_userpic(&self, cx: &Context<Self>) -> Option<PreviewUserpic> {
        let slot = self.accounts.read(cx).active()?;
        let me = slot.me.as_ref()?;
        Some(PreviewUserpic {
            image: slot.userpic.as_ref().map(|(_, i)| i.clone()),
            initials: me.initials.clone(),
            color: me.color,
        })
    }
}

// ----- The preview -----

struct PreviewUserpic {
    image: Option<Arc<RenderImage>>,
    initials: String,
    color: u8,
}

struct PreviewContent {
    dark: bool,
    userpic: Option<PreviewUserpic>,
}

/// The day wallpaper's top for the preview (as wide as the picture, three times as
/// high: `PaintBackground(.., QSize(width, width * 3))`), one for every scale.
static WALLPAPER: Mutex<Option<Arc<RenderImage>>> = Mutex::new(None);
const WALLPAPER_WIDTH: u32 = 640;

fn prepare_wallpaper(cx: &App) {
    if WALLPAPER.lock().unwrap().is_none() {
        cx.background_executor()
            .spawn(async {
                let image = crate::wallpaper::day_background(WALLPAPER_WIDTH, WALLPAPER_WIDTH * 3);
                *WALLPAPER.lock().unwrap() = Some(Arc::new(image));
            })
            .detach();
    }
}

type Rect = (f32, f32, f32, f32);

/// `Preview::updateToScale`: everything in device pixels, from the outer's corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Layout {
    scale: f32,
    outer: (f32, f32),
    inner: Rect,
    userpic: Rect,
    bubble: Rect,
    reply: Rect,
    name: (f32, f32),
    reply_text: (f32, f32),
    message: (f32, f32),
}

/// `widths`: the name's, the reply's and the message's at a scale.
fn layout(percent: u32, userpic: bool, widths: [f32; 3]) -> Layout {
    let scale = percent as f32 / 100.;
    let s = |v: f32| device_at(v, scale);
    let line = font_device(13., scale).1;
    let [name_w, reply_w, message_w] = widths.map(f32::ceil);
    let wanted = (s(11.) + name_w + s(6.))
        .max(s(11.) + reply_w + s(6.))
        .max(message_w);
    let width = wanted.clamp(s(MIN_TEXT_WIDTH), s(MAX_TEXT_WIDTH));
    let reply = (0., s(2.), width, s(2.) + line + line + s(2.));
    let message_top = reply.1 + reply.3 + s(2.);
    let height = message_top + line;
    // msgPadding, the bubble's margins, msgPhotoSkip, callShadow.extend.
    let (pad_l, pad_t, pad_r, pad_b) = (s(13.), s(7.), s(13.), s(8.));
    let skip = if userpic { s(40.) } else { 0. };
    let (out_l, out_t, out_r, out_b) = (s(9.), s(8.), s(9.), s(10.));
    let (bubble_w, bubble_h) = (pad_l + width + pad_r, pad_t + height + pad_b);
    let inner_w = s(20.) + skip + bubble_w + s(20.);
    let inner_h = s(16.) + bubble_h + s(16.);
    let bubble = (out_l + s(20.) + skip, out_t + s(16.), bubble_w, bubble_h);
    let (left, top) = (bubble.0 + pad_l, bubble.1 + pad_t);
    let photo = s(33.);
    Layout {
        scale,
        outer: (out_l + inner_w + out_r, out_t + inner_h + out_b),
        inner: (out_l, out_t, inner_w, inner_h),
        userpic: if userpic {
            (out_l + s(20.), bubble.1 + bubble_h - photo, photo, photo)
        } else {
            Rect::default()
        },
        bubble,
        reply: (left, top + reply.1, reply.2, reply.3),
        name: (left + s(11.), top + reply.1 + s(2.)),
        reply_text: (left + s(11.), top + reply.1 + s(2.) + line),
        message: (left, top + message_top),
    }
}

/// The texts' widths at `percent`, device pixels.
fn text_widths(percent: u32, text: &gpui::WindowTextSystem) -> [f32; 3] {
    let size = font_device(13., percent as f32 / 100.).0;
    [(NAME, true), (REPLY, false), (MESSAGE, false)].map(|(line, semibold)| {
        let mut font = gpui::font("Open Sans");
        if semibold {
            font.weight = FontWeight::SEMIBOLD;
        }
        let run = gpui::TextRun {
            len: line.len(),
            font,
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(
            text.shape_line(line.into(), gpui::px(size), &[run], None)
                .width,
        )
    })
}

/// `updateWindowGlobalPosition`, `adjustByScreenGeometry`: the preview's window for
/// every scale (left, top, width, height) over a slider at `slider`, `slider_w` wide,
/// inside `screen` (left, top, right, bottom).
fn window_place(
    slider: (f32, f32),
    slider_w: f32,
    (min, max): ((f32, f32), (f32, f32)),
    screen: Option<Rect>,
) -> Rect {
    let desired_left = slider.0 - min.0 / 2.;
    let desired_right = slider.0 + slider_w + max.0 / 2.;
    let left = desired_left.min(desired_right - max.0).floor();
    let right = desired_right.max(left + max.0).ceil();
    let top = (slider.1 - max.1).floor();
    let place = (left, top, right - left, max.1);
    let Some((screen_l, screen_t, screen_r, screen_b)) = screen else {
        return place;
    };
    if screen_r - screen_l < max.0 || screen_b - screen_t < max.1 {
        return place;
    }
    let edged_right = screen_r.min(right);
    let left = left.min(edged_right - max.0).max(screen_l);
    let right = edged_right.max(left + max.0);
    (left, top, right - left, max.1)
}

pub(super) struct Preview {
    content: PreviewContent,
    percent: u32,
    /// Where the preview points to, from the window's left (device pixels).
    at: f32,
    window_left: f32,
    /// The window's size (it hears of it from Windows only later).
    size: (f32, f32),
    /// Since when it appears or goes.
    since: Option<Instant>,
    shown: bool,
}

impl Preview {
    fn set(&mut self, percent: u32, global_x: f32) {
        self.percent = percent;
        self.at = global_x - self.window_left;
    }

    fn hide(&mut self, cx: &mut Context<Self>) {
        if self.shown {
            // From where it is.
            let left = 1. - self.level();
            self.shown = false;
            self.since = Instant::now().checked_sub(PREVIEW_DURATION.mul_f32(left));
            cx.notify();
        }
    }

    fn level(&self) -> f32 {
        let t = self.since.map_or(0., |s| {
            (s.elapsed().as_secs_f32() / PREVIEW_DURATION.as_secs_f32()).min(1.)
        });
        if self.shown { t } else { 1. - t }
    }
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.since.get_or_insert_with(Instant::now);
        let shown = self.level();
        if !self.shown && shown <= 0. {
            window.remove_window();
            return div();
        }
        if shown < 1. || (!self.content.dark && WALLPAPER.lock().unwrap().is_none()) {
            window.request_animation_frame();
        }
        let factor = window.scale_factor();
        let l = layout(
            self.percent,
            self.content.userpic.is_some(),
            text_widths(self.percent, window.text_system()),
        );
        // It grows from the middle of its bottom.
        let k = 0.3 + shown * 0.7;
        let (room, bottom) = self.size;
        let left = (self.at - l.outer.0 / 2.)
            .floor()
            .min(room - l.outer.0)
            .max(0.);
        let v = move |value: f32| gpui::px(value * k / factor);
        let s = move |value: f32| v(device_at(value, l.scale));
        let place = move |(x, y, w, h): Rect| div().absolute().left(v(x)).top(v(y)).w(v(w)).h(v(h));
        let p = palette(self.content.dark);
        let (font_size, line) = font_device(13., l.scale);
        let text = |at: (f32, f32), text: &'static str, color, bold: bool| {
            div()
                .absolute()
                .left(v(at.0))
                .top(v(at.1))
                .whitespace_nowrap()
                .text_size(v(font_size))
                .line_height(v(line))
                .when(bold, |d| d.font_weight(FontWeight::SEMIBOLD))
                .text_color(c(color))
                .child(text)
        };
        let radius = s(6.);
        let background = place(l.inner).rounded(radius).shadow(vec![gpui::BoxShadow {
            color: gpui::hsla(0., 0., 0., 0.3),
            offset: point(gpui::px(0.), s(1.)),
            blur_radius: s(8.),
            spread_radius: gpui::px(0.),
        }]);
        let background = if self.content.dark {
            background.bg(c(tdr_theme::NIGHT_CHAT_BACKGROUND))
        } else {
            let image = WALLPAPER.lock().unwrap().clone();
            let part = l.inner.3 / l.inner.2 * WALLPAPER_WIDTH as f32;
            background.bg(gpui::rgb(0xb8cf9f)).child(
                gpui::canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let Some(image) = image else { return };
                        let source = Bounds::new(
                            point(gpui::DevicePixels(0), gpui::DevicePixels(0)),
                            size(
                                gpui::DevicePixels(WALLPAPER_WIDTH as i32),
                                gpui::DevicePixels(part.round() as i32),
                            ),
                        );
                        let corners = gpui::Corners::all(radius);
                        let _ = window.paint_image_cropped(bounds, corners, image, 0, source);
                    },
                )
                .size_full(),
            )
        };
        let userpic = self.content.userpic.as_ref().map(|u| {
            let place = place(l.userpic);
            match &u.image {
                Some(image) => place.child(gpui::img(image.clone()).size_full().rounded_full()),
                None => {
                    let (top, bottom) = super::userpic_colors(p, u.color);
                    let size = font_device(33. * 13. / 33., l.scale).0;
                    place
                        .rounded_full()
                        .bg(gpui::linear_gradient(
                            180.,
                            gpui::linear_color_stop(c(top), 0.),
                            gpui::linear_color_stop(c(bottom), 1.),
                        ))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(v(size))
                        .line_height(v(line))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.history_peer_userpic_fg))
                        .child(u.initials.clone())
                }
            }
        });
        let bubble_radius = s(16.);
        let bubble = |rect: Rect, color| {
            place(rect)
                .rounded(bubble_radius)
                .rounded_bl(gpui::px(0.))
                .bg(c(color))
        };
        let shadow_h = device_at(2., l.scale);
        let (tail_w, tail_h) = (device_at(6., l.scale), device_at(10., l.scale));
        let tail = |color: tdr_theme::Color, down: f32| {
            let image =
                crate::icons::bubble_tail_image(false, color.rgba(), tail_w as u32, tail_h as u32);
            let pad = crate::icons::TAIL_PAD as f32;
            let (x, y) = (l.bubble.0 - tail_w, l.bubble.1 + l.bubble.3 - tail_h + down);
            gpui::img(image)
                .absolute()
                .left(v(x - pad))
                .top(v(y - pad))
                .w(v(tail_w + 2. * pad))
                .h(v(tail_h + 2. * pad))
        };
        let (bx, by, bw, bh) = l.bubble;
        let bar = p.msg_in_reply_bar_color;
        let outline = s(3.);
        let quote_radius = s(5.);
        let quote = place(l.reply).child(
            gpui::canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    crate::rich_text::paint_quote_sized(
                        bounds,
                        bar,
                        (quote_radius, outline),
                        true,
                        window,
                    );
                },
            )
            .size_full(),
        );
        let picture = div()
            .absolute()
            .left(gpui::px((left + l.outer.0 * (1. - k) / 2.) / factor))
            .top(gpui::px((bottom - l.outer.1 * k) / factor))
            .w(v(l.outer.0))
            .h(v(l.outer.1))
            .child(background)
            .children(userpic)
            .child(bubble((bx, by + shadow_h, bw, bh), p.msg_in_shadow))
            .child(tail(p.msg_in_shadow, shadow_h))
            .child(bubble(l.bubble, p.msg_in_bg))
            .child(tail(p.msg_in_bg, 0.))
            .child(quote)
            .child(text(l.name, NAME, p.msg_in_service_fg, true))
            .child(text(l.reply_text, REPLY, p.history_text_in_fg, false))
            .child(text(l.message, MESSAGE, p.history_text_in_fg, false));
        div()
            .size_full()
            .relative()
            .font_family("Open Sans")
            .opacity(shown)
            .child(picture)
    }
}

/// The preview's window at `place`, pointing to `at` (device pixels on the screen).
fn open_preview(
    content: PreviewContent,
    percent: u32,
    at: f32,
    place: Rect,
    factor: f32,
    cx: &mut App,
) -> Option<WindowHandle<Preview>> {
    let logical = |v: f32| gpui::px(v / factor);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(logical(place.0), logical(place.1)),
            size(logical(place.2), logical(place.3)),
        ))),
        titlebar: None,
        // Shown by `show_preview`, without taking the focus.
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        // (See `tray_menu::open`.)
        window_background: WindowBackgroundAppearance::Opaque,
        app_id: Some("naomirust-desktop".into()),
        ..Default::default()
    };
    let handle = cx
        .open_window(options, |_, cx| {
            cx.new(|_| Preview {
                content,
                percent,
                at: at - place.0,
                window_left: place.0,
                size: (place.2, place.3),
                since: None,
                shown: true,
            })
        })
        .inspect_err(|e| tracing::warn!("scale preview: {e}"))
        .ok()?;
    let _ = handle.update(cx, |_, window, cx| {
        show_preview(window, place);
        // Its new size: Windows' message about it came while the app was busy.
        window.update_scale_factor(cx);
    });
    Some(handle)
}

/// The work area of the screen at a point (left, top, right, bottom).
#[cfg(windows)]
fn screen_at((x, y): (f32, f32)) -> Option<Rect> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let at = POINT {
        x: x as i32,
        y: y as i32,
    };
    let found =
        unsafe { GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut info) };
    let r = info.rcWork;
    found
        .as_bool()
        .then_some((r.left as f32, r.top as f32, r.right as f32, r.bottom as f32))
}

#[cfg(not(windows))]
fn screen_at(_: (f32, f32)) -> Option<Rect> {
    None
}

/// Puts the window to its place over the others: no frame, no focus, clicks go through.
#[cfg(windows)]
fn show_preview(window: &Window, (x, y, w, h): Rect) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
        SetWindowLongPtrW, SetWindowPos, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
    };
    crate::tray_menu::no_frame(window);
    let Ok(RawWindowHandle::Win32(handle)) =
        HasWindowHandle::window_handle(window).map(|h| h.as_raw())
    else {
        return;
    };
    let hwnd = HWND(handle.hwnd.get() as *mut _);
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let more = (WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0 as isize;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | more);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x as i32,
            y as i32,
            w as i32,
            h as i32,
            SWP_SHOWWINDOW | SWP_NOACTIVATE,
        );
    }
}

#[cfg(not(windows))]
fn show_preview(_: &Window, _: Rect) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_as_in_tdesktop() {
        let all = values(0);
        assert_eq!((all.len(), all[0], all[15], all[50]), (51, 50, 125, 300));
        assert_eq!(position(&all, 50), 0.);
        assert_eq!(position(&all, 300), 1.);
        assert_eq!(position(&all, 125), 0.3);
        // A setting between two steps is a value of its own.
        let own = values(112);
        assert_eq!(own.len(), 52);
        assert_eq!(&own[12..15], &[110, 112, 115]);
    }

    #[test]
    fn the_mouse_picks_the_nearest_step() {
        // The seek's middle runs from half its size to the other end.
        assert_eq!(index_at(-20., 319., 19., 51), 0);
        assert_eq!(index_at(9.5, 319., 19., 51), 0);
        assert_eq!(index_at(9.5 + 90., 319., 19., 51), 15);
        assert_eq!(index_at(9.5 + 92.9, 319., 19., 51), 15);
        assert_eq!(index_at(900., 319., 19., 51), 50);
    }

    #[test]
    fn preview_layout_and_place() {
        let l = layout(100, true, [70., 90., 185.2]);
        // 13 + 186 + 13 wide, the userpic beside it on its bottom.
        assert_eq!(l.bubble.2, 212.);
        assert_eq!(l.inner.2, 20. + 40. + 212. + 20.);
        assert_eq!(l.outer.0, l.inner.2 + 18.);
        assert_eq!(l.userpic.1 + l.userpic.3, l.bubble.1 + l.bubble.3);
        // Without a userpic nothing is left for it.
        assert_eq!(layout(100, false, [70., 90., 185.2]).inner.2, 252.);
        // At the screen's left edge the window stays on the screen.
        let sizes = ((150., 80.), (900., 450.));
        let screen = Some((0., 0., 1920., 1040.));
        let place = window_place((100., 700.), 300., sizes, screen);
        assert_eq!((place.0, place.1), (0., 250.));
        assert!(place.2 >= 900.);
        let place = window_place((1500., 700.), 300., sizes, screen);
        assert!(place.0 + place.2 <= 1920.);
    }
}
