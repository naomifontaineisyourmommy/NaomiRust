//! The Premium star and the particles around it, ported from tdesktop:
//! `Ui::Premium::Star` (the turning 3D star of the Premium cover: its enter,
//! idle and drag gestures, `premium_star.frag`'s lighting), `StarParticles`
//! (`premium_star_particles.cpp`, the cover's and the Settings rows') and
//! `Ui::StarParticles` (`ministar_particles.cpp`, the Cocoon box).
//!
//! tdesktop draws the star with a GPU pipeline of its own; here a small
//! rasterizer draws it into an image each frame. The visible triangles are
//! found at twice the size (the edges are smooth), the light is counted once
//! per pixel, so a frame takes a couple of milliseconds.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::f32::consts::{PI, TAU};
use std::sync::LazyLock;
use std::time::Instant;

use gpui::{Bounds, Pixels, Rgba, Styled, Window};
use resvg::tiny_skia::{
    FillRule, FilterQuality, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke,
    Transform,
};

use crate::anim::cubic_bezier;

/// The time between frames of the calm particles and of the star's gestures.
const CALM_MS: u64 = 33;
const FAST_MS: u64 = 16;

/// A small fast generator for looks only.
#[derive(Clone)]
pub(super) struct Random(u64);

impl Random {
    pub(super) fn new() -> Random {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9e37_79b9, |d| d.as_nanos() as u64);
        Random(nanos | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// 0..1.
    fn unit(&mut self) -> f32 {
        ((self.next() >> 24) & 0xff_ffff) as f32 / 0x100_0000 as f32
    }

    /// 0..n.
    fn index(&mut self, n: usize) -> usize {
        ((self.next() >> 16) % n.max(1) as u64) as usize
    }
}

/// Milliseconds that stop while the window is not active.
struct Clock {
    last: Instant,
    now: f32,
}

impl Clock {
    fn new() -> Clock {
        Clock {
            last: Instant::now(),
            now: 0.,
        }
    }

    /// The time since the last frame (at most `kMaxFrameDelta`).
    fn tick(&mut self) -> f32 {
        let now = Instant::now();
        let passed = now.duration_since(self.last).as_secs_f32() * 1000.;
        self.last = now;
        let dt = if crate::repaint::paused() {
            0.
        } else {
            passed.min(66.)
        };
        self.now += dt;
        dt
    }
}

/// `kOvershootTension` 2.
fn overshoot(t: f32) -> f32 {
    let u = t - 1.;
    u * u * (3. * u + 2.) + 1.
}

pub(super) fn mix_rgb(a: Rgba, b: Rgba, t: f32) -> Rgba {
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

pub(super) fn paint_of(color: Rgba, alpha: f32) -> Paint<'static> {
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    let to = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    paint.set_color_rgba8(to(color.r), to(color.g), to(color.b), to(color.a * alpha));
    paint
}

// ----- `Ui::Premium::StarParticles` -----

const COLOR_STEPS: usize = 20;
const LIFE_MIN: f32 = 2000.;
const LIFE_RANGE: usize = 1000;
const APPEAR_MS: f32 = 200.;
const FADE_OUT_MS: f32 = 150.;
const FATNESS: f32 = 0.98;
const SPRITE_ALPHA: f32 = 200. / 255.;
const BOUNDS_FACTOR: f32 = 1.6;
const DRIFT: f32 = 4. / 660.;
const ROUND: f32 = 0.8;
const FLING_UP_MS: f32 = 600.;
const FLING_MS: f32 = 2000.;
const SIZES: [f32; 3] = [3., 8., 7.];
const GLYPH_SIZES: [f32; 3] = [8., 9., 10.];
const ROTATION: [f32; 3] = [9., 7.2, 6.];
/// Sprites are drawn twice as large, as in tdesktop (`kMinSoftRatio`).
const RATIO: f32 = 2.;

struct Particle {
    birth: f32,
    death: f32,
    angle: f32,
    /// 0..1 of the field's radius.
    radius: f32,
    distance: f32,
    alpha: f32,
    size: usize,
    color: usize,
}

struct StarParticles {
    /// The smallest ones are little stars (`Glyph::Star`).
    glyph: bool,
    count: usize,
    list: Vec<Particle>,
    random: Random,
    field_angle: [f32; 3],
    fling: Option<(f32, f32)>,
    colors: (Rgba, Rgba),
    /// Device pixels in a style pixel the sprites were made for.
    unit: f32,
    sprites: HashMap<(usize, usize), Pixmap>,
}

impl StarParticles {
    fn new(count: usize, glyph: bool) -> StarParticles {
        StarParticles {
            glyph,
            count,
            list: Vec::new(),
            random: Random::new(),
            field_angle: [0.; 3],
            fling: None,
            colors: (Rgba::default(), Rgba::default()),
            unit: 0.,
            sprites: HashMap::new(),
        }
    }

    fn create(&mut self, now: f32) -> Particle {
        let r = &mut self.random;
        Particle {
            size: r.index(3),
            radius: r.unit(),
            angle: r.index(360) as f32 * PI / 180.,
            alpha: (50 + r.index(50)) as f32 / 100.,
            color: r.index(COLOR_STEPS),
            birth: now,
            death: now + LIFE_MIN + r.index(LIFE_RANGE) as f32,
            distance: 0.,
        }
    }

    /// `fling`: the stars rush outwards after the star was let go.
    fn fling(&mut self, now: f32, strength: f32) {
        let max = if strength < 60. {
            5.
        } else if strength < 180. {
            9.
        } else {
            15.
        };
        self.fling = Some((now, max));
    }

    fn speed(&mut self, now: f32) -> f32 {
        let Some((start, max)) = self.fling else {
            return 1.;
        };
        let elapsed = now - start;
        if elapsed >= FLING_MS {
            self.fling = None;
            1.
        } else if elapsed < FLING_UP_MS {
            1. + (max - 1.) * (elapsed / FLING_UP_MS)
        } else {
            max + (1. - max) * (elapsed - FLING_UP_MS) / (FLING_MS - FLING_UP_MS)
        }
    }

    /// `radius` of the field in style pixels, as every distance here.
    fn tick(&mut self, now: f32, dt: f32, radius: f32) {
        if self.list.is_empty() {
            for _ in 0..self.count {
                let mut p = self.create(now);
                let life = p.death - p.birth;
                let shift = self.random.unit() * life;
                p.birth = now - shift;
                p.death = p.birth + life;
                p.distance = DRIFT * shift;
                self.list.push(p);
            }
        }
        let step = DRIFT * dt * self.speed(now);
        for i in 0..self.list.len() {
            let p = &mut self.list[i];
            p.distance += step;
            if now >= p.death || p.radius * radius + p.distance > radius * BOUNDS_FACTOR {
                self.list[i] = self.create(now);
            }
        }
        for (angle, speed) in self.field_angle.iter_mut().zip(ROTATION) {
            *angle = (*angle + speed * dt / 1000. * PI / 180.) % TAU;
        }
    }

