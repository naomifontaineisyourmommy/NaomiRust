//! The QR code of a profile's link (`PeerQrBox`): a white card over the theme the
//! profile has chosen (`Data::ShareTheme`): a backdrop's colors with a gift's models
//! and symbols, or emoji, that drift round the card and can be dragged. The code
//! blooms out of its middle, the plane flies into its circle and flies on.

use crate::ui::ProfileLayer;
use std::cell::RefCell;
use std::sync::Arc;

use gpui::{
    AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderImage, Styled, Window, canvas, div,
};
use resvg::tiny_skia::{
    BlendMode, FillRule, FilterQuality, Mask, Paint, PathBuilder, Pixmap, PixmapPaint,
    PremultipliedColorU8, Rect, Stroke, Transform,
};
use tdr_data::profile::ShareEmoji;
use tdr_data::tdr_storage::PeerKey;

use crate::bridge::profile::{ProfileKey, Request};
use crate::icons::Icon;
use crate::round_overlay::{draw_text_sharp, text_metrics};
use crate::scale::{self, lg, px};
use crate::toast::ToastIcon;
use crate::ui::MainView;
use crate::ui::layers::{BOX_RADIUS, LayerBox, box_shadow};
use colors::{Colors, colors, mix_lab};
use field::{Area, Item, LARGEST, Motion, SYMBOL_ALPHA};

mod colors;
mod field;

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
const NAME_SIZES: [f32; 3] = [36., 30., 23.];
const NAME_MIN: f32 = 13.;
const SHADOW: (f32, f32, f32) = (0.13, 21., 7.);
const BUTTON: f32 = 40.;
const BUTTON_SKIP: f32 = 16.;
/// The gradient's end, in widths of the card.
const REACH: f32 = 1.6;
/// `PeerQrDefaultAppearance`.
const CENTER: u32 = 0x36_37_38;
const EDGE: u32 = 0x0e_0f_0f;
/// `kImageScale`.
const IMAGE_SCALE: f32 = 4.;

const BLOOM_MS: f32 = 800.;
const BLOOM_SPREAD: f32 = 0.6;
const FLY_IN_MS: f32 = 500.;
const LOOP_MS: f32 = 900.;
/// Lanes of the streaks behind the plane.
const LANES: [f32; 5] = [-0.78, -0.58, 0.66, -0.38, 0.80];
const POP_MS: f32 = 315.;
const MODEL_STAGGER: f32 = 200.;
const FADE_MS: f32 = 300.;
const SYMBOL_STAGGER: f32 = 300.;
const EMOJI_STAGGER: f32 = 60.;

fn rounded_path((x, y, w, h): (f32, f32, f32, f32), r: f32) -> Option<resvg::tiny_skia::Path> {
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
    pb.finish()
}

fn rounded(pixmap: &mut Pixmap, rect: (f32, f32, f32, f32), r: f32, paint: &Paint) {
    if let Some(path) = rounded_path(rect, r) {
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

fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

fn ease_out_back(t: f32) -> f32 {
    const S: f32 = 1.70158;
    let t = t - 1.;
    t * t * ((S + 1.) * t + S) + 1.
}

/// What an emoji of the theme is drawn from.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Art {
    Document(i64),
    Emoji(u16),
}

/// What the pictures are made of.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Look {
    link: String,
    /// "@NAME".
    name: String,
    center: u32,
    edge: u32,
}

/// What stands round the card.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Around {
    Nothing,
    Gift {
        model: i64,
        pattern: i64,
        color: u32,
    },
    Emoji(Vec<Art>),
}

/// The card in device pixels (`ComputeCardLayout`).
struct Layout {
    card: (f32, f32, f32, f32),
    radius: f32,
    /// Left, top, side.
    qr: (f32, f32, f32),
    logo: (f32, f32, f32),
}

fn layout(k: f32, (left, top): (f32, f32)) -> Layout {
    let at = |v: f32| (v * k).round();
    let (left, top) = (at(left), at(top));
    let width = at(CARD);
    let side = (width * QR_SIDE).round();
    let qr = (
        left + ((width - side) / 2.).floor(),
        top + (width * QR_TOP).round(),
        side,
    );
    let logo = (side * LOGO).round();
    let shift = ((side - logo) / 2.).floor();
    Layout {
        card: (left, top, width, (width * CARD_HEIGHT).round()),
        radius: (width * CARD_RADIUS).round(),
        qr,
        logo: (qr.0 + shift, qr.1 + shift, logo),
    }
}

