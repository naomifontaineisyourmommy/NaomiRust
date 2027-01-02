//! A profile's gifts (`Info::PeerGifts`): the page with its cards, its menu and the
//! collectibles pinned round the userpic.

use crate::ui::GiftLayer;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderImage, SharedString, StatefulInteractiveElement, Styled, Window, canvas,
    div, point, prelude::FluentBuilder,
};
use resvg::tiny_skia::{
    Color as SkColor, FillRule, Paint, PathBuilder, Pixmap, PremultipliedColorU8, Rect, Transform,
};
use tdr_data::gifts::{Backdrop, Gift, GiftKind, GiftsFilter, Resale, Unique};
use tdr_data::tdr_storage::PeerKey;

use super::{InfoPage, ListAct, Place};
use crate::anim;
use crate::bridge::profile::Request;
use crate::icons::{Icon, icon};
use crate::popup_menu::{Entry as MenuEntry, MenuAction, PopupMenu};
use crate::present;
use crate::scale::{self, lg, px};
use crate::ui::layers::LayerBox;
use crate::ui::{MainView, c, text_width};

/// `giftBoxPadding`, `giftBoxGiftSkip`, `giftBoxGiftSmall`, `giftBoxGiftRadius`.
const PADDING: f32 = 11.;
const TOP: f32 = 24.;
const SKIP: (f32, f32) = (10., 8.);
/// `boxWideWidth` holds three cards.
const CARD_MIN: f32 = (364. - 2. * PADDING - 2. * SKIP.0) / 3.;
const CARD_H: f32 = 108.;
pub(super) const CARD_RADIUS: f32 = 12.;
const STICKER: f32 = 80.;
/// `giftBoxSmallStickerTop`.
const STICKER_TOP: f32 = 16.;
const BADGE_SIDE: f32 = 24.;
const BADGE_SKIP: f32 = 2.;
const BADGE_FONT: f32 = 10.;
/// `giftListAboutMargin`.
const PRICE: (f32, f32) = (8., 4.);
const PRICE_BOTTOM: f32 = 4.;
const ABOUT_MARGIN: f32 = 24.;
const ABOUT_SIDE: f32 = 12.;
const ABOUT_FONT: f32 = 14.;
const ABOUT_LINE: f32 = 20.;
/// `giftBoxTabs*`: the collections over the gifts.
const TABS_MARGIN: (f32, f32) = (20., 4.);
const TAB_PADDING: (f32, f32) = (8., 2.);
const TAB_SKIP: f32 = 2.;
const TABS_SKIP: f32 = 6.;

/// The pinned gifts of a header: how many, their size and glow, how long they
/// appear.
const MAX_PINNED: usize = 6;
const PINNED: f32 = 20.;
const PINNED_GLOW: f32 = 40.;
const PINNED_MS: f32 = 400.;

#[derive(Default)]
pub(super) struct GiftList {
    pub(super) list: Vec<Gift>,
    pub(super) total: i32,
    pub(super) next: bool,
    pub(super) loading: bool,
    pub(super) loaded: bool,
    pub(super) came: Option<Instant>,
}

/// A symbol of the pattern: its place as parts of the cover, its scale and opacity.
pub(in crate::ui) const PATTERN: [(f32, f32, bool, f32); 18] = [
    (0.5, 0.066, false, 0.2),
    (0.177, 0.168, false, 0.2),
    (0.822, 0.168, false, 0.2),
    (0.37, 0.168, true, 0.3),
    (0.63, 0.168, true, 0.3),
    (0.277, 0.308, false, 0.3),
    (0.723, 0.308, false, 0.3),
    (0.13, 0.42, false, 0.2),
    (0.87, 0.42, false, 0.2),
    (0.27, 0.533, true, 0.3),
    (0.73, 0.533, true, 0.3),
    (0.2, 0.73, false, 0.2),
    (0.8, 0.73, false, 0.2),
    (0.302, 0.825, true, 0.3),
    (0.698, 0.825, true, 0.3),
    (0.5, 0.876, true, 0.2),
    (0.144, 0.936, false, 0.2),
    (0.856, 0.936, false, 0.2),
];

/// `PaintBgPoints`: a backdrop's symbols over `(left, top, w, h)`, small on a
/// card, larger on a box's cover.
pub(super) fn pattern(
    symbol: i64,
    color: u32,
    (left, top, w, h): (f32, f32, f32, f32),
    small: bool,
) -> Vec<AnyElement> {
    let base = crate::custom_emoji::size_large() as f32 / scale::get();
    let color = gpui::Hsla::from(gpui::rgb(color));
    let scales = if small { (0.45, 0.55) } else { (0.7, 0.85) };
    (PATTERN.iter())
        .map(|&(x, y, large, opacity)| {
            let side = base * if large { scales.1 } else { scales.0 };
            let device = (side * scale::get()).round().max(1.) as u32;
            div()
                .absolute()
                .left(gpui::px(left + x * w - side / 2.))
                .top(gpui::px(top + y * h - side / 2.))
                .size(gpui::px(side))
                .opacity(opacity)
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            crate::custom_emoji::paint_still_in(
                                symbol, device, bounds, color, window,
                            );
                        },
                    )
                    .size_full(),
                )
                .into_any_element()
        })
        .collect()
}

