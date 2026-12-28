//! Chat background. The night theme has a solid one; the day theme uses tdesktop's
//! default wallpaper: a four-color "freeform" gradient (ported from lib_ui's
//! `GenerateSmallComplexGradient`) with the doodle pattern (`background.tgv`) over it.

use std::sync::{Arc, LazyLock, Mutex};

use gpui::{Img, ObjectFit, RenderImage, img, prelude::*, relative};
use tdr_theme::Color;

/// lib_ui renders the gradient at 64x64 and scales it smoothly to the chat size.
const SIZE: u32 = 64;
/// Edge pixels repeated around the image. GPUI samples atlas images with linear
/// filtering, so the outer half pixel of a stretched image blends with its
/// transparent atlas surroundings: a grey frame tens of pixels wide. The border is
/// drawn outside the parent (which clips it).
const PAD: u32 = 2;

static DEFAULT_GRADIENT: LazyLock<Arc<RenderImage>> =
    LazyLock::new(|| Arc::new(gradient_image(&tdr_theme::DEFAULT_WALLPAPER_COLORS)));

/// The default wallpaper's gradient, stretched over its parent (which must clip:
/// the repeated border lies outside it).
pub fn default_gradient() -> Img {
    let pad = PAD as f32 / SIZE as f32;
    img(DEFAULT_GRADIENT.clone())
        .absolute()
        .top(relative(-pad))
        .left(relative(-pad))
        .w(relative(1. + 2. * pad))
        .h(relative(1. + 2. * pad))
        .object_fit(ObjectFit::Fill)
}

fn gradient_image(colors: &[Color]) -> RenderImage {
    let rgb = gradient_rgb(colors, 0, 1.);
    let full = SIZE + 2 * PAD;
    let mut buffer = image::RgbaImage::new(full, full);
    for (x, y, px) in buffer.enumerate_pixels_mut() {
        let sx = x.saturating_sub(PAD).min(SIZE - 1);
        let sy = y.saturating_sub(PAD).min(SIZE - 1);
        let [r, g, b] = rgb[(sy * SIZE + sx) as usize];
        px.0 = [b, g, r, 255]; // GPUI wants BGRA
    }
    RenderImage::new(smallvec::smallvec![image::Frame::new(buffer)])
}

/// `GenerateSmallComplexGradient`: four color points moved along a swirl; every pixel
/// is the inverse-distance (4th power) weighted mix of the colors. Row-major RGB.
pub fn gradient_rgb(colors: &[Color], rotation: i32, progress: f32) -> Vec<[u8; 3]> {
    const POSITIONS: [(f32, f32); 8] = [
        (0.80, 0.10),
        (0.60, 0.20),
        (0.35, 0.25),
        (0.25, 0.60),
        (0.20, 0.90),
        (0.40, 0.80),
        (0.65, 0.75),
        (0.75, 0.40),
    ];
    let for_phase = |phase: usize| -> [(f32, f32); 4] {
        std::array::from_fn(|i| {
            let (x, y) = POSITIONS[(phase + i * 2) % 8];
            (x, 1. - y)
        })
    };
    let phase = (rotation.clamp(0, 315) / 45) as usize;
    let previous = for_phase((phase + 1) % 8);
    let current = for_phase(phase);
    let points: Vec<(f32, f32)> = (0..colors.len().min(4))
        .map(|i| {
            (
                previous[i].0 + (current[i].0 - previous[i].0) * progress,
                previous[i].1 + (current[i].1 - previous[i].1) * progress,
            )
        })
        .collect();
    let rgb: Vec<[f32; 3]> = colors
        .iter()
        .map(|c| {
            let v = c.rgba();
            [
                (v >> 24) as u8 as f32,
                (v >> 16) as u8 as f32,
                (v >> 8) as u8 as f32,
            ]
        })
        .collect();

    let mut out = Vec::with_capacity((SIZE * SIZE) as usize);
    let inv = 1. / SIZE as f32;
    for y in 0..SIZE {
        let cy = y as f32 * inv - 0.5;
        for x in 0..SIZE {
            let cx = x as f32 * inv - 0.5;
            let center = (cx * cx + cy * cy).sqrt();
            let swirl = 0.35 * center;
            let theta = swirl * swirl * 0.8 * 8.0;
            let (sin, cos) = theta.sin_cos();
            let px = (0.5 + cx * cos - cy * sin).clamp(0., 1.);
            let py = (0.5 + cx * sin + cy * cos).clamp(0., 1.);

            let mut sum = 0.;
            let mut acc = [0f32; 3];
            for (point, color) in points.iter().zip(&rgb) {
                let (dx, dy) = (px - point.0, py - point.1);
                let distance = (0.9 - (dx * dx + dy * dy).sqrt()).max(0.);
                let fourth = distance.powi(4);
                sum += fourth;
                for c in 0..3 {
                    acc[c] += fourth * color[c];
                }
            }
            out.push(acc.map(|v| (v / sum) as u8));
        }
    }
    out
}