/// The colors under everything.
fn background(look: &Look, (w, h): (u32, u32), middle: (f32, f32), reach: f32) -> Option<Pixmap> {
    const STEPS: usize = 256;
    let mut pixmap = Pixmap::new(w, h)?;
    // `kGradientSteps`: mixed in OKLab at a few points, between them plainly.
    let stops: Vec<u32> = (0..=8)
        .map(|i| mix_lab(look.center, look.edge, f64::from(i) / 8.))
        .collect();
    let table: Vec<PremultipliedColorU8> = (0..=STEPS)
        .filter_map(|i| {
            let at = i as f32 / STEPS as f32 * 8.;
            let from = (at as usize).min(7);
            let part = at - from as f32;
            let of = |shift: u32| {
                let v = |c: u32| ((c >> shift) & 0xff) as f32;
                (v(stops[from]) + (v(stops[from + 1]) - v(stops[from])) * part).round() as u8
            };
            PremultipliedColorU8::from_rgba(of(16), of(8), of(0), 255)
        })
        .collect();
    for (i, pixel) in pixmap.pixels_mut().iter_mut().enumerate() {
        let x = (i as u32 % w) as f32 + 0.5 - middle.0;
        let y = (i as u32 / w) as f32 + 0.5 - middle.1;
        let t = (x.hypot(y) / reach).min(1.);
        *pixel = *table.get((t * STEPS as f32) as usize)?;
    }
    Some(pixmap)
}

/// `PrepareCardShadow` and the card.
fn paint_card(out: &mut Pixmap, l: &Layout, k: f32) {
    let (left, top, w, h) = l.card;
    let (alpha, blur, shift) = SHADOW;
    // A soft shadow: many faint layers.
    let layers = 14;
    for i in 0..layers {
        let grow = blur * k * (1. - 2. * (i as f32 + 0.5) / layers as f32) * 0.5;
        let rect = (
            left - grow,
            top + shift * k - grow,
            w + 2. * grow,
            h + 2. * grow,
        );
        let radius = (l.radius + grow).max(1.);
        rounded(out, rect, radius, &fill(0, alpha / layers as f32));
    }
    rounded(out, l.card, l.radius, &fill(0xff_ffff, 1.));
}

/// `FitUsername`: the size and the lines.
fn fit_name(name: &str, room: f32, band: f32) -> (f32, Vec<String>) {
    let fits = |lines: &[String], size: f32| {
        let height = text_metrics("", size).2 * lines.len() as f32;
        height <= band && lines.iter().all(|l| text_metrics(l, size).0 <= room)
    };
    let single = vec![name.to_string()];
    let smaller = |from: f32| {
        std::iter::successors(Some(from), |s| Some(s - 1.)).take_while(|s| *s >= NAME_MIN)
    };
    let one = NAME_SIZES.into_iter().chain(smaller(NAME_SIZES[2] - 1.));
    if let Some(size) = one.into_iter().find(|s| fits(&single, *s)) {
        return (size, single);
    }
    let wider = |i: usize| {
        let (a, b) = name.split_at(i);
        text_metrics(a, 23.).0.max(text_metrics(b, 23.).0)
    };
    let best = (name.char_indices().skip(1).map(|(i, _)| i))
        .min_by(|a, b| wider(*a).total_cmp(&wider(*b)))
        .unwrap_or(name.len());
    let lines = vec![name[..best].to_string(), name[best..].to_string()];
    let size = smaller(NAME_SIZES[2]).find(|s| fits(&lines, *s));
    (size.unwrap_or(NAME_MIN), lines)
}

/// The name in the middle of what is left under the code (`PaintUsername`).
fn paint_name(out: &mut Pixmap, look: &Look, l: &Layout, ink: u32, k: f32) {
    let (left, top, w, h) = l.card;
    let from = l.qr.1 + l.qr.2;
    let band = top + h - from;
    let (size, lines) = fit_name(&look.name, CARD - 2. * NAME_SKIP, band / k);
    let size = size * k;
    let (_, ascent, height) = text_metrics("", size);
    let mut line_top = from + (band - lines.len() as f32 * height) / 2.;
    for line in &lines {
        let wide = text_metrics(line, size).0;
        let at = (left + (w - wide) / 2., line_top + ascent);
        draw_text_sharp(out, line, size, &fill(ink, 1.), at);
        line_top += height;
    }
}

/// `GenerateFinalQr`: twice as large, then to exactly `side`.
fn code_image(code: &crate::intro::Code, side: f32, ink: u32) -> Option<Pixmap> {
    let size = code.size() as f32;
    let large = code.draw(((2. * side + size - 1.) / size).floor())?;
    let grey = image::GrayImage::from_fn(large.width(), large.height(), |x, y| {
        let pixel = large.pixels()[(y * large.width() + x) as usize];
        image::Luma([255 - pixel.red()])
    });
    let side = side as u32;
    let small = image::imageops::resize(&grey, side, side, image::imageops::FilterType::Triangle);
    let mut out = Pixmap::new(side, side)?;
    let [_, r, g, b] = ink.to_be_bytes();
    for (to, from) in out.pixels_mut().iter_mut().zip(small.pixels()) {
        let a = from.0[0];
        let of = |v: u8| (u16::from(v) * u16::from(a) / 255) as u8;
        *to = PremultipliedColorU8::from_rgba(of(r), of(g), of(b), a)?;
    }
    Some(out)
}

