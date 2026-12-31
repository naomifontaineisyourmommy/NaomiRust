//! The colors of the QR code by its backdrop (`ComputePeerQrColors`), counted in
//! OKLab (`ui/color_contrast.cpp`).

const INK_CONTRAST: f64 = 4.4;
const FOREGROUND_CONTRAST: f64 = 4.5;
const DARK_INK_GLASS: f64 = 0.35;
const WHITE_GLYPH_GLASS: f64 = 0.12;
const WHITE_GLYPH_CONTRAST: f64 = 3.;
/// `kDarkEdgeFrom`, `kDarkEdgeTill`: contrasts of the edge with white.
const DARK_EDGE: (f64, f64) = (7., 11.);
const DARK_INK_CONTRAST: f64 = 2.3;
const WHITE: u32 = 0xff_ffff;

#[derive(Clone, Copy)]
struct Lab {
    l: f64,
    a: f64,
    b: f64,
}

impl Lab {
    fn chroma(self) -> f64 {
        self.a.hypot(self.b)
    }

    /// Radians.
    fn hue(self) -> f64 {
        self.b.atan2(self.a)
    }
}

fn channels(rgb: u32) -> [f64; 3] {
    [16u32, 8, 0].map(|s| f64::from((rgb >> s) & 0xff) / 255.)
}

fn to_linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(v: f64) -> u32 {
    let v = v.clamp(0., 1.);
    let v = if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    };
    (v * 255.).round() as u32
}

fn lab(rgb: u32) -> Lab {
    let [r, g, b] = channels(rgb).map(to_linear);
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    Lab {
        l: 0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        a: 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        b: 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    }
}

fn linear(lightness: f64, chroma: f64, hue: f64) -> [f64; 3] {
    let (a, b) = (chroma * hue.cos(), chroma * hue.sin());
    let l = (lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m = (lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s = (lightness - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
    ]
}

/// `FromLch`: the chroma goes down until the color can be shown.
fn from_lch(lightness: f64, chroma: f64, hue: f64) -> u32 {
    let shown = |chroma: f64| {
        linear(lightness, chroma, hue)
            .iter()
            .all(|v| (-1e-4..=1. + 1e-4).contains(v))
    };
    let mut chroma = chroma;
    if !shown(chroma) {
        let (mut low, mut high) = (0., chroma);
        for _ in 0..30 {
            let middle = (low + high) / 2.;
            if shown(middle) {
                low = middle;
            } else {
                high = middle;
            }
        }
        chroma = low;
    }
    let [r, g, b] = linear(lightness, chroma, hue).map(from_linear);
    r << 16 | g << 8 | b
}

fn contrast(a: u32, b: u32) -> f64 {
    let luminance = |c: u32| {
        let [r, g, b] = channels(c).map(|v| {
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        r * 0.2126 + g * 0.7152 + b * 0.0722
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The lightest color of the hue that is read on `against`.
fn solve(hue: f64, chroma: f64, against: u32, wanted: f64) -> u32 {
    let (mut from, mut till) = (0., lab(against).l);
    for _ in 0..24 {
        let middle = (from + till) / 2.;
        if contrast(from_lch(middle, chroma, hue), against) >= wanted {
            from = middle;
        } else {
            till = middle;
        }
    }
    from_lch(from, chroma, hue)
}

pub(super) fn mix_lab(a: u32, b: u32, t: f64) -> u32 {
    let (a, b) = (lab(a), lab(b));
    let of = |a: f64, b: f64| a + (b - a) * t;
    let mixed = Lab {
        l: of(a.l, b.l),
        a: of(a.a, b.a),
        b: of(a.b, b.b),
    };
    from_lch(mixed.l, mixed.chroma(), mixed.hue())
}

fn mix_rgb(a: u32, b: u32, t: f64) -> u32 {
    let (a, b) = (channels(a), channels(b));
    (0..3).fold(0, |out, i| {
        out << 8 | ((a[i] + (b[i] - a[i]) * t) * 255.).round() as u32
    })
}

fn ink_chroma(chroma: f64) -> f64 {
    (chroma * 1.25 + 0.02).min(0.2)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Colors {
    /// The code and the name.
    pub ink: u32,
    /// Glyphs of the buttons.
    pub foreground: u32,
    /// The white under them is so opaque, percent.
    pub glass: u32,
}

/// `BackdropInk`.
fn ink(center: u32, edge: u32) -> u32 {
    let own = lab(edge);
    let shipped = solve(own.hue(), ink_chroma(own.chroma()), WHITE, INK_CONTRAST);
    let (from, till) = DARK_EDGE;
    let darkness = ((contrast(edge, WHITE) - from) / (till - from)).clamp(0., 1.);
    if darkness <= 0. {
        return shipped;
    }
    let shade = solve(own.hue(), own.chroma(), center, DARK_INK_CONTRAST);
    if contrast(shade, WHITE) <= contrast(shipped, WHITE) {
        shipped
    } else if darkness >= 1. {
        shade
    } else {
        mix_lab(shipped, shade, darkness)
    }
}

pub(super) fn colors(center: u32, edge: u32) -> Colors {
    let own = lab(edge);
    let reference = mix_lab(center, edge, 0.5);
    let darkest = [center, reference, edge]
        .into_iter()
        .max_by(|a, b| contrast(*a, WHITE).total_cmp(&contrast(*b, WHITE)))
        .unwrap_or(edge);
    let chroma = ink_chroma(own.chroma());
    let dark = solve(own.hue(), chroma, darkest, FOREGROUND_CONTRAST);
    let glass = |alpha| mix_rgb(reference, WHITE, alpha);
    let white = contrast(WHITE, glass(WHITE_GLYPH_GLASS));
    let white_glyphs =
        white >= WHITE_GLYPH_CONTRAST || white >= contrast(dark, glass(DARK_INK_GLASS));
    Colors {
        ink: ink(center, edge),
        foreground: if white_glyphs { WHITE } else { dark },
        glass: if white_glyphs { 12 } else { 35 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_go_there_and_back() {
        for color in [0x4a_b8_c9, 0xff_ff_ff, 0x0e_0f_0f, 0xff_d0_10] {
            assert_eq!(mix_lab(color, color, 0.5), color, "{color:x}");
        }
    }

    #[test]
    fn ink_is_read_on_white() {
        let backdrops = [
            (0x5f_c8_d0, 0x4a_b8_c9),
            (0x36_37_38, 0x0e_0f_0f),
            (0xff_e0_60, 0xff_d0_10),
        ];
        for (center, edge) in backdrops {
            let ink = colors(center, edge).ink;
            assert!(contrast(ink, WHITE) >= INK_CONTRAST - 0.1, "{ink:x}");
        }
        // The hue stays: a blue-green one.
        let [r, g, b] = channels(colors(0x5f_c8_d0, 0x4a_b8_c9).ink);
        assert!(b > g && g > r);
    }

    #[test]
    fn buttons_of_a_light_backdrop_are_dark() {
        assert_eq!(colors(0x36_37_38, 0x0e_0f_0f).foreground, WHITE);
        let light = colors(0xf0_f4_f0, 0xd8_e8_d8);
        assert_ne!(light.foreground, WHITE);
        assert_eq!(light.glass, 35);
    }
}
