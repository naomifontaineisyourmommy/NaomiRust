//! Formulas (`iv/markdown/iv_markdown_microtex.cpp`, `tmath_replay.cpp`): TeX
//! is laid out by `tmath`, tdesktop's port of MicroTeX, at 64 times its size, so
//! that the rounding inside of it doesn't show; the calls it makes are drawn
//! with tiny-skia, the glyphs as outlines.

mod fonts;

use std::panic::{AssertUnwindSafe, catch_unwind};

use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};
use tmath::draw::{Op, TextFont};
use ttf_parser::Face;

/// `kFormulaExactMetricScale`.
const METRIC: f32 = 64.;
/// `kMaxFormulaTexLength`.
const MAX_TEX: usize = 32 * 1024;
/// `TMATH`'s style bits.
const BOLD: i32 = 1;
const ITALIC: i32 = 2;

/// A formula laid out for one text size.
#[derive(Clone, Debug)]
pub struct Formula {
    /// Whole pixels of the size it was laid out for.
    pub width: u32,
    pub height: u32,
    /// How much of `height` is over the baseline.
    pub ascent: u32,
    /// The ink without the empty space around it, for a line of text: over the
    /// baseline and under it.
    pub ink: (u32, u32),
    ops: Vec<Op>,
}

/// `RewriteFullWidthEnvironments`: the outer environments take the whole width
/// they are given, the inner ones make the same rows as wide as they are.
fn rewrite_environments(tex: &str) -> String {
    let mut out = tex.to_string();
    if !out.contains("\\begin{") {
        return out;
    }
    for (from, to) in [
        ("align*", "aligned"),
        ("align", "aligned"),
        ("flalign*", "aligned"),
        ("flalign", "aligned"),
        ("alignat*", "alignedat"),
        ("alignat", "alignedat"),
        ("gather*", "gathered"),
        ("gather", "gathered"),
        ("multline*", "gathered"),
        ("multline", "gathered"),
        ("equation*", "gathered"),
        ("equation", "gathered"),
    ] {
        for part in ["begin", "end"] {
            let own = format!("\\{part}{{{from}}}");
            out = out.replace(&own, &format!("\\{part}{{{to}}}"));
        }
    }
    out
}

struct Measure;

impl tmath::boxes::Measure for Measure {
    /// `QFontMetricsF::boundingRect`: the advances, the font's height.
    fn measure(&mut self, font: &TextFont, text: &[u16]) -> tmath::draw::Rect {
        let face = fonts::text(font.style & BOLD != 0);
        let scale = font.size() / f32::from(face.units_per_em());
        let width: f32 = (String::from_utf16_lossy(text).chars())
            .map(|c| advance(face, c) * scale)
            .sum();
        let ascent = f32::from(face.ascender()) * scale;
        tmath::draw::Rect {
            x: 0.,
            y: -ascent,
            w: width,
            h: ascent - f32::from(face.descender()) * scale,
        }
    }
}

fn advance(face: &Face, c: char) -> f32 {
    let glyph = face.glyph_index(c).unwrap_or_default();
    f32::from(face.glyph_hor_advance(glyph).unwrap_or_default())
}

/// Lays `tex` out for a text of `size` pixels; a formula wider or taller than
/// `cap` is refused, as one with an error is. `display`: on a line of its own.
pub fn layout(tex: &str, size: f32, display: bool, cap: (u32, u32)) -> Option<Formula> {
    let tex = tex.trim();
    if tex.is_empty() || tex.encode_utf16().count() > MAX_TEX || size <= 0. {
        return None;
    }
    let mut source = rewrite_environments(tex);
    if display {
        source.insert_str(0, "\\displaystyle ");
    }
    let source: Vec<u16> = source.encode_utf16().collect();
    let size = size * METRIC;
    let laid = catch_unwind(AssertUnwindSafe(|| {
        let width = (cap.0 as f32 * METRIC) as i32;
        let white = 0xFFFF_FFFF;
        let laid = tmath::layout(&source, width, size, size * 0.25, white, &mut Measure).ok()?;
        let insets = laid.render.insets;
        Some((
            (laid.width(), laid.height(), laid.baseline()),
            (insets.top, insets.bottom),
            laid.draw(),
        ))
    }));
    let ((width, height, baseline), insets, ops) = laid.ok().flatten()?;
    // An error inside of an argument leaves nothing (`empty-render`).
    if width <= 0 || height <= 0 || (width <= 1 && height <= 1) {
        return None;
    }
    let up = |v: i32| (v.max(0) as f32 / METRIC).ceil() as u32;
    let ascent = ((baseline * height as f32).round() as i32).clamp(0, height);
    let descent = height - ascent;
    // `InlineFormulaGeometryFrom`.
    let top = insets.0.clamp(0, ascent);
    let bottom = insets.1.clamp(0, descent);
    let (width, whole) = (up(width), up(height));
    if width > cap.0 || whole > cap.1 {
        return None;
    }
    Some(Formula {
        width,
        height: whole,
        ascent: up(ascent).min(whole),
        ink: (up(ascent - top), up(descent - bottom)),
        ops,
    })
}