/// A rounded picture with a backdrop's gradient: its middle is `middle` (parts of
/// the size), it ends at half of the width.
pub(super) fn gradient(
    size: (f32, f32),
    corners: (f32, bool),
    middle: f32,
    colors: (u32, u32),
) -> Option<Arc<RenderImage>> {
    gradient_to(size, corners, (middle, size.0 / 2.), colors)
}

/// [`gradient`] that ends `reach` from its middle.
pub(in crate::ui) fn gradient_to(
    (w, h): (f32, f32),
    (radius, only_top): (f32, bool),
    (middle, reach): (f32, f32),
    (center, edge): (u32, u32),
) -> Option<Arc<RenderImage>> {
    let k = scale::get();
    let (dw, dh) = (
        (w * k).round().max(1.) as u32,
        (h * k).round().max(1.) as u32,
    );
    let r = radius * k;
    let reach = (reach * k).round().max(1.);
    let key = (
        dw,
        dh,
        reach.to_bits(),
        r.to_bits(),
        only_top,
        middle.to_bits(),
        center,
        edge,
    );
    crate::vector::cached_drawing(&key, || {
        let mut pixmap = Pixmap::new(dw, dh)?;
        let (fw, fh) = (dw as f32, dh as f32);
        let part = |v: u32, shift: u32| ((v >> shift) & 0xff) as f32;
        for (i, pixel) in pixmap.pixels_mut().iter_mut().enumerate() {
            let x = (i as u32 % dw) as f32 + 0.5;
            let y = (i as u32 / dw) as f32 + 0.5;
            let t = ((x - fw / 2.).hypot(y - fh * middle) / reach).min(1.);
            // How much of the pixel is inside of the round corner.
            let dx = (r - x).max(x - (fw - r)).max(0.);
            let dy = (r - y)
                .max(if only_top { 0. } else { y - (fh - r) })
                .max(0.);
            let cover = (r - dx.hypot(dy) + 0.5).clamp(0., 1.);
            let of = |shift| {
                let v = part(center, shift) + (part(edge, shift) - part(center, shift)) * t;
                (v * cover).round() as u8
            };
            let a = (255. * cover).round() as u8;
            if let Some(color) =
                PremultipliedColorU8::from_rgba(of(16).min(a), of(8).min(a), of(0).min(a), a)
            {
                *pixel = color;
            }
        }
        Some(pixmap)
    })
}

