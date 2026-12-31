//! The wallet's card as one picture (`CardView::refreshParts`): its field, the
//! balance, the gifts stuck to it and the address down its side.

use resvg::tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap,
    PixmapPaint, Point, PremultipliedColorU8, SpreadMode, Transform,
};
use tdr_data::profile::WalletCard;

use super::super::gifts::PATTERN;
use super::super::pills::gram_parts;
use super::*;
use crate::icons::Icon;
use crate::round_overlay::{Face, draw_text_in, text_metrics_in};

/// `walletCardSecondaryOpacity`.
const SECONDARY: f32 = 0.6;
const TICKER_SKIP: f32 = 7.;
/// `kGramDiamond*`: the diamond in its animation's canvas.
const GEM_SPAN: (f32, f32, f32) = (35. / 512., 477. / 512., 489. / 512.);
const GEM_SKIP: f32 = 6.;
const QR_PLATE: (f32, f32) = (46., 36.);
const QR_RADIUS: f32 = 10.;
const QR_RIGHT: f32 = 42.;
const QR_TOP: f32 = 72.;
const CONTENT_SKIP: f32 = 8.;
/// `walletCardForegroundShadow`: radius, offset, opacity.
const SHADOW: (f32, f32, f32) = (3., 1., 0.45);
/// `walletCardForegroundHalo`, `kHaloSpread`, `kSecondaryLift`.
const HALO: f32 = 4.;
const HALO_SPREAD: f32 = 8.;
const LIFT: f32 = 0.7;
/// `kMarkCast`, `kMarkHueStrength`.
const MARK_CAST: f32 = 99. / 255.;
const MARK_HUE: f32 = 0.3;
/// `kStripDarker`, `kStripLighter`, `kInkSurroundContrast`.
const STRIP_DARKER: f32 = 1.6;
const STRIP_LIGHTER: f32 = 3.;
const SURROUND: f32 = 2.8;
/// A symbol's size over the one of the gifts' pattern (`ScaledPatternEmoji`).
const SYMBOL: f32 = 1.36;
const SYMBOL_OPACITY: f32 = 0.6;

#[derive(Clone, PartialEq)]
pub(super) struct CardArgs {
    pub card: WalletCard,
    pub name: String,
    pub fiat: Option<String>,
    pub surfaces: [u32; 2],
    /// `windowActiveTextFg`: the address on a card of its own colors.
    pub link: u32,
    pub sub: tdr_theme::Color,
    pub animated: bool,
    pub k: f32,
}

/// A gift's frame, its picture and where it stands.
type Gift = (usize, Pixmap, (f32, f32));

/// The card's picture and what it is made of, kept between the frames.
#[derive(Default)]
pub(super) struct Painter {
    args: Option<CardArgs>,
    field: Option<(i32, Pixmap)>,
    /// What is over the field and under the gifts; whether its symbol was there.
    over: Option<(bool, Pixmap)>,
    gifts: Vec<Option<Gift>>,
    address: Option<Address>,
    /// What `out` was made of.
    shown: Option<(i32, bool, Vec<Option<usize>>)>,
    out: Option<Pixmap>,
}

struct Address {
    ink: Pixmap,
    /// Its letters and what is round them over a gift, colored; as opaque as over
    /// a gift that covers the card.
    lifted: Pixmap,
}

fn rgb8(v: Rgb) -> u32 {
    v.iter().fold(0, |sum, v| sum << 8 | u32::from(encoded(*v)))
}

fn paint(rgb: u32, a: f32) -> Paint<'static> {
    let mut paint = Paint {
        anti_alias: true,
        ..Default::default()
    };
    let [_, r, g, b] = rgb.to_be_bytes();
    paint.set_color_rgba8(r, g, b, (a * 255.).round() as u8);
    paint
}

/// `CardReferenceColor`: the middle of the sweep's colors.
fn reference(tint: Option<(Rgb, Rgb)>) -> u32 {
    let (low, high) = sweep_ends();
    let mut sum = [0f32; 3];
    for v in SWEEP {
        let color = match tint {
            None => v,
            Some((dark, light)) => {
                let t = (luminance(linear(v)) - low) / (high - low);
                rgb8(std::array::from_fn(|i| {
                    dark[i] + (light[i] - dark[i]) * t.clamp(0., 1.)
                }))
            }
        };
        for (s, shift) in sum.iter_mut().zip([16, 8, 0]) {
            *s += ((color >> shift) & 0xff) as f32 / SWEEP.len() as f32;
        }
    }
    (sum.iter()).fold(0, |out, v| out << 8 | v.round() as u32)
}

