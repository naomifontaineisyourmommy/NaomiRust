//! A person's public wallet (`Wallet::ShowProfileBalance`): the card with its
//! balance over the darkened window, in the colors of the gift it is dressed in.

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Styled, Window, canvas, div,
};
use resvg::tiny_skia::{
    FilterQuality, Paint, Pixmap, PixmapPaint, PremultipliedColorU8, Transform,
};
use tdr_data::profile::{CardSticker, WalletCard};
use tdr_data::tdr_storage::PeerKey;

use super::gifts::{behind, centered_words, pattern};
use super::pills::{gem, gram_parts};
use crate::bridge::profile::ProfileKey;
use crate::one_line::one_line;
use crate::scale::{self, lg, px};
use crate::ui::{MainView, c, text_width};

/// `walletCard*`.
const WIDTH: f32 = 312.;
const HEIGHT: f32 = 190.;
const RADIUS: f32 = 16.;
const LEFT: f32 = 20.;
const BALANCE_TOP: f32 = 70.;
const MAJOR: f32 = 22.;
const MINOR: f32 = 16.;
const GEM: f32 = 20.;
const FIAT_TOP: f32 = 98.;
const FIAT: f32 = 14.;
const NAME: f32 = 13.;
const NAME_BOTTOM: f32 = 17.;
const ADDRESS: f32 = 9.;
const ADDRESS_TOP: f32 = 13.;
const ADDRESS_RIGHT: f32 = 14.;
const SOFTNESS: f32 = 55.;
const LABEL_WIDTH: f32 = 188.;
const LABEL_SKIP: f32 = 24.;
/// `kOutlineRatio`.
const OUTLINE: f32 = 0.028;

/// `kSweep`: the card's own colors, one every 15 degrees.
const SWEEP: [u32; 24] = [
    0x0773fe, 0x046bfe, 0x0368fe, 0x046cff, 0x0872ff, 0x0b7aff, 0x1084ff, 0x1594ff, 0x1ea3fe,
    0x1da4fe, 0x169cfe, 0x0e94ff, 0x098cff, 0x0483ff, 0x027eff, 0x057efe, 0x0980ff, 0x0c82ff,
    0x1083fe, 0x178efe, 0x1b9afe, 0x1a96fe, 0x1488ff, 0x0d7dff,
];
/// `kSoftness`: how much of the middle's color is left by the way from it.
const SOFT: [f32; 12] = [
    1., 0.87, 0.69, 0.46, 0.33, 0.24, 0.18, 0.15, 0.11, 0.05, 0.03, 0.,
];
const SOFT_COLOR: u32 = 0x0e7fff;
/// White text is read on it, and it is told from what is around.
const TEXT_CONTRAST: f32 = 3.1;
const SURFACE_CONTRAST: f32 = 1.55;

type Rgb = [f32; 3];