/// The default wallpaper's pattern: a gzipped SVG (`art/background.tgv`).
const PATTERN_SVG: &[u8] = include_bytes!("../../../assets/tdesktop-art/background.tgv");
/// The default pattern's SVG (the demo's chat background uses it).
pub const DEFAULT_PATTERN: &[u8] = PATTERN_SVG;
/// `WallPaper::ConstructDefault`: intensity 50, drawn as `patternOpacity` 0.5.
const PATTERN_OPACITY: f32 = 0.5;

static PATTERN: LazyLock<Option<resvg::usvg::Tree>> = LazyLock::new(|| {
    resvg::usvg::Tree::from_data(PATTERN_SVG, &resvg::usvg::Options::default())
        .map_err(|e| tracing::error!("wallpaper pattern: {e}"))
        .ok()
});

/// A rasterized pattern tile: height, width, alpha per pixel.
type Tile = (u32, u32, Arc<Vec<u8>>);

/// The last rasterized pattern tile.
static TILE: Mutex<Option<Tile>> = Mutex::new(None);

/// The pattern scaled to `height` pixels (its aspect kept), as coverage.
fn pattern_tile(height: u32) -> Option<(u32, Arc<Vec<u8>>)> {
    if let Some((h, w, alpha)) = &*TILE.lock().unwrap()
        && *h == height
    {
        return Some((*w, alpha.clone()));
    }
    let tree = PATTERN.as_ref()?;
    let size = tree.size();
    let scale = height as f32 / size.height();
    let width = ((size.width() * scale).round() as u32).max(1);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let alpha: Arc<Vec<u8>> = Arc::new(pixmap.pixels().iter().map(|p| p.alpha()).collect());
    *TILE.lock().unwrap() = Some((height, width, alpha.clone()));
    Some((width, alpha))
}

/// The whole day background for a chat area of `width` x `height` device pixels, as
/// tdesktop's `CacheBackgroundByRequest` makes it: the gradient stretched over the
/// area, then the pattern scaled to the area's height and tiled from the center (an
/// odd number of tiles), blended with `SoftLight` at the pattern opacity.
pub fn day_background(width: u32, height: u32) -> RenderImage {
    let (width, height) = (width.max(1), height.max(1));
    let rgb = gradient_rgb(&tdr_theme::DEFAULT_WALLPAPER_COLORS, 0, 1.);
    let mut small = image::RgbImage::new(SIZE, SIZE);
    for (px, c) in small.pixels_mut().zip(rgb) {
        px.0 = c;
    }
    let gradient =
        image::imageops::resize(&small, width, height, image::imageops::FilterType::Triangle);
    let mut out = image::RgbaImage::new(width, height);
    let tile = pattern_tile(height);
    let (tile_w, xshift) = match &tile {
        Some((w, _)) => {
            let cx = width.div_ceil(*w);
            let cols = (cx / 2) * 2 + 1;
            (*w as i64, (width as i64 - cols as i64 * *w as i64) / 2)
        }
        None => (1, 0),
    };
    for (x, y, px) in out.enumerate_pixels_mut() {
        let [r, g, b] = gradient.get_pixel(x, y).0;
        let a = tile.as_ref().map_or(0., |(_, alpha)| {
            let tx = (x as i64 - xshift).rem_euclid(tile_w) as usize;
            alpha[y as usize * tile_w as usize + tx] as f32 / 255. * PATTERN_OPACITY
        });
        // Qt's `soft_light_op` for a black source of alpha `a` over an opaque
        // destination: D * (1 - a * (1 - D)).
        let blend = |d: u8| {
            let d = d as f32 / 255.;
            ((d * (1. - a * (1. - d))) * 255.).round() as u8
        };
        px.0 = [blend(b), blend(g), blend(r), 255]; // GPUI wants BGRA
    }
    RenderImage::new(smallvec::smallvec![image::Frame::new(out)])
}