/// The code while it blooms out of its middle (`PaintBloom`): dots that grow, then
/// the modules as they stay.
fn bloom_image(code: &crate::intro::Code, whole: &Pixmap, ink: u32, bloom: f32) -> Option<Pixmap> {
    let side = whole.width() as f32;
    let count = code.size();
    let cell = side / count as f32;
    let middle = count as f32 / 2.;
    let corner = (middle - 0.5).hypot(middle - 0.5);
    let mut out = Pixmap::new(whole.width(), whole.height())?;
    let mut finished = Mask::new(whole.width(), whole.height())?;
    let mut dots = PathBuilder::new();
    let mut rects = PathBuilder::new();
    for row in 0..count {
        for column in 0..count {
            let (x, y) = (column as f32 + 0.5, row as f32 + 0.5);
            let distance = (x - middle).hypot(y - middle) / corner;
            let value = ((bloom - BLOOM_SPREAD * distance) / (1. - BLOOM_SPREAD)).clamp(0., 1.);
            if value >= 1. {
                let rect = Rect::from_xywh(column as f32 * cell, row as f32 * cell, cell, cell)?;
                rects.push_rect(rect);
            } else if value > 0. && code.dark(row, column) {
                dots.push_circle(x * cell, y * cell, cell * ease_out_cubic(value) / 2.);
            }
        }
    }
    let as_is = Transform::identity();
    if let Some(path) = dots.finish() {
        out.fill_path(&path, &fill(ink, 1.), FillRule::Winding, as_is, None);
    }
    if let Some(path) = rects.finish() {
        finished.fill_path(&path, FillRule::Winding, false, as_is);
        let paint = PixmapPaint::default();
        out.draw_pixmap(0, 0, whole.as_ref(), &paint, as_is, Some(&finished));
    }
    Some(out)
}

/// The plane in its circle, `ms` from the start (`ComputePlaneState`, `PaintPlane`).
fn logo_image(side: f32, ink: u32, ms: f32) -> Option<Pixmap> {
    let mut out = Pixmap::new(side as u32, side as u32)?;
    let circle = PathBuilder::from_circle(side / 2., side / 2., side / 2.)?;
    let as_is = Transform::identity();
    out.fill_path(&circle, &fill(ink, 1.), FillRule::Winding, as_is, None);
    let mut mask = Mask::new(side as u32, side as u32)?;
    mask.fill_path(&circle, FillRule::Winding, true, as_is);

    let radius = side / 2.;
    let travel = (ms % LOOP_MS) / LOOP_MS;
    let (mut shift, mut size, mut width, mut rotation) = (0., 1., 1., 0.);
    let (mut opacity, mut streaks) = (1., 1.);
    if ms < FLY_IN_MS {
        let t = ms / FLY_IN_MS;
        let eased = ease_out_cubic(t);
        shift = 0.55 * radius * (1. - eased) / std::f32::consts::SQRT_2;
        size = 0.5 + 0.5 * eased;
        opacity = (2. * t).min(1.);
        streaks = t;
    } else {
        let phase = ((ms - FLY_IN_MS) % LOOP_MS) / LOOP_MS;
        let roll = (1. - (std::f32::consts::TAU * phase).cos()) / 2.;
        width = 1. - 0.56 * roll;
        rotation = -8.6 * roll;
    }

    // The lanes come from one point far away: no two of them cross in the circle.
    let angle = 39f32.to_radians();
    let source = (
        radius + angle.cos() * 2.5 * radius,
        radius - angle.sin() * 2.5 * radius,
    );
    let stroke = Stroke {
        width: 0.05 * radius,
        line_cap: resvg::tiny_skia::LineCap::Round,
        ..Default::default()
    };
    let half = 0.45 * radius / 2.;
    for (i, lane) in LANES.iter().enumerate() {
        let lane = angle + (lane / 2.5).asin();
        let along = (lane.cos(), -lane.sin());
        let dot = (source.0 - radius) * along.0 + (source.1 - radius) * along.1;
        let foot = (source.0 - along.0 * dot, source.1 - along.1 * dot);
        let at = (travel + i as f32 / LANES.len() as f32) % 1.;
        let way = 2.5 * radius * (0.5 - at);
        let middle = (foot.0 + along.0 * way, foot.1 + along.1 * way);
        let mut line = PathBuilder::new();
        line.move_to(middle.0 - along.0 * half, middle.1 - along.1 * half);
        line.line_to(middle.0 + along.0 * half, middle.1 + along.1 * half);
        if let Some(path) = line.finish() {
            let paint = fill(0xff_ffff, 0.18 * streaks);
            out.stroke_path(&path, &paint, &stroke, as_is, Some(&mask));
        }
    }

    let svg = include_bytes!("../../../../../assets/tdesktop-icons/plane_white.svg");
    let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()).ok()?;
    let mut plane = Pixmap::new(side as u32, side as u32)?;
    let (own_w, own_h) = (tree.size().width(), tree.size().height());
    let center = (side * 0.46, side * 0.525);
    let anchor = (side * 0.452, side * 0.394);
    let place = Transform::from_translate(center.0 - shift, center.1 + shift)
        .pre_scale(size, size)
        .pre_translate(anchor.0 - center.0, anchor.1 - center.1)
        .pre_rotate(rotation - 35.)
        .pre_scale(1., width)
        .pre_rotate(35.)
        .pre_translate(-anchor.0, -anchor.1)
        .pre_scale(side / own_w, side / own_h);
    resvg::render(&tree, place, &mut plane.as_mut());
    let paint = PixmapPaint {
        opacity,
        ..Default::default()
    };
    out.draw_pixmap(0, 0, plane.as_ref(), &paint, as_is, Some(&mask));
    Some(out)
}

