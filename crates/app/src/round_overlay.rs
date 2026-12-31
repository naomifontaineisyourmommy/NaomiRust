//! What tdesktop draws over a recorded round video outside its circle
//! (`RoundVideoRecorder::Private::drawLogoOnYUV420P`): the corners are
//! darkened to a tenth (`kOverlayOpacity`), its animated logo shows at the
//! bottom left and "TELEGRAM" runs along the circle at the bottom right
//! (`CircularTextImage`). Nobody sees the corners in a Telegram app (rounds
//! are drawn as circles), but a player shows the whole square, so whatever
//! the camera caught there is hidden.
//!
//! tdesktop changes the luma of its YUV frame; we work on the BGRA frame
//! before Media Foundation converts it, with the same result: luma
//! `Y * 0.1 + 16 * 0.9` with neutral chroma is the color times 0.1, and
//! adding to the luma adds `255 / 219` as much to each channel.
//!
//! Ours: "NAOMIRUST" along the circle at the top right, in the same font
//! and light as tdesktop's text, letters upright and spaced by their widths.

use std::sync::OnceLock;

use resvg::tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};

use crate::round::SIDE;
use crate::round_logo;

const SIDE_U: usize = SIDE as usize;
/// `kLogoXShift`, `kLogoYShift`.
const LOGO_X_SHIFT: i32 = -10;
const LOGO_Y_SHIFT: i32 = 10;
/// `kOverlayOpacity`: how much of the picture stays in the corners.
const OVERLAY_OPACITY: f32 = 0.1;
/// `kTextOpaque`: the text adds up to this much luma.
const TEXT_OPAQUE: u32 = 100;
/// `initCircleMask`: the circle's radius over half the side.
const MASK_PADDING: i32 = 3;
/// `kCircularTextRadius` over half the side, and tdesktop's arc (degrees
/// clockwise from the top).
const TEXT_RADIUS_ADD: f32 = 17.;
const TELEGRAM_ARC: (f32, f32) = (125., 145.);
/// Ours: the middle of our arc, and the space between our letters
/// (tdesktop's "TELEGRAM" gets about as much from its arc).
const NAOMI_MIDDLE: f32 = 45.;
const NAOMI_TRACKING: f32 = 1.5;
/// `roundVideoFont`: 14 px semibold.
const FONT_SIZE: f32 = 14.;
const FONT: &[u8] = include_bytes!("../../../assets/fonts/OpenSans-SemiBold.ttf");

/// The overlay of one recording (its logo frame counter).
pub struct Overlay {
    outside: Vec<bool>,
    text: Vec<u8>,
    frame: usize,
}

impl Overlay {
    /// The text is drawn at the interface scale (`roundVideoFont` is a
    /// style font), like tdesktop.
    pub fn new(scale: f32) -> Overlay {
        let center = (SIDE_U / 2) as i32;
        let radius = center + MASK_PADDING;
        let outside = (0..SIDE_U * SIDE_U)
            .map(|i| {
                let (x, y) = ((i % SIDE_U) as i32, (i / SIDE_U) as i32);
                let (dx, dy) = (x - center, y - center);
                dx * dx + dy * dy > radius * radius
            })
            .collect();
        Overlay {
            outside,
            text: circular_text(scale),
            frame: 0,
        }
    }

    /// Draws over a `SIDE` x `SIDE` BGRA frame (already mirrored).
    pub fn apply(&mut self, bgra: &mut [u8]) {
        if bgra.len() < SIDE_U * SIDE_U * 4 {
            return;
        }
        let logos = logos();
        let logo = &logos[self.frame];
        self.frame = (self.frame + 1) % logos.len();
        let size = round_logo::SIZE as i32;
        let side = SIDE_U as i32;
        let logo_top = side - size + LOGO_Y_SHIFT;
        let logo_x = (LOGO_X_SHIFT.max(0), (LOGO_X_SHIFT + size).min(side));
        let lift = 255. / 219.;
        for y in 0..side {
            let row = (y * side) as usize;
            for x in 0..side {
                let i = row + x as usize;
                let px = &mut bgra[i * 4..i * 4 + 3];
                if self.outside[i] {
                    for c in px.iter_mut() {
                        *c = (f32::from(*c) * OVERLAY_OPACITY).round() as u8;
                    }
                }
                // tdesktop reads its logo transposed (`[x][y]`).
                if (logo_top..logo_top + size).contains(&y) && (logo_x.0..logo_x.1).contains(&x) {
                    let v = logo[((x - LOGO_X_SHIFT) * size + (y - logo_top)) as usize];
                    if v > 0. {
                        let f = v / 255.;
                        for c in px.iter_mut() {
                            *c = (f32::from(*c) * (1. - f) + 255. * f).round() as u8;
                        }
                    }
                }
                let add = self.text[i];
                if add > 0 {
                    let add = f32::from(add) * lift;
                    for c in px.iter_mut() {
                        *c = (f32::from(*c) + add).round().min(255.) as u8;
                    }
                }
            }
        }
    }
}