    fn sprite(&mut self, size: usize, color: usize) -> Option<&Pixmap> {
        let (glyph, unit, colors) = (self.glyph, self.unit, self.colors);
        // One color for all: one set of sprites.
        let color = if colors.0 == colors.1 { 0 } else { color };
        if let Entry::Vacant(place) = self.sprites.entry((size, color)) {
            let sizes = if glyph { GLYPH_SIZES } else { SIZES };
            let side = (sizes[size] * unit * RATIO).round().max(1.);
            let round = ROUND * unit * RATIO;
            let pad = round.round() + RATIO;
            let full = (side + 2. * pad) as u32;
            let fill = mix_rgb(colors.0, colors.1, color as f32 / (COLOR_STEPS - 1) as f32);
            let mut pixmap = Pixmap::new(full, full)?;
            if glyph && size == 0 {
                draw_star_glyph(&mut pixmap, pad, side, fill);
            } else {
                let half = side / 2.;
                let mid = half * FATNESS;
                let far = side - mid;
                let mut pb = PathBuilder::new();
                pb.move_to(0., half);
                for (x, y) in [
                    (mid, mid),
                    (half, 0.),
                    (far, mid),
                    (side, half),
                    (far, far),
                    (half, side),
                    (mid, far),
                ] {
                    pb.line_to(x, y);
                }
                pb.close();
                let path = pb.finish()?;
                let paint = paint_of(fill, 1.);
                let at = Transform::from_translate(pad, pad);
                pixmap.fill_path(&path, &paint, FillRule::Winding, at, None);
                let stroke = Stroke {
                    width: round * 2.,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, at, None);
            }
            place.insert(pixmap);
        }
        self.sprites.get(&(size, color))
    }

    /// Draws them around `center` (device pixels); `zoom` is the painter's
    /// scale over the style pixels.
    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        out: &mut Pixmap,
        now: f32,
        center: (f32, f32),
        radius: f32,
        unit: f32,
        zoom: f32,
        colors: (Rgba, Rgba),
        opacity: f32,
    ) {
        if self.unit != unit || self.colors != colors {
            (self.unit, self.colors) = (unit, colors);
            self.sprites.clear();
        }
        for i in 0..self.list.len() {
            let p = &self.list[i];
            let (age, left) = (now - p.birth, p.death - now);
            if age < 0. || left <= 0. {
                continue;
            }
            let scale = overshoot((age / APPEAR_MS).min(1.));
            if scale <= 0. {
                continue;
            }
            let alpha = p.alpha * (left / FADE_OUT_MS).min(1.) * SPRITE_ALPHA * opacity;
            let radial = (p.radius * radius + p.distance) * unit * zoom;
            let theta = p.angle + self.field_angle[p.size];
            let (x, y) = (
                center.0 + radial * theta.cos(),
                center.1 + radial * theta.sin(),
            );
            let (size, color) = (p.size, p.color);
            if let Some(sprite) = self.sprite(size, color) {
                let k = scale * zoom / RATIO;
                let half = sprite.width() as f32 / 2.;
                let paint = PixmapPaint {
                    opacity: alpha,
                    quality: FilterQuality::Bilinear,
                    ..PixmapPaint::default()
                };
                let at = Transform::from_translate(x, y)
                    .pre_scale(k, k)
                    .pre_translate(-half, -half);
                out.draw_pixmap(0, 0, sprite.as_ref(), &paint, at, None);
            }
        }
    }
}

/// The premium star's shape in one color.
fn draw_star_glyph(out: &mut Pixmap, pad: f32, side: f32, color: Rgba) {
    let to = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let fill = format!("#{:02x}{:02x}{:02x}", to(color.r), to(color.g), to(color.b));
    let svg = include_str!("../../../../assets/tdesktop-icons/settings__star.svg")
        .replace("#fff", &fill)
        .replace("gradientPlaceholder", "");
    if let Ok(tree) = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()) {
        let size = tree.size();
        let at = Transform::from_translate(pad, pad)
            .pre_scale(side / size.width(), side / size.height());
        resvg::render(&tree, at, &mut out.as_mut());
    }
}

// ----- `Ui::Premium::Star` -----

#[derive(Clone, Copy)]
enum Channel {
    Yaw,
    Pitch,
    Bob,
}

#[derive(Clone, Copy)]
enum Easing {
    Linear,
    Default,
    EaseOut,
    EaseOutQuint,
    Overshoot,
}

impl Easing {
    fn at(self, t: f32) -> f32 {
        match self {
            Easing::Linear => t,
            Easing::Default => cubic_bezier((0.25, 0.1), (0.25, 1.), t),
            Easing::EaseOut => cubic_bezier((0., 0.), (0.58, 1.), t),
            Easing::EaseOutQuint => cubic_bezier((0.23, 1.), (0.32, 1.), t),
            Easing::Overshoot => overshoot(t),
        }
    }
}

struct Track {
    channel: Channel,
    values: Vec<f32>,
    delay: f32,
    duration: f32,
    easing: Easing,
}

fn track(channel: Channel, values: &[f32], delay: f32, duration: f32, easing: Easing) -> Track {
    Track {
        channel,
        values: values.to_vec(),
        delay,
        duration,
        easing,
    }
}

fn value_at(values: &[f32], eased: f32) -> f32 {
    let last = values.len().saturating_sub(1);
    match last {
        0 => values.first().copied().unwrap_or(0.),
        1 => values[0] + eased * (values[1] - values[0]),
        _ => {
            let position = eased * last as f32;
            let segment = (position.floor().max(0.) as usize).min(last - 1);
            let local = position - segment as f32;
            values[segment] + local * (values[segment + 1] - values[segment])
        }
    }
}

const SHIMMER_SPEED: f32 = 0.03;
const DRAG_YAW: f32 = 0.5;
const DRAG_PITCH: f32 = 0.3;
const MAX_PITCH: f32 = 50.;
const ENTER_DELAY: f32 = 200.;
const ENTER_YAW: f32 = -360.;
const BACK_MS: f32 = 600.;
const IDLE_MS: f32 = 2000.;

#[derive(Default)]
struct Star {
    yaw: f32,
    pitch: f32,
    bob: f32,
    shimmer: f32,
    /// The gesture's start and its tracks.
    gesture: Option<(f32, Vec<Track>)>,
    idle_at: Option<f32>,
    idle_bag: Vec<usize>,
    /// The mouse holds the star; where it was.
    drag: Option<(f32, f32)>,
}

