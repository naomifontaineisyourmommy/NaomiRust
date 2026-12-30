//! Articles inside of messages (`iv/markdown`, rich messages): the pictures,
//! files, cards and buttons that stand between the paragraphs of the text. The
//! text itself, its headings, lists, quotes and tables are `rich_text`'s.

use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, Context, Corners, FontWeight, MouseButton, Pixels, ScrollWheelEvent,
    SharedString, WeakEntity, Window, canvas, div,
};
use tdr_data::describe::{BotAction, BotButton, ButtonColor};
use tdr_data::media::{GeoView, MediaView};
use tdr_data::rich::{ButtonsAlign, ChannelCard, Object, RelatedArticle};
use tdr_data::tdr_storage::PeerKey;

use super::bot_keyboard::button_label;
use super::{MainView, c, icon, media, text_width_emoji};
use crate::icons::Icon;
use crate::one_line::one_line;
use crate::rich_text::{CARD_SEPARATOR, CARD_THUMB, CardLayout, Layout, Scroller};
use crate::scale::{self, lg, px};

// iv.style: defaultMarkdownButtonRow.
const BUTTON_HEIGHT: f32 = 26.;
const BUTTON_SPACING: f32 = 6.;
const BUTTON_PADDING: f32 = 17.;
const BUTTON_MIN_PADDING: f32 = 4.;
const BUTTON_ICON_EXTRA: f32 = 10.;
const BUTTON_ICON_POSITION: (f32, f32) = (6., 5.);
const BUTTON_FONT: f32 = 13.;
const TINT_BG_OPACITY: f32 = 0.12;
const TINT_RIPPLE_OPACITY: f32 = 0.22;
const DISABLED_OPACITY: f32 = 0.33;

// messageMarkdown: displayMath.
const FORMULA_TEXT: f32 = 16.;
const FORMULA_ERROR: &str = "Invalid formula";
const FORMULA_ERROR_LINE: f32 = 20.;
/// Enough for the text in italic.
const FORMULA_ERROR_WIDTH: f32 = 100.;

// messageMarkdownGroupedMedia.
const SLIDES_MIN_HEIGHT: f32 = 160.;
const NAV_SIZE: f32 = 28.;
const NAV_SKIP: f32 = 8.;
const DOT_SIZE: f32 = 6.;
const DOT_STEP: f32 = 14.;
const DOTS_BOTTOM: f32 = 8.;
const DOTS_BG_OPACITY: f32 = 0.34;
const DOT_OPACITY: f32 = 0.5;
const SLIDE_MS: f32 = 200.;
/// The wheel sideways: this far for a slide, forgotten after a pause.
const SLIDE_WHEEL_STEP: f32 = 60.;
const SLIDE_WHEEL_RESET_MS: u128 = 300;
// defaultMarkdownPlaceholder.
const EMBED_PADDING_Y: f32 = 24.;
const EMBED_BORDER: f32 = 3.;
const EMBED_RADIUS: f32 = 16.;
const EMBED_FONT: f32 = 16.;
const EMBED_LINE: f32 = 24.;
// defaultMarkdownChannel.
const CHANNEL_PADDING: (f32, f32) = (18., 8.);
const CHANNEL_FONT: f32 = 16.;
const CHANNEL_LINE: f32 = 24.;

/// Which picture of a slideshow is shown.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Slide {
    index: usize,
    /// The one before, on its way out, and whether the new one comes from the
    /// right.
    from: Option<(usize, bool, Instant)>,
    /// The wheel's way so far.
    wheel: Option<(f32, Instant)>,
}

/// A wide table's scrollbar held by the mouse.
#[derive(Clone, Copy, Debug)]
pub(super) struct TableDrag {
    key: (PeerKey, i32),
    id: u16,
    mouse: f32,
    at: f32,
    ratio: f32,
    max: f32,
}

/// `msgPadding`: what pictures go over.
pub(crate) fn bubble_padding() -> (f32, f32) {
    (lg(super::MSG_PADDING_X), lg(super::MSG_PADDING_Y))
}

pub(crate) fn is_media(object: &Object) -> bool {
    matches!(
        object,
        Object::Media(_)
            | Object::Slideshow(_)
            | Object::Map { .. }
            | Object::Channel(_)
            | Object::Related(_)
    )
}