/// GPUI's pixels (BGRA, straight) as ours, in one color if they are a mask.
fn art_pixmap(side: u32, bytes: &[u8], color: Option<u32>) -> Option<Pixmap> {
    let mut out = Pixmap::new(side, side)?;
    for (to, from) in out.pixels_mut().iter_mut().zip(bytes.as_chunks::<4>().0) {
        let a = u16::from(from[3]);
        let [_, r, g, b] = color.map_or([0, from[2], from[1], from[0]], u32::to_be_bytes);
        let of = |v: u8| (u16::from(v) * a / 255) as u8;
        *to = PremultipliedColorU8::from_rgba(of(r), of(g), of(b), from[3])?;
    }
    Some(out)
}

/// The picture of an emoji or a sticker now; `None` while it loads.
fn art_now(art: Art, side: u32, color: Option<u32>, window: &mut Window) -> Option<Pixmap> {
    match art {
        Art::Document(id) => {
            let (_, read) = crate::custom_emoji::pixels(id, side)?;
            art_pixmap(side, &read(), color)
        }
        Art::Emoji(index) => {
            let image = crate::emoji::image(index, side, window)?;
            let bytes = image.as_bytes(0)?;
            // With the clear border of the atlas.
            let own = ((bytes.len() / 4) as f32).sqrt() as u32;
            art_pixmap(own, bytes, None)
        }
    }
}

/// Paints `art` as `item` at `k` pixels in a style one.
fn paint_item(out: &mut Pixmap, art: &Pixmap, item: &Item, size: f32, opacity: f32, k: f32) {
    let own = art.width() as f32;
    let size = size * k / own;
    let at = Transform::from_translate(item.center.0 * k, item.center.1 * k)
        .pre_rotate(item.rotation)
        .pre_scale(size, size)
        .pre_translate(-own / 2., -own / 2.);
    let paint = PixmapPaint {
        opacity,
        blend_mode: BlendMode::SourceOver,
        quality: FilterQuality::Bilinear,
    };
    out.draw_pixmap(0, 0, art.as_ref(), &paint, at, None);
}

/// When the pictures of the field came, milliseconds from the box's opening.
#[derive(Default)]
struct Ready {
    model: Option<f32>,
    symbol: Option<f32>,
}

/// What moves in the open box.
#[derive(Default)]
pub(super) struct QrBox {
    motion: Motion,
    ready: Ready,
    background: Option<(Look, (u32, u32), Pixmap)>,
}