impl Star {
    fn play(&mut self, now: f32, tracks: Vec<Track>) {
        self.idle_at = None;
        self.gesture = Some((now, tracks));
    }

    /// Springs back to the front; how far it was turned (the particles'
    /// fling).
    fn back_spring(&mut self, now: f32) -> f32 {
        let magnitude = (self.yaw + self.pitch).abs();
        let back = |channel, from| track(channel, &[from, 0.], 0., BACK_MS, Easing::Overshoot);
        self.play(
            now,
            vec![
                back(Channel::Yaw, self.yaw),
                back(Channel::Pitch, self.pitch),
                back(Channel::Bob, self.bob),
            ],
        );
        magnitude
    }

    fn idle_gesture(&mut self, now: f32, random: &mut Random) {
        use Channel::{Bob, Pitch, Yaw};
        if self.idle_bag.is_empty() {
            self.idle_bag = (0..5).collect();
            for i in (1..5).rev() {
                self.idle_bag.swap(i, random.index(i + 1));
            }
        }
        let tracks = match self.idle_bag.pop() {
            // `pullGesture`.
            Some(0) => match random.index(4) {
                0 => vec![
                    track(Pitch, &[0., 48.], 0., 2300., Easing::EaseOutQuint),
                    track(Pitch, &[48., 0.], 2300., 500., Easing::Overshoot),
                ],
                variant => {
                    let to = if variant == 2 { -485. } else { 485. };
                    vec![
                        track(Yaw, &[0., to], 0., 3000., Easing::EaseOutQuint),
                        track(Yaw, &[to, 0.], 3000., 1000., Easing::Overshoot),
                    ]
                }
            },
            // `slowFlipGesture`.
            Some(1) => vec![track(Yaw, &[0., 360.], 0., 8000., Easing::Default)],
            // `sleepGesture`.
            Some(2) => vec![
                track(Yaw, &[0., 184.], 0., 600., Easing::EaseOut),
                track(Pitch, &[0., 50.], 0., 600., Easing::EaseOut),
                track(Yaw, &[180., 0.], 10000., 800., Easing::Overshoot),
                track(Pitch, &[60., 0.], 10000., 800., Easing::Overshoot),
                track(
                    Bob,
                    &[0., 2., -3., 2., -1., 2., -3., 2., -1., 0.],
                    0.,
                    10000.,
                    Easing::Linear,
                ),
            ],
            // `flipGesture`.
            _ => vec![
                track(Yaw, &[0., 180.], 0., 600., Easing::Default),
                track(Yaw, &[180., 360.], 2000., 600., Easing::Default),
            ],
        };
        self.play(now, tracks);
    }

    fn tick(&mut self, now: f32, dt: f32, random: &mut Random) {
        self.shimmer = (self.shimmer + dt / 1000. * SHIMMER_SPEED).fract();
        if let Some((start, tracks)) = &self.gesture {
            let elapsed = now - start;
            let mut total = 0f32;
            let (mut yaw, mut pitch, mut bob) = (self.yaw, self.pitch, self.bob);
            for t in tracks {
                total = total.max(t.delay + t.duration);
                if elapsed < t.delay {
                    continue;
                }
                let fraction = ((elapsed - t.delay) / t.duration).min(1.);
                let value = value_at(&t.values, t.easing.at(fraction));
                match t.channel {
                    Channel::Yaw => yaw = value,
                    Channel::Pitch => pitch = value,
                    Channel::Bob => bob = value,
                }
            }
            (self.yaw, self.pitch, self.bob) = (yaw, pitch, bob);
            if elapsed >= total {
                self.yaw = 0.;
                self.gesture = None;
                self.idle_at = Some(now + IDLE_MS);
            }
        } else if self.drag.is_none() && self.idle_at.is_some_and(|at| now >= at) {
            self.idle_gesture(now, random);
        }
    }

    /// It turns now: the frames come faster.
    fn moving(&self) -> bool {
        self.drag.is_some() || self.gesture.is_some()
    }
}

struct Vertex {
    position: u32,
    normal: [f32; 3],
    uv: [f32; 2],
}

/// `star.obj` with its textures (`LoadStarModel`, `RenderBorderTexture`,
/// `LoadObject3dFlecksTexture`).
struct Model {
    positions: Vec<[f32; 3]>,
    /// Three a triangle.
    vertices: Vec<Vertex>,
    /// Where the border's light is, 0..1.
    border: Vec<f32>,
    flecks: Vec<[f32; 3]>,
    flecks_side: usize,
}

const BORDER_SIDE: usize = 240;

static MODEL: LazyLock<Model> = LazyLock::new(load_model);

