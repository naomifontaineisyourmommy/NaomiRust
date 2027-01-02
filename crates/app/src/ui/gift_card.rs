//! Cards of messages about gifts: a sticker with a text and a button
//! (`HistoryView::ServiceBox`), a collectible on its backdrop
//! (`GenerateUniqueGiftMedia`), and the box of Stars given or received
//! (`GiftedCreditsBox`).

use crate::ui::StarsLayer;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    AnyElement, Bounds, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Pixels, StatefulInteractiveElement, Styled, Window, canvas, div, point, prelude::FluentBuilder,
    size,
};
use resvg::tiny_skia::{Color as SkColor, FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

use tdr_data::gift_message::GiftBoxes;
use tdr_data::gifts::Unique;
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;

use super::info::words::{self, Lines, Run};
use super::info::{Ribbon, gradient_to, ribbon};
use super::layers::LayerBox;
use super::{MainView, c, text_width_emoji};
use crate::bridge::gift_message::{GiftCard, Open, Picture, unique_name};
use crate::bridge::{Command, MessageItem};
use crate::icons;
use crate::present;
use crate::scale::{self, lg, px};

/// `msgServiceStarGiftBoxWidth`, `msgServiceGiftBoxRadius`, `...TopSkip`.
const WIDTH: f32 = 224.;
/// `chatUniqueGiftMaxWidth`.
const MAX_WIDTH: f32 = 272.;
const RADIUS: f32 = 20.;
/// Between the text and the card, as they stand in the original.
const PLAIN_SKIP: f32 = 13.6;
const UNIQUE_SKIP: f32 = 16.;
/// `msgServiceGiftBoxStickerTop`, `...Size`; a star gift's and Grams'.
const BOX_STICKER: (f32, f32) = (-19., 140.);
const GIFT_STICKER: (f32, f32) = (24., 100.);
const BUTTON: f32 = 30.;
/// `msgPadding.left`.
const TEXT_PADDING: f32 = 11.;
/// `chatUniqueGiftBorder`, `chatIntroStickerSize`.
const BORDER: f32 = 4.;
const UNIQUE_STICKER: f32 = 96.;
/// `msgServiceGiftPreview`, `chatUniquePreviewPadding` (above and under the picture),
/// `roundRadiusLarge`.
pub(super) const PREVIEW: f32 = 172.;
const PREVIEW_SKIP: (f32, f32) = (30., 32.);
const PREVIEW_RADIUS: f32 = 6.;
const PERSON: f32 = 16.;
/// `giftBoxReleasedByMargin`.
const RELEASED_MARGIN: (f32, f32, f32) = (8., 2., 3.);
const FRAME_MS: u64 = 33;

pub(super) type Started = Rc<RefCell<HashMap<i32, Instant>>>;

/// What the cards of the open chat remember.
#[derive(Default)]
pub(super) struct GiftCards {
    boxes: Option<GiftBoxes>,
    asked: Cell<bool>,
    chat: Cell<Option<PeerKey>>,
    /// When the pictures of messages began to play: they play once.
    started: Started,
    /// The box of Stars: how many, with whom, whether received.
    pub(super) stars: Option<(i64, Option<PeerKey>, bool)>,
}

impl GiftCards {
    /// A box opens: its picture plays again.
    pub(super) fn restart(&self) {
        self.started.borrow_mut().remove(&i32::MIN);
        self.started.borrow_mut().remove(&(i32::MIN + 1));
    }

    pub(super) fn started(&self) -> Started {
        self.started.clone()
    }
}

/// A sticker that plays once; then its last frame stays, or its first.
/// `after`: when it begins, in milliseconds (until then there is nothing).
pub(super) fn once(
    doc: i64,
    side: f32,
    id: i32,
    started: Started,
    stays: bool,
    after: u64,
) -> AnyElement {
    let device = (side * scale::get()).round().max(1.) as u32;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let Some(durations) = crate::custom_emoji::timeline(doc, device) else {
                crate::custom_emoji::paint_still(doc, bounds.origin, device, window);
                return;
            };
            let began = *(started.borrow_mut().entry(id)).or_insert_with(Instant::now);
            let mut left = began.elapsed().as_millis() as i64 - after as i64;
            if left < 0 {
                crate::repaint::after_ms((-left).unsigned_abs());
                return;
            }
            let mut frame = if stays {
                durations.len().saturating_sub(1)
            } else {
                0
            };
            for (i, ms) in durations.iter().enumerate() {
                left -= i64::from(*ms);
                if left < 0 {
                    frame = i;
                    crate::repaint::after_ms((-left).max(8) as u64);
                    break;
                }
            }
            crate::custom_emoji::paint_frame(doc, device, frame, bounds, window);
        },
    )
    .size(gpui::px(side))
    .flex_none()
    .into_any_element()
}