struct Outline {
    path: PathBuilder,
    /// From the font's units to the text's, `y` down.
    scale: f32,
    at: (f32, f32),
    /// `QFont::setItalic` of an upright font.
    slant: f32,
}

impl Outline {
    fn to(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.at.0 + (x + y * self.slant) * self.scale,
            self.at.1 - y * self.scale,
        )
    }
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.to(x, y);
        self.path.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.to(x, y);
        self.path.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ((x1, y1), (x, y)) = (self.to(x1, y1), self.to(x, y));
        self.path.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let ((x1, y1), (x2, y2), (x, y)) = (self.to(x1, y1), self.to(x2, y2), self.to(x, y));
        self.path.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.path.close();
    }
}

fn outline(face: &Face, text: &str, size: f32, at: (f32, f32), italic: bool) -> Option<Path> {
    let mut out = Outline {
        path: PathBuilder::new(),
        scale: size / f32::from(face.units_per_em()),
        at,
        slant: if italic { 0.2 } else { 0. },
    };
    for c in text.chars() {
        // Symbol fonts keep their characters in a private area.
        let symbol = char::from_u32(0xF000 + u32::from(c)).filter(|_| u32::from(c) < 0x100);
        let glyph = (face.glyph_index(c)).or_else(|| face.glyph_index(symbol?))?;
        face.outline_glyph(glyph, &mut out);
        out.at.0 += f32::from(face.glyph_hor_advance(glyph).unwrap_or_default()) * out.scale;
    }
    out.path.finish()
}

fn round_rect(x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32) -> Option<Path> {
    // A quarter of a circle as a cubic curve.
    const K: f32 = 0.552_284_8;
    let (rx, ry) = (rx.clamp(0., w / 2.), ry.clamp(0., h / 2.));
    let (kx, ky) = (rx * (1. - K), ry * (1. - K));
    let (r, b) = (x + w, y + h);
    let mut p = PathBuilder::new();
    p.move_to(x + rx, y);
    p.line_to(r - rx, y);
    p.cubic_to(r - kx, y, r, y + ky, r, y + ry);
    p.line_to(r, b - ry);
    p.cubic_to(r, b - ky, r - kx, b, r - rx, b);
    p.line_to(x + rx, b);
    p.cubic_to(x + kx, b, x, b - ky, x, b - ry);
    p.line_to(x, y + ry);
    p.cubic_to(x, y + ky, x + kx, y, x + rx, y);
    p.close();
    p.finish()
}