fn load_model() -> Model {
    let obj = include_str!("../../../../assets/tdesktop-art/premium__star.obj");
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut normals = Vec::new();
    let mut vertices = Vec::new();
    for line in obj.lines() {
        let mut words = line.split_ascii_whitespace();
        let kind = words.next().unwrap_or("");
        if kind == "f" {
            for corner in words {
                let mut ids = corner
                    .split('/')
                    .map(|v| v.parse::<usize>().unwrap_or(1).saturating_sub(1));
                let mut id = || ids.next().unwrap_or(0);
                let (position, uv, normal) = (id(), id(), id());
                let [u, v]: [f32; 2] = uvs.get(uv).copied().unwrap_or_default();
                vertices.push(Vertex {
                    position: position as u32,
                    normal: normals.get(normal).copied().unwrap_or_default(),
                    uv: [u, 1. - v],
                });
            }
            continue;
        }
        let mut value = || words.next().and_then(|v| v.parse().ok()).unwrap_or(0f32);
        match kind {
            "v" => positions.push([value(), value(), value()]),
            "vt" => uvs.push([value(), value()]),
            "vn" => normals.push([value(), value(), value()]),
            _ => {}
        }
    }
    let mut border = vec![0.; BORDER_SIDE * BORDER_SIDE];
    let svg = include_str!("../../../../assets/tdesktop-art/premium__star_texture.svg");
    if let (Ok(tree), Some(mut pixmap)) = (
        resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()),
        Pixmap::new(BORDER_SIDE as u32, BORDER_SIDE as u32),
    ) {
        let k = BORDER_SIDE as f32 / tree.size().width();
        resvg::render(&tree, Transform::from_scale(k, k), &mut pixmap.as_mut());
        for (to, from) in border.iter_mut().zip(pixmap.pixels()) {
            *to = f32::from(from.alpha()) / 255.;
        }
    }
    let png = include_bytes!("../../../../assets/tdesktop-art/premium__flecks.png");
    let flecks = image::load_from_memory(png)
        .map(|i| i.to_rgb8())
        .unwrap_or_else(|_| image::RgbImage::new(1, 1));
    Model {
        positions,
        vertices,
        border,
        flecks_side: flecks.width() as usize,
        flecks: flecks
            .pixels()
            .map(|p| p.0.map(|v| f32::from(v) / 255.))
            .collect(),
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalize(a: [f32; 3]) -> [f32; 3] {
    let k = 1. / dot(a, a).sqrt().max(1e-12);
    [a[0] * k, a[1] * k, a[2] * k]
}

impl Model {
    /// The border texture's light (clamped to the edge).
    fn border(&self, uv: [f32; 2]) -> f32 {
        let last = (BORDER_SIDE - 1) as f32;
        let x = (uv[0] * BORDER_SIDE as f32 - 0.5).clamp(0., last);
        let y = (uv[1] * BORDER_SIDE as f32 - 0.5).clamp(0., last);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(BORDER_SIDE - 1), (y0 + 1).min(BORDER_SIDE - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let at = |x: usize, y: usize| self.border[y * BORDER_SIDE + x];
        (at(x0, y0) * (1. - fx) + at(x1, y0) * fx) * (1. - fy)
            + (at(x0, y1) * (1. - fx) + at(x1, y1) * fx) * fy
    }

    /// The flecks' normal map (repeated).
    fn flecks(&self, u: f32, v: f32) -> [f32; 3] {
        let side = self.flecks_side as i32;
        let (x, y) = (u * side as f32 - 0.5, v * side as f32 - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |dx: i32, dy: i32| {
            let x = (x0 as i32 + dx).rem_euclid(side);
            let y = (y0 as i32 + dy).rem_euclid(side);
            self.flecks[(y * side + x) as usize]
        };
        let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
        std::array::from_fn(|i| {
            (a[i] * (1. - fx) + b[i] * fx) * (1. - fy) + (c[i] * (1. - fx) + d[i] * fx) * fy
        })
    }
}

/// Samples in a pixel's side.
const SAMPLES: usize = 2;
/// `kCameraDistance`; tan(`kFieldOfView` / 2).
const CAMERA: f32 = 100.;
const FOV_TAN: f32 = 0.5;
/// `kSpec1`, `kSpec2`, `kDiffuse`, `kNormalSpec`.
const SPEC1: f32 = 2.;
const SPEC2: f32 = 0.13;
const DIFFUSE: f32 = 0.8;
const NORMAL_SPEC: f32 = 0.2;
const NO_TRIANGLE: u32 = u32::MAX;

/// The buffers of a frame, kept between frames.
#[derive(Default)]
struct Raster {
    depth: Vec<f32>,
    triangle: Vec<u32>,
    /// Screen x, y and 1 / distance of each position.
    points: Vec<[f32; 3]>,
}

/// The star of `w` x `h` pixels in `colors` (`StarRenderer::render`).
fn render_star(
    raster: &mut Raster,
    star: &Star,
    (w, h): (usize, usize),
    colors: (Rgba, Rgba),
    alpha: f32,
    golden: bool,
) -> Option<Pixmap> {
    let model = &*MODEL;
    let mut out = Pixmap::new(w as u32, h as u32)?;
    let (sw, sh) = (w * SAMPLES, h * SAMPLES);
    raster.depth.clear();
    raster.depth.resize(sw * sh, 0.);
    raster.triangle.clear();
    raster.triangle.resize(sw * sh, NO_TRIANGLE);

    // world = translate(bob) * rotateX(-pitch) * rotateY(-yaw).
    let (sy, cy) = (-star.yaw).to_radians().sin_cos();
    let (sx, cx) = (-star.pitch).to_radians().sin_cos();
    let rotate = |p: [f32; 3]| {
        let (x, y, z) = (p[0] * cy + p[2] * sy, p[1], -p[0] * sy + p[2] * cy);
        [x, y * cx - z * sx, y * sx + z * cx]
    };
    let aspect = w as f32 / h as f32;
    raster.points.clear();
    raster.points.extend(model.positions.iter().map(|&p| {
        let [x, y, z] = rotate(p);
        let near = 1. / (CAMERA - z);
        let nx = x * near / (FOV_TAN * aspect);
        let ny = (y + star.bob) * near / FOV_TAN;
        [(nx + 1.) / 2. * sw as f32, (1. - ny) / 2. * sh as f32, near]
    }));

    // The weights of the triangle's corners at a point.
    let weights = |[a, b, c]: [[f32; 3]; 3], x: f32, y: f32, k: f32| {
        let wa = ((b[0] - x) * (c[1] - y) - (c[0] - x) * (b[1] - y)) * k;
        let wb = ((c[0] - x) * (a[1] - y) - (a[0] - x) * (c[1] - y)) * k;
        [wa, wb, 1. - wa - wb]
    };
    let area =
        |[a, b, c]: [[f32; 3]; 3]| (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    let corners = |points: &[[f32; 3]], id: usize| {
        let at = |k: usize| points[model.vertices[id * 3 + k].position as usize];
        [at(0), at(1), at(2)]
    };
    for id in 0..model.vertices.len() / 3 {
        let t = corners(&raster.points, id);
        let s = area(t);
        if s.abs() < 1e-6 {
            continue;
        }
        let k = 1. / s;
        let low = |i: usize| t[0][i].min(t[1][i]).min(t[2][i]);
        let high = |i: usize| t[0][i].max(t[1][i]).max(t[2][i]);
        let first = |v: f32| (v - 0.5).ceil().max(0.) as usize;
        let last = |v: f32, n: usize| ((v - 0.5).floor() + 1.).clamp(0., n as f32) as usize;
        for y in first(low(1))..last(high(1), sh) {
            for x in first(low(0))..last(high(0), sw) {
                let [a, b, c] = weights(t, x as f32 + 0.5, y as f32 + 0.5, k);
                if a < 0. || b < 0. || c < 0. {
                    continue;
                }
                let near = a * t[0][2] + b * t[1][2] + c * t[2][2];
                let at = y * sw + x;
                if near > raster.depth[at] {
                    raster.depth[at] = near;
                    raster.triangle[at] = id as u32;
                }
            }
        }
    }

    // `premium_star.frag`.
    let light = |l: [f32; 3]| normalize([l[0], l[1], l[2] + 1.]);
    let light2 = light([-400., 400., 400.]);
    let light4 = light([0., 0., 100.]);
    let light_normal = light([100., -200., 400.]);
    let (c1, c2) = (
        [colors.0.r, colors.0.g, colors.0.b],
        [colors.1.r, colors.1.g, colors.1.b],
    );
    let pixels = out.pixels_mut();
    for y in 0..h {
        for x in 0..w {
            let mut covered = 0;
            let (mut near, mut found) = (0., (0, 0));
            for dy in 0..SAMPLES {
                for dx in 0..SAMPLES {
                    let (px, py) = (x * SAMPLES + dx, y * SAMPLES + dy);
                    let depth = raster.depth[py * sw + px];
                    if depth > 0. {
                        covered += 1;
                    }
                    if depth > near {
                        (near, found) = (depth, (px, py));
                    }
                }
            }
            if covered == 0 {
                continue;
            }
            let id = raster.triangle[found.1 * sw + found.0] as usize;
            let t = corners(&raster.points, id);
            let bary = weights(t, found.0 as f32 + 0.5, found.1 as f32 + 0.5, 1. / area(t));
            let mut normal = [0.; 3];
            let mut uv = [0.; 2];
            let mut place = [0.; 3];
            for k in 0..3 {
                let v = &model.vertices[id * 3 + k];
                let share = bary[k] * t[k][2] / near;
                for (sum, part) in normal.iter_mut().zip(v.normal) {
                    *sum += part * share;
                }
                uv[0] += v.uv[0] * share;
                uv[1] += v.uv[1] * share;
                let at = model.positions[v.position as usize];
                for (sum, part) in place.iter_mut().zip(at) {
                    *sum += part * share;
                }
            }
            let cover = covered as f32 / (SAMPLES * SAMPLES) as f32;
            if golden {
                let flat = normal[2];
                let normal = normalize(rotate(normal));
                let fleck = model.flecks(
                    (uv[0] - 0.7 * star.shimmer) * 2.,
                    (uv[1] + 0.7 * star.shimmer) * 2.,
                );
                let edge = model.border(uv);
                let rgb = golden_pixel(place, normal, flat, edge, fleck, (c1, c2));
                let to = |v: f32| (v.clamp(0., 1.) * alpha * cover * 255. + 0.5) as u8;
                let [r, g, b] = rgb.map(to);
                if let Some(color) =
                    resvg::tiny_skia::PremultipliedColorU8::from_rgba(r, g, b, to(1.))
                {
                    pixels[y * w + x] = color;
                }
                continue;
            }
            let normal = normalize(rotate(normal));
            let fleck = model.flecks((uv[0] - star.shimmer) * 2., (uv[1] + star.shimmer) * 2.);
            let fleck = normalize(fleck.map(|v| v * 2. - 1.));
            let bumped = normalize([
                normal[0] + fleck[0],
                normal[1] + fleck[1],
                normal[2] + fleck[2],
            ]);
            let shine = |n: [f32; 3], l: [f32; 3], power: i32| dot(n, l).max(0.).powi(power);
            let spec = model.border(uv)
                * (shine(normal, light2, 128) * SPEC1 + shine(normal, light4, 30) * SPEC2);
            let glint =
                (shine(bumped, light_normal, 128) + shine(bumped, light2, 128)) * NORMAL_SPEC;
            let mix = (uv[0] - 1.).hypot(uv[1]);
            let opacity = normal[2].clamp(1. - DIFFUSE, 1.) * alpha;
            let rgb: [f32; 3] = std::array::from_fn(|i| {
                ((c1[i] + (c2[i] - c1[i]) * mix + spec + glint).max(0.) * opacity).min(1.) * cover
            });
            // The light brighter than the opacity adds to what is behind.
            let a = (opacity * cover).max(rgb[0]).max(rgb[1]).max(rgb[2]);
            let to = |v: f32| (v * 255. + 0.5) as u8;
            if let Some(color) = resvg::tiny_skia::PremultipliedColorU8::from_rgba(
                to(rgb[0]),
                to(rgb[1]),
                to(rgb[2]),
                to(a),
            ) {
                pixels[y * w + x] = color;
            }
        }
    }
    Some(out)
}

/// `goldenStar()` of `premium_star.frag`: the color of a point of the star, by its
/// place in the model, its normal (turned, and its own depth `flat`), the lines'
/// texture and the flecks' normal map.
fn golden_pixel(
    place: [f32; 3],
    norm: [f32; 3],
    flat: f32,
    edge: f32,
    fleck: [f32; 3],
    (c1, c2): ([f32; 3], [f32; 3]),
) -> [f32; 3] {
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let pos = place.map(|v| v / 100. + 0.5);
    let to = |l: [f32; 3]| normalize([l[0] - pos[0], l[1] - pos[1], l[2] - pos[2]]);
    let line = edge * flat.clamp(0., 1.);
    let share = ((pos[0] - 1.).hypot(pos[1] - 1.) - 0.05 * line).clamp(0., 1.);
    let eye = to([0.; 3]);
    let spec = |light: [f32; 3], k: f32| {
        // reflect(-light, norm)
        let l = to(light);
        let d = 2. * dot(norm, l);
        let r = std::array::from_fn(|i| d * norm[i] - l[i]);
        (k * dot(eye, r).max(0.).powi(2)).clamp(0., 1.)
    };
    let diffuse = dot(norm, to([-3., -3., 20.])).max(0.);
    let mut shine = line * spec([-1., 0.7, 0.2], 2.) / 6.
        + line * spec([8., 0.7, 0.5], 2.) / 6.
        + spec([-3., -3., 0.5], 2.) / 4.
        + spec([4., 3., 2.5], 1.5) / 6.
        + spec([-33., 0.5, 30.], 2.) / 12.;
    shine = shine.clamp(0., 0.7);
    let soft = mix(0.8, 1., line) / 8.;
    for light in [[10., 0.5, 3.3], [-10., 0.5, 3.7], [0.5, 12., 1.5]] {
        shine += soft * spec(light, 2.);
    }
    let shine = shine.clamp(0., 0.9);
    let fleck = normalize(fleck.map(|v| 1. - v));
    let flecks = spec([1.2, -0.2, 0.5], 2.) * flat.abs() * fleck[2];
    let flecks = flecks.clamp(0.2, 0.3) - 0.2;
    std::array::from_fn(|i| {
        let base = mix(c1[i], c2[i], share) * (0.8 + 0.3 * diffuse);
        let bright = mix(1.8, 2., line) * c1[i];
        mix(mix(base, bright, shine), bright, flecks)
    })
}

// ----- The Premium cover -----

/// `kStar3dScale`, `kStarParticlesFieldScale`, `kParticleCount`.
const STAR_SCALE: f32 = 2.;
const FIELD_SCALE: f32 = 3.;
const COVER_PARTICLES: usize = 100;
/// `kGlyphParticleCount`.
const GOLDEN_PARTICLES: usize = 75;
/// The page comes in for this long before the star turns (`showFinished`).
const SHOW_MS: f32 = 200.;

struct Cover {
    golden: bool,
    clock: Clock,
    random: Random,
    star: Star,
    particles: StarParticles,
    entered: bool,
    raster: Raster,
}

thread_local! {
    static COVER: RefCell<Option<Cover>> = const { RefCell::new(None) };
    static ROWS: RefCell<HashMap<&'static str, (Clock, StarParticles)>> =
        RefCell::new(HashMap::new());
    static COCOON: RefCell<Option<MiniStars>> = const { RefCell::new(None) };
}

/// The page is opened again: the star enters with its turn.
pub(super) fn open_cover() {
    COVER.with(|c| *c.borrow_mut() = None);
    // The model is read before the first frame needs it.
    std::thread::spawn(|| LazyLock::force(&MODEL).vertices.len());
}

/// The mouse took the star.
pub(super) fn press_star(at: gpui::Point<Pixels>) {
    COVER.with(|c| {
        if let Some(cover) = c.borrow_mut().as_mut() {
            cover.star.drag = Some((f32::from(at.x), f32::from(at.y)));
            cover.star.gesture = None;
            cover.star.idle_at = None;
            cover.entered = true;
        }
    });
}

fn drag_star(at: gpui::Point<Pixels>) -> bool {
    COVER.with(|c| {
        let mut c = c.borrow_mut();
        let Some(star) = c.as_mut().map(|c| &mut c.star) else {
            return false;
        };
        let Some(last) = star.drag else {
            return false;
        };
        let at = (f32::from(at.x), f32::from(at.y));
        star.yaw -= (at.0 - last.0) * DRAG_YAW;
        star.pitch = (star.pitch - (at.1 - last.1) * DRAG_PITCH).clamp(-MAX_PITCH, MAX_PITCH);
        star.drag = Some(at);
        true
    })
}

fn release_star() -> bool {
    COVER.with(|c| {
        let mut c = c.borrow_mut();
        let Some(cover) = c.as_mut().filter(|c| c.star.drag.is_some()) else {
            return false;
        };
        cover.star.drag = None;
        let now = cover.clock.now;
        let strength = cover.star.back_spring(now);
        if strength > 0. {
            cover.particles.fling(now, strength);
        }
        true
    })
}

/// The star in its particles over the whole cover: `star` is `starRect` in the
/// cover (left, top, width, height), `field` its full size.
pub(super) fn cover_canvas(
    star: (f32, f32, f32, f32),
    opacity: f32,
    star_colors: (Rgba, Rgba),
    particle_color: Rgba,
) -> gpui::Canvas<()> {
    let look = Look {
        star: star_colors,
        particles: (particle_color, particle_color),
        golden: false,
    };
    any_cover(star, opacity, look)
}

/// The same with the golden star and its own particles (`star3dGolden`).
pub(super) fn golden_cover(star: (f32, f32, f32, f32), opacity: f32) -> gpui::Canvas<()> {
    let look = Look {
        star: (gpui::rgb(0xfec846), gpui::rgb(0xec920a)),
        particles: (gpui::rgb(0xfa5416), gpui::rgb(0xffc837)),
        golden: true,
    };
    any_cover(star, opacity, look)
}

#[derive(Clone, Copy)]
struct Look {
    star: (Rgba, Rgba),
    particles: (Rgba, Rgba),
    golden: bool,
}

fn any_cover(star: (f32, f32, f32, f32), opacity: f32, look: Look) -> gpui::Canvas<()> {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            paint_cover(bounds, star, opacity, look, window);
            window.on_mouse_event(|e: &gpui::MouseMoveEvent, phase, window, _| {
                if phase == gpui::DispatchPhase::Capture && drag_star(e.position) {
                    window.refresh();
                }
            });
            window.on_mouse_event(|_: &gpui::MouseUpEvent, phase, window, _| {
                if phase == gpui::DispatchPhase::Capture && release_star() {
                    window.refresh();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn paint_cover(
    bounds: Bounds<Pixels>,
    (left, top, width, height): (f32, f32, f32, f32),
    opacity: f32,
    look: Look,
    window: &mut Window,
) {
    if opacity <= 0. {
        return;
    }
    let scale = window.scale_factor();
    let device = |v: Pixels| (f32::from(v) * scale).round();
    let (w, h) = (device(bounds.size.width), device(bounds.size.height));
    let Some(mut out) = Pixmap::new(w.max(1.) as u32, h.max(1.) as u32) else {
        return;
    };
    let unit = scale;
    let center = ((left + width / 2.) * scale, (top + height / 2.) * scale);
    let fast = COVER.with(|c| {
        let mut c = c.borrow_mut();
        // Each page's star has its own particles.
        if c.as_ref().is_some_and(|c| c.golden != look.golden) {
            *c = None;
        }
        let cover = c.get_or_insert_with(|| Cover {
            golden: look.golden,
            clock: Clock::new(),
            random: Random::new(),
            star: Star::default(),
            particles: match look.golden {
                true => StarParticles::new(GOLDEN_PARTICLES, true),
                false => StarParticles::new(COVER_PARTICLES, false),
            },
            entered: false,
            raster: Raster::default(),
        });
        let dt = cover.clock.tick();
        let now = cover.clock.now;
        if !cover.entered && now >= SHOW_MS + ENTER_DELAY {
            // A whole turn back to the shown pose, so nothing jumps.
            cover.entered = true;
            cover.star.yaw += ENTER_YAW;
            let strength = cover.star.back_spring(now);
            cover.particles.fling(now, strength);
        }
        cover.star.tick(now, dt, &mut cover.random);
        let radius = width.min(height) * scale * FIELD_SCALE / 2. / unit;
        cover.particles.tick(now, dt, radius);
        let colors = look.particles;
        (cover.particles).paint(&mut out, now, center, radius, unit, 1., colors, opacity);
        let side = |v: f32| ((v * scale * STAR_SCALE).round() as usize).max(1);
        let (sw, sh) = (side(width), side(height));
        let image = render_star(
            &mut cover.raster,
            &cover.star,
            (sw, sh),
            look.star,
            opacity,
            look.golden,
        );
        if let Some(image) = image {
            out.draw_pixmap(
                (center.0 - sw as f32 / 2.).round() as i32,
                (center.1 - sh as f32 / 2.).round() as i32,
                image.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        cover.star.moving() || cover.particles.fling.is_some()
    });
    crate::repaint::after_ms(if fast { FAST_MS } else { CALM_MS });
    let origin = (device(bounds.origin.x), device(bounds.origin.y));
    crate::vector::paint_animated("premium-cover", origin, &out, window);
}

// ----- "Telegram Premium" and "My Stars" in Settings -----

/// `AddPremiumStar`: `kParticleCount`, `kParticleScale`.
const ROW_PARTICLES: usize = 16;
const ROW_SCALE: f32 = 0.5;

/// The particles around a row's star, in a square of the row's height.
pub(super) fn row_stars(key: &'static str, colors: (Rgba, Rgba), glyph: bool) -> gpui::Canvas<()> {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let scale = window.scale_factor();
            let side = (f32::from(bounds.size.height) * scale).round();
            let unit = scale;
            let Some(mut out) = Pixmap::new(side.max(1.) as u32, side.max(1.) as u32) else {
                return;
            };
            ROWS.with(|rows| {
                let mut rows = rows.borrow_mut();
                let (clock, particles) = rows
                    .entry(key)
                    .or_insert_with(|| (Clock::new(), StarParticles::new(ROW_PARTICLES, glyph)));
                let dt = clock.tick();
                let radius = side / unit / 2.;
                particles.tick(clock.now, dt, radius);
                let center = (side / 2., side / 2.);
                let now = clock.now;
                particles.paint(&mut out, now, center, radius, unit, ROW_SCALE, colors, 1.);
            });
            crate::repaint::after_ms(CALM_MS);
            let device = |v: Pixels| (f32::from(v) * scale).round();
            let origin = (device(bounds.origin.x), device(bounds.origin.y));
            crate::vector::paint_animated(key, origin, &out, window);
        },
    )
}

// ----- `Ui::StarParticles`, `Type::RadialInside` -----

struct MiniStar {
    color: usize,
    at: (f32, f32),
    speed: (f32, f32),
    rotation: f32,
    turn: f32,
    size: f32,
    alpha: f32,
}

struct MiniStars {
    clock: Clock,
    list: Vec<MiniStar>,
}

const MINI_COUNT: usize = 50;
const MINI_COLORS: usize = 12;
const MINI_SPEED: f32 = 0.05;

impl MiniStars {
    fn new() -> MiniStars {
        let mut random = Random::new();
        let r = &mut random;
        let list = (0..MINI_COUNT)
            .map(|_| {
                let angle = r.unit() * TAU;
                let speed = 0.3 + r.unit() * 0.5;
                MiniStar {
                    at: (r.unit(), r.unit()),
                    size: 0.3 + r.unit() * 0.7,
                    rotation: r.unit() * 360.,
                    turn: (r.unit() - 0.5) * 180.,
                    alpha: 0.3 + r.unit() * 0.7,
                    speed: (-angle.cos() * speed, -angle.sin() * speed),
                    color: r.index(MINI_COLORS),
                }
            })
            .collect();
        MiniStars {
            clock: Clock::new(),
            list,
        }
    }
}

/// A four-pointed star of radius 1 around (0, 0), its inner corners at `inner`.
pub(super) fn four_point_star(inner: f32) -> Option<resvg::tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for i in 0..8 {
        let angle = PI * i as f32 / 4. - PI / 2.;
        let r = if i % 2 == 0 { 1. } else { inner };
        let (x, y) = (r * angle.cos(), r * angle.sin());
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
    pb.finish()
}

/// The stars that fly out of the Cocoon's egg; the canvas is their rectangle,
/// `side` a star's size, `colors` the ends of their colors.
pub(super) fn cocoon_stars(side: f32, colors: (Rgba, Rgba)) -> gpui::Canvas<()> {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let scale = window.scale_factor();
            let device = |v: Pixels| (f32::from(v) * scale).round();
            let (w, h) = (device(bounds.size.width), device(bounds.size.height));
            // The stars go out of the rectangle by a tenth of it.
            let (mx, my) = ((w * 0.15).ceil(), (h * 0.15).ceil());
            let Some(mut out) = Pixmap::new((w + 2. * mx) as u32, (h + 2. * my) as u32) else {
                return;
            };
            let Some(path) = four_point_star(0.4) else {
                return;
            };
            COCOON.with(|c| {
                let mut c = c.borrow_mut();
                let stars = c.get_or_insert_with(MiniStars::new);
                let dt = stars.clock.tick() / 1000.;
                for s in &mut stars.list {
                    s.at.0 += s.speed.0 * MINI_SPEED * dt;
                    s.at.1 += s.speed.1 * MINI_SPEED * dt;
                    s.rotation += s.turn * dt;
                    let inside = -0.1..=1.1;
                    if !inside.contains(&s.at.0) || !inside.contains(&s.at.1) {
                        s.at = (0.5, 0.5);
                    }
                    let t = s.color as f32 / (MINI_COLORS - 1) as f32;
                    let paint = paint_of(mix_rgb(colors.0, colors.1, t), s.alpha);
                    let r = side * scale * s.size / 2.;
                    let at = Transform::from_translate(mx + s.at.0 * w, my + s.at.1 * h)
                        .pre_rotate(s.rotation)
                        .pre_scale(r, r);
                    out.fill_path(&path, &paint, FillRule::Winding, at, None);
                }
            });
            crate::repaint::after_ms(CALM_MS);
            let origin = (device(bounds.origin.x) - mx, device(bounds.origin.y) - my);
            crate::vector::paint_animated("cocoon-stars", origin, &out, window);
        },
    )
}

// ----- `Ui::Premium::ColoredMiniStars`, `MiniStarsType::BiStars` -----

struct FlyingStar {
    birth: f32,
    death: f32,
    angle: f32,
    size: f32,
    sin: f32,
}

struct FlyingStars {
    clock: Clock,
    random: Random,
    next_birth: f32,
    list: Vec<FlyingStar>,
}

thread_local! {
    static FLYING: RefCell<HashMap<&'static str, FlyingStars>> = RefCell::new(HashMap::new());
}

impl FlyingStars {
    fn tick(&mut self) -> f32 {
        // `_availableAngles`.
        const ANGLES: [(f32, f32); 4] = [(-10., 40.), (150., 40.), (195., 50.), (-65., 50.)];
        self.clock.tick();
        let now = self.clock.now;
        self.list.retain(|s| now <= s.death);
        if now > self.next_birth {
            let r = &mut self.random;
            self.next_birth = now + 30. + r.unit() * 40.;
            let (from, length) = ANGLES[r.index(ANGLES.len())];
            let side = if r.unit() < 0.5 { -1. } else { 1. };
            self.list.push(FlyingStar {
                birth: now,
                death: now + 1500. + r.unit() * 500.,
                angle: (from + r.unit() * length).to_radians(),
                size: 5. + r.unit() * 5.,
                sin: side * (0.1 + r.unit() * 1.9),
            });
        }
        now
    }
}

/// Stars flying out of the middle to the sides; the canvas is `setSize`'s rectangle,
/// the colors go from its left to its right.
pub(super) fn mini_stars(key: &'static str, colors: (Rgba, Rgba)) -> gpui::Canvas<()> {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let scale = window.scale_factor();
            let device = |v: Pixels| (f32::from(v) * scale).round();
            let (w, h) = (device(bounds.size.width), device(bounds.size.height));
            let Some(mut out) = Pixmap::new(w.max(1.) as u32, h.max(1.) as u32) else {
                return;
            };
            FLYING.with(|all| {
                let mut all = all.borrow_mut();
                let stars = all.entry(key).or_insert_with(|| FlyingStars {
                    clock: Clock::new(),
                    random: Random::new(),
                    next_birth: 0.,
                    list: Vec::new(),
                });
                let now = stars.tick();
                for s in &stars.list {
                    let progress = (now - s.birth) / (s.death - s.birth);
                    let appear = (progress / 0.2).clamp(0., 1.);
                    let left = 1. - (progress - 0.8).clamp(0., 1.) / 0.2;
                    let (sin, cos) = s.angle.sin_cos();
                    let far = 0.5 + progress;
                    // The rectangle is a third of the size, the way two thirds of it.
                    let x = w / 2. + w / 4.5 * cos * far;
                    let y = h / 2. + h / 4.5 * sin * far;
                    let bend = 1. + 0.1 * (s.sin * progress * TAU).sin();
                    let side = s.size * scale * appear;
                    let wide = cos.abs() >= sin.abs();
                    let sw = side * if wide { left } else { 1. } / bend;
                    let sh = side * if wide { 1. } else { left } * bend;
                    if sw < 0.5 || sh < 0.5 {
                        continue;
                    }
                    let color = mix_rgb(colors.0, colors.1, (x / w).clamp(0., 1.));
                    let paint = paint_of(color, left * appear);
                    let at = Transform::from_translate(x - sw / 2., y - sh / 2.).pre_scale(sw, sh);
                    if let Some(path) = &*STAR_PATH {
                        out.fill_path(path, &paint, FillRule::EvenOdd, at, None);
                    }
                }
            });
            crate::repaint::after_ms(CALM_MS);
            let origin = (device(bounds.origin.x), device(bounds.origin.y));
            crate::vector::paint_animated(key, origin, &out, window);
        },
    )
}

/// The icon's star in a square of side 1.
static STAR_PATH: LazyLock<Option<resvg::tiny_skia::Path>> = LazyLock::new(|| {
    fn first(group: &resvg::usvg::Group) -> Option<resvg::tiny_skia::Path> {
        group.children().iter().find_map(|node| match node {
            resvg::usvg::Node::Path(p) => p.data().clone().transform(p.abs_transform()),
            resvg::usvg::Node::Group(g) => first(g),
            _ => None,
        })
    }
    let svg = include_str!("../../../../assets/tdesktop-icons/settings__star.svg")
        .replace("gradientPlaceholder", "");
    let options = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_str(&svg, &options).ok()?;
    let size = tree.size();
    first(tree.root())?.transform(Transform::from_scale(1. / size.width(), 1. / size.height()))
});

#[cfg(test)]
mod tests {
    use super::*;

    fn white() -> Rgba {
        gpui::rgb(0xffffff)
    }

    #[test]
    fn star_model() {
        let model = &*MODEL;
        assert_eq!(model.positions.len(), 3889);
        assert_eq!(model.vertices.len(), 6575 * 3);
        assert_eq!(model.flecks_side, 128);
        assert!(model.border.iter().any(|&v| v > 0.9));
        assert!(model.border.iter().any(|&v| v < 0.1));
    }

    #[test]
    fn star_is_drawn_in_the_middle() {
        let mut raster = Raster::default();
        let star = Star::default();
        let image = render_star(
            &mut raster,
            &star,
            (168, 162),
            (white(), white()),
            1.,
            false,
        )
        .unwrap();
        let alpha = |x, y| image.pixel(x, y).unwrap().alpha();
        assert!(alpha(84, 81) > 200);
        assert_eq!(alpha(2, 2), 0);
        assert_eq!(alpha(165, 160), 0);
        // Turned by a quarter it is seen from its thin side.
        let side = Star {
            yaw: 90.,
            ..Star::default()
        };
        let thin = render_star(
            &mut raster,
            &side,
            (168, 162),
            (white(), white()),
            1.,
            false,
        )
        .unwrap();
        let width = |i: &Pixmap| {
            (0..168)
                .filter(|&x| i.pixel(x, 75).unwrap().alpha() > 0)
                .count()
        };
        assert!(width(&thin) * 2 < width(&image));
    }

    #[test]
    fn gestures_end_at_the_front() {
        let mut star = Star::default();
        let mut random = Random::new();
        let mut now = 0.;
        star.yaw = ENTER_YAW;
        assert_eq!(star.back_spring(now), 360.);
        for _ in 0..40 {
            now += 16.;
            star.tick(now, 16., &mut random);
        }
        assert_eq!((star.yaw, star.pitch, star.bob), (0., 0., 0.));
        assert!(!star.moving());
        // It waits, then plays the five idle gestures, each to its end.
        for _ in 0..5 {
            while !star.moving() {
                now += 16.;
                star.tick(now, 16., &mut random);
            }
            while star.moving() {
                now += 16.;
                star.tick(now, 16., &mut random);
            }
            assert_eq!((star.yaw, star.pitch, star.bob), (0., 0., 0.));
        }
    }

    #[test]
    fn particles_stay_near_the_field() {
        let mut particles = StarParticles::new(100, false);
        let mut now = 0.;
        particles.fling(now, 360.);
        for _ in 0..300 {
            now += 16.;
            particles.tick(now, 16., 121.);
            assert_eq!(particles.list.len(), 100);
            for p in &particles.list {
                assert!(p.radius * 121. + p.distance <= 121. * BOUNDS_FACTOR);
            }
        }
        assert!(particles.fling.is_none());
    }

    #[test]
    fn easings() {
        for easing in [
            Easing::Linear,
            Easing::Default,
            Easing::EaseOut,
            Easing::EaseOutQuint,
            Easing::Overshoot,
        ] {
            assert!(easing.at(0.).abs() < 0.001);
            assert!((easing.at(1.) - 1.).abs() < 0.001);
        }
        assert_eq!(value_at(&[0., 2., -3.], 0.75), -0.5);
    }

    /// Writes frames of the star to look at (`STAR_PNG`: a folder).
    #[test]
    #[ignore]
    fn star_png() {
        let Ok(folder) = std::env::var("STAR_PNG") else {
            return;
        };
        let mut raster = Raster::default();
        let started = Instant::now();
        for (i, yaw) in [0., 30., 60., 90., 150., 180.].into_iter().enumerate() {
            let star = Star {
                yaw,
                ..Star::default()
            };
            let colors = (gpui::rgb(0x6b93ff), gpui::rgb(0x976fff));
            let image = render_star(&mut raster, &star, (210, 203), colors, 1., false).unwrap();
            image.save_png(format!("{folder}/star{i}.png")).unwrap();
            let gold = (gpui::rgb(0xfec846), gpui::rgb(0xec920a));
            let image = render_star(&mut raster, &star, (210, 203), gold, 1., true).unwrap();
            image.save_png(format!("{folder}/gold{i}.png")).unwrap();
        }
        println!("{:?} a frame with its file", started.elapsed() / 6);
    }
}