fn button_icon(action: &BotAction) -> Option<Icon> {
    match action {
        BotAction::Url(_) | BotAction::UrlAuth(_) => Some(Icon::BotKbUrl),
        BotAction::SwitchInline { .. } => Some(Icon::BotKbSwitch),
        BotAction::Buy => Some(Icon::BotKbPayment),
        BotAction::WebView(_) => Some(Icon::BotKbWebview),
        BotAction::Copy(_) => Some(Icon::BotKbCopy),
        _ => None,
    }
}

/// messageMarkdown's `displayMath`: the padding around a formula.
pub(crate) fn formula_padding() -> (f32, f32) {
    (lg(8.), lg(10.))
}

fn formula_text() -> f32 {
    f32::from(scale::font(FORMULA_TEXT).size)
}

/// A formula on its own lines; one with an error is a short text.
pub(crate) fn formula_size(tex: &str) -> (f32, f32) {
    crate::formula::display_size(tex, formula_text()).unwrap_or_else(|| {
        let text = lg(FORMULA_ERROR_WIDTH) + 2. * lg(8.);
        (text, lg(FORMULA_ERROR_LINE) + 2. * lg(10.))
    })
}

/// `NaturalButtonWidth`.
fn button_width(button: &BotButton, window: &Window) -> f32 {
    let extra = button_icon(&button.action).map_or(0., |_| lg(BUTTON_ICON_EXTRA));
    let text = text_width_emoji(window, &button.text, BUTTON_FONT, FontWeight::SEMIBOLD).ceil();
    (text + 2. * lg(BUTTON_PADDING) + extra).max(lg(BUTTON_HEIGHT))
}

/// The width an object asks for, in the text's band.
pub(crate) fn natural_width(object: &Object, window: &Window) -> f32 {
    match object {
        Object::Media(views) => {
            let most = lg(super::MSG_MAX_WIDTH);
            media::article_media_width(views, most) - 2. * bubble_padding().0
        }
        Object::Buttons { buttons, .. } => {
            let widths: f32 = buttons.iter().map(|b| button_width(b, window)).sum();
            widths + buttons.len().saturating_sub(1) as f32 * lg(BUTTON_SPACING)
        }
        Object::Slideshow(_)
        | Object::Map { .. }
        | Object::Embed { .. }
        | Object::Channel(_)
        | Object::Related(_) => lg(super::MSG_MAX_WIDTH) - 2. * bubble_padding().0,
        Object::Formula(tex) => formula_size(tex).0 + 2. * formula_padding().0,
        Object::Rule | Object::Blank => 0.,
    }
}

/// An object's height at `width`.
pub(crate) fn height(object: &Object, width: f32) -> f32 {
    match object {
        Object::Media(views) => media::article_media_size(views, width).1,
        Object::Buttons { .. } => lg(BUTTON_HEIGHT),
        Object::Formula(tex) => formula_size(tex).1 + 2. * formula_padding().1,
        Object::Rule => lg(1.),
        Object::Blank => scale::font(13.).height,
        Object::Slideshow(views) => {
            let tallest = (views.iter())
                .map(|v| media::article_media_size(std::slice::from_ref(v), width).1)
                .fold(0., f32::max);
            tallest.min(width).max(lg(SLIDES_MIN_HEIGHT))
        }
        Object::Map { w, h, .. } => {
            let natural = width * *h as f32 / (*w).max(1) as f32;
            natural.round().clamp(1., width.max(1.))
        }
        Object::Embed { .. } => lg(EMBED_LINE) + 2. * lg(EMBED_PADDING_Y),
        Object::Channel(_) => lg(CHANNEL_LINE) + 2. * lg(CHANNEL_PADDING.1),
        // Known with its texts (`Layout::card`).
        Object::Related(_) => 0.,
    }
}

/// `DistributeButtonCells`: the row shared by the buttons' natural widths, none
/// narrower than `floor` while there is room.
fn distribute(weights: &[f32], available: f32, spacing: f32, floor: f32) -> Vec<f32> {
    let count = weights.len();
    let free = (available - count.saturating_sub(1) as f32 * spacing).max(0.);
    let floor = if count as f32 * floor > free {
        0.
    } else {
        floor
    };
    let mut pinned = vec![false; count];
    loop {
        let pinned_count = pinned.iter().filter(|p| **p).count();
        let total: f32 = (weights.iter().zip(&pinned))
            .filter(|(_, p)| !**p)
            .map(|(w, _)| w)
            .sum();
        let share = free - pinned_count as f32 * floor;
        let widths: Vec<f32> = (weights.iter().zip(&pinned))
            .map(|(w, p)| {
                if *p {
                    floor
                } else if total > 0. {
                    share * w / total
                } else {
                    0.
                }
            })
            .collect();
        let mut added = false;
        for (k, w) in widths.iter().enumerate() {
            if !pinned[k] && *w < floor - 0.01 {
                pinned[k] = true;
                added = true;
            }
        }
        if !added {
            return widths;
        }
    }
}