/// Draws the field at `ms`; the sides of the pictures are of the screen.
#[allow(clippy::too_many_arguments)]
fn paint_field(
    out: &mut Pixmap,
    around: &Around,
    area: &Area,
    ready: &mut Ready,
    (ms, seconds): (f32, f32),
    screen: f32,
    k: f32,
    window: &mut Window,
) -> bool {
    let side = |largest: f32| (largest * screen).ceil().max(1.) as u32;
    match around {
        Around::Nothing => false,
        Around::Gift {
            model,
            pattern,
            color,
        } => {
            let mut entering = false;
            if let Some(symbol) = art_now(
                Art::Document(*pattern),
                side(LARGEST.1),
                Some(*color),
                window,
            ) {
                let start = *ready.symbol.get_or_insert(ms);
                entering |= ms < start + SYMBOL_STAGGER + FADE_MS;
                for item in area.symbols() {
                    let t = (ms - start - SYMBOL_STAGGER * item.delay) / FADE_MS;
                    let shown = ease_out_cubic(t.clamp(0., 1.));
                    if shown > 0. {
                        paint_item(out, &symbol, &item, item.size, SYMBOL_ALPHA * shown, k);
                    }
                }
            }
            if let Some(image) = art_now(Art::Document(*model), side(LARGEST.0), None, window) {
                let start = *ready.model.get_or_insert(ms);
                entering |= ms < start + MODEL_STAGGER + POP_MS;
                for item in area.models() {
                    let t = (ms - start - MODEL_STAGGER * item.delay) / POP_MS;
                    let size = item.size * ease_out_back(t.clamp(0., 1.));
                    if t > 0. && size > 0. {
                        paint_item(out, &image, &item, size, 1., k);
                    }
                }
            }
            entering
        }
        Around::Emoji(list) => {
            let images: Vec<Option<Pixmap>> = (list.iter())
                .map(|art| art_now(*art, side(LARGEST.2), None, window))
                .collect();
            for item in area.emoji(list.len(), seconds) {
                let Some(image) = &images[item.pick] else {
                    continue;
                };
                let t = (ms - EMOJI_STAGGER * item.delay) / POP_MS;
                let size = item.size * ease_out_back(t.clamp(0., 1.));
                if t > 0. && size > 0. {
                    paint_item(out, image, &item, size, 1., k);
                }
            }
            ms < EMOJI_STAGGER + POP_MS
        }
    }
}

/// Clears the corners of the box.
fn round_corners(out: &mut Pixmap, r: f32) {
    let (w, h) = (out.width() as usize, out.height() as usize);
    let n = (r.ceil() as usize).min(w / 2).min(h / 2);
    let pixels = out.pixels_mut();
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (r - x as f32 - 0.5, r - y as f32 - 0.5);
            let cover = (r - dx.max(0.).hypot(dy.max(0.)) + 0.5).clamp(0., 1.);
            if cover >= 1. {
                continue;
            }
            for (x, y) in [
                (x, y),
                (w - 1 - x, y),
                (x, h - 1 - y),
                (w - 1 - x, h - 1 - y),
            ] {
                let p = pixels[y * w + x];
                let of = |v: u8| (f32::from(v) * cover) as u8;
                let a = (f32::from(p.alpha()) * cover).ceil() as u8;
                if let Some(cut) =
                    PremultipliedColorU8::from_rgba(of(p.red()), of(p.green()), of(p.blue()), a)
                {
                    pixels[y * w + x] = cut;
                }
            }
        }
    }
}

/// The picture that is copied, four times as large (`PreparePeerQrImage`).
fn whole_picture(
    look: &Look,
    around: &Around,
    offset: (f32, f32),
    screen: f32,
    window: Option<&mut Window>,
) -> Option<Vec<u8>> {
    const K: f32 = IMAGE_SCALE;
    let margin = (WIDTH - CARD) / 2.;
    let size = (WIDTH, CARD * CARD_HEIGHT + 2. * margin);
    let l = layout(K, (margin, margin));
    let middle = (l.card.0 + l.card.2 / 2., l.card.1 + l.card.3 / 2.);
    let device = ((size.0 * K) as u32, (size.1 * K).round() as u32);
    let mut out = background(look, device, middle, CARD * REACH * K)?;
    if let Some(window) = window {
        let area = Area {
            size,
            card: (margin, margin, CARD, CARD * CARD_HEIGHT),
            origin: (middle.0 / K + offset.0, middle.1 / K + offset.1),
        };
        // All of it stands already.
        let mut ready = Ready {
            model: Some(0.),
            symbol: Some(0.),
        };
        paint_field(
            &mut out,
            around,
            &area,
            &mut ready,
            (1e5, 0.),
            screen,
            K,
            window,
        );
    }
    let ink = colors(look.center, look.edge).ink;
    paint_card(&mut out, &l, K);
    let code = crate::intro::Code::profile(&look.link)?;
    let paint = PixmapPaint::default();
    let as_is = Transform::identity();
    let qr = code_image(&code, l.qr.2, ink)?;
    out.draw_pixmap(
        l.qr.0 as i32,
        l.qr.1 as i32,
        qr.as_ref(),
        &paint,
        as_is,
        None,
    );
    let logo = logo_image(l.logo.2, ink, FLY_IN_MS)?;
    let at = (l.logo.0 as i32, l.logo.1 as i32);
    out.draw_pixmap(at.0, at.1, logo.as_ref(), &paint, as_is, None);
    paint_name(&mut out, look, &l, ink, K);
    out.encode_png().ok()
}