fn linear(rgb: u32) -> Rgb {
    [16, 8, 0].map(|shift| {
        let v = ((rgb >> shift) & 0xff) as f32 / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn encoded(v: f32) -> u8 {
    let v = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    };
    (v.clamp(0., 1.) * 255.).round() as u8
}

fn luminance(v: Rgb) -> f32 {
    0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]
}

/// The color with another luminance, its hue kept.
fn with_luminance(color: Rgb, wanted: f32) -> Rgb {
    let own = luminance(color);
    if own <= 0.0005 {
        return [wanted; 3];
    }
    let scaled = color.map(|v| v * wanted / own);
    if scaled.iter().all(|v| *v <= 1.) {
        return scaled;
    }
    // Lighter than its hue can be: white is mixed in.
    let most = color.iter().fold(0f32, |a, v| a.max(*v));
    let full = color.map(|v| v / most);
    let light = luminance(full);
    let t = ((wanted - light) / (1. - light).max(0.001)).clamp(0., 1.);
    full.map(|v| v + (1. - v) * t)
}

/// `ComputeCardTint`: the darkest and the lightest color of a card dressed in a
/// gift's backdrop, both away from the `surfaces` around it.
fn card_tint(center: u32, edge: u32, surfaces: [u32; 2]) -> (Rgb, Rgb) {
    let (a, b) = (linear(center), linear(edge));
    let (light, dark) = if luminance(a) >= luminance(b) {
        (a, b)
    } else {
        (b, a)
    };
    let log = |l: f32| (l + 0.05).ln();
    let (from, till) = (log(luminance(dark)), log(luminance(light)));
    let most = 1.05 / TEXT_CONTRAST - 0.05;
    let mut free = vec![(log(0.), log(most))];
    for surface in surfaces {
        let at = log(luminance(linear(surface)));
        let (low, high) = (at - SURFACE_CONTRAST.ln(), at + SURFACE_CONTRAST.ln());
        free = (free.into_iter())
            .flat_map(|(a, b)| [(a, b.min(low)), (a.max(high), b)])
            .filter(|(a, b)| b - a > 0.01)
            .collect();
    }
    let place = |(a, b): (f32, f32)| {
        if till - from >= b - a {
            (a, b)
        } else {
            let shift = (a - from).max(0.) + (b - till).min(0.);
            (from + shift, till + shift)
        }
    };
    let cost = |span: &(f32, f32)| {
        let (a, b) = place(*span);
        (a - from).abs() + (b - till).abs()
    };
    let (low, high) = (free.into_iter())
        .min_by(|x, y| cost(x).total_cmp(&cost(y)))
        .map_or((from, till), place);
    let back = |v: f32| (v.exp() - 0.05).max(0.);
    (
        with_luminance(dark, back(low)),
        with_luminance(light, back(high)),
    )
}

/// The card's field: the sweep with its soft middle, or their luminance between
/// the colors of `tint`. Rounded.
fn field((w, h): (u32, u32), k: f32, tint: Option<(Rgb, Rgb)>) -> Option<Pixmap> {
    let mut pixmap = Pixmap::new(w, h)?;
    let (cx, cy) = (w as f32 / 2., h as f32 / 2.);
    let radius = lg(RADIUS) * k;
    let sweep = SWEEP.map(|v| [16, 8, 0].map(|s| ((v >> s) & 0xff) as f32));
    let soft = [16, 8, 0].map(|s| ((SOFT_COLOR >> s) & 0xff) as f32);
    let light = |v: Rgb| {
        let rgb = (v[0].round() as u32) << 16 | (v[1].round() as u32) << 8 | v[2].round() as u32;
        luminance(linear(rgb))
    };
    let ends = (sweep.iter()).fold((f32::MAX, 0f32), |(a, b), v| {
        (a.min(light(*v)), b.max(light(*v)))
    });
    for (i, pixel) in pixmap.pixels_mut().iter_mut().enumerate() {
        let x = (i as u32 % w) as f32 + 0.5;
        let y = (i as u32 / w) as f32 + 0.5;
        let turn = (x - cx).atan2(cy - y) / std::f32::consts::TAU;
        let at = turn.rem_euclid(1.) * 24.;
        let (n, part) = (at as usize % 24, at.fract());
        let next = sweep[(n + 1) % 24];
        let far = (x - cx).hypot(y - cy) / (lg(SOFTNESS) * k) * 11.;
        let middle = if far >= 11. {
            0.
        } else {
            let j = far as usize;
            SOFT[j] + (SOFT[j + 1] - SOFT[j]) * far.fract()
        };
        let color: Rgb = std::array::from_fn(|j| {
            let own = sweep[n][j] + (next[j] - sweep[n][j]) * part;
            own + (soft[j] - own) * middle
        });
        let bytes = match tint {
            None => color.map(|v| v.round() as u8),
            Some((dark, bright)) => {
                let t = ((light(color) - ends.0) / (ends.1 - ends.0)).clamp(0., 1.);
                std::array::from_fn(|j| encoded(dark[j] + (bright[j] - dark[j]) * t))
            }
        };
        let cover = corner_cover((x, y), (w as f32, h as f32), radius);
        let of = |v: u8| (f32::from(v) * cover).round() as u8;
        let a = (255. * cover).round() as u8;
        *pixel = PremultipliedColorU8::from_rgba(
            of(bytes[0]).min(a),
            of(bytes[1]).min(a),
            of(bytes[2]).min(a),
            a,
        )?;
    }
    Some(pixmap)
}

/// How much of a pixel is inside of a rounded rectangle.
fn corner_cover((x, y): (f32, f32), (w, h): (f32, f32), r: f32) -> f32 {
    let dx = (r - x).max(x - (w - r)).max(0.);
    let dy = (r - y).max(y - (h - r)).max(0.);
    (r - dx.hypot(dy) + 0.5).clamp(0., 1.)
}

/// `CardStickerOutlined`: a frame (straight BGRA) with a white edge round it.
fn outlined(frame: &[u8], side: u32) -> Option<Pixmap> {
    let edge = (side as f32 * OUTLINE).round().max(1.) as i32;
    let full = side as i32 + 2 * edge + 2;
    let mut picture = Pixmap::new(side, side)?;
    for (to, from) in picture
        .pixels_mut()
        .iter_mut()
        .zip(frame.as_chunks::<4>().0)
    {
        let [b, g, r, a] = *from;
        *to = resvg::tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    // Its silhouette in white, moved round a circle.
    let mut white = Pixmap::new(side, side)?;
    for (to, from) in white.pixels_mut().iter_mut().zip(picture.pixels()) {
        let a = from.alpha();
        *to = PremultipliedColorU8::from_rgba(a, a, a, a)?;
    }
    let mut out = Pixmap::new(full as u32, full as u32)?;
    let at = (edge + 1) as f32;
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..Default::default()
    };
    for i in 0..12 {
        let (sin, cos) = (std::f32::consts::TAU * i as f32 / 12.).sin_cos();
        let shift = Transform::from_translate(at + cos * edge as f32, at + sin * edge as f32);
        out.draw_pixmap(0, 0, white.as_ref(), &paint, shift, None);
    }
    let own = Transform::from_translate(at, at);
    out.draw_pixmap(0, 0, picture.as_ref(), &paint, own, None);
    Some(out)
}

/// A gift stuck to the card, playing.
fn card_sticker(s: &CardSticker) -> Option<AnyElement> {
    let k = scale::get();
    let (w, h) = (lg(WIDTH), lg(HEIGHT));
    let part = |v: f64, of: f32| v as f32 / 100. * of;
    let side = part(s.w, w).min(part(s.h, h)).min(h);
    if side <= 1. {
        return None;
    }
    let device = (side * k).round() as u32;
    let doc = s.doc;
    let turn = (s.rotation % 360.) as f32;
    let (cx, cy) = (part(s.x, w) * k, part(s.y, h) * k);
    let half = (device as f32 * (0.5 + OUTLINE) * std::f32::consts::SQRT_2).ceil() + 2.;
    let (left, top) = ((cx - half).floor(), (cy - half).floor());
    let full = (2. * half).ceil() as u32 + 1;
    let place = (left / k, top / k, full as f32 / k);
    Some(
        div()
            .absolute()
            .left(gpui::px(place.0))
            .top(gpui::px(place.1))
            .size(gpui::px(place.2))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let Some((frame, pixels)) = crate::custom_emoji::pixels(doc, device) else {
                            return;
                        };
                        let key = (
                            "wallet-sticker",
                            doc,
                            frame,
                            full,
                            turn.to_bits(),
                            left as i32,
                            top as i32,
                        );
                        let image = crate::vector::cached_drawing(&key, || {
                            let own = outlined(&pixels(), device)?;
                            let mut out = Pixmap::new(full, full)?;
                            let at = Transform::from_translate(cx - left, cy - top)
                                .pre_rotate(turn)
                                .pre_translate(
                                    -(own.width() as f32) / 2.,
                                    -(own.height() as f32) / 2.,
                                );
                            let paint = PixmapPaint {
                                quality: FilterQuality::Bilinear,
                                ..Default::default()
                            };
                            out.draw_pixmap(0, 0, own.as_ref(), &paint, at, None);
                            // `ClipToCard`.
                            let (cw, ch, r) = (w * k, h * k, lg(RADIUS) * k);
                            for (i, pixel) in out.pixels_mut().iter_mut().enumerate() {
                                let x = left + (i as u32 % full) as f32 + 0.5;
                                let y = top + (i as u32 / full) as f32 + 0.5;
                                let inside = x >= 0. && y >= 0. && x <= cw && y <= ch;
                                let cover = if inside {
                                    corner_cover((x, y), (cw, ch), r)
                                } else {
                                    0.
                                };
                                if cover < 1. {
                                    let of = |v: u8| (f32::from(v) * cover) as u8;
                                    *pixel = PremultipliedColorU8::from_rgba(
                                        of(pixel.red()),
                                        of(pixel.green()),
                                        of(pixel.blue()),
                                        of(pixel.alpha()),
                                    )?;
                                }
                            }
                            Some(out)
                        });
                        if let Some(image) = image {
                            let _ = window.paint_image(bounds, Default::default(), image, 0, false);
                        }
                    },
                )
                .size_full(),
            )
            .into_any_element(),
    )
}