/// An image of [`gradient`] behind everything of its parent.
pub(super) fn behind(image: Option<Arc<RenderImage>>) -> Option<AnyElement> {
    let image = image?;
    Some(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let _ = window.paint_image(bounds, Default::default(), image.clone(), 0, false);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element(),
    )
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(in crate::ui) struct Ribbon {
    pub text: String,
    pub bg: u32,
    /// How opaque `bg` is.
    pub alpha: u8,
    /// Drawn over the first at half strength.
    pub second: Option<u32>,
    pub fg: u32,
    /// A white line round it.
    pub border: bool,
    /// Beside, above and under the text, and its size.
    pub padding: (u8, u8, u8),
    pub font: u8,
}

/// "118.3", "0.05": an amount in billionths of a Gram (`FormatGiftGramAmount`).
pub(super) fn grams(nanos: i64) -> String {
    let whole = present::count_decimal((nanos / 1_000_000_000).clamp(0, i32::MAX.into()) as i32);
    // A tail too small beside the rest isn't told.
    let rest = nanos % 1_000_000_000;
    let rest = if nanos >= 1_000_000_000 {
        rest - rest % 100_000
    } else {
        rest
    };
    match format!("{rest:09}").trim_end_matches('0') {
        "" => whole,
        tail => format!("{whole}.{tail}"),
    }
}

/// The price with its sign (`FormatGiftResaleStars`, `FormatGiftResaleTon`).
pub(super) fn price_text(
    price: Resale,
    in_grams: bool,
    color: tdr_theme::Color,
    window: &Window,
) -> Div {
    let line = div().flex().items_center();
    if in_grams {
        line.child(
            div()
                .px(px(1.))
                .pt(px(2.))
                .child(icon(Icon::PriceGram, color, window)),
        )
        .child(grams(price.nanos))
    } else {
        line.child(
            div()
                .px(px(4.))
                .pt(px(1.))
                .child(icon(Icon::PriceStar, color, window)),
        )
        .child(present::count_decimal(
            price.stars.min(i32::MAX.into()) as i32
        ))
    }
}

/// `ValidateRotatedBadge`: the ribbon over a card's top right corner, and how wide
/// its square picture is (logical pixels).
pub(in crate::ui) fn ribbon(
    ribbon: &Ribbon,
    corner: f32,
    window: &Window,
) -> Option<(Arc<RenderImage>, f32)> {
    let size = f32::from(ribbon.font);
    let font = scale::font(size);
    let line = f32::from(font.line_height());
    let (beside, above, under) = ribbon.padding;
    let [beside, above, under] = [beside, above, under].map(|v| lg(f32::from(v)));
    let text_w = text_width(window, &ribbon.text, size, FontWeight::SEMIBOLD).ceil();
    let own = text_w + 2. * beside;
    let side = own + 2. * line;
    let k = scale::get();
    let device = (side * k).ceil().max(1.) as u32;
    let key = (ribbon.clone(), device, corner.to_bits());
    let image = crate::vector::cached_drawing(&key, || {
        let mut pixmap = Pixmap::new(device, device)?;
        let skip = (own / std::f32::consts::SQRT_2).ceil();
        let turned = Transform::from_scale(k, k)
            .pre_translate(side - skip, 0.)
            .pre_rotate(45.);
        let fill = |rgb: u32, a: f32| {
            let part = |shift: u32| ((rgb >> shift) & 0xff) as f32 / 255.;
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            if let Some(color) = SkColor::from_rgba(part(16), part(8), part(0), a) {
                paint.set_color(color);
            }
            paint
        };
        let band = PathBuilder::from_rect(Rect::from_xywh(
            -5. * own,
            0.,
            12. * own,
            above + line + under,
        )?);
        pixmap.fill_path(
            &band,
            &fill(ribbon.bg, f32::from(ribbon.alpha) / 255.),
            FillRule::Winding,
            turned,
            None,
        );
        if let Some(second) = ribbon.second {
            pixmap.fill_path(&band, &fill(second, 0.5), FillRule::Winding, turned, None);
        }
        if ribbon.border {
            let stroke = resvg::tiny_skia::Stroke {
                width: 1.,
                ..Default::default()
            };
            pixmap.stroke_path(&band, &fill(0xff_ffff, 1.), &stroke, turned, None);
        }
        let ascent = line * 0.78;
        crate::round_overlay::draw_text(
            &mut pixmap,
            &ribbon.text,
            f32::from(font.size),
            &fill(ribbon.fg, 1.),
            turned.pre_translate(beside, above + ascent),
        );
        // The card's round corner.
        let r = corner * k;
        let edge = device as f32 - r;
        for (i, pixel) in pixmap.pixels_mut().iter_mut().enumerate() {
            let x = (i as u32 % device) as f32 + 0.5;
            let y = (i as u32 / device) as f32 + 0.5;
            if x > edge && y < r {
                let cover = (r - (x - edge).hypot(r - y) + 0.5).clamp(0., 1.);
                let of = |v: u8| (f32::from(v) * cover) as u8;
                let a = of(pixel.alpha());
                *pixel = PremultipliedColorU8::from_rgba(
                    of(pixel.red()).min(a),
                    of(pixel.green()).min(a),
                    of(pixel.blue()).min(a),
                    a,
                )?;
            }
        }
        Some(pixmap)
    })?;
    Some((image, device as f32 / k))
}

/// How many cards stand in a row and how wide they are.
fn columns(width: f32, count: usize) -> (usize, f32) {
    let (skip, min) = (lg(SKIP.0), lg(CARD_MIN).floor());
    let room = width - 2. * lg(PADDING);
    let fit = ((room + skip) / (min + skip)).floor().max(1.) as usize;
    let per_row = fit.min(count.max(1));
    let one = ((room + skip) / per_row as f32 - skip)
        .floor()
        .min(2. * min);
    (per_row, one)
}

/// Where the gifts round a userpic stand: from its center, by the size of it
/// (`aw`), and the delay of each while the header folds.
fn pinned_place(i: usize, (acx, top, side): (f32, f32, f32)) -> (f32, f32, f32) {
    let l = lg;
    let acy = top + side / 2.;
    match i {
        0 => (acx / 2. - l(15.), acy - l(13.), 1.6),
        1 => (acx * 2. / 3. - l(4.), top - l(4.), 0.),
        2 => (acx * 2. / 3. - l(9.), top + side - l(16.), 0.9),
        3 => (acx + side / 2. + l(50.), acy - l(13.), 1.6),
        4 => (acx + side / 3. + l(30.), top - l(4.), 0.9),
        _ => (acx + side / 3. + l(40.), top + side - l(13.), 0.),
    }
}

/// How much of a gift is still there: `t` is 1 for an open header.
fn pinned_shown(t: f32, delay: f32) -> f32 {
    const MOST: f32 = 0.32;
    let delay = delay * 0.2;
    if t >= 1. - delay {
        1.
    } else {
        ((t - MOST + delay) / (1. - MOST)).clamp(0., 1.)
    }
}

impl MainView {
    pub(super) fn ask_gifts(&mut self, peer: PeerKey, filter: GiftsFilter, more: bool) {
        let gifts = self.info.gifts.entry((peer, filter)).or_default();
        if gifts.loading {
            return;
        }
        gifts.loading = true;
        self.send_profile(Request::Gifts { peer, filter, more });
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn gifts_page(
        &self,
        place: Place,
        peer: PeerKey,
        filter: GiftsFilter,
        width: f32,
        (offset, view): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        // The layer is only as tall as its gifts.
        let fill = place == Place::Side || self.one_column();
        let loaded = (self.info.gifts.get(&(peer, filter))).is_some_and(|g| g.loaded);
        let least = if fill { view } else { lg(TOP + CARD_H * 2.) };
        let page = div()
            .w(gpui::px(width))
            .when(fill || !loaded, |d| d.min_h(gpui::px(least)))
            .flex()
            .flex_col()
            .bg(c(p.box_divider_bg))
            .children(self.collection_tabs(place, peer, filter, width, window, cx));
        let Some(gifts) = self.info.gifts.get(&(peer, filter)).filter(|g| g.loaded) else {
            return page;
        };
        if gifts.list.is_empty() {
            let room = if fill { view } else { least };
            return page.child(self.no_gifts(place, width, room, cx));
        }
        let (per_row, one) = columns(width, gifts.list.len());
        let (skip, step) = (lg(SKIP.0), lg(CARD_H) + lg(SKIP.1));
        let rows = gifts.list.len().div_ceil(per_row);
        let used = per_row as f32 * (one + skip) - skip;
        let left = ((width - used) / 2.).floor();
        // Closer to the tabs, when they are there.
        let tabs = (self.info.collections.get(&peer)).is_some_and(|l| !l.is_empty());
        let top = lg(if tabs { TABS_SKIP } else { TOP });
        let shown = |row: usize| {
            let y = top + row as f32 * step;
            y + step > offset - view && y < offset + 2. * view
        };
        let cards = (gifts.list.iter().enumerate())
            .filter(|(i, _)| shown(i / per_row))
            .map(|(i, gift)| {
                let at = (
                    left + (i % per_row) as f32 * (one + skip),
                    top + (i / per_row) as f32 * step,
                );
                let size = (one, lg(CARD_H));
                self.gift_card((place, i), peer, gift, at, size, window, cx)
            });
        page.child(
            div()
                .relative()
                .flex_none()
                .w_full()
                .h(gpui::px(
                    top + rows as f32 * step - lg(SKIP.1) + lg(PADDING),
                ))
                .children(cards),
        )
        .child(self.gifts_about(peer, width, window, cx).flex_grow())
    }

    fn gifts_about(&self, peer: PeerKey, width: f32, window: &Window, cx: &gpui::App) -> Div {
        let mine = self.me_peer() == Some(peer);
        let name = self.person_item(peer, cx).map(|i| i.name.clone());
        let name = name.unwrap_or_default();
        let parts: Vec<(String, bool)> = if mine {
            vec![(
                "Click on a gift to convert it to Stars or change its privacy settings.".into(),
                false,
            )]
        } else {
            vec![
                ("These gifts were sent to ".into(), false),
                (name, true),
                (".".into(), false),
            ]
        };
        div()
            .flex_none()
            .w_full()
            .py(px(ABOUT_MARGIN))
            .px(px(ABOUT_SIDE))
            .bg(c(self.palette().box_bg))
            .text_color(c(self.palette().window_sub_text_fg))
            .child(centered_words(
                &parts,
                ABOUT_FONT,
                ABOUT_LINE,
                width - 2. * lg(ABOUT_SIDE),
                window,
            ))
    }

    /// `Ui::SubTabs`: "All Gifts" and the collections, in a row that scrolls.
    fn collection_tabs(
        &self,
        place: Place,
        peer: PeerKey,
        filter: GiftsFilter,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let list = (self.info.collections.get(&peer)).filter(|l| !l.is_empty())?;
        let all = (0, None, "All Gifts".to_string());
        let tabs = std::iter::once(all)
            .chain(list.iter().map(|c| (c.id, c.icon, c.title.clone())))
            .collect();
        let bg = self.palette().box_divider_bg;
        Some(self.sub_tabs(
            ("gifts", place, bg),
            tabs,
            filter.collection,
            width,
            window,
            cx,
            move |this, id| {
                let now = GiftsFilter {
                    collection: id,
                    ..filter
                };
                this.show_gifts(place, now);
            },
        ))
    }

    /// `Ui::SubTabs`: ids, pictures and titles.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sub_tabs(
        &self,
        (what, place, bg): (&'static str, Place, tdr_theme::Color),
        tabs: Vec<(i32, Option<i64>, String)>,
        chosen: i32,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, i32) + Clone + 'static,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(13.);
        let side = crate::custom_emoji::size_normal() as f32 / scale::get();
        let height = lg(TABS_MARGIN.1 * 2. + TAB_PADDING.1 * 2.) + f32::from(font.line_height());
        let tabs = (tabs.into_iter()).map(|(id, picture, title)| {
            let on_click = on_click.clone();
            let active = chosen == id;
            let name = format!("{what}-tab-{}-{id}", place == Place::Side);
            let own = text_width(window, &title, 13., FontWeight::SEMIBOLD).ceil() + 1.;
            div()
                .id(SharedString::from(name))
                .flex_none()
                .flex()
                .items_center()
                .px(px(TAB_PADDING.0))
                .py(px(TAB_PADDING.1))
                .rounded_full()
                .cursor_pointer()
                .bg(c(if active { p.window_bg_ripple } else { bg }))
                .text_color(c(if active {
                    p.window_bold_fg
                } else {
                    p.window_sub_text_fg
                }))
                .children(picture.map(|doc| {
                    div()
                        .relative()
                        .flex_none()
                        .size(gpui::px(side))
                        .mr(px(if title.is_empty() { 0. } else { 4. }))
                        .child(sticker(doc, (0., 0.), side, true))
                }))
                .children((!title.is_empty()).then(|| {
                    div()
                        .w(gpui::px(own))
                        .whitespace_nowrap()
                        .child(title.clone())
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    on_click(this, id);
                    cx.notify();
                }))
        });
        let row = div()
            .flex()
            .gap(px(TAB_SKIP))
            // In the middle while they fit.
            .mx_auto()
            .px(px(TABS_MARGIN.0))
            .children(tabs);
        div()
            .id(SharedString::from(format!(
                "{what}-tabs-{}",
                place == Place::Side
            )))
            .flex_none()
            .bg(c(bg))
            .w(gpui::px(width))
            .h(gpui::px(height))
            .flex()
            .items_center()
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .overflow_x_scroll()
            .child(row)
            .into_any_element()
    }

    /// "No matching gifts" with a way back to all of them.
    fn no_gifts(&self, place: Place, width: f32, view: f32, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let font = scale::font(ABOUT_FONT);
        div()
            .w(gpui::px(width))
            .h(gpui::px(view))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.window_sub_text_fg))
            .child("No matching gifts")
            .child(
                div()
                    .id("gifts-view-all")
                    .cursor_pointer()
                    .text_color(c(p.window_active_text_fg))
                    .child("View All Gifts")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_gifts(place, GiftsFilter::default());
                        cx.notify();
                    })),
            )
    }

    pub(super) fn show_gifts(&mut self, place: Place, filter: GiftsFilter) {
        if let Some(entry) = self.info.stack_mut(place).pages.last_mut()
            && entry.gifts != filter
        {
            entry.gifts = filter;
            entry.scroll.set_offset(Default::default());
            self.page_opened(place);
        }
    }

    /// `GiftButton::paint`.
    #[allow(clippy::too_many_arguments)]
    fn gift_card(
        &self,
        (place, index): (Place, usize),
        owner: PeerKey,
        gift: &Gift,
        (x, y): (f32, f32),
        (w, h): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let id: SharedString = format!("gift-{}-{index}", place == Place::Side).into();
        let unique = gift.unique.as_ref();
        let mut card = div()
            .id(id.clone())
            .absolute()
            .left(gpui::px(x))
            .top(gpui::px(y))
            .w(gpui::px(w))
            .h(gpui::px(h))
            .overflow_hidden()
            .rounded(px(CARD_RADIUS))
            .cursor_pointer();
        card = match unique {
            Some(u) => card.children(self.gift_background(&u.backdrop, u.symbol.doc, (w, h))),
            None => card.bg(c(p.window_bg)).shadow(vec![gpui::BoxShadow {
                color: gpui::hsla(0., 0., 0., 0.12),
                offset: point(gpui::px(0.), gpui::px(1.)),
                blur_radius: px(4.),
                spread_radius: gpui::px(0.),
            }]),
        };
        let side = lg(STICKER);
        card = card.child(sticker(
            gift.doc,
            ((w - side) / 2., lg(STICKER_TOP)),
            side,
            true,
        ));
        if gift.hidden {
            card = card.child(
                div()
                    .absolute()
                    .left(gpui::px((w - lg(32.)) / 2.))
                    .top(gpui::px(lg(STICKER_TOP) + (side - lg(32.)) / 2.))
                    .size(px(32.))
                    .rounded_full()
                    .bg(c(p.msg_date_img_bg))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::GiftHidden, p.premium_button_fg, window)),
            );
        }
        // Who gave it, then the pin.
        let mut left = BADGE_SKIP;
        let badge = |left: f32| {
            div()
                .absolute()
                .left(px(left))
                .top(px(BADGE_SKIP))
                .size(px(BADGE_SIDE))
        };
        if let Some(from) = gift.from.and_then(|from| self.person_item(from, cx)) {
            card = card.child(badge(left).child(self.chat_userpic(BADGE_SIDE, &from)));
            left += BADGE_SIDE + BADGE_SKIP;
        } else if gift.from.is_none() && unique.is_none() {
            card = card.child(badge(left).child(self.hidden_userpic(BADGE_SIDE, window)));
            left += BADGE_SIDE + BADGE_SKIP;
        }
        if let Some(u) = unique.filter(|_| gift.pinned) {
            card = card.child(
                badge(left)
                    .rounded_full()
                    .bg(gpui::rgb(u.backdrop.pattern))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::DialogsPinned, p.premium_button_fg, window)),
            );
        }
        let white = 0xff_ffff;
        let rgb = |color: tdr_theme::Color| color.rgba() >> 8;
        // `lng_gift_limited_of_count`.
        let limited = |count: i32| match count {
            1 => "unique".into(),
            n if n % 1000 != 0 && n < 10_000 => format!("1 of {}", present::count_decimal(n)),
            n => format!("1 of {}", present::count_short(n)),
        };
        let numbered = gift.pinned || self.me_peer() == Some(owner);
        let look = match unique {
            Some(u) if u.resale.is_some() => Some(Ribbon {
                text: "on sale".into(),
                bg: rgb(p.box_text_fg_good),
                alpha: 0xff,
                second: None,
                fg: rgb(p.window_bg),
                border: true,
                padding: (0, 0, 0),
                font: BADGE_FONT as u8,
            }),
            Some(u) if numbered || u.total > 0 => Some(Ribbon {
                text: if numbered {
                    format!("#{}", present::count_decimal(u.num))
                } else {
                    limited(u.total)
                },
                bg: u.backdrop.edge,
                alpha: 0xff,
                second: Some(u.backdrop.pattern),
                fg: white,
                border: false,
                padding: (0, 0, 0),
                font: BADGE_FONT as u8,
            }),
            None if gift.total > 0 || gift.auction => Some(Ribbon {
                text: if gift.auction {
                    "auction".into()
                } else {
                    limited(gift.total)
                },
                bg: rgb(p.window_active_text_fg),
                alpha: 0xff,
                second: None,
                fg: rgb(p.window_bg),
                border: false,
                padding: (0, 0, 0),
                font: BADGE_FONT as u8,
            }),
            _ => None,
        };
        // What it is sold for, at the bottom.
        if let Some((u, price)) = unique.and_then(|u| Some((u, u.resale?))) {
            let font = scale::font(13.);
            let height = f32::from(font.line_height()) + 2. * lg(PRICE.1);
            let pattern = c(tdr_theme::Color(u.backdrop.pattern << 8 | 0xff));
            card = card.child(
                div()
                    .absolute()
                    .left_0()
                    .w_full()
                    .bottom(px(PRICE_BOTTOM))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .h(gpui::px(height))
                            .px(px(PRICE.0))
                            .rounded(gpui::px(height / 2.))
                            .bg(gpui::Rgba { a: 0.8, ..pattern })
                            .flex()
                            .items_center()
                            .text_size(font.size)
                            .line_height(font.line_height())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(gpui::white())
                            .whitespace_nowrap()
                            .child(price_text(
                                price,
                                price.asked_in_grams(),
                                p.premium_button_fg,
                                window,
                            )),
                    ),
            );
        }
        if let Some((image, side)) = look.and_then(|look| ribbon(&look, lg(CARD_RADIUS), window)) {
            card = card.children(behind(Some(image)).map(|picture| {
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .size(gpui::px(side))
                    .child(picture)
            }));
        }
        let hover = id.clone();
        let opened = gift.clone();
        let link = unique.map(|u| u.slug.clone());
        card.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            if *hovered {
                this.button_hovered = Some(hover.clone());
            } else if this.button_hovered.as_ref() == Some(&hover) {
                this.button_hovered = None;
            }
            cx.notify();
        }))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_gift(owner, opened.clone());
            cx.notify();
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                if let Some(slug) = &link {
                    this.open_gift_menu(place, slug.clone(), e.position, false);
                }
                cx.notify();
            }),
        )
        .into_any_element()
    }

    /// A backdrop's gradient and symbols on a card.
    pub(super) fn gift_background(
        &self,
        backdrop: &Backdrop,
        symbol: i64,
        (w, h): (f32, f32),
    ) -> Vec<AnyElement> {
        let colors = (backdrop.center, backdrop.edge);
        let picture = gradient((w, h), (lg(CARD_RADIUS), false), 0.5, colors);
        let mut out: Vec<_> = behind(picture).into_iter().collect();
        if symbol != 0 {
            let more = w / 3.;
            out.extend(pattern(
                symbol,
                backdrop.pattern,
                (-more, 0., w + 2. * more, h),
                true,
            ));
        }
        out
    }

    /// The menu of a collectible.
    pub(super) fn open_gift_menu(
        &mut self,
        place: Place,
        slug: String,
        at: gpui::Point<gpui::Pixels>,
        right: bool,
    ) {
        let act = |act| MenuAction::InfoList(place, act);
        let me = self.me_peer();
        let mut lists = self.info.gifts.values().flat_map(|g| g.list.iter());
        let known = lists.find_map(|g| g.unique.as_ref().filter(|u| u.slug == slug));
        // `MakeOfferToBuy`: another person's that takes offers.
        let offers = (known.or_else(|| self.info.gift_box.unique().filter(|u| u.slug == slug)))
            .is_some_and(|u| {
                let user = |o: PeerKey| o.kind == tdr_data::tdr_storage::PeerKind::User;
                u.offers && u.owner.is_some_and(|o| user(o) && Some(o) != me)
            });
        let link = format!("https://t.me/nft/{slug}");
        self.info.gift_link = slug;
        let mut entries = vec![
            MenuEntry::action("Copy Link", Icon::MenuCopy, act(ListAct::GiftLink)),
            MenuEntry::action("Share", Icon::MenuShare, MenuAction::ShareLink(link)),
        ];
        if offers {
            let offer = MenuEntry::action("Offer to Buy", Icon::MenuEarn, act(ListAct::Stub));
            entries.push(offer);
        }
        let menu = PopupMenu::new(entries, true, at);
        self.open_popup(if right { menu.top_right_origin() } else { menu });
    }

    /// The page's "⋮" (`InnerWidget::fillMenu`).
    pub(super) fn gifts_menu(&self, place: Place, now: GiftsFilter) -> Vec<MenuEntry> {
        let act = |filter| MenuAction::InfoList(place, ListAct::Gifts(filter));
        let sorted = GiftsFilter {
            by_value: !now.by_value,
            ..now
        };
        let mut e = vec![
            if now.by_value {
                MenuEntry::action("Sort by Date", Icon::MenuCalendar, act(sorted))
            } else {
                MenuEntry::action("Sort by Value", Icon::MenuEarn, act(sorted))
            },
            MenuEntry::Separator,
        ];
        for (label, kind) in [
            ("Unlimited", GiftKind::Unlimited),
            ("Limited", GiftKind::Limited),
            ("Upgradable", GiftKind::Upgradable),
            ("Unique", GiftKind::Unique),
        ] {
            e.push(MenuEntry::check(
                label,
                act(now.toggled(kind)),
                now.shows(kind),
            ));
        }
        e
    }

    pub(in crate::ui) fn open_gift(&mut self, owner: PeerKey, gift: Gift) {
        self.info.gift_box.open(owner, gift);
        self.layers.show_layer(LayerBox::Gift(GiftLayer::Gift));
    }

    /// A gift known by its link alone; `of`: whose it is thought to be.
    pub(in crate::ui) fn ask_gift(&mut self, slug: String, of: PeerKey) {
        self.info.gift_told = None;
        self.info.gift_asked = Some((slug.clone(), of));
        self.send_profile(Request::Gift(slug));
    }

    /// A gift told of by a message: as the server knows it now, else `gift` itself
    /// (`OpenStarGiftLink`).
    pub(in crate::ui) fn ask_message_gift(
        &mut self,
        owner: PeerKey,
        gift: Gift,
        saved: tdr_data::gift_message::SavedAs,
    ) {
        let key = format!("message {saved:?}");
        let slug = gift.unique.as_ref().map(|u| u.slug.clone());
        self.info.gift_asked = Some((key.clone(), owner));
        self.info.gift_told = Some(gift);
        self.send_profile(Request::SavedGift { key, saved, slug });
    }

    pub(super) fn gift_came(&mut self, slug: &str, gift: Option<Gift>) {
        let asked = self.info.gift_asked.take_if(|(asked, _)| asked == slug);
        let told = (self.info.gift_told).take_if(|_| asked.is_some());
        let gift = gift.or(told);
        let Some((_, of)) = asked else {
            return;
        };
        let Some(gift) = gift else {
            self.show_toast("This gift can't be opened.", None);
            return;
        };
        let unique = gift.unique.as_ref();
        let owner = unique.and_then(|u| u.owner.or(u.host)).unwrap_or(of);
        self.open_gift(owner, gift);
    }

    pub(super) fn open_gifts(&mut self, place: Place, peer: PeerKey, cx: &mut Context<Self>) {
        self.push_page(place, InfoPage::Gifts(peer), cx);
    }

    /// The collectibles pinned to a profile, round its userpic
    /// (`TopBar::setupPinnedToTopGifts`). `t`: how open the header is.
    pub(super) fn pinned_gifts(
        &self,
        place: Place,
        peer: PeerKey,
        (left, top, side): (f32, f32, f32),
        t: f32,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(gifts) = self.info.gifts.get(&(peer, GiftsFilter::default())) else {
            return Vec::new();
        };
        let since = gifts.came.map_or(1., |at| {
            (at.elapsed().as_secs_f32() * 1000. / PINNED_MS).min(1.)
        });
        if since < 1. {
            crate::repaint::after_ms(16);
        }
        let appeared = anim::ease_out_quint(since);
        let acx = left + side / 2.;
        let acy = top + side / 2.;
        let own = lg(PINNED);
        let glow = lg(PINNED_GLOW);
        // The one worn as the emoji status is beside the name already (`setupNewGifts`).
        let view = self.info.views.get(&super::ProfileKey::of(peer));
        let worn = view.and_then(|v| v.info.collectible.as_ref());
        let pinned: Vec<(&Gift, &Unique)> = (gifts.list.iter())
            .filter(|g| g.pinned)
            .filter_map(|g| Some((g, g.unique.as_ref()?)))
            .filter(|(_, u)| worn.is_none_or(|worn| worn.slug != u.slug))
            .take(MAX_PINNED)
            .collect();
        // They stand in a random order, the same while the profile is open.
        let turn = peer.id.unsigned_abs() as usize % MAX_PINNED;
        (pinned.into_iter().enumerate())
            .filter_map(|(i, (gift, u))| {
                let (x, y, delay) = pinned_place((i * 5 + turn) % MAX_PINNED, (acx, top, side));
                let shown = pinned_shown(t, delay) * appeared;
                if shown <= 0. {
                    return None;
                }
                let (cx0, cy0) = (x + own / 2., y + own / 2.);
                let eased = 1. - (1. - shown) * (1. - shown);
                let mx = acx + (cx0 - acx) * eased;
                let my = acy + (cy0 - acy) * shown;
                let opened = gift.clone();
                let light = pinned_glow(glow, u.backdrop.center);
                Some(
                    div()
                        .absolute()
                        .left(gpui::px(mx - glow / 2.))
                        .top(gpui::px(my - glow / 2.))
                        .size(gpui::px(glow))
                        .opacity(shown)
                        .children(behind(light))
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "pinned-gift-{}-{}",
                                    place == Place::Side,
                                    gift.key
                                )))
                                .absolute()
                                .left(gpui::px((glow - own) / 2.))
                                .top(gpui::px((glow - own) / 2.))
                                .size(gpui::px(own))
                                .cursor_pointer()
                                .child(sticker(gift.doc, (0., 0.), own, true))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_gift(peer, opened.clone());
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }
}