/// The same number for the same `seed`, from 0 up to `under`.
fn random(seed: u64, under: u64) -> u64 {
    let mut x = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (x ^ (x >> 31)) % under
}

/// Small stars flying out of a button's middle (`Premium::MiniStars`, slow ones).
fn button_stars(color: Color, seed: u64) -> AnyElement {
    /// As many as are born every 300-700 ms and live for 3-7 seconds.
    const COUNT: u64 = 10;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            static BEGAN: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
            let k = window.scale_factor();
            let now = BEGAN.elapsed().as_millis() as u64 + 100_000;
            let (cx, cy) = (
                f32::from(bounds.center().x) * k,
                f32::from(bounds.center().y) * k,
            );
            let (w, h) = (
                f32::from(bounds.size.width) * k,
                f32::from(bounds.size.height) * k,
            );
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                for slot in 0..COUNT {
                    let own = random(seed ^ (slot << 32), u64::MAX);
                    let life = 3000 + random(own, 4000);
                    let at = now + random(own ^ 1, life);
                    let star = random(own ^ (at / life), u64::MAX);
                    let t = (at % life) as f32 / life as f32;
                    let of = |n: u64, under: u64| random(star ^ n, under) as f32;
                    // Left or right, not straight up or down.
                    let angle = (of(2, 180) - 90. + 180. * of(3, 2)).to_radians();
                    let sway = (10. + of(4, 190)) / 100. * (1. - 2. * of(5, 2));
                    let far = 0.5 + 0.5 * t;
                    let x = cx + w / 1.5 * far * angle.cos();
                    let y = cy + h / 1.5 * far * (angle.sin() + sway * (t * 3.).sin() * 0.3);
                    let shown = (t / 0.01).min(1.) * ((1. - t) / 0.2).min(1.);
                    let alpha = shown * (0.4 + of(6, 60) / 100.);
                    let side = ((2. + of(7, 4)) * scale::get()).round().max(2.) as u32;
                    paint_star(
                        (x - side as f32 / 2., y - side as f32 / 2.),
                        side,
                        color,
                        alpha,
                        window,
                    );
                }
            });
            crate::repaint::after_ms(FRAME_MS);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

fn paint_star(at: (f32, f32), side: u32, color: Color, alpha: f32, window: &mut Window) {
    // Few strengths: the pictures are kept.
    let strength = (alpha.clamp(0., 1.) * 12.).round() as u8;
    if strength == 0 {
        return;
    }
    let image = crate::vector::cached_drawing(&(side, color.0, strength), || {
        let svg = include_str!("../../../../assets/tdesktop-icons/settings__star.svg")
            .replace("gradientPlaceholder", "");
        let options = resvg::usvg::Options::default();
        let tree = resvg::usvg::Tree::from_str(&svg, &options).ok()?;
        let mut pixmap = Pixmap::new(side, side)?;
        let own = tree.size();
        let fit = Transform::from_scale(side as f32 / own.width(), side as f32 / own.height());
        resvg::render(&tree, fit, &mut pixmap.as_mut());
        let a = (color.0 & 0xff) * u32::from(strength) / 12;
        crate::vector::tint(&mut pixmap, Color(color.0 & 0xffff_ff00 | a));
        Some(pixmap)
    });
    if let Some(image) = image {
        crate::vector::paint_whole(image, (at.0.round(), at.1.round()), window);
    }
}