/// The address down the card's right side: two lines of groups of four, every
/// other one dimmer.
fn address_image(address: &str) -> Option<AnyElement> {
    if address.is_empty() {
        return None;
    }
    let k = scale::get();
    let size = lg(ADDRESS) * k;
    let (step, line) = (size * 0.66, (size * 1.45).round());
    let chars: Vec<char> = address.chars().collect();
    let per_line = chars.len().div_ceil(2).next_multiple_of(4);
    let count = |n: usize| (n + n.saturating_sub(1) / 4) as f32;
    let long = (count(per_line) * step).ceil() as u32 + 2;
    let wide = (2. * line) as u32;
    let text = address.to_string();
    let image = crate::vector::cached_drawing(&("wallet-address", text, wide, long), || {
        let mut out = Pixmap::new(wide, long)?;
        for (i, ch) in chars.iter().enumerate() {
            let (row, n) = (i / per_line, i % per_line);
            let mut paint = Paint {
                anti_alias: true,
                ..Default::default()
            };
            let strong = (i / 4).is_multiple_of(2);
            paint.set_color_rgba8(255, 255, 255, if strong { 215 } else { 130 });
            // Down the side, the first line at the right.
            let x = wide as f32 - (row as f32 + 1.) * line + line * 0.3;
            let y = (n + n / 4) as f32 * step;
            let at = Transform::from_translate(x, y).pre_rotate(90.);
            crate::round_overlay::draw_text(&mut out, &ch.to_string(), size, &paint, at);
        }
        Some(out)
    });
    let (w, h) = (wide as f32 / k, long as f32 / k);
    Some(
        div()
            .absolute()
            .top(px(ADDRESS_TOP))
            .right(px(ADDRESS_RIGHT))
            .w(gpui::px(w))
            .h(gpui::px(h))
            .children(behind(image))
            .into_any_element(),
    )
}