/// The light behind a pinned gift.
fn pinned_glow(side: f32, color: u32) -> Option<Arc<RenderImage>> {
    let device = (side * scale::get()).round().max(1.) as u32;
    crate::vector::cached_drawing(&("pinned-glow", device, color), || {
        let mut pixmap = Pixmap::new(device, device)?;
        let half = device as f32 / 2.;
        for (i, pixel) in pixmap.pixels_mut().iter_mut().enumerate() {
            let x = (i as u32 % device) as f32 + 0.5 - half;
            let y = (i as u32 / device) as f32 + 0.5 - half;
            let a = 1. - (x.hypot(y) / half).min(1.);
            let of = |shift: u32| (((color >> shift) & 0xff) as f32 * a) as u8;
            *pixel =
                PremultipliedColorU8::from_rgba(of(16), of(8), of(0), (255. * a).round() as u8)?;
        }
        Some(pixmap)
    })
}

/// A gift's picture; it moves only when `plays`.
pub(super) fn sticker(doc: i64, (x, y): (f32, f32), side: f32, plays: bool) -> Div {
    let device = (side * scale::get()).round().max(1.) as u32;
    div()
        .absolute()
        .left(gpui::px(x.round()))
        .top(gpui::px(y.round()))
        .size(gpui::px(side))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    if plays {
                        crate::custom_emoji::paint(
                            doc,
                            bounds.origin,
                            device,
                            gpui::Hsla::default(),
                            window,
                        );
                    } else {
                        crate::custom_emoji::paint_still(doc, bounds.origin, device, window);
                    }
                },
            )
            .size_full(),
        )
}