fn mixed(a: u32, b: u32, t: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |out, shift| {
        let of = |v: u32| ((v >> shift) & 0xff) as f32;
        out << 8 | (of(a) + (of(b) - of(a)) * t).round() as u32
    })
}

/// `CardStripInk`.
fn strip_ink((dark, _): (Rgb, Rgb)) -> u32 {
    let shifted = luminance(dark) + 0.05;
    let darker = shifted / STRIP_DARKER - 0.05;
    let wanted = if darker >= 0. {
        darker
    } else {
        shifted * STRIP_LIGHTER - 0.05
    };
    rgb8(with_luminance(dark, wanted))
}

/// `CardInkSurround`.
fn surround(card: u32, ink: u32) -> u32 {
    let most = (luminance(linear(ink)) + 0.05) / SURROUND - 0.05;
    if luminance(linear(card)) <= most {
        card
    } else {
        rgb8(with_luminance(linear(card), most))
    }
}

/// `CardMarkTinter`: the diamond takes something of the card's color.
fn tint_mark(pixmap: &mut Pixmap, hue: Rgb) {
    for pixel in pixmap.pixels_mut() {
        let c = pixel.demultiply();
        let own = [c.red(), c.green(), c.blue()];
        let top = f32::from(own.into_iter().max().unwrap_or(0));
        let low = f32::from(own.into_iter().min().unwrap_or(0));
        if top <= low {
            continue;
        }
        let cast = ((top - low) / (top * MARK_CAST)).min(1.) * MARK_HUE;
        let from = linear(u32::from(own[0]) << 16 | u32::from(own[1]) << 8 | u32::from(own[2]));
        let light = luminance(from);
        let to = with_luminance(hue, light);
        let [r, g, b] = to.map(|v| encoded(light + (v - light) * cast));
        *pixel = resvg::tiny_skia::ColorU8::from_rgba(r, g, b, c.alpha()).premultiply();
    }
}

fn gem(side: u32, hue: Option<Rgb>) -> Option<Pixmap> {
    static BYTES: &[u8] =
        include_bytes!("../../../../../../assets/tdesktop-animations/gram_white.tgs");
    static ART: std::sync::OnceLock<Option<tdr_lottie::Animation>> = std::sync::OnceLock::new();
    let art = ART
        .get_or_init(|| tdr_lottie::Animation::from_tgs(BYTES).ok())
        .as_ref()?;
    let mut out = art.render(0, side, side)?;
    if let Some(hue) = hue {
        tint_mark(&mut out, hue);
    }
    Some(out)
}

/// How opaque the picture is round every pixel, 0 to 1 (three box blurs).
fn blurred_alpha(from: &Pixmap, radius: f32) -> Vec<f32> {
    let (w, h) = (from.width() as usize, from.height() as usize);
    let mut now: Vec<f32> = (from.pixels().iter())
        .map(|p| f32::from(p.alpha()) / 255.)
        .collect();
    let r = (radius / 2.).round().max(1.) as usize;
    let mut line = Vec::new();
    let mut pass = |now: &mut [f32], start: usize, step: usize, count: usize| {
        line.clear();
        line.extend((0..count).map(|i| now[start + i * step]));
        let mut sum: f32 = line.iter().take(r).sum();
        for i in 0..count {
            sum += line.get(i + r).copied().unwrap_or(0.);
            now[start + i * step] = sum / (2 * r + 1) as f32;
            if i >= r {
                sum -= line[i - r];
            }
        }
    };
    for _ in 0..2 {
        for y in 0..h {
            pass(&mut now, y * w, 1, w);
        }
        for x in 0..w {
            pass(&mut now, x, w, h);
        }
    }
    now
}