impl MainView {
    /// The box's content is the whole window: the text and the card in its middle.
    pub(in crate::ui) fn render_wallet_card(
        &self,
        peer: PeerKey,
        window: &Window,
        _: &mut Context<Self>,
    ) -> AnyElement {
        let view = self.info.views.get(&ProfileKey::of(peer));
        let Some((view, card)) = view.and_then(|v| Some((v, v.info.wallet.as_ref()?))) else {
            return div().into_any_element();
        };
        let p = self.palette();
        let grams = |nanos| {
            let (whole, fraction) = gram_parts(nanos, true);
            whole + &fraction
        };
        let first = if view.first_name.is_empty() {
            view.item.name.clone()
        } else {
            view.first_name.clone()
        };
        let total = grams(card.total());
        let text = if view.me {
            "Your balance is public due to blockchain transparency.".to_string()
        } else if card.staked > 0 {
            format!(
                "{first} owns {total}, including {} staked.",
                grams(card.staked)
            )
        } else {
            let plural = if card.total() == 1_000_000_000 {
                ""
            } else {
                "s"
            };
            format!("{first} owns {total} Gram{plural} on the TON blockchain.")
        };
        // It is over a blurred window in the original: darker here instead.
        let shade = if self.dark { 0.55 } else { 0.3 };
        div()
            .size_full()
            .bg(gpui::hsla(0., 0., 0., shade))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(
                div()
                    .mb(px(LABEL_SKIP))
                    .text_color(c(if self.dark {
                        p.window_sub_text_fg
                    } else {
                        p.video_play_icon_fg
                    }))
                    .child(centered_words(
                        &[(text, false)],
                        13.,
                        18.,
                        lg(LABEL_WIDTH),
                        window,
                    )),
            )
            .child(self.wallet_card(card, &view.item.name, window))
            // The text keeps the card in the middle.
            .child(div().h(px(LABEL_SKIP + 36.)))
            .into_any_element()
    }