/// Centered text with bold parts, broken into lines by its words (GPUI measures
/// wrapped text wrong). The color is the parent's.
pub(super) fn centered_words(
    parts: &[(String, bool)],
    size: f32,
    line_h: f32,
    room: f32,
    window: &Window,
) -> Div {
    let weight = |bold: bool| {
        if bold {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        }
    };
    let space = text_width(window, "a a", size, FontWeight::NORMAL)
        - text_width(window, "aa", size, FontWeight::NORMAL);
    // Words; a part that begins without a space sticks to the word before it.
    let mut words: Vec<Vec<(String, bool)>> = Vec::new();
    let mut open = false;
    for (text, bold) in parts {
        for (i, piece) in text.split(' ').enumerate() {
            if i > 0 {
                open = false;
            }
            if piece.is_empty() {
                continue;
            }
            if open && let Some(last) = words.last_mut() {
                last.push((piece.to_string(), *bold));
            } else {
                words.push(vec![(piece.to_string(), *bold)]);
            }
            open = true;
        }
    }
    let wide = |word: &[(String, bool)]| -> f32 {
        (word.iter())
            .map(|(t, bold)| text_width(window, t, size, weight(*bold)))
            .sum()
    };
    let mut lines: Vec<Vec<Vec<(String, bool)>>> = Vec::new();
    let mut used = 0.;
    for word in words {
        let own = wide(&word);
        match lines.last_mut() {
            Some(line) if used + space + own <= room => {
                used += space + own;
                line.push(word);
            }
            _ => {
                used = own;
                lines.push(vec![word]);
            }
        }
    }
    div()
        .w(gpui::px(room))
        .flex()
        .flex_col()
        .text_size(scale::font(size).size)
        .line_height(px(line_h))
        .children(lines.into_iter().map(|line| {
            div()
                .w_full()
                .flex()
                .justify_center()
                .gap(gpui::px(space))
                .children(line.into_iter().map(|word| {
                    div()
                        .flex()
                        .flex_none()
                        .whitespace_nowrap()
                        .children(word.into_iter().map(|(text, bold)| {
                            div().flex_none().font_weight(weight(bold)).child(text)
                        }))
                }))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_in_rows() {
        let (count, one) = columns(lg(392.), 20);
        assert_eq!(count, 3);
        assert!(one >= lg(CARD_MIN).floor());
        // One gift is a wide card.
        let (count, one) = columns(lg(392.), 1);
        assert_eq!((count, one), (1, 2. * lg(CARD_MIN).floor()));
    }

    #[test]
    fn pinned_go_into_the_userpic() {
        assert_eq!(pinned_shown(1., 0.), 1.);
        assert_eq!(pinned_shown(0., 0.9), 0.);
        // The delayed ones stay longer.
        assert!(pinned_shown(0.7, 1.6) > pinned_shown(0.7, 0.));
    }
}