impl Formula {
    /// The formula's image in `rgba`. As in tdesktop everything has the text's
    /// color (`style::colorizeImage`), only what is transparent stays so.
    pub fn draw(&self, [r, g, b, a]: [u8; 4]) -> Option<Pixmap> {
        let mut out = Pixmap::new(self.width.max(1), self.height.max(1))?;
        let start = Transform::from_scale(1. / METRIC, 1. / METRIC);
        let mut at = start;
        let mut stroke = Stroke::default();
        let mut font: Option<&Face> = None;
        let mut alpha = 255_u32;
        for op in &self.ops {
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color_rgba8(r, g, b, (u32::from(a) * alpha / 255) as u8);
            let mut fill = |path: Option<Path>, at: Transform| {
                if let Some(path) = path {
                    out.fill_path(&path, &paint, FillRule::Winding, at, None);
                }
            };
            match op {
                Op::SetColor(c) => alpha = c >> 24,
                Op::SetStroke(s) => {
                    stroke = Stroke {
                        width: s.line_width,
                        miter_limit: s.miter_limit.max(1.),
                        line_cap: match s.cap {
                            tmath::draw::CAP_ROUND => LineCap::Round,
                            2 => LineCap::Square,
                            _ => LineCap::Butt,
                        },
                        line_join: match s.join {
                            tmath::draw::JOIN_BEVEL => LineJoin::Bevel,
                            tmath::draw::JOIN_ROUND => LineJoin::Round,
                            _ => LineJoin::Miter,
                        },
                        dash: None,
                    };
                }
                Op::SetStrokeWidth(w) => stroke.width = *w,
                Op::SetFont(id) => font = fonts::tex(*id),
                Op::Translate(x, y) => at = at.pre_translate(*x, *y),
                Op::Scale(x, y) => at = at.pre_scale(*x, *y),
                Op::Rotate(angle) => at = at.pre_concat(Transform::from_rotate(angle.to_degrees())),
                Op::RotateAt(angle, x, y) => {
                    let turn = Transform::from_rotate_at(angle.to_degrees(), *x, *y);
                    at = at.pre_concat(turn);
                }
                Op::Reset => at = start,
                Op::DrawChar(c, x, y) => {
                    if let (Some(font), Some(c)) = (font, char::from_u32(u32::from(*c))) {
                        let text = c.encode_utf8(&mut [0; 4]).to_string();
                        fill(outline(font, &text, 1., (*x, *y), false), at);
                    }
                }
                Op::DrawText(text, x, y) => {
                    let text = String::from_utf16_lossy(text);
                    let (font, size) = font.map_or((fonts::text(false), 20.), |f| (f, 1.));
                    fill(outline(font, &text, size, (*x, *y), false), at);
                }
                Op::Layout(font, text, x, y) => {
                    let face = fonts::text(font.style & BOLD != 0);
                    let text = String::from_utf16_lossy(text);
                    let italic = font.style & ITALIC != 0;
                    fill(outline(face, &text, font.size(), (*x, *y), italic), at);
                }
                Op::FillRect(x, y, w, h) => {
                    fill(
                        Rect::from_xywh(*x, *y, *w, *h).map(PathBuilder::from_rect),
                        at,
                    );
                }
                Op::FillRoundRect(x, y, w, h, rx, ry) => {
                    fill(round_rect(*x, *y, *w, *h, *rx, *ry), at);
                }
                Op::DrawLine(..) | Op::DrawRect(..) | Op::DrawRoundRect(..) => {
                    let path = match op {
                        Op::DrawLine(x1, y1, x2, y2) => {
                            let mut p = PathBuilder::new();
                            p.move_to(*x1, *y1);
                            p.line_to(*x2, *y2);
                            p.finish()
                        }
                        Op::DrawRect(x, y, w, h) => {
                            Rect::from_xywh(*x, *y, *w, *h).map(PathBuilder::from_rect)
                        }
                        Op::DrawRoundRect(x, y, w, h, rx, ry) => {
                            round_rect(*x, *y, *w, *h, *rx, *ry)
                        }
                        _ => None,
                    };
                    if let Some(path) = path {
                        out.stroke_path(&path, &paint, &stroke, at, None);
                    }
                }
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAP: (u32, u32) = (1600, 1200);

    fn ink(pixmap: &Pixmap) -> usize {
        pixmap.pixels().iter().filter(|p| p.alpha() > 128).count()
    }

    #[test]
    fn formulas_are_laid_out_and_drawn() {
        for tex in [
            "x",
            "E = mc^2",
            r"\frac{a}{b} + \sqrt{x^2 + 1}",
            r"\sum_{i=1}^{n} i = \frac{n(n+1)}{2}",
            r"\begin{align} a &= b \\ c &= d \end{align}",
            r"\int_0^\infty e^{-x^2}\,dx \leq \mathbb{R} \cup \mathcal{L}",
            r"\text{when } x > 0",
        ] {
            let f = layout(tex, 32., true, CAP).unwrap_or_else(|| panic!("{tex}"));
            assert!(f.ascent <= f.height, "{tex}");
            let image = f.draw([255; 4]).unwrap();
            assert!(ink(&image) > 40, "{tex}: {}", ink(&image));
        }
    }

    #[test]
    fn what_is_broken_is_refused() {
        assert!(layout("", 16., true, CAP).is_none());
        assert!(layout(r"\frac{a}{", 16., true, CAP).is_none());
        let long = "x + ".repeat(2000) + "x";
        assert!(layout(&long, 16., true, CAP).is_none());
    }

    /// `FORMULA_PNG=<dir>`: the formulas as pictures, to look at.
    #[test]
    #[ignore]
    fn sample_png() {
        let Ok(dir) = std::env::var("FORMULA_PNG") else {
            return;
        };
        let samples = [
            r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a} + \sum_{i=1}^{n} \left( x_i \right)^2",
            r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}, \quad \mathbb{R} \cup \mathcal{L} \cap \mathfrak{g}",
            r"A = \begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}, \; f(x) = \begin{cases} x & \text{when } x > 0 \\ 0 & \text{иначе} \end{cases}",
            r"\boxed{\hat{x} \cdot \vec{y}} \rightarrow \overbrace{a+b}^{c} \; \rotatebox{30}{z} \; \cancel{q}",
        ];
        for (k, tex) in samples.iter().enumerate() {
            let f = layout(tex, 40., true, CAP).unwrap_or_else(|| panic!("{tex}"));
            let ink = f.draw([0, 0, 0, 255]).unwrap();
            let mut page = Pixmap::new(f.width, f.height).unwrap();
            page.fill(tiny_skia::Color::WHITE);
            page.draw_pixmap(
                0,
                0,
                ink.as_ref(),
                &Default::default(),
                Transform::identity(),
                None,
            );
            page.save_png(format!("{dir}/f{k}.png")).unwrap();
        }
    }
}