    fn wallet_card(&self, card: &WalletCard, name: &str, window: &Window) -> Div {
        let p = self.palette();
        let k = scale::get();
        let (w, h) = (lg(WIDTH), lg(HEIGHT));
        let device = ((w * k).round() as u32, (h * k).round() as u32);
        let look = card.look.as_deref();
        let rgb = |color: tdr_theme::Color| color.rgba() >> 8;
        let surfaces = [rgb(p.window_bg), rgb(p.window_bg_over)];
        let colors = look.map(|u| (u.backdrop.center, u.backdrop.edge, surfaces));
        let back = crate::vector::cached_drawing(&("wallet-card", device, colors), || {
            let tint = colors.map(|(center, edge, s)| card_tint(center, edge, s));
            field(device, k, tint)
        });
        let symbols = look
            .filter(|u| u.symbol.doc != 0)
            .map(|u| pattern(u.symbol.doc, 0, (0., h * 0.125, w, h * 0.79), true))
            .unwrap_or_default();
        let (whole, fraction) = gram_parts(card.total(), false);
        let usd = self.info.ton.usd * card.total() as f64 / 1e9;
        let fiat = (usd > 0.).then(|| crate::currency::format((usd * 100.).round() as i64, "USD"));
        let text = |size: f32| {
            let font = scale::font(size);
            div()
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
        };
        let staked = (card.staked > 0).then(|| {
            let (whole, fraction) = gram_parts(card.staked, true);
            div()
                .absolute()
                .left(px(LEFT))
                .top(px(20.))
                .h(px(16.))
                .px(px(6.))
                .rounded(px(8.))
                .bg(gpui::hsla(0., 0., 0., 0.16))
                .flex()
                .items_center()
                .child(text(11.).child(format!("{whole}{fraction} staked")))
        });
        let name = name.to_uppercase();
        let name_w = (text_width(window, &name, NAME, FontWeight::SEMIBOLD) + 2.)
            .ceil()
            .min(w - lg(LEFT) - lg(48.));
        div()
            .relative()
            .flex_none()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .text_color(gpui::white())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(behind(back))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .overflow_hidden()
                    .opacity(0.6)
                    .children(symbols),
            )
            .children(staked)
            .child(
                div()
                    .absolute()
                    .left(px(LEFT))
                    .top(px(BALANCE_TOP))
                    .flex()
                    .items_end()
                    .child(gem(lg(GEM), gpui::rgb(0x45_b4_ff)).mr(px(6.)).mb(px(4.)))
                    .child(text(MAJOR).child(whole))
                    .child(text(MINOR).pb(px(2.)).child(fraction))
                    .child(text(MINOR).ml(px(7.)).pb(px(2.)).opacity(0.6).child("GRAM")),
            )
            .children(fiat.map(|fiat| {
                text(FIAT)
                    .absolute()
                    .left(px(LEFT))
                    .top(px(FIAT_TOP))
                    .opacity(0.75)
                    .child(fiat)
            }))
            .child(
                text(NAME)
                    .absolute()
                    .left(px(LEFT))
                    .bottom(px(NAME_BOTTOM))
                    .w(gpui::px(name_w))
                    .child(one_line(name)),
            )
            .children(address_image(&card.address))
            .children(card.stickers.iter().filter_map(card_sticker))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tints_are_read_and_seen() {
        for (center, edge) in [
            (0xffffff, 0xf0e0d0),
            (0x808080, 0x303030),
            (0x000000, 0x050505),
        ] {
            for surfaces in [[0xffffff, 0xf1f1f1], [0x17212b, 0x202b36]] {
                let (dark, light) = card_tint(center, edge, surfaces);
                assert!(luminance(dark) <= luminance(light) + 0.001);
                assert!(1.05 / (luminance(light) + 0.05) >= TEXT_CONTRAST - 0.05);
            }
        }
    }

    #[test]
    fn hue_is_kept() {
        let red = with_luminance(linear(0x800000), 0.1);
        assert!(red[0] > red[1] && red[1] == red[2]);
        let pale = with_luminance(linear(0x0000ff), 0.5);
        assert!((luminance(pale) - 0.5).abs() < 0.01);
        assert!(pale[2] >= pale[0]);
    }

    #[test]
    fn stickers_get_an_edge() {
        let side = 40u32;
        let mut frame = vec![0u8; (side * side * 4) as usize];
        let at = ((20 * side + 20) * 4) as usize;
        frame[at..at + 4].copy_from_slice(&[0, 0, 255, 255]);
        let out = outlined(&frame, side).unwrap();
        // The pixel itself, white beside it.
        assert_eq!(out.pixel(22, 22).unwrap().red(), 255);
        assert_eq!(out.pixel(22, 22).unwrap().blue(), 0);
        assert_eq!(out.pixel(23, 22).unwrap().blue(), 255);
    }
}