/// `PrecomputedLogos`: every frame unpacked and softened by a 3 x 3
/// gaussian (`kAntialiasRadius`), as `[row][column]`.
fn logos() -> &'static [Vec<f32>] {
    static LOGOS: OnceLock<Vec<Vec<f32>>> = OnceLock::new();
    LOGOS.get_or_init(|| {
        let n = round_logo::SIZE;
        let factor = 1. / (2. * 0.4 * 0.4);
        round_logo::FRAMES
            .iter()
            .map(|rle| {
                let mut frame = vec![0u8; n * n];
                let mut at = 0;
                for &(count, value) in rle.iter() {
                    for _ in 0..count {
                        if at >= n * n {
                            break;
                        }
                        frame[at] = value;
                        at += 1;
                    }
                }
                let mut out = vec![0f32; n * n];
                for y in 0..n {
                    for x in 0..n {
                        let (mut sum, mut weights) = (0f64, 0f64);
                        for sy in y.saturating_sub(1)..=(y + 1).min(n - 1) {
                            for sx in x.saturating_sub(1)..=(x + 1).min(n - 1) {
                                let dy = sy as f64 - y as f64;
                                let dx = sx as f64 - x as f64;
                                let w = (-(dx * dx + dy * dy) * factor).exp();
                                sum += f64::from(frame[sy * n + sx]) * w;
                                weights += w;
                            }
                        }
                        out[y * n + x] = if weights > 0. {
                            (sum / weights) as f32
                        } else {
                            0.
                        };
                    }
                }
                out
            })
            .collect()
    })
}

/// A glyph outline for tiny-skia.
struct Outline(PathBuilder);

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

/// The fonts of text drawn into pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Semibold,
    /// The system's monospaced font (`ManualMonospaceFont`), semibold.
    Mono,
}

/// Cascadia Mono's file (or Consolas's bold one), and whether its weight is set by
/// a variation.
fn mono_font() -> Option<&'static (Vec<u8>, bool)> {
    static BYTES: OnceLock<Option<(Vec<u8>, bool)>> = OnceLock::new();
    BYTES
        .get_or_init(|| {
            let fonts = std::path::PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
            [("CascadiaMono.ttf", true), ("consolab.ttf", false)]
                .into_iter()
                .find_map(|(name, varies)| Some((std::fs::read(fonts.join(name)).ok()?, varies)))
        })
        .as_ref()
}

/// The faces a text is drawn with: a letter the first doesn't have is the
/// second's.
fn faces(face: Face) -> Vec<ttf_parser::Face<'static>> {
    let mut out = Vec::new();
    if face == Face::Mono
        && let Some((bytes, varies)) = mono_font()
        && let Ok(mut mono) = ttf_parser::Face::parse(bytes, 0)
    {
        if *varies {
            mono.set_variation(ttf_parser::Tag::from_bytes(b"wght"), 600.);
        }
        out.push(mono);
    }
    out.extend(ttf_parser::Face::parse(FONT, 0));
    out
}

/// A line of text; `transform` puts its baseline's start in place.
pub fn draw_text_in(
    face: Face,
    pixmap: &mut Pixmap,
    text: &str,
    size: f32,
    paint: &Paint,
    transform: Transform,
) {
    let faces = faces(face);
    let mut x = 0.;
    for ch in text.chars() {
        let Some((face, glyph)) = faces.iter().find_map(|f| Some((f, f.glyph_index(ch)?))) else {
            continue;
        };
        let units = size / f32::from(face.units_per_em());
        let mut outline = Outline(PathBuilder::new());
        if face.outline_glyph(glyph, &mut outline).is_some()
            && let Some(path) = outline.0.finish()
        {
            let at = transform.pre_translate(x, 0.).pre_scale(units, -units);
            pixmap.fill_path(&path, paint, FillRule::Winding, at, None);
        }
        x += face.glyph_hor_advance(glyph).map_or(0., f32::from) * units;
    }
}

