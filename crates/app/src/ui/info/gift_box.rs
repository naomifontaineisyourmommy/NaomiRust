//! The boxes of a gift: itself (`GenericCreditsEntryBox`), what it is worth
//! (`UniqueGiftValueBox`), the traits its kind can have (`StarGiftPreviewBox`), and
//! the short profile of its owner (`PeerShortInfoBox`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, Corners, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder,
};
use tdr_data::gifts::{Backdrop, Gift, Resale, Trait, Traits, Unique, Value};
use tdr_data::media::PhotoRef;
use tdr_data::tdr_storage::{PeerKey, PeerKind};

use super::gifts::{CARD_RADIUS, behind, centered_words, gradient, pattern, price_text, sticker};
use super::words::{self, Lines, Run};
use super::{Area, MainView, Place};
use crate::bridge::profile::{ProfileKey, Request};
use crate::icons::{self, Icon, icon};
use crate::one_line::one_line;
use crate::present;
use crate::scale::{self, lg, px};
use crate::ui::layers::{BOX_RADIUS, LayerBox, box_shadow};
use crate::ui::{c, text_width};

/// `boxWideWidth`.
const WIDTH: f32 = 364.;
/// `giftBox.buttonPadding`, `buttonHeight`.
const BUTTON_SIDE: f32 = 22.;
const BUTTON_TOP: f32 = 11.;
const BUTTON_BOTTOM: f32 = 22.;
const BUTTON_H: f32 = 42.;
/// `uniqueGiftModelTop`, `uniqueGiftTitleTop`, `uniqueGiftSubtitleTop`,
/// `uniqueGiftBottom`; the pattern's height.
const MODEL_TOP: f32 = 20.;
const MODEL: f32 = 120.;
const TITLE_TOP: f32 = 140.;
const SUBTITLE_TOP: f32 = 170.;
const COVER_BOTTOM: f32 = 20.;
const PATTERN_H: f32 = 170.;
/// `giveawayGiftCodeTable`.
const TABLE_SIDE: f32 = 24.;
const TABLE_RADIUS: f32 = 6.;
const LABEL_MIN: f32 = 91.;
const CELL: (f32, f32) = (13., 9.);
const TABLE_FONT: f32 = 12.;
const PILL_H: f32 = 18.;
const USERPIC: f32 = 24.;
/// `kTooltipDuration`.
const HINT_TIME: Duration = Duration::from_secs(6);
/// The traits box: three attribute buttons, cards three in a row, tabs.
const ATTRIBUTE_H: f32 = 50.;
const TRAIT_CARD: f32 = 108.;
const TRAIT_STICKER: f32 = 64.;
const TRAIT_NAME_TOP: f32 = 84.;
const TRAIT_SKIP: f32 = 10.;
const TRAIT_ROW_SKIP: f32 = 8.;
/// `giftBoxReleasedByMargin`.
const PILL_MARGIN: (f32, f32, f32) = (6., 1., 2.);
const HIDDEN: &str = "Hidden User";
const TAB_H: f32 = 34.;
const TRAITS_LIST: f32 = 460.;
/// Random traits change this often.
const RANDOM_MS: u128 = 3000;
/// `shortInfoWidth`, `shortInfoCover`.
const SHORT: f32 = 304.;
const SHORT_NAME: (f32, f32) = (25., 37.);
const SHORT_STATUS: (f32, f32) = (25., 14.);
const SHORT_SHADOW: f32 = 80.;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Tab {
    #[default]
    Models,
    Backdrops,
    Symbols,
}

/// The traits chosen in the box: by their documents, by the backdrop's id.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Chosen {
    model: Option<i64>,
    backdrop: Option<i32>,
    symbol: Option<i64>,
}

#[derive(Default)]
pub(in crate::ui) struct GiftBox {
    owner: Option<PeerKey>,
    gift: Option<Gift>,
    traits: HashMap<i64, Arc<Traits>>,
    values: HashMap<String, Option<Value>>,
    tab: Tab,
    crafted: bool,
    chosen: Chosen,
    since: Option<Instant>,
    scroll: ScrollHandle,
    pub(in crate::ui) traits_scroll: ScrollHandle,
    hint: Option<(String, Point<Pixels>, Instant)>,
    /// Whose short profile is open, which photo of it.
    pub(super) short: Option<PeerKey>,
    photos: HashMap<PeerKey, Vec<PhotoRef>>,
    photo: usize,
}

impl GiftBox {
    pub(super) fn open(&mut self, owner: PeerKey, gift: Gift) {
        self.owner = Some(owner);
        self.gift = Some(gift);
        self.scroll = ScrollHandle::new();
        self.hint = None;
    }

    pub(super) fn traits_came(&mut self, kind: i64, traits: Arc<Traits>) {
        self.traits.insert(kind, traits);
    }

    pub(super) fn value_came(&mut self, slug: String, value: Option<Value>) {
        self.values.insert(slug, value);
    }

    pub(super) fn photos_came(&mut self, peer: PeerKey, photos: Vec<PhotoRef>) {
        self.photos.insert(peer, photos);
    }

    pub(super) fn unique(&self) -> Option<&Unique> {
        self.gift.as_ref()?.unique.as_ref()
    }
}