thread_local! {
    /// The code of the open box: asked for by every frame of the bloom.
    static CODE: RefCell<Option<(String, crate::intro::Code)>> = const { RefCell::new(None) };
}

fn with_code<R>(link: &str, f: impl FnOnce(&crate::intro::Code) -> R) -> Option<R> {
    CODE.with_borrow_mut(|kept| {
        if kept.as_ref().is_none_or(|(l, _)| l != link) {
            *kept = Some((link.to_string(), crate::intro::Code::profile(link)?));
        }
        kept.as_ref().map(|(_, code)| f(code))
    })
}

impl MainView {
    pub(super) fn open_qr(&mut self, peer: PeerKey) {
        self.info.qr = RefCell::default();
        let view = self.info.views.get(&ProfileKey::of(peer));
        let theme = view.and_then(|v| v.info.share_theme.as_ref());
        if theme.is_some_and(|t| t.backdrop.is_some()) && self.info.qr_backdrops.is_empty() {
            self.send_profile(Request::QrBackdrops);
        }
        self.layers
            .show_layer(LayerBox::Profile(ProfileLayer::Qr(peer)));
    }

    /// Our own code, from Settings: the profile may not be known yet.
    pub(in crate::ui) fn open_my_qr(&mut self) {
        let Some(me) = self.me_peer() else { return };
        self.info.qr_for = Some(me);
        self.watch_profiles();
        self.show_waiting_qr();
    }

    /// The profile a code waits for is here.
    pub(super) fn show_waiting_qr(&mut self) {
        let Some(peer) = self.info.qr_for else { return };
        if let Some(view) = self.info.views.get(&ProfileKey::of(peer)) {
            let named = !view.info.usernames.is_empty();
            self.info.qr_for = None;
            if named {
                self.open_qr(peer);
            } else {
                self.show_toast("Set a username to have a QR code.", None);
            }
        }
    }

    /// The link, the name and the theme of a profile's code.
    fn qr_look(&self, peer: PeerKey) -> Option<(Look, Around)> {
        let view = self.info.views.get(&ProfileKey::of(peer))?;
        let username = view.info.usernames.first()?;
        let theme = view.info.share_theme.as_ref();
        let gift = theme.and_then(|t| t.gift.as_ref());
        let backdrop = theme.and_then(|t| t.backdrop).and_then(|id| {
            let mut list = self.info.qr_backdrops.iter();
            list.find(|(own, ..)| *own == id)
        });
        let (center, edge) = match (gift, backdrop) {
            (Some(g), _) => (g.center, g.edge),
            (None, Some((_, center, edge))) => (*center, *edge),
            _ => (CENTER, EDGE),
        };
        let emoji = theme.map_or(&[][..], |t| &t.emoji);
        let around = match gift {
            Some(g) => Around::Gift {
                model: g.model,
                pattern: g.pattern,
                color: g.pattern_color,
            },
            None if !emoji.is_empty() => {
                let art = |e: &ShareEmoji| match e {
                    ShareEmoji::Custom(id) => Some(Art::Document(*id)),
                    ShareEmoji::Emoji(text) => {
                        match crate::emoji::find_all(text).into_iter().next()?.1 {
                            crate::emoji::Glyph::Emoji(index) => Some(Art::Emoji(index)),
                            _ => None,
                        }
                    }
                };
                Around::Emoji(emoji.iter().filter_map(art).take(6).collect())
            }
            None => Around::Nothing,
        };
        let look = Look {
            link: format!("https://t.me/{username}"),
            name: format!("@{}", username.to_uppercase()),
            center,
            edge,
        };
        Some((look, around))
    }