/// `UniqueGiftMessageBubble::Path`: a bubble with a small tail at its left bottom.
fn note_bubble(w: f32, h: f32) -> Option<Arc<gpui::RenderImage>> {
    let k = scale::get();
    let tail = (4. * k, 5. * k);
    let (dw, dh) = ((w * k).round(), (h * k).round());
    crate::vector::cached_drawing(&("gift-note", dw as u32, dh as u32), || {
        let mut out = Pixmap::new((dw + tail.0).ceil() as u32, dh as u32)?;
        let line = k.round().max(1.);
        let half = line / 2.;
        let (left, top, right, bottom) = (tail.0 + half, half, tail.0 + dw - half, dh - half);
        let r = (10. * k).min(dh / 2.) - half;
        let arc = r * 0.552_284_8;
        let mut p = PathBuilder::new();
        p.move_to(left + r, top);
        p.line_to(right - r, top);
        p.cubic_to(right - r + arc, top, right, top + r - arc, right, top + r);
        p.line_to(right, bottom - r);
        p.cubic_to(
            right,
            bottom - r + arc,
            right - r + arc,
            bottom,
            right - r,
            bottom,
        );
        p.line_to(left + r, bottom);
        let up = |part: f32| bottom - tail.1 * part;
        p.cubic_to(
            left + r * 0.766_886_4,
            bottom,
            left + r * 0.552_400_9,
            up(0.427_035_3),
            left + r * 0.382_359_4,
            up(0.427_035_3),
        );
        let back = |part: f32| left - tail.0 * part + half;
        p.cubic_to(
            left + r * 0.212_316_8,
            up(0.159_552_9),
            back(0.007_362),
            bottom,
            back(0.8),
            bottom,
        );
        p.line_to(back(1.), bottom);
        p.line_to(back(1.), up(0.071_929_4));
        p.cubic_to(
            back(0.545_927_9),
            up(0.172_952_9),
            left,
            up(0.415_870_6),
            left,
            up(1.),
        );
        p.line_to(left, top + r);
        p.cubic_to(left, top + r - arc, left + r - arc, top, left + r, top);
        p.close();
        let path = p.finish()?;
        let white = |a: f32| {
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(SkColor::from_rgba(1., 1., 1., a).unwrap_or(SkColor::WHITE));
            paint
        };
        let same = Transform::identity();
        out.fill_path(&path, &white(1. / 6.), FillRule::Winding, same, None);
        let stroke = Stroke {
            width: line,
            ..Stroke::default()
        };
        out.stroke_path(&path, &white(0.5), &stroke, same, None);
        Some(out)
    })
}

/// The height of a link's picture.
pub(super) fn preview_height() -> f32 {
    lg(PREVIEW_SKIP.0) + lg(UNIQUE_STICKER) + lg(PREVIEW_SKIP.1)
}