/// How much more the last sale cost: "+85,858%", "-1.25%".
fn change_text(initial: i64, last: i64) -> Option<String> {
    if initial == 0 {
        return None;
    }
    let diff = 100. * (last - initial) as f64 / initial as f64;
    let sign = if diff > 0. { "+" } else { "" };
    if diff.abs() >= 10. {
        let whole = diff.round() as i64;
        let grouped = present::count_decimal(whole.unsigned_abs().min(i32::MAX as u64) as i32);
        let minus = if whole < 0 { "-" } else { "" };
        return Some(format!("{sign}{minus}{grouped}%"));
    }
    let text = format!("{diff:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    Some(format!("{sign}{text}%"))
}

/// The chosen of `list`, or one that changes with time.
fn pick<T>(list: &[T], chosen: impl Fn(&T) -> bool, turn: usize) -> Option<&T> {
    (list.iter().find(|t| chosen(t))).or_else(|| list.get(turn % list.len().max(1)))
}

/// `buttonPadding` of most boxes with a wide button.
pub(super) const BUTTON_PAD: (f32, f32, f32) = (BUTTON_SIDE, BUTTON_TOP, BUTTON_BOTTOM);

impl MainView {
    // ----- Parts -----

    pub(in crate::ui) fn gift_frame(&self, width: f32, window: &Window) -> gpui::Stateful<Div> {
        let room = f32::from(window.viewport_size().height) - lg(crate::ui::TITLE_HEIGHT);
        div()
            .id("layer-box")
            .occlude()
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .max_h(gpui::px((room - 2. * lg(20.)).max(lg(100.))))
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c(self.palette().box_bg))
            .rounded(px(BOX_RADIUS))
            .shadow(box_shadow())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    /// The wide "OK" (`giftBox.button`).
    pub(in crate::ui) fn gift_ok(
        &self,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.box_wide_button(
            "gift-ok",
            "OK",
            None,
            (width, BUTTON_PAD),
            window,
            cx,
            |this, _, _| {
                this.info.gift_box.hint = None;
                this.layers.hide_layer();
            },
        )
    }

    /// "Buy for ★5,555": nothing is bought here yet.
    fn gift_buy(
        &self,
        price: Resale,
        in_grams: bool,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let fg = self.palette().active_button_fg;
        let title = div()
            .flex()
            .items_center()
            .whitespace_nowrap()
            .child("Buy for\u{a0}")
            .child(price_text(price, in_grams, fg, window));
        let font = scale::font(12.);
        // `SetButtonTwoLabels`: what the same is in Stars.
        let equals = (in_grams && price.stars > 0).then(|| {
            let stars = present::count_decimal(price.stars.min(i32::MAX.into()) as i32);
            div()
                .flex()
                .items_center()
                .whitespace_nowrap()
                .text_size(font.size)
                .line_height(font.line_height())
                .child("Equals to\u{a0}")
                .child(div().pt(px(3.)).child(icon(Icon::MiniStar, fg, window)))
                .child(stars)
        });
        let two = equals.is_some();
        let title = title.when(two, |d| {
            let font = scale::font(13.);
            d.line_height(font.line_height())
        });
        let label = div()
            .flex()
            .flex_col()
            .items_center()
            .child(title)
            .children(equals);
        self.box_wide_button_with("gift-buy", label, (width, BUTTON_PAD), cx, |this, _, _| {
            this.show_toast("Buying gifts is not supported yet.", None);
        })
    }

    /// The only button of a box, as wide as it; `room`: the box's width and what is left
    /// beside, over and under the button.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn box_wide_button(
        &self,
        id: &'static str,
        label: &'static str,
        glyph: Option<Icon>,
        room: (f32, (f32, f32, f32)),
        window: &Window,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Div {
        let fg = self.palette().active_button_fg;
        let label = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .children(glyph.map(|g| icon(g, fg, window)))
            .child(label);
        self.box_wide_button_with(id, label, room, cx, on_click)
    }

    fn box_wide_button_with(
        &self,
        id: &'static str,
        label: impl IntoElement,
        (width, (side, above, under)): (f32, (f32, f32, f32)),
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Div {
        let p = self.palette();
        let over = self.hovered_button(id);
        let (w, h) = (width - 2. * lg(side), lg(BUTTON_H));
        let font = scale::font(13.);
        div()
            .flex_none()
            .px(px(side))
            .pt(px(above))
            .pb(px(under))
            .child(
                div()
                    .id(id)
                    .relative()
                    .w(gpui::px(w))
                    .h(gpui::px(h))
                    .rounded(px(4.))
                    .overflow_hidden()
                    .bg(c(if over {
                        p.active_button_bg_over
                    } else {
                        p.active_button_bg
                    }))
                    .cursor_pointer()
                    .children(self.ripple_layer(id, w, h, p.active_button_bg_ripple, false))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(font.size)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.active_button_fg))
                            .child(label),
                    )
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.set_button_hover(id, *hovered);
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.press_button(id.into(), (w / 2., h / 2.));
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.release_buttons();
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.release_buttons();
                        on_click(this, window, cx);
                        cx.notify();
                    })),
            )
    }

    /// `TableLayout`: labels and values with lines between them.
    pub(in crate::ui) fn gift_table(
        &self,
        width: f32,
        rows: Vec<(&'static str, AnyElement)>,
        note: Option<(AnyElement, bool)>,
        window: &Window,
    ) -> Div {
        let p = self.palette();
        let line = c(p.input_border_fg);
        let font = scale::font(TABLE_FONT);
        let label_w = (rows.iter())
            .map(|(label, _)| text_width(window, label, TABLE_FONT, FontWeight::SEMIBOLD))
            .fold(lg(LABEL_MIN), |a, w| a.max(w.ceil() + 2. * lg(CELL.0) + 3.));
        let own = width - 2. * lg(TABLE_SIDE);
        let mut table = div()
            .w(gpui::px(own))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(TABLE_RADIUS))
            .border_1()
            .border_color(line)
            .text_size(font.size)
            .line_height(font.line_height());
        let count = rows.len();
        for (i, (label, value)) in rows.into_iter().enumerate() {
            let radius = |on: bool| if on { px(TABLE_RADIUS) } else { gpui::px(0.) };
            table = table.child(
                div()
                    .flex()
                    .w_full()
                    .when(i > 0, |d| d.border_t_1().border_color(line))
                    .child(
                        div()
                            .flex_none()
                            .w(gpui::px(label_w))
                            .px(px(CELL.0))
                            .py(px(CELL.1 + 1.))
                            .border_r_1()
                            .border_color(line)
                            .bg(c(p.window_bg_over))
                            .rounded_tl(radius(i == 0))
                            .rounded_bl(radius(i + 1 == count && note.is_none()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.window_bold_fg))
                            .whitespace_nowrap()
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(gpui::px(0.))
                            .px(px(CELL.0))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_color(c(p.window_fg))
                            .child(value),
                    ),
            );
        }
        // What is told of a collectible stands as the labels do.
        if let Some((note, header)) = note {
            table = table.child(
                div()
                    .w_full()
                    .border_t_1()
                    .border_color(line)
                    .px(px(CELL.0))
                    .py(px(CELL.1))
                    .rounded_b(px(TABLE_RADIUS))
                    .when(header, |d| d.bg(c(p.window_bg_over)))
                    .text_color(c(p.window_fg))
                    .child(note),
            );
        }
        div()
            .flex_none()
            .px(px(TABLE_SIDE))
            .pt(px(14.))
            .pb(px(4.))
            .child(table)
    }

    /// `defaultTableSmallButton` after a value.
    pub(in crate::ui) fn small_pill(
        &self,
        id: &'static str,
        text: String,
        cx: &mut Context<Self>,
        on_click: Option<impl Fn(&mut Self, Point<Pixels>, &mut Context<Self>) + 'static>,
    ) -> AnyElement {
        let p = self.palette();
        let pill = div()
            .id(id)
            .flex_none()
            .h(px(PILL_H))
            .px(px(6.))
            .rounded(px(PILL_H / 2.))
            .bg(c(p.light_button_bg_over))
            .flex()
            .items_center()
            .whitespace_nowrap()
            .text_color(c(p.window_active_text_fg))
            .child(text);
        match on_click {
            Some(on_click) => pill
                .cursor_pointer()
                .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                    on_click(this, e.position(), cx);
                    cx.notify();
                }))
                .into_any_element(),
            None => pill.into_any_element(),
        }
    }

    pub(in crate::ui) fn person_value(
        &self,
        id: &'static str,
        peer: PeerKey,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let item = self.person_item(peer, cx)?;
        Some(
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .child(self.chat_userpic(USERPIC, &item))
                .child(
                    div()
                        .w(gpui::px(width))
                        .text_color(c(self.palette().window_active_text_fg))
                        .child(one_line(item.name.clone())),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_short_info(peer);
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    /// `MakeUniqueGiftCover`: the backdrop with its symbols, the model.
    fn unique_cover(
        &self,
        width: f32,
        height: f32,
        backdrop: &Backdrop,
        model: i64,
        symbol: i64,
    ) -> Div {
        let colors = (backdrop.center, backdrop.edge);
        let middle = lg(MODEL_TOP + MODEL / 2.) / height;
        let side = lg(MODEL);
        div()
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .h(gpui::px(height))
            .overflow_hidden()
            .children(behind(gradient(
                (width, height),
                (lg(BOX_RADIUS), true),
                middle,
                colors,
            )))
            .children(pattern(
                symbol,
                backdrop.pattern,
                (0., 0., width, lg(PATTERN_H)),
                false,
            ))
            .child(sticker(
                model,
                ((width - side) / 2., lg(MODEL_TOP)),
                side,
                true,
            ))
    }

    fn cover_line(&self, top: f32, size: f32, weight: FontWeight) -> Div {
        let font = scale::font(size);
        div()
            .absolute()
            .left_0()
            .w_full()
            .top(px(top))
            .flex()
            .justify_center()
            .items_end()
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(weight)
            .whitespace_nowrap()
    }

    fn cover_close(&self, id: &'static str, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let fg = self.palette().video_play_icon_fg;
        self.icon_button(
            id,
            Icon::BoxButtonClose,
            (48., 48.),
            None,
            ((4., 4.), 40.),
            (fg, fg),
            window,
            cx,
            |this, _, _| {
                this.info.gift_box.hint = None;
                this.layers.hide_layer();
            },
        )
        .into_any_element()
    }

    /// The plate of a "?" or a rarity, for a while.
    fn gift_hint(&self, window: &Window) -> Option<AnyElement> {
        let (text, at, since) = self.info.gift_box.hint.as_ref()?;
        let left = HINT_TIME.checked_sub(since.elapsed())?;
        crate::repaint::after_ms(left.as_millis() as u64 + 1);
        let p = self.palette();
        let (lines, w) = crate::ui::important_tooltip::nice_lines(window, text, 13., lg(240.));
        let line = f32::from(scale::font(13.).line_height());
        let h = lines.len() as f32 * line + 2. * lg(8.);
        let w = w.ceil() + 2. * lg(12.);
        let room = f32::from(window.viewport_size().width);
        let x = (f32::from(at.x) - w / 2.).clamp(lg(8.), (room - w - lg(8.)).max(lg(8.)));
        let y = f32::from(at.y) - h - lg(14.);
        let plate = div()
            .absolute()
            .left(gpui::px(x))
            .top(gpui::px(y))
            .w(gpui::px(w))
            .h(gpui::px(h))
            .rounded(px(8.))
            .bg(c(p.important_tooltip_bg))
            .py(px(8.))
            .flex()
            .flex_col()
            .items_center()
            .text_size(scale::font(13.).size)
            .line_height(gpui::px(line))
            .text_color(c(p.important_tooltip_fg))
            .children(
                lines
                    .into_iter()
                    .map(|l| div().whitespace_nowrap().child(l)),
            );
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(gpui::point(gpui::px(0.), gpui::px(0.)))
                    .child(
                        div()
                            .relative()
                            .w(gpui::px(room))
                            .h(window.viewport_size().height)
                            .child(plate),
                    ),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    fn show_gift_hint(&mut self, text: String, at: Point<Pixels>) {
        self.info.gift_box.hint = Some((text, at, Instant::now()));
    }

    fn stars_text(&self, stars: i64, window: &Window) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(icons::premium_star(&stars_gradient(), 14., window))
            .child(present::count_decimal(stars.min(i32::MAX as i64) as i32))
    }

    // ----- The gift -----

    pub(in crate::ui) fn render_gift_box(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = lg(WIDTH);
        let frame = self.gift_frame(width, window);
        let Some(gift) = &self.info.gift_box.gift else {
            return frame.into_any_element();
        };
        let body = match &gift.unique {
            Some(u) => self.unique_box(gift, u, width, window, cx),
            None => self.plain_gift_box(gift, width, window, cx),
        };
        frame
            .child(
                div()
                    .id("gift-scroll")
                    .min_h(gpui::px(0.))
                    .overflow_y_scroll()
                    .track_scroll(&self.info.gift_box.scroll)
                    .child(body),
            )
            .child(match self.gift_price(gift) {
                Some((price, in_grams)) => self.gift_buy(price, in_grams, width, window, cx),
                None => self.gift_ok(width, window, cx),
            })
            .children(self.gift_hint(window))
            .into_any_element()
    }

    /// `canBuyResold`: another's gift that is for sale, whether for Grams.
    fn gift_price(&self, gift: &Gift) -> Option<(Resale, bool)> {
        let unique = gift.unique.as_ref()?;
        let price = unique.resale?;
        let owner = unique.owner.or(self.info.gift_box.owner);
        (owner.is_none() || owner != self.me_peer()).then_some(())?;
        Some((price, price.button_in_grams()?))
    }

    /// The header of a transaction's box with a unique gift.
    pub(in crate::ui) fn unique_head(
        &self,
        u: &Unique,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        let sub = scale::font(13.);
        let (subtitle, subtitle_h) = self.cover_subtitle(u, window, cx);
        let height = lg(SUBTITLE_TOP) + subtitle_h + lg(COVER_BOTTOM);
        let slug = u.slug.clone();
        let white = p.video_play_icon_fg;
        let menu = self.icon_button(
            "stars-gift-menu",
            Icon::MenuDots,
            (40., 48.),
            None,
            ((0., 4.), 40.),
            (white, white),
            window,
            cx,
            move |this, window, _| {
                this.open_gift_menu(Place::Layer, slug.clone(), window.mouse_position(), true);
            },
        );
        self.unique_cover(width, height, &u.backdrop, u.model.doc, u.symbol.doc)
            .child(
                self.cover_line(TITLE_TOP, 16., FontWeight::SEMIBOLD)
                    .gap(px(5.))
                    .text_color(c(white))
                    .child(u.title.clone())
                    .child(
                        div()
                            .text_size(sub.size)
                            .text_color(gpui::rgb(u.backdrop.text))
                            .child(format!("#{}", present::count_decimal(u.num))),
                    ),
            )
            .child(subtitle)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .flex()
                    .child(menu)
                    .child(self.cover_close("stars-gift-close", window, cx)),
            )
    }

    /// What stands under a gift's name: the price, who released it, or the model
    /// (`released.subtitle`), and how high it is.
    fn cover_subtitle(&self, u: &Unique, window: &Window, cx: &mut Context<Self>) -> (Div, f32) {
        let white = self.palette().video_play_icon_fg;
        let font = scale::font(10.);
        let line = f32::from(font.line_height());
        let own = c(tdr_theme::Color(u.backdrop.pattern << 8 | 0xff));
        let (above, under) = (PILL_MARGIN.1, PILL_MARGIN.2);
        let pill = div()
            .px(px(PILL_MARGIN.0))
            .pt(px(above))
            .pb(px(under))
            .rounded(gpui::px((line + lg(above) + lg(under)) / 2.))
            .bg(gpui::Rgba { a: 0.5, ..own })
            .flex()
            .items_center()
            .text_size(font.size)
            .line_height(font.line_height());
        let row = self.cover_line(SUBTITLE_TOP - above, 10., FontWeight::NORMAL);
        if let Some(price) = u.resale {
            let grams = price.asked_in_grams();
            let sign = if grams {
                Icon::PriceGram
            } else {
                Icon::MiniStar
            };
            let text = if grams {
                super::gifts::grams(price.nanos)
            } else {
                present::count_decimal(price.stars.min(i32::MAX.into()) as i32)
            };
            let pill = pill
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(white))
                .child("On sale for\u{a0}")
                .child(
                    div()
                        .h(gpui::px(line))
                        .flex()
                        .items_center()
                        .when(grams, |d| d.pt(px(2.)))
                        .child(icon(sign, white, window)),
                )
                .child(text);
            return (row.child(pill), line);
        }
        if let Some((peer, name)) = u.released_by.clone() {
            let pill = pill
                .id("gift-released-by")
                .cursor_pointer()
                .text_color(gpui::rgb(u.backdrop.text))
                .child("released by\u{a0}")
                .child(div().text_color(c(white)).child(format!("@{name}")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.layers.hide_all();
                    this.go_to_original(peer, None, window, cx);
                }));
            return (row.child(pill), line);
        }
        let model = self
            .cover_line(SUBTITLE_TOP, 13., FontWeight::NORMAL)
            .text_color(gpui::rgb(u.backdrop.text))
            .child(u.model.name.clone());
        (model, f32::from(scale::font(13.).line_height()))
    }

    fn unique_box(
        &self,
        gift: &Gift,
        u: &Unique,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        let white = c(p.video_play_icon_fg);
        let sub = scale::font(13.);
        let (subtitle, subtitle_h) = self.cover_subtitle(u, window, cx);
        let height = lg(SUBTITLE_TOP) + subtitle_h + lg(COVER_BOTTOM);
        let slug = u.slug.clone();
        let cover = self
            .unique_cover(width, height, &u.backdrop, u.model.doc, u.symbol.doc)
            .child(
                self.cover_line(TITLE_TOP, 16., FontWeight::SEMIBOLD)
                    .gap(px(5.))
                    .text_color(white)
                    .child(u.title.clone())
                    .child(
                        div()
                            .text_size(sub.size)
                            .text_color(gpui::rgb(u.backdrop.text))
                            .child(format!("#{}", present::count_decimal(u.num))),
                    ),
            )
            .child(subtitle)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .flex()
                    .child(self.icon_button(
                        "gift-menu",
                        Icon::MenuDots,
                        (40., 48.),
                        None,
                        ((0., 4.), 40.),
                        (p.video_play_icon_fg, p.video_play_icon_fg),
                        window,
                        cx,
                        move |this, window, _| {
                            let at = window.mouse_position();
                            this.open_gift_menu(Place::Layer, slug.clone(), at, true);
                        },
                    ))
                    .child(self.cover_close("gift-close", window, cx)),
            );

        let mut rows: Vec<(&'static str, AnyElement)> = Vec::new();
        let name_w = lg(150.);
        // A gift in a wallet isn't owned by the profile it is shown in.
        let in_wallet = !u.owner_name.is_empty() || !u.owner_address.is_empty();
        let shown_in = self.info.gift_box.owner.filter(|_| !in_wallet);
        let owner = u.owner.or(shown_in);
        if let Some(value) = owner.and_then(|o| self.person_value("gift-owner", o, name_w, cx)) {
            rows.push(("Owner", value));
        } else if !u.owner_name.is_empty() {
            rows.push((
                "Owner",
                self.wallet_owner(&u.owner_name, &u.owner_name, name_w, cx),
            ));
        } else if !u.owner_address.is_empty() {
            rows.push((
                "Owner",
                self.wallet_owner(&u.owner_address, &u.owner_address, name_w, cx),
            ));
        }
        if owner.is_none()
            && let Some(host) = u.host
            && let Some(value) = self.person_value("gift-host", host, name_w, cx)
        {
            rows.push(("Telegram", value));
        }
        let mut attribute = |label, id, name: &str, rarity: String, tab| {
            let pill = self.small_pill(
                id,
                rarity,
                cx,
                Some(move |this: &mut Self, _, _: &mut Context<Self>| this.open_traits(tab)),
            );
            let value = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .whitespace_nowrap()
                .child(name.to_string())
                .child(pill);
            rows.push((label, value.into_any_element()));
        };
        let (m, s, b) = (&u.model, &u.symbol, &u.backdrop);
        attribute("Model", "gift-model", &m.name, m.rarity.text(), Tab::Models);
        attribute(
            "Symbol",
            "gift-symbol",
            &s.name,
            s.rarity.text(),
            Tab::Symbols,
        );
        attribute(
            "Backdrop",
            "gift-backdrop",
            &b.name,
            b.rarity.text(),
            Tab::Backdrops,
        );
        rows.push((
            "Quantity",
            div()
                .whitespace_nowrap()
                .child(format!(
                    "{} of {} issued",
                    present::count_decimal(u.issued),
                    present::count_decimal(u.total)
                ))
                .into_any_element(),
        ));
        if let Some((amount, currency)) = &u.value {
            let more = self.small_pill(
                "gift-value",
                "learn more".into(),
                cx,
                Some(|this: &mut Self, _, _: &mut Context<Self>| this.open_gift_value()),
            );
            let value = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .whitespace_nowrap()
                .child(match week_change(u.value_usd, u.value_week_ago_usd) {
                    None => div().child(format!("~{}", crate::currency::format(*amount, currency))),
                    Some(0) => div().child("0%"),
                    Some(n) if n > 0 => {
                        let good = c(p.settings_icon_bg2);
                        div().text_color(good).child(format!("+{n}%"))
                    }
                    Some(n) => {
                        let bad = c(p.attention_button_fg);
                        div().text_color(bad).child(format!("\u{2212}{}%", -n))
                    }
                })
                .child(more);
            rows.push(("Value", value.into_any_element()));
        }
        let _ = gift;
        let note = u.details.as_ref().map(|d| {
            let link = |peer: PeerKey| {
                let name = self.person_item(peer, cx).map(|c| c.name.clone());
                let view = cx.weak_entity();
                let color = c(p.window_active_text_fg);
                Run::new(name.unwrap_or_else(|| HIDDEN.into())).link(color, move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.open_short_info(peer);
                        cx.notify();
                    });
                })
            };
            let date = short_date(d.date);
            let mut runs = Vec::new();
            match d.from {
                Some(from) => {
                    runs.extend([Run::new("Gifted by "), link(from), Run::new(" to ")]);
                }
                None => runs.push(Run::new("Gifted to ")),
            }
            runs.push(link(d.to));
            runs.push(Run::new(if d.message.is_empty() {
                format!(" on {date}.")
            } else {
                format!(" on {date} with the comment \"{}\".", d.message)
            }));
            let text = words::text("gift-details", &runs, note_lines(width), window);
            (text.into_any_element(), true)
        });
        // `AddUniqueGiftCover`'s last line: where the chain shows it.
        let on_chain = if u.address.is_empty() {
            &u.owner_address
        } else {
            &u.address
        };
        let chain = (!on_chain.is_empty()).then(|| {
            let url = format!("{}/{on_chain}", self.info.ton.explorer);
            div()
                .flex()
                .justify_center()
                .pb(px(8.))
                .text_size(sub.size)
                .line_height(sub.line_height())
                .text_color(c(p.window_sub_text_fg))
                .whitespace_nowrap()
                .child("This gift is on the TON blockchain.\u{a0}")
                .child(
                    div()
                        .id("gift-on-chain")
                        .cursor_pointer()
                        .text_color(c(p.window_active_text_fg))
                        .child("View \u{203a}")
                        .on_click(cx.listener(move |this, _, _, cx| this.open_web(&url, cx))),
                )
        });
        div()
            .flex()
            .flex_col()
            .child(cover)
            .child(self.gift_table(width, rows, note, window))
            .children(chain)
    }

    /// An owner on the chain: a click copies the address.
    fn wallet_owner(
        &self,
        shown: &str,
        copied: &str,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let colors = (c(p.window_fg), c(p.window_sub_text_fg));
        let is_address = shown.len() >= 48;
        let copied = copied.to_string();
        div()
            .id("gift-owner-address")
            .w(gpui::px(width))
            .cursor_pointer()
            .text_color(colors.0)
            // A name ("name.t.me") stays whole, an address is split into groups.
            .child(if is_address && !shown.contains('.') {
                super::nft::address_text(shown, 4, colors).into_any_element()
            } else {
                one_line(shown.to_string()).into_any_element()
            })
            .on_click(cx.listener(move |this, _, _, cx| this.copy_address(&copied, cx)))
            .into_any_element()
    }

    fn plain_gift_box(
        &self,
        gift: &Gift,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        let side = lg(MODEL);
        let title = scale::font(16.);
        let cover = div()
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .h(gpui::px(
                lg(TITLE_TOP) + f32::from(title.line_height()) + lg(6.),
            ))
            .child(sticker(
                gift.doc,
                ((width - side) / 2., lg(MODEL_TOP)),
                side,
                true,
            ))
            .child(
                self.cover_line(TITLE_TOP, 16., FontWeight::SEMIBOLD)
                    .text_color(c(p.window_bold_fg))
                    .child(if gift.num > 0 && !gift.title.is_empty() {
                        let num = present::count_decimal(gift.num);
                        format!("{} #{num}", gift.title)
                    } else {
                        "Gift".into()
                    }),
            );
        let mut rows: Vec<(&'static str, AnyElement)> = Vec::new();
        let from = (gift.from).and_then(|f| self.person_value("gift-from", f, lg(150.), cx));
        rows.push((
            "From",
            from.unwrap_or_else(|| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(self.hidden_userpic(USERPIC, window))
                    .child(HIDDEN)
                    .into_any_element()
            }),
        ));
        if gift.date > 0 {
            let date = super::nft::date_text(gift.date, "%b %-d, %Y at %H:%M");
            rows.push(("Date", div().child(date).into_any_element()));
        }
        if gift.stars > 0 {
            rows.push((
                "Value",
                self.stars_text(gift.stars, window).into_any_element(),
            ));
        }
        if gift.total > 0 {
            let total = present::count_decimal(gift.total);
            let text = match gift.left {
                0 => format!("None of {total} left"),
                n => format!("{} of {total} left", present::count_decimal(n)),
            };
            rows.push(("Availability", div().child(text).into_any_element()));
        }
        let note = (!gift.message.is_empty()).then(|| {
            let runs = [Run::new(gift.message.clone())];
            let text = words::text("gift-message", &runs, note_lines(width), window);
            (text.into_any_element(), false)
        });
        // `CreateCreditsTermsLabel`.
        let view = cx.weak_entity();
        let terms = [
            Run::new("Review the "),
            Run::new("Terms of Service").link(c(p.window_active_text_fg), move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.open_web("https://telegram.org/tos/stars", cx);
                });
            }),
            Run::new(" for Stars."),
        ];
        let lines = Lines {
            size: 13.,
            height: 18.,
            room: width - 2. * lg(TABLE_SIDE),
            centered: true,
            similar: false,
        };
        let terms = div()
            .px(px(TABLE_SIDE))
            .pt(px(8.))
            .pb(px(4.))
            .text_color(c(p.window_sub_text_fg))
            .child(words::text("gift-terms", &terms, lines, window));
        div()
            .flex()
            .flex_col()
            .child(cover)
            .child(self.gift_table(width, rows, note, window))
            .child(terms)
    }

    // ----- What it is worth -----

    fn open_gift_value(&mut self) {
        let Some(slug) = self.info.gift_box.unique().map(|u| u.slug.clone()) else {
            return;
        };
        self.info.gift_box.hint = None;
        if !matches!(self.info.gift_box.values.get(&slug), Some(Some(_))) {
            self.info.gift_box.values.remove(&slug);
            self.send_profile(Request::Value(slug));
        }
        self.layers.show_layer(LayerBox::Gift(GiftLayer::Value));
    }

    pub(in crate::ui) fn render_gift_value(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let width = lg(WIDTH);
        let frame = self.gift_frame(width, window);
        let state = &self.info.gift_box;
        let Some(u) = state.unique() else {
            return frame.into_any_element();
        };
        let Some(Some(value)) = state.values.get(&u.slug) else {
            let failed = state.values.contains_key(&u.slug);
            let text = if failed {
                "No price is known."
            } else {
                "Loading..."
            };
            return frame
                .child(
                    div()
                        .h(px(120.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(scale::font(13.).size)
                        .text_color(c(p.window_sub_text_fg))
                        .child(text),
                )
                .child(self.gift_ok(width, window, cx))
                .into_any_element();
        };
        let price = |amount: i64| crate::currency::format(amount, &value.currency);
        let side = lg(MODEL);
        let big = scale::font(20.);
        let last = value.last_price > value.average_price || !value.average;
        let about: Vec<(String, bool)> = if last {
            let platform = if value.last_on_fragment {
                "Fragment"
            } else {
                "Telegram"
            };
            vec![
                ("This is the price at which ".into(), false),
                (
                    format!("{} #{}", u.title, present::count_decimal(u.num)),
                    true,
                ),
                (format!(" was last sold on {platform}."), false),
            ]
        } else {
            vec![
                ("The average sale price of ".into(), false),
                (u.title.clone(), true),
                (
                    " gifts on Telegram and Fragment over the past month.".into(),
                    false,
                ),
            ]
        };
        let mut rows: Vec<(&'static str, AnyElement)> = Vec::new();
        let plain = |text: String| div().whitespace_nowrap().child(text).into_any_element();
        if value.initial_date > 0 {
            rows.push(("Initial Sale", plain(value_date(value.initial_date))));
        }
        rows.push((
            "Initial Price",
            self.stars_text(value.initial_stars, window)
                .whitespace_nowrap()
                .child(format!("(~{})", price(value.initial_price)))
                .into_any_element(),
        ));
        if value.last_date > 0 {
            rows.push(("Last Sale", plain(value_date(value.last_date))));
        }
        if value.last_price > 0 {
            let none = None::<fn(&mut Self, Point<Pixels>, &mut Context<Self>)>;
            let change = change_text(value.initial_price, value.last_price)
                .map(|text| self.small_pill("value-change", text, cx, none));
            let cell = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .whitespace_nowrap()
                .child(price(value.last_price))
                .children(change);
            rows.push(("Last Price", cell.into_any_element()));
        }
        let mut asked = |label, id, amount: i64, text: String| {
            let hint = move |this: &mut Self, at, _: &mut Context<Self>| {
                this.show_gift_hint(text.clone(), at);
            };
            let cell = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(price(amount))
                .child(self.small_pill(id, "?".into(), cx, Some(hint)));
            rows.push((label, cell.into_any_element()));
        };
        let title = &u.title;
        if value.minimum > 0 {
            let text = format!(
                "{} is the floor price for {title} gifts listed on Telegram and Fragment.",
                price(value.minimum)
            );
            asked("Minimum Price", "value-minimum", value.minimum, text);
        }
        if value.average_price > 0 {
            let text = format!(
                "{} is the average sale price of {title} gifts on Telegram and Fragment over \
                 the past month.",
                price(value.average_price)
            );
            asked("Average Price", "value-average", value.average_price, text);
        }
        // They lead nowhere yet.
        let link = |count: i32, platform: &str| {
            let font = scale::font(14.);
            let emoji = lg(18.);
            (count > 0).then(|| {
                div()
                    .w(gpui::px(width))
                    .flex()
                    .justify_center()
                    .items_center()
                    .gap(px(4.))
                    .py(px(4.))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .whitespace_nowrap()
                    .text_color(c(p.window_active_text_fg))
                    .child(present::count_decimal(count))
                    .child(div().relative().size(gpui::px(emoji)).child(sticker(
                        u.model.doc,
                        (0., 0.),
                        emoji,
                        false,
                    )))
                    .child(format!("for sale on {platform} \u{203a}"))
            })
        };
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .flex_none()
                    .h(px(10. + 125.))
                    .child(sticker(
                        u.model.doc,
                        ((width - side) / 2., lg(10.)),
                        side,
                        true,
                    )),
            )
            .child(
                div().flex().justify_center().pt(px(14.)).child(
                    div()
                        .px(px(12.))
                        .py(px(6.))
                        .rounded_full()
                        .bg(c(p.window_bg_active))
                        .text_size(big.size)
                        .line_height(big.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.window_fg_active))
                        .child(price(value.value)),
                ),
            )
            .child(
                div()
                    .px(px(TABLE_SIDE))
                    .pt(px(14.))
                    .text_color(c(p.window_fg))
                    .child(centered_words(
                        &about,
                        13.,
                        18.,
                        width - 2. * lg(TABLE_SIDE),
                        window,
                    )),
            )
            .child(self.gift_table(width, rows, None, window))
            .child(
                div()
                    .pt(px(6.))
                    .children(link(value.on_telegram, "Telegram"))
                    .children(link(value.on_fragment, "Fragment")),
            );
        let close = self.icon_button(
            "value-close",
            Icon::BoxButtonClose,
            (48., 48.),
            None,
            ((4., 4.), 40.),
            (p.box_title_close_fg, p.box_title_close_fg_over),
            window,
            cx,
            |this, _, _| {
                this.info.gift_box.hint = None;
                this.layers.hide_layer();
            },
        );
        frame
            .child(
                div()
                    .id("value-scroll")
                    .min_h(gpui::px(0.))
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(self.gift_ok(width, window, cx))
            .child(div().absolute().top_0().right_0().child(close))
            .children(self.gift_hint(window))
            .into_any_element()
    }

    // ----- The traits -----

    fn open_traits(&mut self, tab: Tab) {
        let Some(gift) = &self.info.gift_box.gift else {
            return;
        };
        let Some(u) = &gift.unique else { return };
        let kind = gift.kind;
        let chosen = Chosen {
            model: Some(u.model.doc),
            backdrop: Some(u.backdrop.id),
            symbol: Some(u.symbol.doc),
        };
        let crafted = u.model.crafted;
        let state = &mut self.info.gift_box;
        state.tab = tab;
        state.crafted = crafted;
        state.chosen = chosen;
        state.since = Some(Instant::now());
        state.traits_scroll = ScrollHandle::new();
        state.hint = None;
        if !state.traits.contains_key(&kind) {
            self.send_profile(Request::Traits(kind));
        }
        self.layers.show_layer(LayerBox::Gift(GiftLayer::Traits));
    }

    pub(in crate::ui) fn render_gift_traits(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let width = lg(WIDTH);
        let frame = self.gift_frame(width, window);
        let state = &self.info.gift_box;
        let (Some(gift), Some(u)) = (&state.gift, state.unique()) else {
            return frame.into_any_element();
        };
        let own;
        let traits = match state.traits.get(&gift.kind) {
            Some(traits) if !traits.models.is_empty() => traits,
            // Its own until all of them come.
            _ => {
                own = Arc::new(Traits {
                    models: vec![u.model.clone()],
                    symbols: vec![u.symbol.clone()],
                    backdrops: vec![u.backdrop.clone()],
                });
                &own
            }
        };
        let chosen = state.chosen;
        let all_chosen =
            chosen.model.is_some() && chosen.backdrop.is_some() && chosen.symbol.is_some();
        let turn = state
            .since
            .map_or(0, |s| s.elapsed().as_millis() / RANDOM_MS) as usize;
        if !all_chosen && let Some(since) = state.since {
            let passed = since.elapsed().as_millis() % RANDOM_MS;
            crate::repaint::after_ms((RANDOM_MS - passed) as u64 + 1);
        }
        let model = pick(
            &traits.models,
            |m| Some(m.doc) == chosen.model,
            turn * 7 + 3,
        )
        .unwrap_or(&u.model);
        let symbol = pick(
            &traits.symbols,
            |m| Some(m.doc) == chosen.symbol,
            turn * 5 + 1,
        )
        .unwrap_or(&u.symbol);
        let backdrop = pick(
            &traits.backdrops,
            |b| Some(b.id) == chosen.backdrop,
            turn * 11 + 2,
        )
        .unwrap_or(&u.backdrop);
        let subtitle = if chosen == Chosen::default() {
            "Random Traits"
        } else {
            "Selected Traits"
        };
        let sub = scale::font(13.);
        let sub_h = f32::from(sub.line_height());
        let buttons_top = SUBTITLE_TOP + sub_h / lg(1.) + 10.;
        let height = lg(buttons_top + ATTRIBUTE_H + 14.);
        let gap = lg(8.);
        let one = ((width - 2. * lg(PADDING_SIDE) - 2. * gap) / 3.).floor();
        let small = scale::font(12.);
        let button = |i: usize, name: &str, kind: &'static str, percent: String| {
            let line = f32::from(small.line_height());
            div()
                .absolute()
                .left(gpui::px(lg(PADDING_SIDE) + i as f32 * (one + gap)))
                .top(px(buttons_top))
                .w(gpui::px(one))
                .h(px(ATTRIBUTE_H))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded(px(ATTRIBUTE_H / 3.))
                        .bg(gpui::rgb(backdrop.pattern))
                        .opacity(0.6),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(8.))
                        .w_full()
                        .px(px(6.))
                        .text_size(small.size)
                        .line_height(gpui::px(line))
                        .child(
                            div()
                                .flex()
                                .justify_center()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c(p.video_play_icon_fg))
                                .child(fitted(name, 12., one - 2. * lg(6.), window)),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_center()
                                .text_color(gpui::rgb(backdrop.text))
                                .child(kind),
                        ),
                )
                .child(
                    // `mix(bg, fg, 0.3)`, its right end over the button's.
                    div()
                        .absolute()
                        .right(gpui::px(-lg(4.)))
                        .top(gpui::px(-lg(10.)))
                        .px(px(4.))
                        .rounded_full()
                        .bg(crate::ui::mix(
                            gpui::rgb(backdrop.pattern),
                            gpui::rgb(backdrop.text),
                            0.3,
                            1.,
                        ))
                        .text_size(small.size)
                        .line_height(gpui::px(line))
                        .text_color(c(p.video_play_icon_fg))
                        .child(percent),
                )
        };
        let cover = self
            .unique_cover(width, height, backdrop, model.doc, symbol.doc)
            .child(
                self.cover_line(TITLE_TOP, 16., FontWeight::SEMIBOLD)
                    .text_color(c(p.video_play_icon_fg))
                    .child(u.title.clone()),
            )
            .child(
                self.cover_line(SUBTITLE_TOP, 13., FontWeight::NORMAL)
                    .text_color(gpui::rgb(backdrop.text))
                    .child(subtitle),
            )
            .child(button(0, &model.name, "model", model.rarity.text()))
            .child(button(
                1,
                &backdrop.name,
                "backdrop",
                backdrop.rarity.text(),
            ))
            .child(button(2, &symbol.name, "symbol", symbol.rarity.text()))
            .child(div().absolute().top_0().right_0().child(self.cover_close(
                "traits-close",
                window,
                cx,
            )));

        // The cards of the tab.
        let shown = |m: &&Trait| m.crafted == state.crafted;
        let models: Vec<&Trait> = traits.models.iter().filter(shown).collect();
        let (count, what) = match state.tab {
            Tab::Models if state.crafted => (models.len(), "craftable model"),
            Tab::Models => (models.len(), "unique model"),
            Tab::Backdrops => (traits.backdrops.len(), "unique backdrop"),
            Tab::Symbols => (traits.symbols.len(), "unique symbol"),
        };
        let plural = if count == 1 { "" } else { "s" };
        let about = [
            ("This collection features ".to_string(), false),
            (count.to_string(), true),
            (format!(" {what}{plural}."), false),
        ];
        let craftable = state.tab == Tab::Models && traits.models.iter().any(|m| m.crafted);
        let skip = lg(TRAIT_SKIP);
        let card_w = ((width - 2. * lg(PADDING_SIDE) - 2. * skip) / 3.).floor();
        let card_h = lg(TRAIT_CARD);
        let mut cards: Vec<AnyElement> = Vec::new();
        // The gift's own trait goes first.
        let ordered = |own: usize, len: usize| {
            std::iter::once(own).chain((0..len).filter(move |i| *i != own))
        };
        let mut card = |index: usize,
                        key: String,
                        on: bool,
                        b: Option<&Backdrop>,
                        pics: (i64, i64),
                        name: &str,
                        percent: String,
                        set: Chosen| {
            let at = (
                lg(PADDING_SIDE) + (index % 3) as f32 * (card_w + skip),
                (index / 3) as f32 * (card_h + lg(TRAIT_ROW_SKIP)),
            );
            // Only the ones near the view.
            let from = -f32::from(state.traits_scroll.offset().y);
            if at.1 + card_h < from - lg(200.) || at.1 > from + lg(TRAITS_LIST + 300.) {
                return;
            }
            cards.push(self.trait_card(
                key,
                on,
                b,
                pics,
                (name, percent),
                at,
                (card_w, card_h),
                set,
                window,
                cx,
            ));
        };
        match state.tab {
            Tab::Models => {
                let own = models
                    .iter()
                    .position(|m| m.doc == u.model.doc)
                    .unwrap_or(0);
                for (k, i) in ordered(own, models.len()).enumerate() {
                    let Some(m) = models.get(i) else { continue };
                    let on = chosen.model == Some(m.doc);
                    let set = Chosen {
                        model: (!on).then_some(m.doc),
                        ..chosen
                    };
                    let key = format!("trait-m-{}-{i}", m.doc);
                    let pics = (m.doc, 0);
                    card(k, key, on, None, pics, &m.name, m.rarity.text(), set);
                }
            }
            Tab::Symbols => {
                let list = &traits.symbols;
                let own = list.iter().position(|m| m.doc == u.symbol.doc).unwrap_or(0);
                for (k, i) in ordered(own, list.len()).enumerate() {
                    let Some(m) = list.get(i) else { continue };
                    let on = chosen.symbol == Some(m.doc);
                    let set = Chosen {
                        symbol: (!on).then_some(m.doc),
                        ..chosen
                    };
                    let key = format!("trait-s-{}-{i}", m.doc);
                    card(
                        k,
                        key,
                        on,
                        Some(backdrop),
                        (0, m.doc),
                        &m.name,
                        m.rarity.text(),
                        set,
                    );
                }
            }
            Tab::Backdrops => {
                let list = &traits.backdrops;
                let own = list.iter().position(|b| b.id == u.backdrop.id).unwrap_or(0);
                for (k, i) in ordered(own, list.len()).enumerate() {
                    let Some(b) = list.get(i) else { continue };
                    let on = chosen.backdrop == Some(b.id);
                    let set = Chosen {
                        backdrop: (!on).then_some(b.id),
                        ..chosen
                    };
                    let key = format!("trait-b-{}", b.id);
                    let pics = (model.doc, symbol.doc);
                    card(k, key, on, Some(b), pics, &b.name, b.rarity.text(), set);
                }
            }
        }
        let rows = count.div_ceil(3) as f32;
        let crafted = state.crafted;
        let list = div()
            .id("traits-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&state.traits_scroll)
            .child(
                div()
                    .flex_none()
                    .py(px(24.))
                    .px(px(20.))
                    .text_color(c(p.window_sub_text_fg))
                    .child(centered_words(&about, 14., 20., width - lg(40.), window))
                    .when(craftable, |d| {
                        let text = if crafted {
                            "View primary models \u{203a}"
                        } else {
                            "View craftable models \u{203a}"
                        };
                        d.child(
                            div()
                                .id("traits-crafted")
                                .pt(px(4.))
                                .flex()
                                .justify_center()
                                .cursor_pointer()
                                .text_size(sub.size)
                                .line_height(sub.line_height())
                                .text_color(c(p.window_active_text_fg))
                                .child(text)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let state = &mut this.info.gift_box;
                                    state.crafted = !state.crafted;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .h(gpui::px((rows * (card_h + lg(TRAIT_ROW_SKIP))).max(1.)))
                    .children(cards),
            );
        frame
            .child(cover)
            .child(
                div()
                    .id("traits-area")
                    .relative()
                    .flex_shrink()
                    .min_h(px(120.))
                    .h(px(TRAITS_LIST))
                    .bg(c(p.box_divider_bg))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        this.area_hovered(Area::Share, *hovered, cx);
                    }))
                    .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                        this.scrolled(Area::Share, cx);
                    }))
                    .child(list)
                    .children(self.render_scrollbar(Area::Share, cx)),
            )
            .child(self.trait_tabs(width, window, cx))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn trait_card(
        &self,
        key: String,
        on: bool,
        backdrop: Option<&Backdrop>,
        (picture, symbol): (i64, i64),
        (name, percent): (&str, String),
        (x, y): (f32, f32),
        (w, h): (f32, f32),
        set: Chosen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let id: SharedString = key.into();
        let side = lg(TRAIT_STICKER);
        let small = scale::font(12.);
        let badge = scale::font(12.);
        // A symbol is shown white, in place of a model.
        let main = if picture != 0 {
            sticker(picture, ((w - side) / 2., lg(16.)), side, true).into_any_element()
        } else {
            let device = (side * scale::get()).round() as u32;
            let color = gpui::white();
            div()
                .absolute()
                .left(gpui::px(((w - side) / 2.).round()))
                .top(px(16.))
                .size(gpui::px(side))
                .child(
                    gpui::canvas(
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
        };
        let white = c(p.video_play_icon_fg);
        // `PaintGiftCardBackground` for a model: no backdrop.
        let (name_fg, badge_bg, badge_fg) = match backdrop {
            Some(b) => (white, gpui::rgb(b.pattern), white),
            None if on => (
                c(p.window_bold_fg),
                c(p.window_bg_active),
                c(p.window_fg_active),
            ),
            None => (
                c(p.window_bold_fg),
                c(p.window_bg_over),
                c(p.window_sub_text_fg),
            ),
        };
        let background = match backdrop {
            Some(b) => self.gift_background(b, symbol, (w, h)),
            None => vec![
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(px(CARD_RADIUS))
                    .bg(c(p.window_bg))
                    .into_any_element(),
            ],
        };
        div()
            .id(id)
            .absolute()
            .left(gpui::px(x))
            .top(gpui::px(y))
            .w(gpui::px(w))
            .h(gpui::px(h))
            .overflow_hidden()
            .cursor_pointer()
            .children(background)
            .child(main)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(TRAIT_NAME_TOP))
                    .w_full()
                    .flex()
                    .justify_center()
                    .text_size(small.size)
                    .line_height(small.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(name_fg)
                    .child(fitted(name, 12., w - 2. * lg(6.), window)),
            )
            .child(
                div()
                    .absolute()
                    .right(px(6.))
                    .top(px(6.))
                    .px(px(4.))
                    .rounded(px(CARD_RADIUS - 6.))
                    .bg(badge_bg)
                    .text_size(badge.size)
                    .line_height(badge.line_height())
                    .text_color(badge_fg)
                    .child(percent),
            )
            .when(on, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(4.))
                        .left(px(4.))
                        .right(px(4.))
                        .bottom(px(4.))
                        .rounded(px(CARD_RADIUS - 4.))
                        .border(px(2.))
                        .border_color(c(p.box_bg)),
                )
                .when(backdrop.is_none(), |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .rounded(px(CARD_RADIUS))
                            .border(px(2.))
                            .border_color(c(p.window_bg_active)),
                    )
                })
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.info.gift_box.chosen = set;
                this.info.gift_box.since = Some(Instant::now());
                cx.notify();
            }))
            .into_any_element()
    }

    fn trait_tabs(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let gap = lg(10.);
        let one = ((width - 2. * lg(10.) - 2. * gap) / 3.).floor();
        let font = scale::font(13.);
        let now = self.info.gift_box.tab;
        div()
            .flex_none()
            .p(px(10.))
            .flex()
            .gap(gpui::px(gap))
            .children(
                [
                    (Tab::Models, "Models", Icon::MenuUnique, "traits-models"),
                    (
                        Tab::Backdrops,
                        "Backdrops",
                        Icon::MenuPalette,
                        "traits-backdrops",
                    ),
                    (
                        Tab::Symbols,
                        "Symbols",
                        Icon::MenuAllMedia,
                        "traits-symbols",
                    ),
                ]
                .map(|(tab, label, glyph, id)| {
                    let on = tab == now;
                    let (fg, bg) = if on {
                        (p.active_button_fg, p.active_button_bg)
                    } else {
                        (p.window_bold_fg, p.window_bg_over)
                    };
                    div()
                        .id(id)
                        .w(gpui::px(one))
                        .h(px(TAB_H))
                        .rounded(px(8.))
                        .bg(c(bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(3.))
                        .cursor_pointer()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(fg))
                        .child(icon(glyph, fg, window))
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let state = &mut this.info.gift_box;
                            if state.tab != tab {
                                state.tab = tab;
                                state.traits_scroll.set_offset(Default::default());
                            }
                            cx.notify();
                        }))
                }),
            )
    }

    // ----- The short profile -----

    fn open_short_info(&mut self, peer: PeerKey) {
        self.info.gift_box.short = Some(peer);
        self.info.gift_box.photo = 0;
        self.info.gift_box.hint = None;
        self.watch_profiles();
        if peer.kind == PeerKind::User && !self.info.gift_box.photos.contains_key(&peer) {
            self.send_profile(Request::Photos(peer));
        }
        self.layers.show_layer(LayerBox::Gift(GiftLayer::ShortInfo));
    }

    pub(in crate::ui) fn render_short_info(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let width = lg(SHORT);
        let frame = self.gift_frame(width, window);
        let Some(peer) = self.info.gift_box.short else {
            return frame.into_any_element();
        };
        let key = ProfileKey::of(peer);
        let Some(item) = self.info_item(key) else {
            return frame.h(px(200.)).into_any_element();
        };
        let view = self.info.views.get(&key);
        let photos: Vec<&PhotoRef> = match self.info.gift_box.photos.get(&peer) {
            Some(list) if !list.is_empty() => list.iter().collect(),
            _ => (view.and_then(|v| v.info.photo.as_ref()))
                .into_iter()
                .collect(),
        };
        let count = photos.len();
        let index = self.info.gift_box.photo.min(count.saturating_sub(1));
        let corners = Corners {
            top_left: px(BOX_RADIUS),
            top_right: px(BOX_RADIUS),
            ..Default::default()
        };
        self.media_ui.set_origin(None);
        let picture = photos.get(index).map(|photo| {
            self.cover_canvas(
                photo.large().map(|s| photo.file(s)),
                (photo.stripped.clone()).map(|b| (format!("stripped:photo:{}", photo.id), b)),
                p.window_bg_over,
                corners,
                false,
                None,
            )
        });
        let name_font = scale::font(15.);
        let status_font = scale::font(13.);
        let (status, _) = self.info_status(key, &item);
        let segment = {
            let room = SHORT - 16. - (count.max(1) - 1) as f32 * 4.;
            room / count.max(1) as f32
        };
        let shade = gpui::linear_gradient(
            180.,
            gpui::linear_color_stop(gpui::hsla(0., 0., 0., 0.), 0.),
            gpui::linear_color_stop(gpui::hsla(0., 0., 0., 0.5), 1.),
        );
        let text_w = width - 2. * lg(SHORT_NAME.0);
        let cover = div()
            .id("short-photo")
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .h(gpui::px(width))
            .overflow_hidden()
            .when(count > 1, |d| d.cursor_pointer())
            .child(self.short_userpic(&item))
            .children(
                picture.map(|picture| div().absolute().top_0().left_0().size_full().child(picture)),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .bottom_0()
                    .w_full()
                    .h(px(SHORT_SHADOW))
                    .bg(shade),
            )
            .when(count > 1, |d| {
                d.children((0..count).map(|i| {
                    div()
                        .absolute()
                        .top(px(8.))
                        .left(px(8. + i as f32 * (segment + 4.)))
                        .w(px(segment))
                        .h(px(2.))
                        .rounded_full()
                        .bg(gpui::hsla(0., 0., 1., if i == index { 1. } else { 0.5 }))
                }))
            })
            .child(
                div()
                    .absolute()
                    .left(px(SHORT_NAME.0))
                    .bottom(px(SHORT_NAME.1))
                    .w(gpui::px(text_w))
                    .text_size(name_font.size)
                    .line_height(name_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(gpui::white())
                    .child(one_line(item.name.clone())),
            )
            .child(
                div()
                    .absolute()
                    .left(px(SHORT_STATUS.0))
                    .bottom(px(SHORT_STATUS.1))
                    .w(gpui::px(text_w))
                    .text_size(status_font.size)
                    .line_height(status_font.line_height())
                    .text_color(gpui::hsla(0., 0., 1., 0.7))
                    .child(one_line(status)),
            )
            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                if count < 2 {
                    return;
                }
                // The left third goes back.
                let left = (f32::from(window.viewport_size().width) - width) / 2.;
                let back = f32::from(e.position().x) - left < width / 3.;
                let to = if back { index + count - 1 } else { index + 1 };
                this.info.gift_box.photo = to % count;
                cx.notify();
            }));

        let mut lines: Vec<(&'static str, String)> = Vec::new();
        if let Some(v) = view {
            let person = peer.kind == PeerKind::User;
            let username = v.info.usernames.first();
            if let Some(name) = username.filter(|_| !person) {
                lines.push(("Link", format!("https://t.me/{name}")));
            }
            if let Some(phone) = &v.phone {
                lines.push(("Mobile", phone.clone()));
            }
            if !v.info.about.is_empty() {
                let label = if person && !v.bot { "Bio" } else { "About" };
                lines.push((label, v.info.about.clone()));
            }
            if let Some(name) = username.filter(|_| person) {
                lines.push(("Username", format!("@{name}")));
            }
        }
        let room = width - 2. * lg(24.);
        let font = scale::font(13.);
        let text = scale::font(14.);
        let rows = lines.into_iter().map(|(label, value)| {
            div()
                .px(px(24.))
                .pt(px(16.))
                .child(
                    div()
                        .text_size(text.size)
                        .line_height(px(20.))
                        .text_color(c(p.window_fg))
                        .children(
                            (value.split('\n'))
                                .flat_map(|l| wrapped(l, 14., room, window))
                                .map(|l| div().whitespace_nowrap().child(l)),
                        ),
                )
                .child(
                    div()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .text_color(c(p.window_sub_text_fg))
                        .child(label),
                )
        });
        let close = self.box_button("short-close", "Close", false, window, cx, |this, _, _| {
            this.layers.hide_layer();
        });
        let open = match (peer.kind, item.kind) {
            (PeerKind::User, _) => "Send Message",
            (_, tdr_data::describe::PeerKind::Channel) => "View Channel",
            _ => "View Group",
        };
        let mine = self.me_peer() == Some(peer);
        let open = (!mine).then(|| {
            self.box_button(
                "short-open",
                open,
                false,
                window,
                cx,
                move |this, window, cx| {
                    this.open_from_info(peer, None, window, cx);
                },
            )
        });
        frame
            .child(
                div()
                    .id("short-scroll")
                    .min_h(gpui::px(0.))
                    .overflow_y_scroll()
                    .child(div().flex().flex_col().child(cover).children(rows)),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_between()
                    .px(px(8.))
                    .pt(px(16.))
                    .pb(px(12.))
                    .child(div().children(open))
                    .child(close),
            )
            .into_any_element()
    }

    /// The userpic as large as the box, until its photo comes.
    fn short_userpic(&self, item: &crate::bridge::DialogItem) -> Div {
        div()
            .absolute()
            .top_0()
            .left_0()
            .child(self.square_userpic(SHORT, BOX_RADIUS, item))
    }
}

