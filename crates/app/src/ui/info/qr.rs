//! The QR code of a profile's link (`PeerQrBox`): a white card over the profile's
//! colors, copied as a picture.

use std::sync::Arc;

use gpui::{
    AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderImage, Styled, Window, canvas, div,
};
use resvg::tiny_skia::{
    FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, PremultipliedColorU8, Rect, Transform,
};
use tdr_data::tdr_storage::PeerKey;

use super::gifts::{behind, sticker};
use crate::bridge::profile::ProfileKey;
use crate::icons::Icon;
use crate::scale::{self, lg, px};
use crate::toast::ToastIcon;
use crate::ui::MainView;
use crate::ui::layers::{BOX_RADIUS, LayerBox, box_shadow};

/// `aboutWidth`, the card in it (`PeerQrSurface`).
const WIDTH: f32 = 390.;
const HEIGHT: f32 = 498.;
const CARD: f32 = 288.;
const CARD_TOP: f32 = 76.;
const CARD_HEIGHT: f32 = 1.07;
const CARD_RADIUS: f32 = 0.125;
const QR_SIDE: f32 = 0.7;
const QR_TOP: f32 = 0.12;
const LOGO: f32 = 0.175;
const NAME_SKIP: f32 = 18.;
const SHADOW: (f32, f32, f32) = (0.13, 21., 7.);
const BUTTON: f32 = 40.;
const BUTTON_SKIP: f32 = 16.;
/// `kInkContrast`.
const INK_CONTRAST: f32 = 4.4;
/// The gradient's end, in widths of the card.
const REACH: f32 = 1.6;
/// `PeerQrDefaultAppearance`.
const CENTER: u32 = 0x36_37_38;
const EDGE: u32 = 0x0e_0f_0f;

/// Where the gifts (large ones) and the symbols stand: the middle in parts of the
/// box, the size.
const GIFTS: [(f32, f32, f32); 14] = [
    (0.14, 0.045, 14.),
    (0.48, 0.05, 24.),
    (0.86, 0.045, 14.),
    (0.29, 0.15, 44.),
    (0.69, 0.14, 40.),
    (0.05, 0.2, 20.),
    (0.95, 0.2, 20.),
    (0.1, 0.43, 48.),
    (0.9, 0.46, 40.),
    (0.05, 0.7, 20.),
    (0.945, 0.71, 20.),
    (0.51, 0.94, 28.),
    (0.32, 0.99, 14.),
    (0.72, 0.985, 14.),
];
const SYMBOLS: [(f32, f32, f32, f32); 14] = [
    (0.31, 0.06, 18., 0.5),
    (0.66, 0.07, 18., 0.5),
    (0.2, 0.12, 14., 0.4),
    (0.8, 0.14, 14., 0.4),
    (0.03, 0.09, 16., 0.4),
    (0.07, 0.32, 16., 0.4),
    (0.94, 0.33, 16., 0.4),
    (0.05, 0.57, 16., 0.4),
    (0.95, 0.59, 16., 0.4),
    (0.16, 0.81, 20., 0.6),
    (0.34, 0.79, 24., 0.6),
    (0.5, 0.85, 26., 0.7),
    (0.67, 0.79, 24., 0.6),
    (0.84, 0.82, 20., 0.6),
];