/// A collectible's backdrop with its symbols, for whatever height the card has.
/// `border`: the line round it; `radius`: of its corners.
fn backdrop(u: &Unique, border: f32, radius: f32) -> AnyElement {
    let (center, edge) = (u.backdrop.center, u.backdrop.edge);
    let color = gpui::Hsla::from(gpui::rgb(u.backdrop.pattern));
    let symbol = u.symbol.doc;
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let border = lg(border);
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let (iw, ih) = (w - 2. * border, h - 2. * border);
            let inner = Bounds::new(
                bounds.origin + point(gpui::px(border), gpui::px(border)),
                size(gpui::px(iw), gpui::px(ih)),
            );
            let radius = lg(radius);
            if let Some(image) =
                gradient_to((iw, ih), (radius, false), (0.5, ih / 2.), (center, edge))
            {
                let _ = window.paint_image(inner, Default::default(), image, 0, false);
            }
            let grow = w / 12.;
            let base = crate::custom_emoji::size_large() as f32 / scale::get();
            window.with_content_mask(Some(gpui::ContentMask { bounds: inner }), |window| {
                for (x, y, large, opacity) in super::info::PATTERN {
                    let side = base * if large { 0.85 } else { 0.7 };
                    let device = (side * scale::get()).round().max(1.) as u32;
                    let at = bounds.origin
                        + point(
                            gpui::px(x * (w + 2. * grow) - grow - side / 2.),
                            gpui::px(y * (h + 2. * grow) - grow - side / 2.),
                        );
                    let area = Bounds::new(at, size(gpui::px(side), gpui::px(side)));
                    window.with_element_opacity(Some(opacity), |window| {
                        crate::custom_emoji::paint_still_in(symbol, device, area, color, window);
                    });
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// The ribbon over a collectible's corner.
fn unique_ribbon(u: &Unique, text: &str, padding: (u8, u8, u8)) -> Ribbon {
    Ribbon {
        text: text.into(),
        bg: u.backdrop.edge,
        alpha: 0xff,
        second: Some(u.backdrop.pattern),
        fg: u.backdrop.text,
        border: false,
        padding,
        font: 11,
    }
}

fn corner(image: Option<(Arc<gpui::RenderImage>, f32)>, skip: f32) -> Option<Div> {
    let (image, side) = image?;
    Some(
        div()
            .absolute()
            .top(gpui::px(skip))
            .right(gpui::px(skip))
            .size(gpui::px(side))
            .child(
                gpui::img(image)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(gpui::px(side)),
            ),
    )
}

impl MainView {
    pub(super) fn gift_boxes_came(&mut self, boxes: GiftBoxes) {
        self.gift_cards.boxes = Some(boxes);
    }

    /// When the animations of the open chat's messages began.
    pub(super) fn card_started(&self) -> Started {
        if self.gift_cards.chat.replace(self.selected) != self.selected {
            self.gift_cards.started.borrow_mut().clear();
        }
        self.gift_cards.started.clone()
    }

    /// The document of a card's picture, once it is known.
    pub(super) fn gift_picture(&self, picture: Picture) -> Option<i64> {
        if let Picture::Doc(doc) = picture {
            return Some(doc).filter(|d| *d != 0);
        }
        if !self.gift_cards.asked.replace(true) {
            let _ = self.commands.send(Command::LoadGiftBoxes);
        }
        let boxes = self.gift_cards.boxes.as_ref()?;
        match picture {
            Picture::Doc(_) => None,
            Picture::Months(n) => boxes.premium(n),
            Picture::Stars(n) => boxes.stars(n),
            Picture::Grams(n) => boxes.grams(n),
        }
    }

    /// The service text (`width` wide) with the card under it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_gift_message(
        &self,
        item: &MessageItem,
        card: &GiftCard,
        text: &str,
        width: f32,
        live: bool,
        window: &Window,
        view: &gpui::WeakEntity<Self>,
    ) -> Div {
        if self.gift_cards.chat.replace(self.selected) != self.selected {
            self.gift_cards.started.borrow_mut().clear();
        }
        div()
            .flex()
            .flex_col()
            .items_center()
            .when(card.with_text, |d| {
                d.child(self.service_text(item, text, width, live, window, view))
            })
            .child(match card.unique() {
                Some(u) => self.unique_gift_card(item.id, card, u, window, view),
                None => self.plain_gift_card(item.id, card, window, view),
            })
    }

    fn gift_title(
        &self,
        card: &GiftCard,
        font_size: f32,
        (with_userpic, width): (bool, f32),
        window: &Window,
    ) -> Div {
        let room = width - 2. * lg(TEXT_PADDING);
        let font = scale::font(font_size);
        let line = div()
            .max_w(gpui::px(room))
            .flex()
            .items_center()
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD);
        let Some((who, name)) = &card.person else {
            return line.child(card.title.clone());
        };
        let mut left = room
            - text_width_emoji(
                window,
                &format!("{}\u{a0}", card.title),
                font_size,
                FontWeight::SEMIBOLD,
            );
        if with_userpic {
            left -= lg(PERSON + 4.);
        }
        let own = text_width_emoji(window, name, font_size, FontWeight::SEMIBOLD).ceil() + 1.;
        line.child(div().flex_none().child(format!("{}\u{a0}", card.title)))
            .when(with_userpic, |d| {
                d.child(div().mr(px(4.)).child(self.userpic(
                    PERSON,
                    who.key,
                    who.photo,
                    &who.initials,
                    who.color,
                    false,
                )))
            })
            .child(
                div()
                    .w(gpui::px(own.min(left)))
                    .child(crate::one_line::one_line(name.clone())),
            )
    }

    /// "released by @name" in a pill.
    fn gift_released_by(
        &self,
        id: i32,
        card: &GiftCard,
        (bg, fg, name_fg): (gpui::Rgba, gpui::Rgba, gpui::Rgba),
        view: &gpui::WeakEntity<Self>,
    ) -> Option<AnyElement> {
        let (peer, name) = card.released_by.clone()?;
        let font = scale::font(10.);
        let (side, above, under) = RELEASED_MARGIN;
        let view = view.clone();
        Some(
            div()
                .id(("gift-released", id as u32 as usize))
                .cursor_pointer()
                .px(px(side))
                .pt(px(above))
                .pb(px(under))
                .rounded(gpui::px(
                    (f32::from(font.line_height()) + lg(above) + lg(under)) / 2.,
                ))
                .bg(bg)
                .flex()
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(fg)
                .child("released by\u{a0}")
                .child(div().text_color(name_fg).child(format!("@{name}")))
                .on_click(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| this.go_to_original(peer, None, window, cx));
                })
                .into_any_element(),
        )
    }

    /// The button with small stars flying inside.
    pub(super) fn gift_button(
        &self,
        id: i32,
        label: &'static str,
        bg: gpui::Rgba,
        fg: Color,
        window: &Window,
    ) -> Div {
        let own = super::text_width(window, label, 13., FontWeight::SEMIBOLD).ceil();
        div()
            .relative()
            .w(gpui::px(own + lg(BUTTON) + lg(2.)))
            .h(px(BUTTON))
            .rounded(px(BUTTON / 2.))
            .bg(bg)
            .flex()
            .items_center()
            .justify_center()
            .text_size(scale::font(13.).size)
            .line_height(scale::font(13.).line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(fg))
            .child(button_stars(fg, id as u32 as u64))
            .child(div().relative().child(label))
    }

    fn gift_click(
        &self,
        card: &GiftCard,
        view: &gpui::WeakEntity<Self>,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
        let (view, open) = (view.clone(), card.open.clone());
        move |_, _, cx| {
            let open = open.clone();
            let _ = view.update(cx, |this, cx| {
                this.open_message_gift(open);
                cx.notify();
            });
        }
    }

    /// `ServiceBox::draw`.
    fn plain_gift_card(
        &self,
        id: i32,
        card: &GiftCard,
        window: &Window,
        view: &gpui::WeakEntity<Self>,
    ) -> Div {
        let p = self.palette();
        let (top, side, stays) = match card.picture {
            Picture::Doc(_) => (GIFT_STICKER.0, GIFT_STICKER.1, false),
            Picture::Grams(_) => (GIFT_STICKER.0, GIFT_STICKER.1, true),
            _ => (BOX_STICKER.0, BOX_STICKER.1, true),
        };
        let started = self.gift_cards.started.clone();
        let sticker =
            (self.gift_picture(card.picture)).map(|doc| once(doc, lg(side), id, started, stays, 0));
        let runs: Vec<Run> = (card.subtitle.iter())
            .map(|(text, bold)| {
                let run = Run::new(text.clone());
                if *bold { run.bold() } else { run }
            })
            .collect();
        let lines = Lines {
            size: 12.,
            height: 16.,
            room: lg(WIDTH - 2. * TEXT_PADDING),
            centered: true,
            similar: false,
        };
        let fg = c(p.msg_service_fg);
        let dim = gpui::Rgba {
            a: fg.a * 0.65,
            ..fg
        };
        let tag = card.tag.as_ref().and_then(|text| {
            let look = Ribbon {
                text: text.clone(),
                bg: p.msg_service_bg.0 >> 8,
                alpha: (p.msg_service_bg.0 & 0xff) as u8,
                second: None,
                fg: p.msg_service_fg.0 >> 8,
                border: false,
                padding: (3, 2, 2),
                font: 11,
            };
            ribbon(&look, lg(RADIUS), window)
        });
        div()
            .relative()
            .mt(px(PLAIN_SKIP))
            .w(px(WIDTH))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .rounded(px(RADIUS))
            .bg(c(p.msg_service_bg))
            .text_color(fg)
            .child(
                div()
                    .id(("gift-picture", id as u32 as usize))
                    .relative()
                    .cursor_pointer()
                    .size(px(side))
                    .mt(px(top.max(0.)))
                    .when(top < 0., |d| d.h(px(side + top)))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(top.min(0.)))
                            .children(sticker),
                    )
                    .on_click(self.gift_click(card, view)),
            )
            .child(
                self.gift_title(card, 13., (true, lg(WIDTH)), window)
                    .mt(px(24.))
                    .mb(px(7.)),
            )
            .children(
                self.gift_released_by(id, card, (c(p.msg_service_bg), dim, fg), view)
                    .map(|pill| div().mb(px(7.)).child(pill)),
            )
            .child(words::text("gift-about", &runs, lines, window).mb(px(7.)))
            .child(
                div()
                    .id(("gift-button", id as u32 as usize))
                    .cursor_pointer()
                    .mt(px(6.))
                    .mb(px(17.))
                    .child(self.gift_button(
                        id,
                        card.button,
                        c(p.msg_service_bg),
                        p.msg_service_fg,
                        window,
                    ))
                    .on_click(self.gift_click(card, view)),
            )
            .children(corner(tag, 0.))
    }

    /// The picture of a collectible in its link's preview
    /// (`GenerateUniqueGiftPreview` over `UniqueGiftBg`), `w` x `h`.
    pub(super) fn gift_preview(
        &self,
        id: i32,
        u: &Unique,
        (w, h): (f32, f32),
        window: &Window,
    ) -> AnyElement {
        let look = unique_ribbon(u, "gift", (0, 0, 0));
        let side = lg(UNIQUE_STICKER);
        div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .child(backdrop(u, 0., PREVIEW_RADIUS))
            .child(
                div()
                    .absolute()
                    .left(gpui::px(((w - side) / 2.).floor()))
                    .top(px(PREVIEW_SKIP.0))
                    .child(once(
                        u.model.doc,
                        side,
                        id,
                        self.gift_cards.started.clone(),
                        false,
                        0,
                    )),
            )
            .children(corner(ribbon(&look, lg(PREVIEW_RADIUS), window), 0.))
            .into_any_element()
    }

    /// A collectible's card is as wide as its texts need (`MediaGeneric`, up to
    /// `chatUniqueGiftMaxWidth`); `table` is the width of its traits.
    fn unique_card_width(&self, card: &GiftCard, u: &Unique, table: f32, window: &Window) -> f32 {
        let bold = FontWeight::SEMIBOLD;
        let title = match &card.person {
            Some((_, name)) => format!("{}\u{a0}{name}", card.title),
            None => card.title.clone(),
        };
        let title = text_width_emoji(window, &title, 15., bold).ceil() + 2.;
        let name = text_width_emoji(window, &unique_name(u), 12., bold).ceil();
        let own = title.max(name).max(table) + lg(24.);
        own.clamp(lg(WIDTH), lg(MAX_WIDTH))
    }

    fn unique_gift_card(
        &self,
        id: i32,
        card: &GiftCard,
        u: &Unique,
        window: &Window,
        view: &gpui::WeakEntity<Self>,
    ) -> Div {
        let p = self.palette();
        let white = p.video_play_icon_fg;
        let text = gpui::rgb(u.backdrop.text);
        let own = gpui::rgb(u.backdrop.pattern);
        let small = scale::font(12.);
        let started = self.gift_cards.started.clone();
        let tag = card.tag.as_ref().and_then(|tag| {
            let look = unique_ribbon(u, tag, (12, 0, 2));
            ribbon(&look, lg(RADIUS - 2. * BORDER + 2.), window)
        });
        let rows = [
            ("Model", &u.model.name),
            ("Symbol", &u.symbol.name),
            ("Backdrop", &u.backdrop.name),
        ];
        let widest = |of: &dyn Fn(usize) -> f32| (0..rows.len()).map(of).fold(1., f32::max);
        let label =
            widest(&|i| super::text_width(window, rows[i].0, 12., FontWeight::NORMAL).ceil());
        let value =
            widest(&|i| text_width_emoji(window, rows[i].1, 12., FontWeight::SEMIBOLD).ceil());
        let width = self.unique_card_width(card, u, label + lg(9.) + value, window);
        let room = width - lg(24.) - lg(9.);
        let labels = (label * room / (label + value)).floor();
        div()
            .relative()
            .mt(px(UNIQUE_SKIP))
            .w(gpui::px(width))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .rounded(px(RADIUS))
            .bg(c(p.msg_service_bg))
            .text_color(c(white))
            .child(backdrop(u, BORDER, RADIUS - 2. * BORDER + 2.))
            .child(
                div()
                    .id(("gift-picture", id as u32 as usize))
                    .relative()
                    .cursor_pointer()
                    .mt(px(35.))
                    .mb(px(9.))
                    .child(once(u.model.doc, lg(UNIQUE_STICKER), id, started, false, 0))
                    .on_click(self.gift_click(card, view)),
            )
            .child(
                self.gift_title(card, 15., (false, width), window)
                    .relative()
                    .mt(px(8.)),
            )
            .child(
                div()
                    .relative()
                    .mt(px(2.))
                    .mb(px(7.))
                    .text_size(small.size)
                    .line_height(small.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(text)
                    .child(unique_name(u)),
            )
            .children(
                self.gift_released_by(
                    id,
                    card,
                    (gpui::Rgba { a: 0.5, ..own }, text, c(white)),
                    view,
                )
                .map(|pill| div().relative().mb(px(6.)).child(pill)),
            )
            .child(
                div()
                    .relative()
                    .w(gpui::px(width - lg(24.)))
                    .mt(px(2.))
                    .mb(px(7.))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .text_size(small.size)
                    .line_height(small.line_height())
                    .children(rows.into_iter().map(|(name, value)| {
                        div()
                            .flex()
                            .child(
                                div()
                                    .w(gpui::px(labels))
                                    .flex_none()
                                    .flex()
                                    .justify_end()
                                    .text_color(text)
                                    .child(name),
                            )
                            .child(
                                div()
                                    .ml(px(9.))
                                    .w(gpui::px(room - labels))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(crate::one_line::one_line(value.clone())),
                            )
                    })),
            )
            .children(self.gift_note(card, window))
            .child(
                div()
                    .id(("gift-button", id as u32 as usize))
                    .relative()
                    .cursor_pointer()
                    .mt(px(5.))
                    .mb(px(21.))
                    .child(self.gift_button(
                        id,
                        card.button,
                        gpui::Rgba { a: 0.75, ..own },
                        white,
                        window,
                    ))
                    .on_click(self.gift_click(card, view)),
            )
            .children(corner(tag, lg(BORDER)))
    }

    /// `UniqueGiftMessagePart`: what was written with the gift, in a bubble.
    fn gift_note(&self, card: &GiftCard, window: &Window) -> Option<Div> {
        let (author, text) = card.comment.as_ref()?;
        let widest = lg(WIDTH - 44. - 20. - 4. - 12.);
        let own = (text.lines())
            .map(|l| text_width_emoji(window, l, 12., FontWeight::NORMAL).ceil())
            .fold(0., f32::max)
            + 1.;
        let room = own.min(widest);
        let lines = Lines {
            size: 12.,
            height: 15.,
            room,
            centered: false,
            similar: false,
        };
        let w = room + lg(12.);
        let tail = lg(4.);
        Some(
            div()
                .relative()
                .mt(px(6.))
                .mb(px(7.))
                .flex()
                .items_end()
                .child(match author {
                    Some(who) => {
                        self.userpic(20., who.key, who.photo, &who.initials, who.color, false)
                    }
                    None => self.hidden_userpic(20., window),
                })
                .child(
                    div()
                        .relative()
                        .ml(gpui::px(tail))
                        .w(gpui::px(w))
                        .p(px(6.))
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    let own = f32::from(bounds.size.height);
                                    let k = window.scale_factor();
                                    if let Some(image) = note_bubble(w, own) {
                                        let x = f32::from(bounds.left()) - tail;
                                        let y = f32::from(bounds.top());
                                        let at = ((x * k).round(), (y * k).round());
                                        crate::vector::paint_whole(image, at, window);
                                    }
                                },
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        )
                        .child(
                            words::text("gift-note", &[Run::new(text.clone())], lines, window)
                                .relative(),
                        ),
                ),
        )
    }

    fn open_message_gift(&mut self, open: Open) {
        match open {
            Open::Gift { burned: true, .. } => {
                self.show_toast("This gift was burned in crafting.", None);
            }
            Open::Gift {
                gift, owner, saved, ..
            } => match saved {
                Some(saved) => self.ask_message_gift(owner, *gift, saved),
                None => self.open_gift(owner, *gift),
            },
            Open::Stars {
                count,
                peer,
                received,
            } => {
                self.gift_cards.stars = Some((count, peer, received));
                self.layers.show_layer(LayerBox::Stars(StarsLayer::Gifted));
            }
            Open::Premium => self.show_premium(),
            Open::Link | Open::Grams => self.show_toast("This is not available yet.", None),
        }
    }

    /// `GiftedCreditsBox`.
    pub(super) fn render_gifted_stars(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const BOX: f32 = 364.;
        const STICKER: f32 = 150.;
        let p = self.palette();
        let frame = self.gift_frame(lg(BOX), window);
        let Some((count, peer, received)) = self.gift_cards.stars else {
            return frame.into_any_element();
        };
        let link = c(p.window_active_text_fg);
        let clicks = |f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let view = cx.weak_entity();
            move |window: &mut Window, cx: &mut gpui::App| {
                let _ = view.update(cx, |this, cx| {
                    f(this, window, cx);
                    cx.notify();
                });
            }
        };
        let examples = Run::new("See Examples \u{203a}").link(
            link,
            clicks(|this, _, _| this.show_toast("This is not available yet.", None)),
        );
        let who = peer
            .and_then(|peer| self.person_item(peer, cx))
            .map(|item| item.name.clone());
        let about = match who.filter(|_| !received) {
            Some(name) => vec![
                Run::new("With Stars, "),
                Run::new(name).bold(),
                Run::new(" will be able to unlock content and services on Telegram.\n"),
                examples,
            ],
            None => vec![
                Run::new("Use Stars to unlock content and services on Telegram. "),
                examples,
            ],
        };
        let terms = [
            Run::new("Review the "),
            Run::new("Terms of Service").link(
                link,
                clicks(|this, window, cx| {
                    this.open_url("https://telegram.org/tos/stars", window, cx)
                }),
            ),
            Run::new(" for Stars."),
        ];
        let lines = Lines {
            size: 13.,
            height: 18.,
            room: lg(BOX - 2. * 24.),
            centered: true,
            similar: false,
        };
        let title = scale::font(16.);
        let amount = scale::font(13.);
        let count = present::count_decimal(count.min(i32::MAX.into()) as i32);
        let sticker = self.gift_picture(Picture::Stars(
            self.gift_cards.stars.map_or(0, |(count, ..)| count),
        ));
        frame
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .relative()
                            .mt(px(20.))
                            .w(px(STICKER))
                            .h(px(105.))
                            .children(sticker.map(|doc| {
                                let started = self.gift_cards.started.clone();
                                div().absolute().left_0().top(px(-40.)).child(once(
                                    doc,
                                    lg(STICKER),
                                    i32::MIN,
                                    started,
                                    true,
                                    0,
                                ))
                            })),
                    )
                    .child(
                        div()
                            .mt(px(8.))
                            .text_size(title.size)
                            .line_height(title.line_height())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.window_bold_fg))
                            .child(if received {
                                "Received Gift"
                            } else {
                                "Sent Gift"
                            }),
                    )
                    .child(
                        div()
                            .mt(px(5.))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .text_size(amount.size)
                            .line_height(amount.line_height())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(link)
                            .child(format!("+{count}"))
                            .child(icons::premium_star(
                                &super::info::stars_gradient(),
                                14.,
                                window,
                            )),
                    )
                    .child(
                        words::text("stars-about", &about, lines, window)
                            .mt(px(5.))
                            .text_color(c(p.window_fg)),
                    )
                    .child(
                        words::text("stars-terms", &terms, lines, window)
                            .mt(px(16.))
                            .mb(px(8.))
                            .text_color(c(p.window_sub_text_fg)),
                    ),
            )
            .child(self.gift_ok(lg(BOX), window, cx))
            .into_any_element()
    }
}