fn over(out: &mut Pixmap, what: &Pixmap) {
    let paint = PixmapPaint::default();
    out.draw_pixmap(0, 0, what.as_ref(), &paint, Transform::identity(), None);
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<resvg::tiny_skia::Path> {
    const C: f32 = 0.552_284_8;
    let c = r * (1. - C);
    let (right, low) = (x + w, y + h);
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(right - r, y);
    p.cubic_to(right - c, y, right, y + c, right, y + r);
    p.line_to(right, low - r);
    p.cubic_to(right, low - c, right - c, low, right - r, low);
    p.line_to(x + r, low);
    p.cubic_to(x + c, low, x, low - c, x, low - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + c, x + c, y, x + r, y);
    p.close();
    p.finish()
}

impl CardArgs {
    fn size(&self) -> (u32, u32) {
        let of = |v: f32| (lg(v) * self.k).round() as u32;
        (of(WIDTH), of(HEIGHT))
    }

    /// A style size in the picture's pixels.
    fn px(&self, v: f32) -> f32 {
        (lg(v) * self.k).round()
    }

    fn tint(&self) -> Option<(Rgb, Rgb)> {
        let look = self.card.look.as_deref()?;
        Some(card_tint(
            look.backdrop.center,
            look.backdrop.edge,
            self.surfaces,
        ))
    }

    /// `ComputeCardTextLayout`: the baseline of the address's left line and the
    /// left side of its strip.
    fn strip(&self) -> (f32, f32) {
        let (_, ascent, height) = text_metrics_in(Face::Mono, "", self.px(ADDRESS));
        let (ascent, height) = (ascent.round(), height.round());
        let base = self.size().0 as f32 - self.px(ADDRESS_RIGHT) - height - ascent;
        (base, base - (height - ascent))
    }

    /// The symbols of its gift (`PaintBgPoints`).
    fn symbols(&self, out: &mut Pixmap) -> bool {
        let Some(doc) = (self.card.look.as_deref())
            .map(|u| u.symbol.doc)
            .filter(|doc| *doc != 0)
        else {
            return true;
        };
        let (w, h) = (out.width() as f32, out.height() as f32);
        let base = crate::custom_emoji::size_large() as f32 * SYMBOL;
        let mut whole = true;
        for (x, y, large, opacity) in PATTERN {
            let side = (base * if large { 0.55 } else { 0.45 }).round().max(1.) as u32;
            let Some(pixels) = crate::custom_emoji::still_pixels(doc, side) else {
                whole = false;
                continue;
            };
            let Some(mut own) = Pixmap::new(side, side) else {
                continue;
            };
            for (to, from) in own.pixels_mut().iter_mut().zip(pixels.as_chunks::<4>().0) {
                let a = f32::from(from[3]) * opacity * SYMBOL_OPACITY;
                *to = PremultipliedColorU8::from_rgba(0, 0, 0, a.round() as u8)
                    .unwrap_or(PremultipliedColorU8::TRANSPARENT);
            }
            let left = (x * w - side as f32 / 2.).round() as i32;
            let top = (h * 0.125 + y * h * 0.79 - side as f32 / 2.).round() as i32;
            out.draw_pixmap(
                left,
                top,
                own.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        whole
    }

    /// The balance and the name (`CardForeground`).
    fn words(&self) -> Option<Pixmap> {
        let (w, h) = self.size();
        let mut out = Pixmap::new(w, h)?;
        let left = self.px(LEFT);
        let (major, minor) = (self.px(MAJOR), self.px(MINOR));
        let (_, strip) = self.strip();
        let room = strip - self.px(CONTENT_SKIP) - left;
        let (whole, fraction) = gram_parts(self.card.total(), false);
        let ascent = text_metrics_in(Face::Semibold, "", major).1.round();
        let base = self.px(BALANCE_TOP) + ascent;
        let gem_side = self.px(GEM);
        let canvas = gem_side / (GEM_SPAN.1 - GEM_SPAN.0);
        if let Some(art) = gem(
            canvas.round() as u32,
            self.tint().map(|t| linear(reference(Some(t)))),
        ) {
            out.draw_pixmap(
                (left - canvas * GEM_SPAN.0).round() as i32,
                (base - canvas * GEM_SPAN.2).round() as i32,
                art.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        let wide = |text: &str, size: f32| text_metrics_in(Face::Semibold, text, size).0;
        let start = left + gem_side + self.px(GEM_SKIP);
        let second = wide(&whole, major);
        let third = second + wide(&fraction, minor) + self.px(TICKER_SKIP);
        let full = third + wide("GRAM", major);
        let fit = ((room - (start - left)) / full).min(1.);
        for (x, text, size, a) in [
            (0., whole.as_str(), major, 1.),
            (second, fraction.as_str(), minor, 1.),
            (third, "GRAM", major, SECONDARY),
        ] {
            let at = Transform::from_translate(start + x * fit, base);
            let paint = paint(0xff_ffff, a);
            draw_text_in(Face::Semibold, &mut out, text, size * fit, &paint, at);
        }
        if let Some(fiat) = &self.fiat {
            let size = self.px(FIAT);
            let base = self.px(FIAT_TOP) + text_metrics_in(Face::Semibold, "", size).1.round();
            let at = Transform::from_translate(left, base);
            let paint = paint(0xff_ffff, SECONDARY);
            draw_text_in(Face::Semibold, &mut out, fiat, size, &paint, at);
        }
        let size = self.px(NAME);
        let mut name: Vec<char> = self.name.to_uppercase().chars().collect();
        let fits = |t: &str| text_metrics_in(Face::Mono, t, size).0 <= room;
        let mut text: String = name.iter().collect();
        while !fits(&text) && name.pop().is_some() {
            text = name.iter().collect::<String>().trim_end().to_string() + "\u{2026}";
        }
        let at = Transform::from_translate(left, h as f32 - self.px(NAME_BOTTOM));
        draw_text_in(Face::Mono, &mut out, &text, size, &paint(0xff_ffff, 1.), at);
        Some(out)
    }

    /// `PaintCardQrPlate`.
    fn qr_plate(&self, out: &mut Pixmap) {
        let (w, h) = (self.px(QR_PLATE.0), self.px(QR_PLATE.1));
        let left = out.width() as f32 - self.px(QR_RIGHT) - w;
        let top = self.px(QR_TOP);
        let (sin, cos) = 119.72f32.to_radians().sin_cos();
        let half = (w * sin.abs() + h * cos.abs()) / 2.;
        let (cx, cy) = (left + w / 2., top + h / 2.);
        let color = |v: u8, b: u8, c: u8| Color::from_rgba8(v, b, c, 224);
        let shader = LinearGradient::new(
            Point::from_xy(cx - sin * half, cy + cos * half),
            Point::from_xy(cx + sin * half, cy - cos * half),
            vec![
                GradientStop::new(0.0799, color(255, 255, 255)),
                GradientStop::new(0.922, color(187, 189, 192)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        );
        let Some((shader, path)) = shader.zip(rounded(left, top, w, h, self.px(QR_RADIUS))) else {
            return;
        };
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Default::default()
        };
        let own = Transform::identity();
        out.fill_path(&path, &paint, FillRule::Winding, own, None);
        let icon = crate::icons::tinted_pixmap(Icon::MenuQrCode, self.sub, self.k);
        let x = (cx - icon.width() as f32 / 2.).round() as i32;
        let y = (cy - icon.height() as f32 / 2.).round() as i32;
        out.draw_pixmap(x, y, icon.as_ref(), &PixmapPaint::default(), own, None);
    }

    /// What is staked, at the card's top (`PaintCardOverlay`).
    fn staked(&self, out: &mut Pixmap) {
        if self.card.staked <= 0 {
            return;
        }
        let (whole, fraction) = gram_parts(self.card.staked, true);
        let text = format!("{whole}{fraction} staked");
        let size = self.px(11.);
        let (wide, ascent, height) = text_metrics_in(Face::Semibold, &text, size);
        let (left, h, pad) = (self.px(LEFT), self.px(16.), self.px(6.));
        let own = Transform::identity();
        if let Some(path) = rounded(left, left, wide + 2. * pad, h, h / 2.) {
            out.fill_path(&path, &paint(0, 0.16), FillRule::Winding, own, None);
        }
        let base = left + ((h - height) / 2.).round() + ascent.round();
        let at = Transform::from_translate(left + pad, base);
        draw_text_in(Face::Semibold, out, &text, size, &paint(0xff_ffff, 1.), at);
    }

    /// All that is under the gifts but the field; false while its symbol loads.
    fn under(&self) -> Option<(bool, Pixmap)> {
        let (w, h) = self.size();
        let mut out = Pixmap::new(w, h)?;
        let whole = self.symbols(&mut out);
        let words = self.words()?;
        let shade = blurred_alpha(&words, SHADOW.0 * self.k);
        let down = (SHADOW.1 * self.k).round() as usize * w as usize;
        let mut shadow = Pixmap::new(w, h)?;
        for (i, pixel) in shadow.pixels_mut().iter_mut().enumerate().skip(down) {
            let a = (shade[i - down] * SHADOW.2 * 255.).round() as u8;
            *pixel = PremultipliedColorU8::from_rgba(0, 0, 0, a)?;
        }
        over(&mut out, &shadow);
        over(&mut out, &words);
        self.qr_plate(&mut out);
        self.staked(&mut out);
        Some((whole, out))
    }

    /// The address: two lines of groups of four, down the right side.
    fn address(&self) -> Option<Address> {
        let (w, h) = self.size();
        let mut ink = Pixmap::new(w, h)?;
        let size = self.px(ADDRESS);
        let height = text_metrics_in(Face::Mono, "", size).2.round();
        let (base, _) = self.strip();
        let chars: Vec<char> = self.card.address.chars().collect();
        let tint = self.tint();
        let color = tint.map_or(self.link, strip_ink);
        let half = chars.len().div_ceil(2).max(1);
        for (row, line) in chars.chunks(half).enumerate() {
            let text = (line.chunks(4))
                .map(|g| g.iter().collect::<String>())
                .collect::<Vec<_>>()
                .join(" ");
            let x = base + if row == 0 { height } else { 0. };
            let at = Transform::from_translate(x, self.px(ADDRESS_TOP)).pre_rotate(90.);
            draw_text_in(Face::Mono, &mut ink, &text, size, &paint(color, 1.), at);
        }
        // `MakeSecondary`.
        let spread = blurred_alpha(&ink, HALO * self.k);
        let card = reference(tint);
        let letters = mixed(card, 0xff_ffff, LIFT);
        let round = surround(card, letters);
        let mut lifted = Pixmap::new(w, h)?;
        for ((to, own), spread) in (lifted.pixels_mut().iter_mut())
            .zip(ink.pixels())
            .zip(spread)
        {
            let glyph = f32::from(own.alpha()) / 255.;
            let halo = (spread * HALO_SPREAD).min(1.) * (1. - glyph);
            let a = ((glyph + halo) * 255.).round() as u8;
            let of = |shift: u32| {
                let part = |v: u32| ((v >> shift) & 0xff) as f32;
                ((part(letters) * glyph + part(round) * halo).round() as u8).min(a)
            };
            *to = PremultipliedColorU8::from_rgba(of(16), of(8), of(0), a)?;
        }
        Some(Address { ink, lifted })
    }

    /// Gift `i` with its edge, turned, and where it stands.
    fn gift(&self, i: usize, now: Option<usize>) -> Option<Gift> {
        let s = &self.card.stickers[i];
        let (w, h) = self.size();
        let (w, h) = (w as f32, h as f32);
        let part = |v: f64, of: f32| v as f32 / 100. * of;
        let side = part(s.w, w).min(part(s.h, h)).min(h).round() as u32;
        if side <= 1 {
            return None;
        }
        let (frame, pixels) = if self.animated {
            let (frame, read) = crate::custom_emoji::pixels(s.doc, side)?;
            if now == Some(frame) {
                return None;
            }
            (frame, read())
        } else if now.is_some() {
            return None;
        } else {
            (0, crate::custom_emoji::still_pixels(s.doc, side)?)
        };
        let own = outlined(&pixels, side)?;
        let (cx, cy) = (part(s.x, w), part(s.y, h));
        let half = (own.width() as f32 / 2. * std::f32::consts::SQRT_2).ceil() + 1.;
        let (left, top) = ((cx - half).floor(), (cy - half).floor());
        let mut out = Pixmap::new(2 * half as u32 + 1, 2 * half as u32 + 1)?;
        let at = Transform::from_translate(cx - left, cy - top)
            .pre_rotate((s.rotation % 360.) as f32)
            .pre_translate(-(own.width() as f32) / 2., -(own.height() as f32) / 2.);
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..Default::default()
        };
        out.draw_pixmap(0, 0, own.as_ref(), &paint, at, None);
        Some((frame, out, (left, top)))
    }
}

impl Painter {
    /// The card with its field turned by `angle` quarters of a degree.
    pub fn frame(&mut self, args: CardArgs, angle: i32) -> Option<&Pixmap> {
        if self.args.as_ref() != Some(&args) {
            *self = Self {
                gifts: args.card.stickers.iter().map(|_| None).collect(),
                address: args.address(),
                args: Some(args),
                ..Default::default()
            };
        }
        let args = self.args.as_ref()?;
        if self.field.as_ref().is_none_or(|(a, _)| *a != angle) {
            let made = field(args.size(), args.k, args.tint(), angle as f32 / 4.)?;
            self.field = Some((angle, made));
        }
        if !self.over.as_ref().is_some_and(|(whole, _)| *whole) {
            self.over = args.under();
        }
        for (i, gift) in self.gifts.iter_mut().enumerate() {
            if let Some(new) = args.gift(i, gift.as_ref().map(|g| g.0)) {
                *gift = Some(new);
            }
        }
        let made_of = (
            angle,
            self.over.as_ref().is_some_and(|o| o.0),
            self.gifts.iter().map(|g| g.as_ref().map(|g| g.0)).collect(),
        );
        if self.shown.as_ref() != Some(&made_of) || self.out.is_none() {
            self.out = self.compose();
            self.shown = Some(made_of);
        }
        self.out.as_ref()
    }

    fn compose(&self) -> Option<Pixmap> {
        let mut out = self.field.as_ref()?.1.clone();
        let (w, h) = (out.width(), out.height());
        let mut gifts = Pixmap::new(w, h)?;
        for (_, picture, at) in self.gifts.iter().flatten() {
            gifts.draw_pixmap(
                at.0 as i32,
                at.1 as i32,
                picture.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        let address = self.address.as_ref();
        let over = &self.over.as_ref()?.1;
        let layers = [
            Some(over),
            address.map(|a| &a.ink),
            Some(&gifts),
            address.map(|a| &a.lifted),
        ];
        // All of it is only where the card is; the lifted letters where gifts are.
        for (i, to) in out.pixels_mut().iter_mut().enumerate() {
            let shape = u32::from(to.alpha());
            if shape == 0 {
                continue;
            }
            let mut now = [to.red(), to.green(), to.blue(), to.alpha()].map(u32::from);
            for (n, layer) in layers.iter().enumerate() {
                let Some(layer) = layer else {
                    continue;
                };
                let p = layer.pixels()[i];
                if p.alpha() == 0 {
                    continue;
                }
                let part = if n == 3 {
                    shape * u32::from(gifts.pixels()[i].alpha()) / 255
                } else {
                    shape
                };
                let own = [p.red(), p.green(), p.blue(), p.alpha()]
                    .map(|v| (u32::from(v) * part + 127) / 255);
                for j in 0..4 {
                    now[j] = own[j] + (now[j] * (255 - own[3]) + 127) / 255;
                }
            }
            let a = now[3].min(255);
            let [r, g, b, _] = now.map(|v| v.min(a) as u8);
            *to = PremultipliedColorU8::from_rgba(r, g, b, a as u8)?;
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(look: bool) -> CardArgs {
        CardArgs {
            card: WalletCard {
                address: "UQ".repeat(24),
                balance: 1_234_500_000_000,
                look: crate::bridge::gifts::demo_wallet().look.filter(|_| look),
                ..Default::default()
            },
            name: "A name that is much longer than there is room for on a card".into(),
            fiat: Some("$12.30".into()),
            surfaces: [0x17_212b, 0x20_2b36],
            link: 0x6a_b3f3,
            sub: tdr_theme::Color(0x70_8499ff),
            animated: false,
            k: 1.,
        }
    }

    #[test]
    fn a_card_is_drawn() {
        for look in [false, true] {
            let mut painter = Painter::default();
            let card = painter.frame(args(look), 0).unwrap();
            assert_eq!((card.width(), card.height()), (312, 190));
            assert_eq!(card.pixel(0, 0).unwrap().alpha(), 0);
            assert_eq!(card.pixel(150, 95).unwrap().alpha(), 255);
            if let Ok(dir) = std::env::var("WALLET_PNG") {
                card.save_png(format!("{dir}/card-{look}.png")).unwrap();
            }
        }
    }

    #[test]
    fn words_keep_off_the_address() {
        let args = args(true);
        let (_, strip) = args.strip();
        let words = args.words().unwrap();
        let ink = args.address().unwrap().ink;
        let columns = |p: &Pixmap| {
            let xs: Vec<u32> = (p.pixels().iter().enumerate())
                .filter(|(_, p)| p.alpha() > 0)
                .map(|(i, _)| i as u32 % p.width())
                .collect();
            (*xs.iter().min().unwrap(), *xs.iter().max().unwrap())
        };
        assert!((columns(&words).1 as f32) < strip);
        assert!(columns(&ink).0 as f32 >= strip - 1.);
    }
}