fn luminance(rgb: u32) -> f32 {
    let channel = |shift: u32| {
        let v = ((rgb >> shift) & 0xff) as f32 / 255.;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

/// `BackdropInk`: the edge's hue, stronger, as dark as a code on white has to be.
fn ink(edge: u32) -> u32 {
    let rgb = [16u32, 8, 0].map(|s| ((edge >> s) & 0xff) as f32);
    let most = rgb.iter().fold(0f32, |a, v| a.max(*v));
    let least = rgb.iter().fold(255f32, |a, v| a.min(*v));
    let grey = most - least < 14.;
    let mut k = 255. / most.max(1.);
    loop {
        let color = rgb.map(|v| {
            // The weakest part goes down first: the color gets purer.
            let purer = if grey {
                v
            } else {
                v - least * 0.8 * (1. - (v - least) / (most - least))
            };
            (purer * k).clamp(0., 255.).round() as u32
        });
        let out = color[0] << 16 | color[1] << 8 | color[2];
        if 1.05 / (luminance(out) + 0.05) >= INK_CONTRAST || k <= 0.02 {
            return out;
        }
        k *= 0.96;
    }
}

fn rounded(pixmap: &mut Pixmap, (x, y, w, h): (f32, f32, f32, f32), r: f32, paint: &Paint) {
    let k = 0.552_284_8 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    if let Some(path) = pb.finish() {
        pixmap.fill_path(&path, paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn fill(rgb: u32, a: f32) -> Paint<'static> {
    let mut paint = Paint {
        anti_alias: true,
        ..Default::default()
    };
    let [_, r, g, b] = rgb.to_be_bytes();
    paint.set_color_rgba8(r, g, b, (a * 255.).round() as u8);
    paint
}

/// What the pictures are made of.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Look {
    link: String,
    /// "@NAME", its font size and its width at that size, in tenths.
    name: String,
    size: u32,
    wide: u32,
    center: u32,
    edge: u32,
}

/// The colors under everything, with the box's round corners.
fn background(look: &Look, k: f32, round: bool) -> Option<Pixmap> {
    let (w, h) = (WIDTH * k, HEIGHT * k);
    let mut pixmap = Pixmap::new(w.round() as u32, h.round() as u32)?;
    let wide = pixmap.width();
    let middle = (CARD_TOP + CARD * CARD_HEIGHT / 2.) * k;
    let reach = CARD * REACH * k;
    let r = if round { BOX_RADIUS * k } else { 0. };
    let (w, h) = (wide as f32, pixmap.height() as f32);
    for (i, pixel) in pixmap.pixels_mut().iter_mut().enumerate() {
        let x = (i as u32 % wide) as f32 + 0.5;
        let y = (i as u32 / wide) as f32 + 0.5;
        let t = ((x - w / 2.).hypot(y - middle) / reach).min(1.);
        let dx = (r - x).max(x - (w - r)).max(0.);
        let dy = (r - y).max(y - (h - r)).max(0.);
        let cover = (r - dx.hypot(dy) + 0.5).clamp(0., 1.);
        let cover = if round { cover } else { 1. };
        let of = |shift: u32| {
            let part = |v: u32| ((v >> shift) & 0xff) as f32;
            let v = part(look.center) + (part(look.edge) - part(look.center)) * t;
            (v * cover) as u8
        };
        *pixel =
            PremultipliedColorU8::from_rgba(of(16), of(8), of(0), (255. * cover).round() as u8)?;
    }
    Some(pixmap)
}

/// The card with its shadow, the code, the plane and the name, in the box's place.
fn card(look: &Look, k: f32) -> Option<Pixmap> {
    let mut out = Pixmap::new((WIDTH * k).round() as u32, (HEIGHT * k).round() as u32)?;
    let at = |v: f32| (v * k).round();
    let (left, top) = (at((WIDTH - CARD) / 2.), at(CARD_TOP));
    let (w, h) = (at(CARD), at(CARD * CARD_HEIGHT));
    let r = at(CARD * CARD_RADIUS);
    // A soft shadow: many faint layers.
    let (alpha, blur, shift) = SHADOW;
    let layers = 14;
    for i in 0..layers {
        let grow = blur * k * (1. - 2. * (i as f32 + 0.5) / layers as f32) * 0.5;
        let rect = (
            left - grow,
            top + shift * k - grow,
            w + 2. * grow,
            h + 2. * grow,
        );
        let radius = (r + grow).max(1.);
        rounded(&mut out, rect, radius, &fill(0, alpha / layers as f32));
    }
    rounded(&mut out, (left, top, w, h), r, &fill(0xff_ffff, 1.));

    let ink = ink(look.edge);
    let side = at(CARD * QR_SIDE);
    let qr = crate::intro::qr_modules(&look.link, side)?;
    let own = qr.width() as f32;
    let qr_left = left + ((w - own) / 2.).floor();
    let qr_top = top + at(CARD * QR_TOP) + ((side - own) / 2.).floor();
    // Black becomes the ink, white is the card.
    let mut tinted = qr;
    let [_, ir, ig, ib] = ink.to_be_bytes();
    for pixel in tinted.pixels_mut() {
        let a = 255 - pixel.red();
        let of = |v: u8| (u16::from(v) * u16::from(a) / 255) as u8;
        *pixel = PremultipliedColorU8::from_rgba(of(ir), of(ig), of(ib), a)?;
    }
    out.draw_pixmap(
        qr_left as i32,
        qr_top as i32,
        tinted.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    // The plane in its circle.
    let logo = (own * LOGO).round();
    let (cx, cy) = (qr_left + own / 2., qr_top + own / 2.);
    let circle = (cx - logo / 2., cy - logo / 2., logo, logo);
    rounded(&mut out, circle, logo / 2., &fill(ink, 1.));
    let svg = include_bytes!("../../../../../assets/tdesktop-icons/plane_white.svg");
    let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let place = Transform::from_translate(circle.0, circle.1)
        .pre_scale(logo / size.width(), logo / size.height());
    resvg::render(&tree, place, &mut out.as_mut());

    // The name in the middle of what is left.
    let band = (qr_top + own, top + h);
    let text = look.size as f32 * k;
    let wide = look.wide as f32 / 10. * k;
    let baseline = (band.0 + band.1) / 2. + text * 0.33;
    let start = Transform::from_translate(left + (w - wide) / 2., baseline);
    crate::round_overlay::draw_text(&mut out, &look.name, text, &fill(ink, 1.), start);
    Some(out)
}

/// The picture that is copied: the colors and the card, twice as large.
fn whole_picture(look: &Look) -> Option<Vec<u8>> {
    const K: f32 = 2.;
    let mut out = background(look, K, false)?;
    let over = card(look, K)?;
    out.draw_pixmap(
        0,
        0,
        over.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    // Without the place for the buttons.
    let rect = Rect::from_xywh(0., 36. * K, WIDTH * K, (HEIGHT - 110.) * K)?;
    out.clone_rect(rect.round_out()?)?.encode_png().ok()
}

impl MainView {
    pub(super) fn open_qr(&mut self, peer: PeerKey) {
        self.layers.show_layer(LayerBox::Qr(peer));
    }

    /// The link, the name and the colors of a profile's code; the gift and the
    /// symbol round it.
    fn qr_look(&self, peer: PeerKey, window: &Window) -> Option<(Look, Option<i64>, Option<i64>)> {
        let view = self.info.views.get(&ProfileKey::of(peer))?;
        let username = view.info.usernames.first()?;
        let name = format!("@{}", username.to_uppercase());
        let room = CARD - 2. * NAME_SKIP;
        let unit = lg(1.);
        let wide = |size: u32| {
            crate::ui::text_width(window, &name, size as f32, gpui::FontWeight::SEMIBOLD) / unit
        };
        let size = ([36, 30, 23].into_iter())
            .chain((8..23).rev())
            .find(|s| wide(*s) <= room)
            .unwrap_or(8);
        let (center, edge) = match (&view.info.collectible, &view.color) {
            (Some(c), _) => (c.center, c.edge),
            (None, Some(color)) if !color.light.is_empty() => {
                let edge = color.light[0];
                (*color.light.get(1).unwrap_or(&edge), edge)
            }
            _ => (CENTER, EDGE),
        };
        let look = Look {
            link: format!("https://t.me/{username}"),
            wide: (wide(size) * 10.).round() as u32,
            size,
            name,
            center,
            edge,
        };
        let gift = view.info.collectible.as_ref().map(|c| c.doc);
        let symbol = (view.info.collectible.as_ref().map(|c| c.pattern)).or(view.info.pattern);
        Some((look, gift, symbol))
    }

    pub(in crate::ui) fn render_qr_box(
        &self,
        peer: PeerKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((look, gift, symbol)) = self.qr_look(peer, window) else {
            return div().into_any_element();
        };
        let k = lg(1.) * scale::get();
        let key = |what| (what, look.clone(), k.to_bits());
        let back = crate::vector::cached_drawing(&key("qr-back"), || background(&look, k, true));
        let front = crate::vector::cached_drawing(&key("qr-card"), || card(&look, k));
        let (w, h) = (lg(WIDTH), lg(HEIGHT));
        let symbols = symbol.filter(|id| *id != 0).map(|id| {
            let color = gpui::Hsla::from(gpui::rgb(ink(look.edge)));
            SYMBOLS.iter().map(move |&(x, y, side, a)| {
                let side = lg(side);
                let device = (side * scale::get()).round().max(1.) as u32;
                div()
                    .absolute()
                    .left(gpui::px(x * w - side / 2.))
                    .top(gpui::px(y * h - side / 2.))
                    .size(gpui::px(side))
                    .opacity(a * 0.5)
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                crate::custom_emoji::paint_still_in(
                                    id, device, bounds, color, window,
                                );
                            },
                        )
                        .size_full(),
                    )
            })
        });
        let gifts = gift.filter(|id| *id != 0).map(|id| {
            GIFTS.iter().map(move |&(x, y, side)| {
                let side = lg(side);
                sticker(id, (x * w - side / 2., y * h - side / 2.), side, true)
            })
        });
        let picture = |image: Option<Arc<RenderImage>>| behind(image);
        let button =
            |id: &'static str,
             glyph,
             act: fn(&mut Self, &Window, &mut Context<Self>),
             cx: &mut _| { self.qr_button_round(id, glyph, &look, act, window, cx) };
        let close = button(
            "qr-close",
            Icon::BoxButtonClose,
            |this, _, _| this.layers.hide_layer(),
            cx,
        );
        let share = button(
            "qr-share",
            Icon::MenuShare,
            |this, _, _| this.show_toast("This is not available yet.", None),
            cx,
        );
        let copy = self
            .qr_button_round("qr-copy", Icon::MenuCopy, &look, Self::copy_qr, window, cx)
            .bottom(px(BUTTON_SKIP))
            .left(px(BUTTON_SKIP));
        div()
            .id("layer-box")
            .occlude()
            .relative()
            .flex_none()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .rounded(px(BOX_RADIUS))
            .shadow(box_shadow())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(picture(back))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .overflow_hidden()
                    .children(symbols.into_iter().flatten())
                    .children(gifts.into_iter().flatten()),
            )
            .children(picture(front))
            .child(close.top(px(BUTTON_SKIP)).right(px(BUTTON_SKIP)))
            .child(copy)
            .child(share.bottom(px(BUTTON_SKIP)).right(px(BUTTON_SKIP)))
            .into_any_element()
    }

    /// A button of glass.
    fn qr_button_round(
        &self,
        id: &'static str,
        glyph: Icon,
        look: &Look,
        act: fn(&mut Self, &Window, &mut Context<Self>),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let light = luminance(look.edge) > 0.18;
        let fg = if light {
            tdr_theme::Color(ink(look.edge) << 8 | 0xff)
        } else {
            self.palette().video_play_icon_fg
        };
        let glass = if light { 0.35 } else { 0.16 };
        div()
            .absolute()
            .size(px(BUTTON))
            .rounded(px(BUTTON / 2.))
            .bg(gpui::hsla(0., 0., 1., glass))
            .child(self.icon_button(
                id,
                glyph,
                (BUTTON, BUTTON),
                None,
                ((0., 0.), BUTTON),
                (fg, fg),
                window,
                cx,
                move |this, window, cx| act(this, window, cx),
            ))
    }

    fn qr_peer(&self) -> Option<PeerKey> {
        match self.layers.current() {
            Some(LayerBox::Qr(peer)) => Some(peer),
            _ => None,
        }
    }

    fn copy_qr(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((look, ..)) = self.qr_peer().and_then(|peer| self.qr_look(peer, window)) else {
            return;
        };
        if let Some(png) = whole_picture(&look) {
            let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png);
            cx.write_to_clipboard(ClipboardItem::new_image(&image));
            self.show_toast("QR Code copied to clipboard.", Some(ToastIcon::Copy));
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_is_read_on_white() {
        for edge in [0x4a_b8_c9, 0xff_ff_ff, 0x0e_0f_0f, 0xff_d0_10, 0x33_66_ff] {
            let contrast = 1.05 / (luminance(ink(edge)) + 0.05);
            assert!(contrast >= INK_CONTRAST - 0.05, "{edge:x}: {contrast}");
        }
        // The hue stays.
        let [_, r, g, b] = ink(0x4a_b8_c9).to_be_bytes();
        assert!(b >= g && g > r);
    }

    #[test]
    fn the_code_is_drawn() {
        let look = Look {
            link: "https://t.me/example".into(),
            name: "@EXAMPLE".into(),
            size: 30,
            wide: 1500,
            center: 0x4a_b8_c9,
            edge: 0x3a_98_a9,
        };
        let png = whole_picture(&look).unwrap();
        let picture = image::load_from_memory(&png).unwrap().to_rgb8();
        // Read as a camera would: dark and light modules in the first finder.
        let left = (((WIDTH - CARD * QR_SIDE) / 2.) * 2.) as u32 + 6;
        let top = ((CARD_TOP + CARD * QR_TOP - 36.) * 2.) as u32 + 60;
        let dark = picture.get_pixel(left, top);
        assert!(dark[0] < 120, "{dark:?}");
        if let Ok(path) = std::env::var("QR_PNG") {
            std::fs::write(path, png).unwrap();
        }
    }
}