/// The skip at the sides of the traits.
const PADDING_SIDE: f32 = 16.;

/// `CreditsIconGradientStops`.
pub(in crate::ui) fn stars_gradient() -> [(f32, tdr_theme::Color); 2] {
    [
        (0., tdr_theme::Color(0xffd9_51ff)),
        (1., tdr_theme::Color(0xf397_1aff)),
    ]
}

/// "June 22, 2024".
fn value_date(date: i32) -> String {
    present::day_of(date).map_or_else(String::new, |d| d.format("%B %-d, %Y").to_string())
}

/// The value's change in a week, percent (`MakeUniqueGiftValueLabel`); `None`: it is
/// not known what it was.
fn week_change(now: i64, was: i64) -> Option<i64> {
    (was > 0).then(|| (100. * (now - was) as f64 / was as f64).round() as i64)
}

fn short_date(date: i32) -> String {
    present::day_of(date).map_or_else(String::new, |d| d.format("%b %-d, %Y").to_string())
}

/// A text in the table under its rows.
fn note_lines(width: f32) -> Lines {
    Lines {
        size: TABLE_FONT,
        height: 16.,
        room: width - 2. * lg(TABLE_SIDE + CELL.0) - 4.,
        centered: false,
        similar: false,
    }
}

/// A name cut with "…" where it doesn't fit.
fn fitted(text: &str, size: f32, room: f32, window: &Window) -> String {
    let wide = |t: &str| text_width(window, t, size, FontWeight::SEMIBOLD);
    if wide(text) <= room {
        return text.to_string();
    }
    let mut cut = text.to_string();
    while cut.pop().is_some() {
        let short = format!("{}\u{2026}", cut.trim_end());
        if wide(&short) <= room {
            return short;
        }
    }
    String::new()
}