/// A line of a card's text, cut at its end.
fn card_line(
    text: String,
    (x, y, w): (f32, f32, f32),
    (size, line): (f32, f32),
    color: tdr_theme::Color,
    weight: FontWeight,
) -> gpui::Div {
    let font = scale::font(size);
    div()
        .absolute()
        .left(gpui::px(x))
        .top(gpui::px(y))
        .w(gpui::px(w))
        .h(gpui::px(line))
        .flex()
        .items_center()
        .text_size(font.size)
        .line_height(font.line_height())
        .font_weight(weight)
        .text_color(c(color))
        .child(div().w(gpui::px(w)).child(one_line(text)))
}

/// `ClickHandler`s of the cards: a press and a release over the same card.
fn clickable(
    area: gpui::Div,
    id: String,
    view: &WeakEntity<MainView>,
    act: impl Fn(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
) -> AnyElement {
    let view = view.clone();
    area.id(SharedString::from(id))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| act(this, window, cx));
        })
        .into_any_element()
}

impl MainView {
    /// `PaintDisplayMathBlock`; `scrolled`: how far a wide one is moved.
    fn render_formula(
        &self,
        tex: &str,
        w: f32,
        h: f32,
        scrolled: Option<f32>,
        out: bool,
    ) -> AnyElement {
        let p = self.palette();
        let color = if out {
            p.history_text_out_fg
        } else {
            p.history_text_in_fg
        };
        if crate::formula::display_size(tex, formula_text()).is_none() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(scale::font(13.).size)
                .italic()
                .text_color(c(color))
                .child(FORMULA_ERROR)
                .into_any_element();
        }
        let tex = tex.to_string();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let (full, _) = formula_size(&tex);
                let x = scrolled.map_or((w - full) / 2., |at| -at);
                let at = bounds.origin + gpui::point(gpui::px(x), gpui::px(0.));
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    crate::formula::paint_display(
                        &tex,
                        formula_text(),
                        at,
                        c(color).into(),
                        window,
                    );
                });
            },
        )
        .w(gpui::px(w))
        .h(gpui::px(h))
        .into_any_element()
    }

    /// The objects over the text, each at its place. `top` are the bubble's
    /// corners, for a picture that starts it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_article_objects(
        &self,
        layout: &Layout,
        key: (PeerKey, i32),
        out: bool,
        live: bool,
        top: Option<(Pixels, Pixels)>,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> Vec<AnyElement> {
        let mut elements = Vec::new();
        for (object, bounds, index) in layout.objects() {
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let element = match object.as_ref() {
                Object::Rule | Object::Blank => continue,
                Object::Formula(tex) => {
                    let id = crate::rich_text::FORMULA_SCROLL | index as u16;
                    let at = (layout.scrollers().iter()).find(|s| s.id == id);
                    self.render_formula(tex, w, h, at.map(|s| s.at), out)
                }
                Object::Media(views) => {
                    let Some(plan) = self.article_plan(views, key.1) else {
                        continue;
                    };
                    let (own, _) = media::article_media_size(views, w);
                    let zero = gpui::px(0.);
                    // Rounded with the bubble when it takes its whole width.
                    let (tl, tr) = match top {
                        Some(corners) if index == 0 && own >= w - 0.5 => corners,
                        _ => (zero, zero),
                    };
                    let corners = Corners {
                        top_left: tl,
                        top_right: tr,
                        bottom_left: zero,
                        bottom_right: zero,
                    };
                    // The message's menu has "Save Image" over a photo.
                    let photo = match views.as_slice() {
                        [MediaView::Photo { photo, .. }] if live => Some(photo.clone()),
                        _ => None,
                    };
                    let view = view.clone();
                    div()
                        .absolute()
                        .top_0()
                        .left(gpui::px((w - own) / 2.))
                        .on_mouse_down(gpui::MouseButton::Right, move |_, _, cx| {
                            if let Some(photo) = &photo {
                                let _ = view.update(cx, |this, _| {
                                    this.text_ui.menu_photo = Some((key.1, photo.clone()));
                                });
                            }
                        })
                        .child(self.render_media(
                            &plan,
                            key,
                            (own, h),
                            corners,
                            (out, true, true),
                            window,
                        ))
                        .into_any_element()
                }
                Object::Buttons { align, buttons } => self.render_article_buttons(
                    buttons,
                    *align,
                    (key, index),
                    w,
                    (out, live),
                    view,
                    window,
                ),
                Object::Slideshow(views) => {
                    let corners = Corners {
                        top_left: top.filter(|_| index == 0).map_or(gpui::px(0.), |t| t.0),
                        top_right: top.filter(|_| index == 0).map_or(gpui::px(0.), |t| t.1),
                        bottom_left: gpui::px(0.),
                        bottom_right: gpui::px(0.),
                    };
                    self.render_slideshow(views, (key, index), (w, h), corners, out, view, window)
                }
                Object::Map { geo, .. } => {
                    self.render_article_map(object, geo, (key, index), (w, h), view, window)
                }
                Object::Embed { url } => self.render_embed(url, (key, index), (w, h), view),
                Object::Channel(card) => {
                    self.render_channel_card(card, (key, index), (w, h), view, window)
                }
                Object::Related(card) => {
                    let Some(layout) = layout.card(index) else {
                        continue;
                    };
                    self.render_related(card, layout, (key, index), (w, h), view)
                }
            };
            elements.push(
                div()
                    .absolute()
                    .left(bounds.origin.x)
                    .top(bounds.origin.y)
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .child(element)
                    .into_any_element(),
            );
        }
        for (avatar, bounds) in layout.avatars() {
            let round = Corners::all(bounds.size.height / 2.);
            elements.push(
                div()
                    .absolute()
                    .left(bounds.origin.x)
                    .top(bounds.origin.y)
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .child(self.small_photo(avatar, key, round))
                    .into_any_element(),
            );
        }
        if live {
            for scroller in layout.scrollers() {
                elements.extend(self.render_scroller(scroller, key, view));
            }
        }
        elements
    }

    /// A photo's small size in the element.
    fn small_photo(
        &self,
        view: &MediaView,
        key: (PeerKey, i32),
        corners: Corners<Pixels>,
    ) -> AnyElement {
        let MediaView::Photo { photo, .. } = view else {
            return div().into_any_element();
        };
        self.media_ui.set_origin(Some(key));
        // The `m` size (320 px), else the nearest.
        let size = (photo.sizes.iter())
            .find(|s| s.kind == "m")
            .or_else(|| photo.large());
        let stripped =
            (photo.stripped.clone()).map(|b| (format!("stripped:photo:{}", photo.id), b));
        let fill = self.palette().window_bg_over;
        self.picture_canvas(size.map(|s| photo.file(s)), stripped, fill, corners, false)
    }

    /// `SlideshowMediaBlock`: one picture at a time, the arrows at the sides,
    /// the dots at the bottom.
    #[allow(clippy::too_many_arguments)]
    fn render_slideshow(
        &self,
        views: &[MediaView],
        (key, index): ((PeerKey, i32), usize),
        (w, h): (f32, f32),
        corners: Corners<Pixels>,
        out: bool,
        view: &WeakEntity<Self>,
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let count = views.len();
        let slide = (self.text_ui.slides.get(&(key, index)).copied()).unwrap_or_default();
        let shown = slide.index.min(count - 1);
        let way = slide.from.and_then(|(from, forward, start)| {
            let t = start.elapsed().as_secs_f32() * 1000. / SLIDE_MS;
            (t < 1. && from < count).then(|| {
                let left = t - 1.;
                (from, forward, (1. - left * left).max(0.).sqrt())
            })
        });
        let picture = |k: usize, x: f32| {
            let plan = self.article_plan(std::slice::from_ref(&views[k]), key.1)?;
            let element = self.render_media(&plan, key, (w, h), corners, (out, true, true), window);
            Some(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(x))
                    .w(gpui::px(w))
                    .h(gpui::px(h))
                    .child(element),
            )
        };
        let mut root = div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .overflow_hidden()
            .bg(c(p.window_bg_over));
        if let Some((from, forward, t)) = way {
            let side = if forward { 1. } else { -1. };
            root = root
                .children(picture(from, -side * w * t))
                .children(picture(shown, side * w * (1. - t)))
                .child(
                    canvas(
                        |_, _, _| {},
                        |_, _, window, _| window.request_animation_frame(),
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(gpui::px(1.)),
                );
        } else {
            root = root.children(picture(shown, 0.));
        }
        // The dots over a soft dark band.
        let (dot, step) = (lg(DOT_SIZE), lg(DOT_STEP));
        let room = w - 2. * lg(NAV_SKIP) - step;
        let visible = ((room / step) as usize).clamp(1, count);
        let first = shown.saturating_sub(visible / 2).min(count - visible);
        let band = visible as f32 * step;
        let mut dots = div()
            .absolute()
            .left(gpui::px((w - band) / 2.))
            .top(gpui::px(h - lg(DOTS_BOTTOM) - step))
            .w(gpui::px(band))
            .h(gpui::px(step))
            .rounded(gpui::px(step / 2.))
            .shadow(vec![gpui::BoxShadow {
                color: gpui::hsla(0., 0., 0., DOTS_BG_OPACITY),
                offset: gpui::point(gpui::px(0.), gpui::px(0.)),
                blur_radius: gpui::px(step / 2.),
                spread_radius: gpui::px(0.),
            }]);
        for k in 0..visible {
            let mut color = gpui::white();
            if first + k != shown {
                color.a = DOT_OPACITY;
            }
            dots = dots.child(
                div()
                    .absolute()
                    .left(gpui::px(k as f32 * step + (step - dot) / 2.))
                    .top(gpui::px((step - dot) / 2.))
                    .size(gpui::px(dot))
                    .rounded(gpui::px(dot / 2.))
                    .bg(color),
            );
        }
        root = root.child(dots);
        let size = lg(NAV_SIZE);
        for (forward, x) in [(false, lg(NAV_SKIP)), (true, w - lg(NAV_SKIP) - size)] {
            let glyph = if forward {
                Icon::BoxForward
            } else {
                Icon::BoxBack
            };
            let over = p.window_bg_over;
            let button = div()
                .absolute()
                .left(gpui::px(x))
                .top(gpui::px((h - size) / 2.))
                .size(gpui::px(size))
                .rounded(gpui::px(size / 2.))
                .bg(c(p.window_bg))
                .hover(move |s| s.bg(c(over)))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(glyph, p.window_sub_text_fg, window));
            let id = format!("slide-{}-{}-{index}-{forward}", key.0.id, key.1);
            root = root.child(clickable(button, id, view, move |this, _, cx| {
                this.move_slide((key, index), count, forward);
                cx.notify();
            }));
        }
        let view = view.clone();
        root.on_scroll_wheel(move |e: &ScrollWheelEvent, window, cx| {
            let d = e.delta.pixel_delta(window.line_height());
            if d.x.abs() <= d.y.abs() {
                return;
            }
            cx.stop_propagation();
            let _ = view.update(cx, |this, cx| {
                let slide = this.text_ui.slides.entry((key, index)).or_default();
                let before = (slide.wheel)
                    .filter(|(_, at)| at.elapsed().as_millis() < SLIDE_WHEEL_RESET_MS)
                    .map_or(0., |(way, _)| way);
                let way = before - f32::from(d.x);
                let turns = way.abs() >= SLIDE_WHEEL_STEP;
                slide.wheel = Some((if turns { 0. } else { way }, Instant::now()));
                if turns {
                    this.move_slide((key, index), count, way > 0.);
                    cx.notify();
                }
            });
        })
        .into_any_element()
    }

    fn move_slide(&mut self, id: ((PeerKey, i32), usize), count: usize, forward: bool) {
        let slide = self.text_ui.slides.entry(id).or_default();
        let from = slide.index.min(count - 1);
        slide.index = if forward {
            (from + 1) % count
        } else {
            (from + count - 1) % count
        };
        slide.from = Some((from, forward, Instant::now()));
    }

    /// `MapMediaBlock`: the map with its pin, a click opens the place.
    fn render_article_map(
        &self,
        object: &Object,
        geo: &GeoView,
        (key, index): ((PeerKey, i32), usize),
        (w, h): (f32, f32),
        view: &WeakEntity<Self>,
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        self.media_ui.set_origin(Some(key));
        let pin = crate::icons::icon_width(Icon::MapPoint, window);
        let map = self.picture_canvas(
            object.map(),
            None,
            p.msg_service_bg,
            Corners::default(),
            false,
        );
        let area = div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .child(map)
            .child(
                div()
                    .absolute()
                    .left(gpui::px((w - pin) / 2.))
                    .top(gpui::px(h / 2. - lg(42.)))
                    .child(icon(Icon::MapPoint, p.map_point_drop, window))
                    .child(div().absolute().left_0().top_0().child(icon(
                        Icon::MapPointInner,
                        p.map_point_dot,
                        window,
                    ))),
            );
        let (lat, long) = (geo.lat, geo.long);
        let url = format!("https://maps.google.com/maps?q={lat},{long}&ll={lat},{long}&z=16");
        let id = format!("article-map-{}-{}-{index}", key.0.id, key.1);
        clickable(area, id, view, move |this, window, cx| {
            this.open_url(&url, window, cx);
        })
    }

    /// A page inside of the article: "Click to View" opens it in the browser.
    fn render_embed(
        &self,
        url: &str,
        (key, index): ((PeerKey, i32), usize),
        (w, h): (f32, f32),
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(EMBED_FONT);
        let area = div()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .rounded(px(EMBED_RADIUS))
            .border(px(EMBED_BORDER))
            .border_color(c(p.window_active_text_fg))
            .bg(c(p.window_bg_over))
            .flex()
            .items_center()
            .justify_center()
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(p.window_active_text_fg))
            .child("Click to View");
        if url.is_empty() {
            return area.into_any_element();
        }
        let url = url.to_string();
        let id = format!("article-embed-{}-{}-{index}", key.0.id, key.1);
        clickable(area, id, view, move |this, window, cx| {
            this.open_hidden_url(&url, window, cx);
        })
    }

    /// `ChannelMediaBlock`: the title and "Join" until we are in it.
    fn render_channel_card(
        &self,
        card: &ChannelCard,
        (key, index): ((PeerKey, i32), usize),
        (w, h): (f32, f32),
        view: &WeakEntity<Self>,
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let peer = PeerKey::channel(card.id);
        let pad = lg(CHANNEL_PADDING.0);
        let joined = self.dialogs.iter().any(|d| d.peer == peer);
        let join = "Join";
        let join_w = if joined {
            pad
        } else {
            text_width_emoji(window, join, CHANNEL_FONT, FontWeight::SEMIBOLD).ceil() + 2. * pad
        };
        let line = lg(CHANNEL_LINE);
        let title_w = (w - pad - join_w).max(1.);
        let title = card_line(
            card.title.clone(),
            (pad, (h - line) / 2., title_w),
            (CHANNEL_FONT, line),
            p.window_fg,
            FontWeight::SEMIBOLD,
        );
        let id = format!("article-channel-{}-{}-{index}", key.0.id, key.1);
        let username = card.username.clone();
        let area = div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .bg(c(p.window_bg_over))
            .child(title);
        let mut root = div().relative().child(clickable(
            area,
            id.clone(),
            view,
            move |this, window, cx| match &username {
                Some(name) => this.open_url(&format!("https://t.me/{name}"), window, cx),
                None => this.go_to_original(peer, None, window, cx),
            },
        ));
        if !joined {
            let button = div()
                .absolute()
                .top_0()
                .left(gpui::px(w - join_w))
                .w(gpui::px(join_w))
                .h(gpui::px(h))
                .child(card_line(
                    join.into(),
                    (pad, (h - line) / 2., join_w - pad),
                    (CHANNEL_FONT, line),
                    p.window_active_text_fg,
                    FontWeight::SEMIBOLD,
                ));
            let join = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                let _ = this.commands.send(crate::bridge::Command::Join(peer));
                cx.notify();
            };
            root = root.child(clickable(button, format!("{id}-join"), view, join));
        }
        root.into_any_element()
    }

    /// `PaintRelatedArticleBlock`.
    fn render_related(
        &self,
        card: &RelatedArticle,
        layout: &CardLayout,
        (key, index): ((PeerKey, i32), usize),
        (w, h): (f32, f32),
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let mut area = div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .bg(c(p.window_bg));
        for (k, (y, size, line, text)) in layout.lines.iter().enumerate() {
            let (color, weight) = if k < layout.parts.0 {
                (p.window_fg, FontWeight::SEMIBOLD)
            } else if k < layout.parts.1 {
                (p.window_fg, FontWeight::NORMAL)
            } else {
                (p.window_sub_text_fg, FontWeight::NORMAL)
            };
            let place = (layout.text_x, *y, layout.text_w + 1.);
            area = area.child(card_line(
                text.clone(),
                place,
                (*size, *line),
                color,
                weight,
            ));
        }
        if let (Some((x, y)), Some(photo)) = (layout.thumb, &card.photo) {
            area = area.child(
                div()
                    .absolute()
                    .left(gpui::px(x))
                    .top(gpui::px(y))
                    .size(px(CARD_THUMB))
                    .child(self.small_photo(photo, key, Corners::default())),
            );
        }
        let area = area.child(
            div()
                .absolute()
                .left_0()
                .top(gpui::px(h - lg(CARD_SEPARATOR)))
                .w(gpui::px(w))
                .h(px(CARD_SEPARATOR))
                .bg(c(p.box_divider_bg)),
        );
        let url = card.url.clone();
        let id = format!("article-related-{}-{}-{index}", key.0.id, key.1);
        clickable(area, id, view, move |this, window, cx| {
            this.open_hidden_url(&url, window, cx);
        })
    }

    /// A wide table: the wheel sideways and its bar move it.
    fn render_scroller(
        &self,
        scroller: &Scroller,
        key: (PeerKey, i32),
        view: &WeakEntity<Self>,
    ) -> [AnyElement; 2] {
        let place = |b: Bounds<Pixels>| {
            div()
                .absolute()
                .left(b.origin.x)
                .top(b.origin.y)
                .w(b.size.width)
                .h(b.size.height)
        };
        let Scroller { id, at, max, .. } = *scroller;
        let wheel_view = view.clone();
        let table =
            place(scroller.viewport).on_scroll_wheel(move |e: &ScrollWheelEvent, window, cx| {
                let d = e.delta.pixel_delta(window.line_height());
                let way = if e.modifiers.shift && d.x == gpui::Pixels::ZERO {
                    d.y
                } else {
                    d.x
                };
                if way.abs() <= d.y.abs() && !e.modifiers.shift {
                    return;
                }
                cx.stop_propagation();
                let _ = wheel_view.update(cx, |this, cx| {
                    this.scroll_table(key, id, (at - f32::from(way)).clamp(0., max));
                    cx.notify();
                });
            });
        let view = view.clone();
        let free = f32::from(scroller.track.size.width - scroller.thumb.size.width).max(1.);
        let (thumb_x, thumb_w) = (
            f32::from(scroller.thumb.origin.x - scroller.track.origin.x),
            f32::from(scroller.thumb.size.width),
        );
        let origin: std::rc::Rc<std::cell::Cell<f32>> = Default::default();
        let set = origin.clone();
        let bar = place(scroller.track)
            .child(
                canvas(
                    move |b, _, _| set.set(f32::from(b.origin.x)),
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                cx.stop_propagation();
                let mouse = f32::from(e.position.x);
                let x = mouse - origin.get();
                // Beside the thumb: its middle goes under the mouse.
                let at = if (thumb_x..thumb_x + thumb_w).contains(&x) {
                    at
                } else {
                    ((x - thumb_w / 2.) * max / free).clamp(0., max)
                };
                let _ = view.update(cx, |this, cx| {
                    this.scroll_table(key, id, at);
                    this.table_drag = Some(TableDrag {
                        key,
                        id,
                        mouse,
                        at,
                        ratio: max / free,
                        max,
                    });
                    cx.notify();
                });
            });
        [table.into_any_element(), bar.into_any_element()]
    }

    fn scroll_table(&mut self, key: (PeerKey, i32), id: u16, at: f32) {
        let scroll = &mut self.text_ui.views.entry(key).or_default().scroll;
        match scroll.iter_mut().find(|(k, _)| *k == id) {
            Some(saved) => saved.1 = at,
            None => scroll.push((id, at)),
        }
    }

    pub(super) fn table_drag_moved(&mut self, x: f32, cx: &mut Context<Self>) {
        if let Some(d) = self.table_drag {
            let at = (d.at + (x - d.mouse) * d.ratio).clamp(0., d.max);
            self.scroll_table(d.key, d.id, at);
            cx.notify();
        }
    }

    /// `PaintButtonRow`: pills over the row's width or at a side of it.
    #[allow(clippy::too_many_arguments)]
    fn render_article_buttons(
        &self,
        buttons: &[BotButton],
        align: ButtonsAlign,
        ((peer, msg_id), index): ((PeerKey, i32), usize),
        width: f32,
        (out, live): (bool, bool),
        view: &WeakEntity<Self>,
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let spacing = lg(BUTTON_SPACING);
        let natural: Vec<f32> = buttons.iter().map(|b| button_width(b, window)).collect();
        let total: f32 =
            natural.iter().sum::<f32>() + buttons.len().saturating_sub(1) as f32 * spacing;
        let (widths, mut x) = if align == ButtonsAlign::Stretch || total > width {
            (distribute(&natural, width, spacing, lg(BUTTON_HEIGHT)), 0.)
        } else {
            let x = match align {
                ButtonsAlign::Center => (width - total) / 2.,
                ButtonsAlign::Right => width - total,
                _ => 0.,
            };
            (natural, x)
        };
        let font = scale::font(BUTTON_FONT);
        let radius = BUTTON_HEIGHT / 2.;
        let tint = |color: tdr_theme::Color, alpha: f32| {
            let mut tinted = c(color);
            tinted.a = alpha;
            tinted
        };
        let mut row = div().relative().w(gpui::px(width)).h(px(BUTTON_HEIGHT));
        for (k, (button, w)) in buttons.iter().zip(widths).enumerate() {
            let (bg, ripple, fg) = match button.color {
                ButtonColor::Primary if out => (
                    c(p.msg_out_reply_bar_color),
                    c(p.msg_file_out_bg),
                    p.msg_out_bg,
                ),
                ButtonColor::Primary => (
                    c(p.active_button_bg),
                    c(p.active_button_bg_ripple),
                    p.active_button_fg,
                ),
                ButtonColor::Success | ButtonColor::Danger => {
                    let color = if button.color == ButtonColor::Success {
                        p.history_peer2_name_fg
                    } else {
                        p.history_peer1_name_fg
                    };
                    (
                        tint(color, TINT_BG_OPACITY),
                        tint(color, TINT_RIPPLE_OPACITY),
                        color,
                    )
                }
                ButtonColor::Normal if out => (
                    tint(p.msg_out_reply_bar_color, TINT_BG_OPACITY),
                    tint(p.msg_out_reply_bar_color, TINT_RIPPLE_OPACITY),
                    p.msg_out_reply_bar_color,
                ),
                ButtonColor::Normal => {
                    (c(p.window_bg_over), c(p.window_bg_ripple), p.window_bold_fg)
                }
            };
            let id = SharedString::from(format!("article-{}-{msg_id}-{index}-{k}", peer.id));
            let radii = (radius, radius, radius, radius);
            let disabled = button.action == BotAction::Disabled;
            let action = button.action.clone();
            let bounds_set = self.bot_button_bounds.clone();
            let bounds_map = self.bot_button_bounds.clone();
            let (set_id, down_id) = (id.clone(), id.clone());
            let (view_down, view_up, view) = (view.clone(), view.clone(), view.clone());
            let label_w = (w - 2. * lg(BUTTON_MIN_PADDING)).max(1.);
            row = row.child(
                div()
                    .id(id.clone())
                    .absolute()
                    .top_0()
                    .left(gpui::px(x))
                    .w(gpui::px(w))
                    .h(px(BUTTON_HEIGHT))
                    .rounded(px(radius))
                    .bg(bg)
                    .when(disabled, |d| d.opacity(DISABLED_OPACITY))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(fg))
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                bounds_set.borrow_mut().insert(set_id.clone(), bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .children(self.rounded_ripple(&id, radii, ripple))
                    .child(button_label(button, label_w, fg, BUTTON_FONT, window))
                    .children(button_icon(&button.action).map(|glyph| {
                        div()
                            .absolute()
                            .right(px(BUTTON_ICON_POSITION.0))
                            .top(px(BUTTON_ICON_POSITION.1))
                            .child(icon(glyph, fg, window))
                    }))
                    .when(live && !disabled, |d| {
                        d.cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                                cx.stop_propagation();
                                let origin = bounds_map
                                    .borrow()
                                    .get(&down_id)
                                    .map(|b: &Bounds<Pixels>| b.origin);
                                let _ = view_down.update(cx, |this, cx| {
                                    let center = origin.map_or((0., 0.), |o| {
                                        (
                                            f32::from(e.position.x - o.x),
                                            f32::from(e.position.y - o.y),
                                        )
                                    });
                                    this.press_button(down_id.clone(), center);
                                    cx.notify();
                                });
                            })
                            .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                                let _ = view_up.update(cx, |this, cx| {
                                    this.release_buttons();
                                    cx.notify();
                                });
                            })
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.press_bot_button(peer, msg_id, &action, window, cx);
                                    cx.notify();
                                });
                            })
                    }),
            );
            x += w + spacing;
        }
        row.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::distribute;

    #[test]
    fn rows_are_shared_by_natural_widths() {
        assert_eq!(distribute(&[100.], 300., 6., 26.), vec![300.]);
        let widths = distribute(&[100., 200.], 306., 6., 26.);
        assert!((widths[0] - 100.).abs() < 0.01 && (widths[1] - 200.).abs() < 0.01);
        // A cell under the floor gets it, the rest share what is left.
        let widths = distribute(&[1., 100.], 106., 6., 26.);
        assert!((widths[0] - 26.).abs() < 0.01 && (widths[1] - 74.).abs() < 0.01);
    }
}