/// A line of semibold capitals as a hinted font draws them: every letter's left side,
/// the baseline and the letters' tops stand on whole pixels.
pub fn draw_text_sharp(
    pixmap: &mut Pixmap,
    text: &str,
    size: f32,
    paint: &Paint,
    (left, baseline): (f32, f32),
) {
    let faces = faces(Face::Semibold);
    let mut x = left;
    for ch in text.chars() {
        let Some((face, glyph)) = faces.iter().find_map(|f| Some((f, f.glyph_index(ch)?))) else {
            continue;
        };
        let units = size / f32::from(face.units_per_em());
        let capital = face.capital_height().map_or(0., f32::from) * units;
        let tall = if capital > 1. {
            units * capital.round() / capital
        } else {
            units
        };
        let mut outline = Outline(PathBuilder::new());
        if let Some(around) = face.outline_glyph(glyph, &mut outline)
            && let Some(path) = outline.0.finish()
        {
            let side = f32::from(around.x_min) * units;
            let at = Transform::from_translate((x + side).round() - side, baseline.round())
                .pre_scale(units, -tall);
            pixmap.fill_path(&path, paint, FillRule::Winding, at, None);
        }
        x += face.glyph_hor_advance(glyph).map_or(0., f32::from) * units;
    }
}

/// A line's width, its ascent and its height (`QFontMetricsF`).
pub fn text_metrics_in(face: Face, text: &str, size: f32) -> (f32, f32, f32) {
    let faces = faces(face);
    let Some(first) = faces.first() else {
        return (0., size, size);
    };
    let wide = (text.chars())
        .filter_map(|ch| faces.iter().find_map(|f| Some((f, f.glyph_index(ch)?))))
        .map(|(f, glyph)| {
            f.glyph_hor_advance(glyph).map_or(0., f32::from) * size / f32::from(f.units_per_em())
        })
        .sum::<f32>();
    let units = size / f32::from(first.units_per_em());
    let ascent = f32::from(first.ascender()) * units;
    (wide, ascent, ascent - f32::from(first.descender()) * units)
}

/// A line of semibold text.
pub fn draw_text(pixmap: &mut Pixmap, text: &str, size: f32, paint: &Paint, transform: Transform) {
    draw_text_in(Face::Semibold, pixmap, text, size, paint, transform);
}

pub fn text_metrics(text: &str, size: f32) -> (f32, f32, f32) {
    text_metrics_in(Face::Semibold, text, size)
}

/// One letter of an arc: its center's angle (degrees clockwise from the
/// top), its rotation and its shift along the baseline.
struct Placed {
    ch: char,
    angle: f32,
    rotation: f32,
    shift: f32,
}