    pub(in crate::ui) fn render_qr_box(
        &self,
        peer: PeerKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((look, around)) = self.qr_look(peer) else {
            return div().into_any_element();
        };
        let k = scale::get();
        let (w, h) = (lg(WIDTH), lg(HEIGHT));
        let palette = colors(look.center, look.edge);
        let l = layout(k, ((WIDTH - CARD) / 2., CARD_TOP));
        let ms = self.layers.layer_time().min(1e6);
        let key = |what| (what, look.clone(), k.to_bits());
        let card = crate::vector::cached_drawing(&key("qr-card"), || {
            let mut out = Pixmap::new((WIDTH * k).round() as u32, (HEIGHT * k).round() as u32)?;
            paint_card(&mut out, &l, k);
            paint_name(&mut out, &look, &l, palette.ink, k);
            Some(out)
        });

        let view = cx.entity().downgrade();
        let field = {
            let (view, look) = (view.clone(), look.clone());
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    let _ = view.update(cx, |this, _| {
                        let mut state = this.info.qr.borrow_mut();
                        let at = device_origin(bounds);
                        if let Some(image) = state.frame(&look, &around, ms, k, window) {
                            crate::vector::paint_animated("qr-field", at, &image, window);
                        }
                    });
                },
            )
        };
        let code = {
            let (look, l) = (look.clone(), layout(k, ((WIDTH - CARD) / 2., CARD_TOP)));
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let at = device_origin(bounds);
                    let ink = palette.ink;
                    let qr_at = (at.0 + l.qr.0, at.1 + l.qr.1);
                    let whole =
                        || with_code(&look.link, |code| code_image(code, l.qr.2, ink)).flatten();
                    let bloom = ms / BLOOM_MS;
                    if bloom >= 1. {
                        let key = ("qr-code", look.link.clone(), ink, l.qr.2.to_bits());
                        if let Some(image) = crate::vector::cached_drawing(&key, whole) {
                            crate::vector::paint_whole(image, qr_at, window);
                        }
                    } else if let Some(whole) = whole() {
                        let now = with_code(&look.link, |c| bloom_image(c, &whole, ink, bloom));
                        if let Some(image) = now.flatten() {
                            crate::vector::paint_animated("qr-bloom", qr_at, &image, window);
                        }
                        crate::repaint::after_ms(16);
                    }
                    if let Some(logo) = logo_image(l.logo.2, ink, ms) {
                        let at = (at.0 + l.logo.0, at.1 + l.logo.1);
                        crate::vector::paint_animated("qr-logo", at, &logo, window);
                        crate::repaint::after_ms(if ms < FLY_IN_MS { 16 } else { 33 });
                    }
                },
            )
        };
        let whole = |d: gpui::Canvas<()>| d.absolute().top_0().left_0().size_full();
        // On whole pixels, or its text is blurred.
        let picture = |image: Option<Arc<RenderImage>>| {
            whole(canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    if let Some(image) = image {
                        crate::vector::paint_whole(image, device_origin(bounds), window);
                    }
                },
            ))
        };

        let button =
            |id: &'static str,
             glyph,
             act: fn(&mut Self, &mut Window, &mut Context<Self>),
             cx: &mut _| { self.qr_button_round(id, glyph, palette, act, window, cx) };
        let close = button(
            "qr-close",
            Icon::BoxButtonClose,
            |this, _, _| this.layers.hide_layer(),
            cx,
        );
        let share = button("qr-share", Icon::MenuShare, Self::share_qr, cx);
        let copy = button("qr-copy", Icon::MenuCopy, Self::copy_qr, cx);
        div()
            .id("layer-box")
            .occlude()
            .relative()
            .flex_none()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .rounded(px(BOX_RADIUS))
            .shadow(box_shadow())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                    this.info
                        .qr
                        .borrow_mut()
                        .motion
                        .press(style_point(e.position));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, _, cx| {
                let mut state = this.info.qr.borrow_mut();
                if state.motion.dragged() {
                    if e.pressed_button == Some(MouseButton::Left) {
                        state.motion.drag(style_point(e.position));
                    } else {
                        state.motion.release();
                    }
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::qr_released))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::qr_released))
            .child(whole(field))
            .child(picture(card))
            .child(whole(code))
            .child(close.top(px(BUTTON_SKIP)).right(px(BUTTON_SKIP)))
            .child(copy.bottom(px(BUTTON_SKIP)).left(px(BUTTON_SKIP)))
            .child(share.bottom(px(BUTTON_SKIP)).right(px(BUTTON_SKIP)))
            .into_any_element()
    }

    fn qr_released(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.info.qr.borrow_mut().motion.release();
        cx.notify();
    }

    /// A button of glass.
    fn qr_button_round(
        &self,
        id: &'static str,
        glyph: Icon,
        palette: Colors,
        act: fn(&mut Self, &mut Window, &mut Context<Self>),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let fg = tdr_theme::Color(palette.foreground << 8 | 0xff);
        div()
            .absolute()
            .size(px(BUTTON))
            .rounded(px(BUTTON / 2.))
            .bg(gpui::hsla(0., 0., 1., palette.glass as f32 / 100.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.icon_button(
                id,
                glyph,
                (BUTTON, BUTTON),
                None,
                ((0., 0.), BUTTON),
                (fg, fg),
                window,
                cx,
                act,
            ))
    }

    fn qr_peer(&self) -> Option<PeerKey> {
        match self.layers.current() {
            Some(LayerBox::Profile(ProfileLayer::Qr(peer))) => Some(peer),
            _ => None,
        }
    }

    /// The picture with the link as its caption (`FastShareImage`).
    fn share_qr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((look, around)) = self.qr_peer().and_then(|peer| self.qr_look(peer)) else {
            return;
        };
        let offset = self.info.qr.borrow().motion.offset();
        let screen = scale::get();
        if let Some(png) = whole_picture(&look, &around, offset, screen, Some(window)) {
            self.share_picture(png, look.link, window, cx);
        }
    }

    fn copy_qr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((look, around)) = self.qr_peer().and_then(|peer| self.qr_look(peer)) else {
            return;
        };
        let offset = self.info.qr.borrow().motion.offset();
        let screen = scale::get();
        if let Some(png) = whole_picture(&look, &around, offset, screen, Some(window)) {
            let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png);
            cx.write_to_clipboard(ClipboardItem::new_image(&image));
            self.show_toast("QR Code copied to clipboard.", Some(ToastIcon::Copy));
            cx.notify();
        }
    }
}

