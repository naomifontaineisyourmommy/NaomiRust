//! Small vector drawings (strokes) painted as images rasterized on the CPU.
//!
//! GPUI 0.2.2 draws every batch of paths through a window-sized 4x MSAA texture
//! that is cleared and resolved each time; paths interleaved with other primitives
//! become one such batch each. On a weak GPU a few of them made every frame cost
//! tens of milliseconds, so lines, arcs and the like are drawn with tiny-skia into
//! a small image instead (cached while painted, dropped from the atlas after).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex};

use gpui::{Bounds, Corners, RenderImage, Rgba, Window, point, px, size};
use resvg::tiny_skia::{
    self, LineCap as SkCap, LineJoin as SkJoin, Paint, PathBuilder, Pixmap, Stroke as SkStroke,
    Transform,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cap {
    Butt,
    Round,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Join {
    Miter,
    Round,
}

/// A stroke's width (logical pixels), caps and joins.
#[derive(Clone, Copy)]
pub struct Stroke {
    pub width: f32,
    pub cap: Cap,
    pub join: Join,
}

impl Stroke {
    pub fn new(width: f32) -> Self {
        Self {
            width,
            cap: Cap::Butt,
            join: Join::Miter,
        }
    }

    pub fn cap(mut self, cap: Cap) -> Self {
        self.cap = cap;
        self
    }

    pub fn join(mut self, join: Join) -> Self {
        self.join = join;
        self
    }
}

struct Cached {
    image: Arc<RenderImage>,
    painted: u64,
}

#[derive(Default)]
struct State {
    images: HashMap<u64, Cached>,
    /// The last frame of each animation (`paint_animated`).
    animated: HashMap<&'static str, Cached>,
    /// Replaced frames, to be taken from the atlas.
    replaced: Vec<Arc<RenderImage>>,
    counter: u64,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);

/// Images not painted for this many frames leave the atlas (animated drawings
/// make a new image each frame).
const KEEP_UNUSED: u64 = 30;

/// Called once per frame of the main window, before painting.
pub fn begin_frame(window: &mut Window) {
    let dropped: Vec<Arc<RenderImage>> = {
        let mut s = STATE.lock().unwrap();
        s.counter += 1;
        let counter = s.counter;
        let stale: Vec<u64> = s
            .images
            .iter()
            .filter(|(_, v)| counter - v.painted > KEEP_UNUSED)
            .map(|(k, _)| *k)
            .collect();
        let mut dropped = std::mem::take(&mut s.replaced);
        dropped.extend(
            stale
                .into_iter()
                .filter_map(|k| s.images.remove(&k).map(|v| v.image)),
        );
        s.animated.retain(|_, v| {
            let keep = counter - v.painted <= KEEP_UNUSED;
            if !keep {
                dropped.push(v.image.clone());
            }
            keep
        });
        dropped
    };
    for image in dropped {
        let _ = window.drop_image(image);
    }
}

/// Paints a whole picture at `origin` (device pixels), pixel for pixel.
pub fn paint_whole(image: Arc<RenderImage>, origin: (f32, f32), window: &mut Window) {
    let scale = window.scale_factor();
    let own = image.size(0);
    let bounds = Bounds::new(
        gpui::point(px(origin.0 / scale), px(origin.1 / scale)),
        size(
            px(own.width.0 as f32 / scale),
            px(own.height.0 as f32 / scale),
        ),
    );
    let _ = window.paint_image(bounds, Corners::default(), image, 0, false);
}

/// Paints an animation's new frame at `origin` (device pixels); the frame it
/// had before leaves the atlas.
pub fn paint_animated(key: &'static str, origin: (f32, f32), pixmap: &Pixmap, window: &mut Window) {
    let size = (pixmap.width(), pixmap.height());
    paint_animated_render(key, origin, size, to_image(pixmap), window);
}

/// Every pixel in one color, as opaque as it was.
pub fn tint(pixmap: &mut Pixmap, color: tdr_theme::Color) {
    let [r, g, b, a] = color.0.to_be_bytes().map(u32::from);
    for pixel in pixmap.data_mut().as_chunks_mut::<4>().0 {
        let own = u32::from(pixel[3]) * a / 255;
        for (to, from) in pixel.iter_mut().zip([r, g, b, 255]) {
            *to = (from * own / 255) as u8;
        }
    }
}

/// `paint_animated` for pixels already in GPUI's order (BGRA, straight).
pub fn paint_animated_image(
    key: &'static str,
    origin: (f32, f32),
    image: image::RgbaImage,
    window: &mut Window,
) {
    let size = image.dimensions();
    let image = RenderImage::new(smallvec::smallvec![image::Frame::new(image)]);
    paint_animated_render(key, origin, size, Arc::new(image), window);
}

fn paint_animated_render(
    key: &'static str,
    origin: (f32, f32),
    (width, height): (u32, u32),
    image: Arc<RenderImage>,
    window: &mut Window,
) {
    {
        let mut s = STATE.lock().unwrap();
        let painted = s.counter;
        let frame = Cached {
            image: image.clone(),
            painted,
        };
        if let Some(old) = s.animated.insert(key, frame) {
            s.replaced.push(old.image);
        }
    }
    let scale = window.scale_factor();
    let bounds = Bounds::new(
        point(px(origin.0 / scale), px(origin.1 / scale)),
        size(px(width as f32 / scale), px(height as f32 / scale)),
    );
    let _ = window.paint_image(bounds, Corners::default(), image, 0, false);
}

/// Strokes the polylines `lines` (logical window coordinates) with `stroke` in
/// `color`, as one image covering their bounds.
pub fn paint_strokes(lines: &[&[(f32, f32)]], stroke: Stroke, color: Rgba, window: &mut Window) {
    let scale = window.scale_factor();
    let points = lines.iter().flat_map(|l| l.iter());
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in points {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    if x0 > x1 || color.a <= 0. {
        return;
    }
    // The image's device rectangle: the bounds with the stroke and a pixel around.
    let margin = stroke.width * scale / 2. + 2.;
    let left = (x0 * scale - margin).floor();
    let top = (y0 * scale - margin).floor();
    let w = ((x1 * scale + margin).ceil() - left).max(1.) as u32;
    let h = ((y1 * scale + margin).ceil() - top).max(1.) as u32;
    if w > 4096 || h > 4096 {
        return;
    }
    let local: Vec<Vec<(f32, f32)>> = lines
        .iter()
        .map(|l| {
            l.iter()
                .map(|&(x, y)| (x * scale - left, y * scale - top))
                .collect()
        })
        .collect();
    let to = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let rgba = [to(color.r), to(color.g), to(color.b), to(color.a)];

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (w, h, rgba, stroke.cap, stroke.join).hash(&mut hasher);
    ((stroke.width * scale * 64.).round() as i32).hash(&mut hasher);
    for line in &local {
        line.len().hash(&mut hasher);
        for &(x, y) in line {
            ((x * 64.).round() as i32, (y * 64.).round() as i32).hash(&mut hasher);
        }
    }
    let key = hasher.finish();

    let image = cached(key, || {
        rasterize(&local, stroke.width * scale, stroke, rgba, w, h)
    });
    let Some(image) = image else {
        return;
    };
    let bounds = Bounds::new(
        point(px(left / scale), px(top / scale)),
        size(px(w as f32 / scale), px(h as f32 / scale)),
    );
    let _ = window.paint_image(bounds, Corners::default(), image, 0, false);
}

/// Chrome's mark of a misspelled word (`MisspelledMarker`): a wave `width` long
/// from `at`, on the bottom of `descent`; `factor` is a tenth of the font's
/// size. All in device pixels.
pub fn paint_wave(
    at: (f32, f32),
    (width, descent): (f32, f32),
    factor: f32,
    color: Rgba,
    window: &mut Window,
) {
    let scale = window.scale_factor();
    let (w, h) = (width.round().max(1.) as u32, descent.round().max(1.) as u32);
    if w > 4096 || color.a <= 0. {
        return;
    }
    let to = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let rgba = [to(color.r), to(color.g), to(color.b), to(color.a)];
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ("wave", w, h, rgba, (factor * 64.).round() as i32).hash(&mut hasher);
    let image = cached(hasher.finish(), || {
        // `kMarkerWidth` and `kMarkerHeight`: a period is whole pixels.
        let period = (4. * factor).round().max(1.);
        let (low, high) = (1.5 * factor, 0.5 * factor);
        let top = h as f32 - 2. * factor;
        let mut pb = PathBuilder::new();
        let mut x = -3. / 8. * period;
        pb.move_to(x, top + low);
        let (mut from, mut till) = (low, high);
        while x < w as f32 + period {
            let next = x + period / 2.;
            let middle = x + period / 4.;
            pb.cubic_to(middle, top + from, middle, top + till, next, top + till);
            (from, till) = (till, from);
            x = next;
        }
        let mut pixmap = Pixmap::new(w, h)?;
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        let stroke = SkStroke {
            width: factor,
            line_cap: SkCap::Round,
            line_join: SkJoin::Round,
            ..SkStroke::default()
        };
        pixmap.stroke_path(&pb.finish()?, &paint, &stroke, Transform::identity(), None);
        Some(to_image(&pixmap))
    });
    if let Some(image) = image {
        let bounds = Bounds::new(
            point(px(at.0.round() / scale), px(at.1.round() / scale)),
            size(px(w as f32 / scale), px(h as f32 / scale)),
        );
        let _ = window.paint_image(bounds, Corners::default(), image, 0, false);
    }
}

/// One kind of a story ring's segments (`Ui::OutlineSegment`).
#[derive(Clone, Copy)]
pub struct Segments {
    /// How many of them, from the newest (counterclockwise from the top).
    pub from: u32,
    pub till: u32,
    /// Logical pixels.
    pub width: f32,
    /// A gradient from the top right to the bottom left.
    pub colors: [Rgba; 2],
}

/// Qt's circle: 1/16 of a degree.
const RING_FULL: f32 = 5760.;
/// `kOutlineSegmentsMax`.
const RING_MAX: u32 = 50;

/// The arcs (start and end, 1/16 of a degree) of the segments `from..till`
/// of `count` (`PaintOutlineSegments`): `shown` 0 is a whole circle that
/// opens into the segments at 1.
fn ring_arcs(count: u32, from: u32, till: u32, shown: f32) -> Vec<(f32, f32)> {
    let n = count as f32;
    let separator = if RING_FULL > 1.1 * 160. * n {
        160.
    } else {
        RING_FULL / (n * 1.1)
    };
    let length = (RING_FULL - separator * n) / n;
    let spin = separator * (1. - shown);
    let start = RING_FULL / 4. + separator / 2. + 3. * spin;
    (from..till)
        .map(|i| {
            let mut added = spin;
            // The last one of a kind takes the place of the others.
            if i + 1 == till {
                added += (count - till) as f32 * (separator + length) * (1. - shown);
            }
            let at = start + i as f32 * (length + separator);
            (at, at + length + added)
        })
        .collect()
}

/// A story ring over the circle inside `bounds` (logical window coordinates):
/// `count` segments of the `kinds`.
pub fn paint_ring(
    bounds: Bounds<gpui::Pixels>,
    count: u32,
    kinds: &[Segments],
    shown: f32,
    window: &mut Window,
) {
    let kinds: Vec<Segments> = (kinds.iter().copied())
        .filter(|k| k.width > 0. && k.from < k.till)
        .collect();
    let Some(widest) = kinds.iter().map(|k| k.width).reduce(f32::max) else {
        return;
    };
    let count = count.clamp(1, RING_MAX);
    let scale = window.scale_factor();
    let margin = widest * scale / 2. + 2.;
    let (x, y) = (
        f32::from(bounds.left()) * scale,
        f32::from(bounds.top()) * scale,
    );
    let side = f32::from(bounds.size.width) * scale;
    let (left, top) = ((x - margin).floor(), (y - margin).floor());
    let w = ((x + side + margin).ceil() - left).max(1.) as u32;
    let h = ((y + side + margin).ceil() - top).max(1.) as u32;
    if w > 1024 || h > 1024 {
        return;
    }
    let (x, y) = (x - left, y - top);

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let near = |v: f32| (v * 64.).round() as i32;
    ("ring", w, h, count, near(x), near(y), near(side)).hash(&mut hasher);
    near(shown * 16.).hash(&mut hasher);
    for k in &kinds {
        (k.from, k.till, near(k.width * scale)).hash(&mut hasher);
        for color in k.colors {
            u32::from(color).hash(&mut hasher);
        }
    }
    let image = cached(hasher.finish(), || {
        let mut pixmap = Pixmap::new(w, h)?;
        let r = side / 2.;
        for k in &kinds {
            let mut pb = PathBuilder::new();
            if count == 1 {
                pb.push_circle(x + r, y + r, r);
            } else {
                let (from, till) = (k.from.min(count), k.till.min(count));
                for (from, till) in ring_arcs(count, from, till, shown) {
                    let steps = ((till - from).abs() / 48.).ceil().max(1.) as usize;
                    for i in 0..=steps {
                        let a = from + (till - from) * i as f32 / steps as f32;
                        let a = (a / 16.).to_radians();
                        let (px, py) = (x + r + r * a.cos(), y + r - r * a.sin());
                        if i == 0 {
                            pb.move_to(px, py);
                        } else {
                            pb.line_to(px, py);
                        }
                    }
                }
            }
            let Some(path) = pb.finish() else {
                continue;
            };
            let [first, second] = k.colors.map(|color| {
                tiny_skia::Color::from_rgba(
                    color.r.clamp(0., 1.),
                    color.g.clamp(0., 1.),
                    color.b.clamp(0., 1.),
                    color.a.clamp(0., 1.),
                )
                .unwrap_or(tiny_skia::Color::TRANSPARENT)
            });
            let shader = tiny_skia::LinearGradient::new(
                tiny_skia::Point::from_xy(x + side, y),
                tiny_skia::Point::from_xy(x, y + side),
                vec![
                    tiny_skia::GradientStop::new(0., first),
                    tiny_skia::GradientStop::new(1., second),
                ],
                tiny_skia::SpreadMode::Pad,
                Transform::identity(),
            )?;
            let paint = Paint {
                anti_alias: true,
                shader,
                ..Paint::default()
            };
            let stroke = SkStroke {
                width: k.width * scale,
                line_cap: SkCap::Round,
                ..SkStroke::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
        Some(to_image(&pixmap))
    });
    let Some(image) = image else {
        return;
    };
    let bounds = Bounds::new(
        point(px(left / scale), px(top / scale)),
        size(px(w as f32 / scale), px(h as f32 / scale)),
    );
    let _ = window.paint_image(bounds, Corners::default(), image, 0, false);
}

/// An image drawn once, for as long as it is painted; `key` says what it is.
pub fn cached_drawing(
    key: &(impl Hash + std::any::Any),
    draw: impl FnOnce() -> Option<Pixmap>,
) -> Option<Arc<RenderImage>> {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (std::any::Any::type_id(key), key).hash(&mut hasher);
    cached(hasher.finish(), || Some(to_image(&draw()?)))
}

/// The drawing of `key`, made on its first use.
fn cached(key: u64, draw: impl FnOnce() -> Option<Arc<RenderImage>>) -> Option<Arc<RenderImage>> {
    {
        let mut s = STATE.lock().unwrap();
        let counter = s.counter;
        if let Some(v) = s.images.get_mut(&key) {
            v.painted = counter;
            return Some(v.image.clone());
        }
    }
    let image = draw()?;
    let mut s = STATE.lock().unwrap();
    let painted = s.counter;
    s.images.insert(
        key,
        Cached {
            image: image.clone(),
            painted,
        },
    );
    Some(image)
}

fn rasterize(
    lines: &[Vec<(f32, f32)>],
    width: f32,
    stroke: Stroke,
    [r, g, b, a]: [u8; 4],
    w: u32,
    h: u32,
) -> Option<Arc<RenderImage>> {
    let mut pixmap = Pixmap::new(w, h)?;
    let mut pb = PathBuilder::new();
    for line in lines {
        for (k, &(x, y)) in line.iter().enumerate() {
            if k == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
    }
    let path = pb.finish()?;
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color_rgba8(r, g, b, a);
    let sk = SkStroke {
        width,
        line_cap: match stroke.cap {
            Cap::Butt => SkCap::Butt,
            Cap::Round => SkCap::Round,
        },
        line_join: match stroke.join {
            Join::Miter => SkJoin::Miter,
            Join::Round => SkJoin::Round,
        },
        ..SkStroke::default()
    };
    pixmap.stroke_path(&path, &paint, &sk, Transform::identity(), None);
    Some(to_image(&pixmap))
}

/// A tiny-skia pixmap as a GPUI image (straight BGRA).
pub fn to_image(pixmap: &Pixmap) -> Arc<RenderImage> {
    let mut data = Vec::with_capacity(pixmap.data().len());
    for p in pixmap.pixels() {
        let c: tiny_skia::ColorU8 = p.demultiply();
        data.extend_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
    }
    let out = image::RgbaImage::from_raw(pixmap.width(), pixmap.height(), data)
        .unwrap_or_else(|| image::RgbaImage::new(pixmap.width(), pixmap.height()));
    Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        out
    )]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_segments() {
        // Two whole ones: a gap at the top, one at the bottom.
        let arcs = ring_arcs(2, 0, 2, 1.);
        assert_eq!(arcs, [(1520., 4240.), (4400., 7120.)]);
        // Not opened yet: they meet (a gap's length more each).
        let arcs = ring_arcs(2, 0, 2, 0.);
        assert_eq!(arcs[0].1, arcs[1].0);
        assert_eq!(arcs[1].1 - arcs[0].0, RING_FULL);
        // The only new one of three is a whole circle at first.
        let arcs = ring_arcs(3, 0, 1, 0.);
        assert!((arcs[0].1 - arcs[0].0 - RING_FULL).abs() < 0.1);
        // A lot of them: the gaps get smaller, never over the circle.
        let arcs = ring_arcs(50, 0, 50, 1.);
        assert!(arcs.windows(2).all(|w| w[0].1 < w[1].0));
    }
}