/// A text in lines by its words.
fn wrapped(text: &str, size: f32, room: f32, window: &Window) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let Some(line) = lines.last_mut() else { break };
        let next = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if line.is_empty() || text_width(window, &next, size, FontWeight::NORMAL) <= room {
            *line = next;
        } else {
            lines.push(word.to_string());
        }
    }
    lines
}

/// A gift and the boxes over it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum GiftLayer {
    /// A gift of a profile and the boxes over it (`ui/info/gift_box.rs`).
    Gift,
    Value,
    Traits,
    ShortInfo,
}

impl GiftLayer {
    /// The box it stands over.
    pub(in crate::ui) fn under(self) -> Option<LayerBox> {
        (self != Self::Gift).then_some(LayerBox::Gift(Self::Gift))
    }
}

impl MainView {
    pub(in crate::ui) fn render_gift_layer(
        &self,
        layer: GiftLayer,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layer {
            GiftLayer::Gift => self.render_gift_box(window, cx),
            GiftLayer::Value => self.render_gift_value(window, cx),
            GiftLayer::Traits => self.render_gift_traits(window, cx),
            GiftLayer::ShortInfo => self.render_short_info(window, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_of_the_price() {
        assert_eq!(change_text(0, 10), None);
        assert_eq!(change_text(47, 40_400).as_deref(), Some("+85,857%"));
        assert_eq!(change_text(1000, 1050).as_deref(), Some("+5%"));
        assert_eq!(change_text(1000, 987).as_deref(), Some("-1.3%"));
        assert_eq!(change_text(1000, 100).as_deref(), Some("-90%"));
    }

    #[test]
    fn traits_are_picked() {
        let list = [1, 2, 3];
        assert_eq!(pick(&list, |v| *v == 3, 0), Some(&3));
        assert_eq!(pick(&list, |_| false, 4), Some(&2));
        assert_eq!(pick(&[] as &[i32], |_| false, 4), None);
    }
}