fn style_point(at: gpui::Point<gpui::Pixels>) -> (f32, f32) {
    (f32::from(at.x), f32::from(at.y))
}

fn device_origin(bounds: gpui::Bounds<gpui::Pixels>) -> (f32, f32) {
    let k = scale::get();
    (
        (f32::from(bounds.origin.x) * k).round(),
        (f32::from(bounds.origin.y) * k).round(),
    )
}

impl QrBox {
    /// The colors and what stands round the card, as they are now.
    fn frame(
        &mut self,
        look: &Look,
        around: &Around,
        ms: f32,
        k: f32,
        window: &mut Window,
    ) -> Option<Pixmap> {
        let still = *around == Around::Nothing || crate::repaint::paused();
        let quick = self.motion.advance(still);
        let size = ((WIDTH * k).round() as u32, (HEIGHT * k).round() as u32);
        let l = layout(k, ((WIDTH - CARD) / 2., CARD_TOP));
        let middle = (l.card.0 + l.card.2 / 2., l.card.1 + l.card.3 / 2.);
        if !matches!(&self.background, Some((of, at, _)) if of == look && *at == size) {
            let made = background(look, size, middle, CARD * REACH * k)?;
            self.background = Some((look.clone(), size, made));
        }
        let mut out = self.background.as_ref()?.2.clone();
        let offset = self.motion.offset();
        let area = Area {
            size: (WIDTH, HEIGHT),
            card: (
                (WIDTH - CARD) / 2.,
                CARD_TOP,
                CARD,
                (CARD * CARD_HEIGHT).round(),
            ),
            origin: (middle.0 / k + offset.0, middle.1 / k + offset.1),
        };
        let times = (ms, ms / 1000.);
        let entering = paint_field(
            &mut out,
            around,
            &area,
            &mut self.ready,
            times,
            k,
            k,
            window,
        );
        if *around != Around::Nothing {
            crate::repaint::after_ms(if quick || entering { 16 } else { 33 });
        }
        round_corners(&mut out, BOX_RADIUS * k);
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> Look {
        Look {
            link: "https://t.me/example".into(),
            name: "@EXAMPLE".into(),
            center: 0x5f_c8_d0,
            edge: 0x4a_b8_c9,
        }
    }

    #[test]
    fn the_name_is_in_the_middle() {
        let k = 2.;
        let l = layout(k, (0., 0.));
        let mut out = Pixmap::new(l.card.2 as u32, l.card.3 as u32).unwrap();
        paint_name(&mut out, &look(), &l, 0, k);
        let w = out.width() as usize;
        let columns: Vec<usize> = (out.pixels().iter().enumerate())
            .filter(|(_, p)| p.alpha() > 128)
            .map(|(i, _)| i % w)
            .collect();
        let (from, till) = (
            *columns.iter().min().unwrap(),
            *columns.iter().max().unwrap(),
        );
        assert!(
            (from as i32 - (w - 1 - till) as i32).abs() <= 8,
            "{from} {till} {w}"
        );
    }

    #[test]
    fn long_names_take_two_lines() {
        assert_eq!(fit_name("@BOB", 252., 60.).0, 36.);
        let (size, lines) = fit_name("@WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW", 252., 60.);
        assert_eq!(lines.len(), 2);
        assert!((NAME_MIN..=23.).contains(&size));
    }

    #[test]
    fn the_code_is_drawn() {
        let png = whole_picture(&look(), &Around::Nothing, (0., 0.), 1., None).unwrap();
        let picture = image::load_from_memory(&png).unwrap().to_rgb8();
        // The corner square of the code: dark on white.
        let l = layout(IMAGE_SCALE, (51., 51.));
        let dark = picture.get_pixel(l.qr.0 as u32 + 6, l.qr.1 as u32 + 60);
        assert!(dark[0] < 120, "{dark:?}");
        if let Ok(path) = std::env::var("QR_PNG") {
            std::fs::write(path, png).unwrap();
        }
    }
}