/// A chat's own background as it came (`Data::WallPaper`): its colors as
/// `0xRRGGBB`, the gradient's rotation, the pattern's intensity, and its file
/// (the pattern's SVG or a picture).
#[derive(Debug, PartialEq)]
pub struct ChatWallpaper {
    pub colors: Vec<u32>,
    pub rotation: i32,
    pub intensity: i32,
    pub pattern: Option<Vec<u8>>,
    pub picture: Option<Vec<u8>>,
    pub blur: bool,
}

/// `Ui::GenerateGradient` (two colors along `rotation`), the freeform gradient
/// (three or four), or one color, at `width` x `height`.
fn colors_image(colors: &[u32], rotation: i32, width: u32, height: u32) -> image::RgbImage {
    let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    match colors {
        [] => image::RgbImage::from_pixel(width, height, image::Rgb([0, 0, 0])),
        [one] => image::RgbImage::from_pixel(width, height, image::Rgb(rgb(*one))),
        [a, b] => {
            let (a, b) = (rgb(*a), rgb(*b));
            let angle = (rotation as f32).to_radians();
            let (sin, cos) = angle.sin_cos();
            image::RgbImage::from_fn(width, height, |x, y| {
                // From the top (rotation 0) toward `rotation` clockwise.
                let nx = x as f32 / width.max(1) as f32 - 0.5;
                let ny = y as f32 / height.max(1) as f32 - 0.5;
                let t = (nx * sin + ny * cos + 0.5).clamp(0., 1.);
                image::Rgb(std::array::from_fn(|i| {
                    (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8
                }))
            })
        }
        many => {
            let colors: Vec<Color> = many.iter().map(|c| Color(c << 8 | 0xff)).collect();
            let rgb = gradient_rgb(&colors, rotation, 1.);
            let mut small = image::RgbImage::new(SIZE, SIZE);
            for (px, c) in small.pixels_mut().zip(rgb) {
                px.0 = c;
            }
            image::imageops::resize(&small, width, height, image::imageops::FilterType::Triangle)
        }
    }
}

/// `kMaxSize` of a blurred background.
const BLUR_SIDE: f32 = 900.;

/// A chat's own background for `width` x `height` device pixels
/// (`CacheBackgroundByRequest`): a picture covering the area (blurred when
/// asked), or its colors with the pattern tiled over them at its intensity
/// (a negative one shows the colors through the pattern on black). In the dark
/// theme a picture is dimmed by its intensity (`darkModeDimming`).
pub fn render_chat(w: &ChatWallpaper, dark: bool, width: u32, height: u32) -> RenderImage {
    let (width, height) = (width.max(1), height.max(1));
    let to_bgra = |rgb: &image::RgbImage| {
        let mut out = image::RgbaImage::new(rgb.width(), rgb.height());
        for (o, i) in out.pixels_mut().zip(rgb.pixels()) {
            o.0 = [i.0[2], i.0[1], i.0[0], 255];
        }
        out
    };
    if let Some(bytes) = &w.picture
        && let Ok(picture) = image::load_from_memory(bytes)
    {
        let mut picture = picture.to_rgb8();
        if w.blur {
            // `PrepareBlurredBackground`: shrunk to 900 px, then blurred by 24.
            let (pw, ph) = picture.dimensions();
            let k = BLUR_SIDE / pw.max(ph).max(1) as f32;
            if k < 1. {
                let side = |v: u32| ((v as f32 * k).round() as u32).max(1);
                picture = image::imageops::resize(
                    &picture,
                    side(pw),
                    side(ph),
                    image::imageops::FilterType::Triangle,
                );
            }
            picture = image::imageops::fast_blur(&picture, 12.);
        }
        if dark {
            let keep = 1. - w.intensity.clamp(0, 100) as f32 / 100.;
            for v in picture.iter_mut() {
                *v = (*v as f32 * keep).round() as u8;
            }
        }
        let (pw, ph) = (
            picture.width().max(1) as f32,
            picture.height().max(1) as f32,
        );
        let k = (width as f32 / pw).max(height as f32 / ph);
        let (sw, sh) = ((pw * k).ceil() as u32, (ph * k).ceil() as u32);
        let scaled =
            image::imageops::resize(&picture, sw, sh, image::imageops::FilterType::Triangle);
        let cut =
            image::imageops::crop_imm(&scaled, (sw - width) / 2, (sh - height) / 2, width, height)
                .to_image();
        return RenderImage::new(smallvec::smallvec![image::Frame::new(to_bgra(&cut))]);
    }
    let colors = colors_image(&w.colors, w.rotation, width, height);
    let tree = w
        .pattern
        .as_ref()
        .and_then(|svg| resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()).ok());
    let Some(tree) = tree else {
        return RenderImage::new(smallvec::smallvec![image::Frame::new(to_bgra(&colors))]);
    };
    // The pattern scaled to the area's height, tiled from the center.
    let size = tree.size();
    let scale = height as f32 / size.height();
    let tile_w = ((size.width() * scale).round() as u32).max(1);
    let alpha: Vec<u8> = match resvg::tiny_skia::Pixmap::new(tile_w, height) {
        Some(mut pixmap) => {
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(scale, scale),
                &mut pixmap.as_mut(),
            );
            pixmap.pixels().iter().map(|p| p.alpha()).collect()
        }
        None => vec![0; (tile_w * height) as usize],
    };
    let columns = (width.div_ceil(tile_w) / 2) * 2 + 1;
    let shift = (width as i64 - columns as i64 * tile_w as i64) / 2;
    let opacity = (w.intensity.unsigned_abs().min(100)) as f32 / 100.;
    let dark = w.intensity < 0;
    let mut out = image::RgbaImage::new(width, height);
    for (x, y, px) in out.enumerate_pixels_mut() {
        let [r, g, b] = colors.get_pixel(x, y).0;
        let tx = (x as i64 - shift).rem_euclid(tile_w as i64) as usize;
        let a = alpha[y as usize * tile_w as usize + tx] as f32 / 255.;
        let blend = |d: u8| {
            let d = d as f32 / 255.;
            let v = if dark {
                // The colors through the pattern, over black.
                d * a * opacity
            } else {
                // `SoftLight` of black at the pattern's opacity.
                d * (1. - a * opacity * (1. - d))
            };
            (v * 255.).round() as u8
        };
        px.0 = [blend(b), blend(g), blend(r), 255];
    }
    RenderImage::new(smallvec::smallvec![image::Frame::new(out)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradient_stays_within_the_colors() {
        let colors = tdr_theme::DEFAULT_WALLPAPER_COLORS;
        let rgb = gradient_rgb(&colors, 0, 1.);
        assert_eq!(rgb.len(), 64 * 64);
        // Every pixel is a convex mix: each channel lies within the colors' range.
        for c in 0..3 {
            let channel = |v: u32| (v >> (24 - 8 * c)) as u8;
            let lo = colors.iter().map(|k| channel(k.rgba())).min().unwrap();
            let hi = colors.iter().map(|k| channel(k.rgba())).max().unwrap();
            assert!(
                rgb.iter()
                    .all(|p| p[c] >= lo.saturating_sub(1) && p[c] <= hi)
            );
        }
        // And it is not flat.
        assert_ne!(rgb[0], rgb[64 * 64 - 1]);
    }

    #[test]
    fn pattern_darkens_the_gradient_in_places() {
        let (width, alpha) = pattern_tile(296).expect("pattern parses");
        assert_eq!(width, 144); // 1440 x 2960
        let covered = alpha.iter().filter(|&&a| a > 0).count();
        // Doodles, not a fill: some of the tile, far from all of it.
        assert!(covered > alpha.len() / 50 && covered < alpha.len() / 2);
        let image = day_background(300, 296);
        assert_eq!(image.size(0), gpui::size(300.into(), 296.into()));
    }

    /// A picture is dimmed by its intensity in the dark theme only.
    #[test]
    fn pictures_are_dimmed_in_the_dark() {
        let mut picture = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([200, 100, 40]))
            .write_to(&mut picture, image::ImageFormat::Png)
            .unwrap();
        let w = ChatWallpaper {
            colors: Vec::new(),
            rotation: 0,
            intensity: 75,
            pattern: None,
            picture: Some(picture.into_inner()),
            blur: true,
        };
        let pixel = |dark| render_chat(&w, dark, 4, 6).as_bytes(0).unwrap()[..4].to_vec();
        assert_eq!(pixel(false), [40, 100, 200, 255]);
        assert_eq!(pixel(true), [10, 25, 50, 255]);
    }
}