/// `initCircularTextAdd`: the luma both texts add, per pixel.
fn circular_text(scale: f32) -> Vec<u8> {
    let mut out = vec![0u8; SIDE_U * SIDE_U];
    let Ok(face) = ttf_parser::Face::parse(FONT, 0) else {
        return out;
    };
    let Some(mut pixmap) = Pixmap::new(SIDE, SIDE) else {
        return out;
    };
    let px = (FONT_SIZE * scale - 0.01).round().max(1.);
    let units = px / f32::from(face.units_per_em());
    let advance = |ch: char| {
        face.glyph_index(ch)
            .and_then(|g| face.glyph_hor_advance(g))
            .map_or(0., |a| (f32::from(a) * units).round())
    };
    let ascent = (f32::from(face.ascender()) * units).round();
    let radius = SIDE as f32 / 2. + TEXT_RADIUS_ADD;

    // tdesktop's: letters spread evenly over the arc, from its end back
    // (`reverseDirection`), standing on the circle's outside.
    let telegram: Vec<char> = "TELEGRAM".chars().collect();
    let (start, end) = TELEGRAM_ARC;
    let last = telegram.len() - 1;
    let mut placed: Vec<Placed> = telegram
        .iter()
        .enumerate()
        .map(|(i, &ch)| {
            let ratio = 1. - i as f32 / last as f32;
            let angle = start + ratio * (end - start);
            Placed {
                ch,
                angle,
                rotation: angle - 180.,
                shift: if i == last { 2. } else { 0. },
            }
        })
        .collect();

    // Ours: upright at the top right, spaced by the letters' widths.
    let naomi: Vec<char> = "NAOMIRUST".chars().collect();
    let widths: Vec<f32> = naomi.iter().map(|&c| advance(c) + NAOMI_TRACKING).collect();
    let total: f32 = widths.iter().sum::<f32>() - NAOMI_TRACKING;
    let mut along = -total / 2.;
    for (&ch, w) in naomi.iter().zip(&widths) {
        let middle = along + (w - NAOMI_TRACKING) / 2.;
        let angle = NAOMI_MIDDLE + middle / radius * 180. / std::f32::consts::PI;
        placed.push(Placed {
            ch,
            angle,
            rotation: angle,
            shift: 0.,
        });
        along += w;
    }

    let mut paint = Paint::default();
    paint.set_color_rgba8(255, 255, 255, 255);
    paint.anti_alias = true;
    let half = SIDE as f32 / 2.;
    for p in placed {
        let Some(glyph) = face.glyph_index(p.ch) else {
            continue;
        };
        let mut outline = Outline(PathBuilder::new());
        if face.outline_glyph(glyph, &mut outline).is_none() {
            continue;
        }
        let Some(path) = outline.0.finish() else {
            continue;
        };
        // `CircularTextImage`: the angle from the top, `drawText` at
        // `(-advance / 2 + offset, ascent / 2)` in whole pixels.
        let rad = (p.angle - 90.).to_radians();
        let (x, y) = (radius * rad.cos(), radius * rad.sin());
        let left = (-(advance(p.ch) as i32) / 2) as f32 + p.shift;
        let baseline = ((ascent as i32) / 2) as f32;
        let transform = Transform::from_translate(half + x, half + y)
            .pre_rotate(p.rotation)
            .pre_translate(left, baseline)
            .pre_scale(units, -units);
        pixmap.fill_path(&path, &paint, FillRule::Winding, transform, None);
    }
    for (o, p) in out.iter_mut().zip(pixmap.pixels()) {
        *o = (u32::from(p.alpha()) * TEXT_OPAQUE / 255) as u8;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_frames_are_whole() {
        for frame in round_logo::FRAMES.iter() {
            let total: usize = frame.iter().map(|&(c, _)| usize::from(c)).sum();
            assert_eq!(total, round_logo::SIZE * round_logo::SIZE);
        }
    }

    #[test]
    fn corners_darken_and_the_middle_stays() {
        let mut overlay = Overlay::new(1.);
        let mut frame = vec![200u8; SIDE_U * SIDE_U * 4];
        overlay.apply(&mut frame);
        let at = |x: usize, y: usize| frame[(y * SIDE_U + x) * 4];
        assert_eq!(at(200, 200), 200);
        assert_eq!(at(2, 2), 20);
        // Both texts are there.
        assert!(overlay.text.iter().filter(|&&a| a > 0).count() > 200);
        let top_right = (0..120)
            .flat_map(|y| (280..400).map(move |x| (x, y)))
            .filter(|&(x, y)| overlay.text[y * SIDE_U + x] > 0)
            .count();
        let bottom_right = (280..400)
            .flat_map(|y| (280..400).map(move |x| (x, y)))
            .filter(|&(x, y)| overlay.text[y * SIDE_U + x] > 0)
            .count();
        assert!(top_right > 100 && bottom_right > 100);
    }

    /// Writes a sample frame for eyes (`ROUND_OVERLAY_PNG=path`).
    #[test]
    #[ignore]
    fn sample_png() {
        let Ok(path) = std::env::var("ROUND_OVERLAY_PNG") else {
            return;
        };
        let mut overlay = Overlay::new(1.25);
        let mut frame = vec![0u8; SIDE_U * SIDE_U * 4];
        for y in 0..SIDE_U {
            for x in 0..SIDE_U {
                let o = (y * SIDE_U + x) * 4;
                frame[o] = (120 + x / 4) as u8;
                frame[o + 1] = (140 + y / 5) as u8;
                frame[o + 2] = 200;
                frame[o + 3] = 255;
            }
        }
        for _ in 0..14 {
            overlay.apply(&mut frame.clone());
        }
        overlay.apply(&mut frame);
        let rgba: Vec<u8> = frame
            .chunks(4)
            .flat_map(|p| [p[2], p[1], p[0], 255])
            .collect();
        image::save_buffer(&path, &rgba, SIDE, SIDE, image::ColorType::Rgba8).unwrap();
    }
}
