//! The animated header of "Private by Design" (`settings_dictation_header.cpp`):
//! the voice's bars come from the left, break into dust near the button, the
//! dust circles into it (its blobs grow with what arrives), little stars are
//! pulled in from around, and the text leaves to the right. Everything but the
//! text is drawn into one image a frame.

use std::cell::RefCell;
use std::f32::consts::{PI, TAU};
use std::time::Instant;

use gpui::{Bounds, Pixels, Window};
use resvg::tiny_skia::{
    FillRule, FilterQuality, LineCap, LineJoin, PathBuilder, Pixmap, PixmapPaint,
    PremultipliedColorU8, Stroke, Transform,
};

use super::premium_fx::{four_point_star, mix_rgb, paint_of};
use super::record_bar::{BLOB_ALPHA, Blobs};
use crate::icons::Icon;
use crate::scale;

/// `settingsDictationHeader*`.
pub(super) const HEADER_HEIGHT: f32 = 168.;
const HEADER_FONT: f32 = 20.;
const BAR_WIDTH: f32 = 3.;
const BAR_STEP: f32 = 6.;
const BAR_MIN: f32 = 5.;
const BAR_MAX: f32 = 38.;
const BARS_FADE: f32 = 43.;
const BREAK_DISTANCE: f32 = 86.;
const GRAVITY_PULL: f32 = 16.;
const GRAVITY_REACH: f32 = 32.;
const TEXT_START: f32 = 30.;
/// `kSpeed`, `kButtonBreath`, `kMicScale`, `kTextFadeIn/Out`, `kTextOpacity`.
const SPEED: f32 = 48.;
const BUTTON_BREATH: f32 = 0.012;
const MIC_SCALE: f32 = 1.25;
const TEXT_FADE_IN: f32 = 0.17;
const TEXT_FADE_OUT: f32 = 0.62;
const TEXT_OPACITY: f32 = 0.85;
/// The button: `settingsDictationArt` grown by `settingsAgeVerifyIconPadding`.
const ART_PADDING: f32 = 16.;
const SAMPLE: &str = "Hey! Running ten minutes late, see you at the café near the station  ·  ";

/// `settingsDictationHeaderBlobSize` over the blobs' own size
/// (`2 * historyRecordMajorBlobMaxRadius`), `kBlobMaxLevel`, `kBlobLevelLimit`.
const BLOB_SCALE: f32 = 160. / 100.;
const BLOB_MAX_LEVEL: f32 = 4.;
const BLOB_LEVEL_LIMIT: f32 = 2.4;
/// `settingsDictationHeaderDust*`, `...GrainCell`, `...Spark*`, `...Star*`.
const DUST_TARGET: f32 = 30.;
const DUST_FADE_START: f32 = 44.;
const DUST_FADE_END: f32 = 34.;
const DUST_ARRIVING: f32 = 48.;
const GRAIN_CELL: f32 = 1.4;
const SPARK_RADIUS: (f32, f32) = (56., 96.);
const SPARK_END: f32 = 36.;
const STAR_OUTER: (f32, f32) = (2.8, 5.6);
/// The four-pointed star's inner corners (`FourPointStarArgs::corner` 0.85).
const STAR_INNER: f32 = 0.15 * std::f32::consts::SQRT_2;
const BAR_SAMPLES: usize = 7;
const GRAIN_COLUMNS: i64 = 2;
const GRAINS_PER_LEVEL: f32 = 60.;
const DETACH_SPREAD: f32 = 0.18;
const QUICK_FLIGHT: (f32, f32) = (0.9, 0.5);
const ORBIT_FLIGHT: (f32, f32) = (2.8, 1.2);
const ORBIT_SHARE: f32 = 0.55;
const LIGHT_SHARE: f32 = 0.2;
const LIGHT_MIX: f32 = 0.45;
const MIN_ALPHA: f32 = 0.08;
const BUTTON_GULP: f32 = 0.04;
const GULP_GRAINS: f32 = 70.;
/// `kGulpEase` of a frame, 60 a second.
const GULP_EASE: f32 = 0.18;
const SPARK_INTERVAL: f32 = 0.08;
const SPARK_LIFE: (f32, f32) = (2.8, 1.4);
const SPARK_APPEAR: f32 = 0.35;
const SPARK_STARS: f32 = 0.3;
const STAR_SPIN: f32 = 1.2;

#[derive(Clone, Copy)]
pub(super) struct HeaderColors {
    pub(super) accent: gpui::Rgba,
    pub(super) bg: gpui::Rgba,
    /// `settingsDictationArt`'s `windowFgActive`.
    pub(super) art: tdr_theme::Color,
}

/// `Noise`: a stable pseudo-random value in 0..1 for (a, b, salt).
fn noise(a: i64, b: i64, salt: i64) -> f32 {
    let mut x = (a as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (b as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ (salt as u64).wrapping_mul(0x1656_67b1_9e37_79f9)
        ^ 0x5eec4;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^= x >> 33;
    (x % (1 << 24)) as f32 / (1 << 24) as f32
}

/// `GenerateLevels`: syllables of loud bars between short pauses.
fn levels() -> &'static [f32] {
    static LEVELS: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    LEVELS.get_or_init(|| {
        let mut result = Vec::new();
        let mut n = 0i64;
        let mut random = |lo: f32, hi: f32| {
            n += 1;
            lo + (hi - lo) * noise(n, 7, 3)
        };
        while result.len() < 140 {
            let syllables = 1 + (random(0., 2.999) as usize);
            let loudness = random(0.55, 1.);
            for _ in 0..syllables {
                let length = 3 + (random(0., 3.999) as usize);
                let peak = loudness * random(0.7, 1.);
                for j in 0..length {
                    let shape = (std::f32::consts::PI * (j as f32 + 0.5) / length as f32)
                        .sin()
                        .powf(0.7);
                    let jitter = random(0.82, 1.18);
                    result.push((peak * shape * jitter).clamp(0.06, 1.));
                }
            }
            let pause = 1 + (random(0., 2.999) as usize);
            for _ in 0..pause {
                result.push(random(0.04, 0.12));
            }
        }
        result
    })
}

/// `Header::barHeight`.
fn bar_height(k: i64, x: f32, at: f32) -> f32 {
    let levels = levels();
    let count = levels.len() as i64;
    let loudness = levels[(((k % count) + count) % count) as usize];
    let frequency = 0.6 + 0.7 * noise(k, 0, 20);
    let pulse = 0.5 + 0.5 * (std::f32::consts::TAU * (frequency * at + noise(k, 0, 21))).sin();
    let ripple = 0.5 + 0.5 * (x * 0.04 - at * 3.).sin();
    let level = (loudness * (0.45 + 0.4 * pulse + 0.25 * ripple)).min(1.);
    BAR_MIN + (BAR_MAX - BAR_MIN) * level
}

/// `Gravity`: a bar's point pulled towards the button near it.
fn gravity((x, y): (f32, f32), time: f32) -> (f32, f32) {
    let distance = x.hypot(y).max(1.);
    let pull = (GRAVITY_PULL * 1.6)
        .min(GRAVITY_PULL * ((BREAK_DISTANCE - distance) / GRAVITY_REACH).exp());
    let closeness = pull / GRAVITY_PULL;
    let factor = pull.min(distance - 24.) / distance;
    let bow = 4.5 * closeness * (1. - y * y / (24. * 24.)).max(0.);
    let squeeze = 0.12 * closeness.min(1.) * y;
    let wave = 0.5 * closeness * closeness * (y * 0.18 - time * 9.).sin();
    (x * (1. - factor) + bow + wave, y * (1. - factor) - squeeze)
}

pub(super) fn with_alpha(color: gpui::Rgba, a: f32) -> gpui::Rgba {
    gpui::Rgba {
        a: color.a * a,
        ..color
    }
}

/// What a frame keeps for the next one.
struct Motion {
    started: Instant,
    last: Instant,
    /// Seconds, stopped while the window is not active.
    time: f32,
    blobs: Blobs,
    blob_target: f32,
    gulp: f32,
    gulp_target: f32,
}

thread_local! {
    static MOTION: RefCell<Option<Motion>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct DustCounts {
    arriving: usize,
    swallowing: usize,
}

struct GrainPath {
    radius: f32,
    angle: f32,
    swirl: f32,
    puff_angle: f32,
    puff_length: f32,
    orbits: bool,
}

/// `PlaceGrain`: where the grain is and how far from the center.
fn place_grain(path: &GrainPath, p: f32) -> ((f32, f32), f32) {
    let pull = if path.orbits {
        0.1 * p + 0.9 * p * p * p
    } else {
        0.12 * p + 0.88 * p.powf(2.2)
    };
    let turn = if path.orbits {
        0.85 * p + 0.15 * p * p
    } else {
        p.powf(1.25)
    };
    let radius = DUST_TARGET + (path.radius - DUST_TARGET) * (1. - pull);
    let angle = path.angle + path.swirl * turn;
    let puff = path.puff_length * (PI * (p / 0.35).min(1.)).sin();
    let at = (
        radius * angle.cos() + puff * path.puff_angle.cos(),
        radius * angle.sin() + puff * path.puff_angle.sin(),
    );
    (at, radius)
}

/// The image of a frame with the painter's place: style pixels around the
/// button's center.
struct Canvas {
    out: Pixmap,
    center: (f32, f32),
    /// Device pixels in a style pixel.
    unit: f32,
}

impl Canvas {
    fn transform(&self) -> Transform {
        Transform::from_translate(self.center.0, self.center.1).pre_scale(self.unit, self.unit)
    }

    /// `FillGrain`: a small square (its edges are smooth).
    fn grain(&mut self, at: (f32, f32), size: f32, alpha: f32, color: gpui::Rgba) {
        if alpha < MIN_ALPHA {
            return;
        }
        let (w, h) = (self.out.width() as i32, self.out.height() as i32);
        let half = size * self.unit / 2.;
        let x = self.center.0 + at.0 * self.unit;
        let y = self.center.1 + at.1 * self.unit;
        let (x0, x1, y0, y1) = (x - half, x + half, y - half, y + half);
        let covered = |cell: i32, from: f32, to: f32| {
            (to.min(cell as f32 + 1.) - from.max(cell as f32)).clamp(0., 1.)
        };
        let pixels = self.out.pixels_mut();
        for py in (y0.floor() as i32).max(0)..(y1.ceil() as i32).min(h) {
            for px in (x0.floor() as i32).max(0)..(x1.ceil() as i32).min(w) {
                let a = covered(px, x0, x1) * covered(py, y0, y1) * alpha;
                let to = &mut pixels[(py * w + px) as usize];
                let mix = |was: u8, now: f32| {
                    (f32::from(was) * (1. - a) + now * a * 255. + 0.5).min(255.) as u8
                };
                let na = mix(to.alpha(), 1.);
                let (r, g, b) = (
                    mix(to.red(), color.r).min(na),
                    mix(to.green(), color.g).min(na),
                    mix(to.blue(), color.b).min(na),
                );
                if let Some(color) = PremultipliedColorU8::from_rgba(r, g, b, na) {
                    *to = color;
                }
            }
        }
    }

    /// `paintBars` with its fade at the left edge.
    fn bars(&mut self, time: f32, color: gpui::Rgba) {
        let shift = time * SPEED;
        let left = -self.center.0 / self.unit;
        let first = (shift / BAR_STEP).floor() as i64 + 1;
        let last = ((-BREAK_DISTANCE - left + shift + BAR_WIDTH) / BAR_STEP).floor() as i64;
        let stroke = Stroke {
            width: BAR_WIDTH,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        let paint = paint_of(color, 1.);
        let at = self.transform();
        for k in first..=last {
            let x = -BREAK_DISTANCE + shift - k as f32 * BAR_STEP;
            let half = ((bar_height(k, x, time) - BAR_WIDTH) / 2.).max(0.);
            let line_x = x + BAR_WIDTH / 2.;
            let mut pb = PathBuilder::new();
            for i in 0..BAR_SAMPLES {
                let y = -half + 2. * half * i as f32 / (BAR_SAMPLES - 1) as f32;
                let (x, y) = gravity((line_x, y), time);
                if i == 0 {
                    pb.move_to(x, y);
                } else {
                    pb.line_to(x, y);
                }
            }
            if let Some(path) = pb.finish() {
                self.out.stroke_path(&path, &paint, &stroke, at, None);
            }
        }
        let w = self.out.width() as usize;
        let fade = BARS_FADE * self.unit;
        let columns = (fade.ceil() as usize).min(w);
        for row in self.out.pixels_mut().chunks_mut(w) {
            for (x, pixel) in row[..columns].iter_mut().enumerate() {
                if pixel.alpha() == 0 {
                    continue;
                }
                let k = ((x as f32 + 0.5) / fade).min(1.);
                let to = |v: u8| (f32::from(v) * k) as u8;
                if let Some(color) = PremultipliedColorU8::from_rgba(
                    to(pixel.red()),
                    to(pixel.green()),
                    to(pixel.blue()),
                    to(pixel.alpha()),
                ) {
                    *pixel = color;
                }
            }
        }
    }

    /// `paintButton` without the microphone: the blobs and the circle.
    fn button(&mut self, blobs: &Blobs, radius: f32, color: gpui::Rgba) {
        let at = self.transform();
        let paint = paint_of(color, BLOB_ALPHA);
        for blob in &blobs.blobs {
            if let Some(path) = blob.path(BLOB_SCALE) {
                self.out
                    .fill_path(&path, &paint, FillRule::Winding, at, None);
            }
        }
        if let Some(circle) = PathBuilder::from_circle(0., 0., radius) {
            let paint = paint_of(color, 1.);
            self.out
                .fill_path(&circle, &paint, FillRule::Winding, at, None);
        }
    }

    /// `paintDust`: what the bars that came to the break point turn into.
    fn dust(&mut self, time: f32, color: gpui::Rgba) -> DustCounts {
        let light = mix_rgb(color, gpui::rgb(0xffffff), LIGHT_MIX);
        let shift = time * SPEED;
        let lifetime = DETACH_SPREAD + ORBIT_FLIGHT.0 + ORBIT_FLIGHT.1;
        let first = ((shift - lifetime * SPEED) / BAR_STEP).ceil() as i64;
        let last = (shift / BAR_STEP).floor() as i64;
        let mut counts = DustCounts::default();
        for k in first..=last {
            let since = (shift - k as f32 * BAR_STEP) / SPEED;
            let bar = bar_height(k, -BREAK_DISTANCE, time - since);
            let rows = ((bar / GRAIN_CELL).round() as i64).max(2);
            let top = -rows as f32 * GRAIN_CELL / 2.;
            for j in 0..rows * GRAIN_COLUMNS {
                let grid = (
                    -BREAK_DISTANCE + ((j % GRAIN_COLUMNS) as f32 + 0.5) * GRAIN_CELL,
                    top + ((j / GRAIN_COLUMNS) as f32 + 0.5) * GRAIN_CELL,
                );
                self.dust_grain((k, j), grid, since, time, (color, light), &mut counts);
            }
        }
        counts
    }

    /// `paintGrain`.
    fn dust_grain(
        &mut self,
        (k, j): (i64, i64),
        grid: (f32, f32),
        since: f32,
        time: f32,
        (color, light): (gpui::Rgba, gpui::Rgba),
        counts: &mut DustCounts,
    ) {
        let detach = DETACH_SPREAD * noise(k, j, 0);
        let orbits = noise(k, j, 9) < ORBIT_SHARE;
        let (from, range) = if orbits { ORBIT_FLIGHT } else { QUICK_FLIGHT };
        let flight = from + range * noise(k, j, 1);
        let progress = (since - detach) / flight;
        if progress >= 1. {
            return;
        }
        if progress < 0. {
            let at = gravity((grid.0 + since * SPEED, grid.1), time);
            self.grain(at, GRAIN_CELL * 1.05, 1., color);
            return;
        }
        let start = gravity((grid.0 + detach * SPEED, grid.1), time);
        let swirl = if orbits {
            6. + 3. * noise(k, j, 3)
        } else {
            let side = if noise(k, j, 2) < 0.5 { 1. } else { -1. };
            side * (1.6 + 1.4 * noise(k, j, 3))
        };
        let path = GrainPath {
            radius: start.0.hypot(start.1),
            angle: start.1.atan2(start.0),
            swirl,
            puff_angle: TAU * noise(k, j, 7),
            puff_length: 5. + 11. * noise(k, j, 8),
            orbits,
        };
        let (at, radius) = place_grain(&path, progress);
        let fade = ((radius - DUST_FADE_END) / (DUST_FADE_START - DUST_FADE_END)).clamp(0., 1.);
        let size = (1. + noise(k, j, 6)) * (1. - 0.35 * progress * progress);
        let alpha = (0.6 + 0.4 * noise(k, j, 4)) * fade;
        let color = if noise(k, j, 5) < LIGHT_SHARE {
            light
        } else {
            color
        };
        self.grain(at, size, alpha, color);
        if progress > if orbits { 0.82 } else { 0.6 } {
            let back = if orbits { 0.015 } else { 0.035 };
            let (at, _) = place_grain(&path, progress - back);
            self.grain(at, size * 0.8, alpha * 0.45, color);
        }
        if radius < DUST_ARRIVING {
            counts.arriving += 1;
        }
        if radius < DUST_FADE_START {
            counts.swallowing += 1;
        }
    }

    /// `paintSparks`: the dots and stars pulled in from around the button.
    fn sparks(&mut self, time: f32, blob_target: f32, color: gpui::Rgba) {
        let first = ((time - SPARK_LIFE.0 - SPARK_LIFE.1) / SPARK_INTERVAL).floor() as i64;
        let last = (time / SPARK_INTERVAL).floor() as i64;
        let shine = 0.75 + 0.25 * (blob_target / BLOB_LEVEL_LIMIT).min(1.);
        let Some(star) = four_point_star(STAR_INNER) else {
            return;
        };
        for i in first..=last {
            let age = time - i as f32 * SPARK_INTERVAL;
            let life = SPARK_LIFE.0 + SPARK_LIFE.1 * noise(i, 0, 30);
            if age < 0. || age >= life {
                continue;
            }
            let progress = age / life;
            let from = SPARK_RADIUS.0 + (SPARK_RADIUS.1 - SPARK_RADIUS.0) * noise(i, 0, 31);
            let radius = from - (from - SPARK_END) * progress.powf(1.8);
            let angle = TAU * noise(i, 0, 32) + 0.55 * age + 1.8 * progress.powf(2.4);
            let appear = (age / SPARK_APPEAR).min(1.);
            let swallow = ((radius - SPARK_END) / 10.).clamp(0., 1.);
            let twinkle = 0.75 + 0.25 * (age * 9. + 6. * noise(i, 0, 33)).sin();
            let alpha = appear * swallow * twinkle * shine * (0.7 + 0.3 * noise(i, 0, 34));
            if alpha < MIN_ALPHA {
                continue;
            }
            let at = (radius * angle.cos(), radius * angle.sin() * 0.9);
            let paint = paint_of(color, alpha);
            let place = self.transform().pre_translate(at.0, at.1);
            if noise(i, 0, 35) < SPARK_STARS {
                let outer = STAR_OUTER.0 + (STAR_OUTER.1 - STAR_OUTER.0) * noise(i, 0, 36);
                let outer = outer * (1. - 0.4 * progress);
                let place = place
                    .pre_rotate((age * STAR_SPIN).to_degrees())
                    .pre_scale(outer, outer);
                self.out
                    .fill_path(&star, &paint, FillRule::Winding, place, None);
            } else {
                let size = (1.4 + 1.6 * noise(i, 0, 36)) * (1. - 0.35 * progress);
                if let Some(dot) = PathBuilder::from_circle(0., 0., size / 2.) {
                    self.out
                        .fill_path(&dot, &paint, FillRule::Winding, place, None);
                }
            }
        }
    }
}

impl Canvas {
    /// The microphone, a part of the frame's image: grown on its own it would
    /// show the edge of its picture (GPUI samples past it).
    fn mic(&mut self, color: tdr_theme::Color, grown: f32) {
        let mask = crate::icons::tinted_pixmap(Icon::RecordFilled, color, self.unit);
        let half = (mask.width() as f32 / 2., mask.height() as f32 / 2.);
        let paint = PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..PixmapPaint::default()
        };
        let at = Transform::from_translate(self.center.0, self.center.1)
            .pre_scale(grown, grown)
            .pre_translate(-half.0, -half.1);
        self.out.draw_pixmap(0, 0, mask.as_ref(), &paint, at, None);
    }
}

/// `Header::paintEvent`; `started` is when the box was opened.
pub(super) fn paint_header(
    bounds: Bounds<Pixels>,
    started: Instant,
    colors: HeaderColors,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let (ox, oy) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    // `ConvertScaleExact`: these sizes are not rounded to whole pixels.
    let device = window.scale_factor();
    let (cx0, cy0) = (ox + (w / 2.).floor(), oy + (h / 2.).floor());
    let rect = |x: f32, y: f32, rw: f32, rh: f32| {
        Bounds::new(
            gpui::point(gpui::px(x), gpui::px(y)),
            gpui::size(gpui::px(rw), gpui::px(rh)),
        )
    };
    let origin = ((ox * device).round(), (oy * device).round());
    let size = ((w * device).round(), (h * device).round());
    let Some(out) = Pixmap::new(size.0.max(1.) as u32, size.1.max(1.) as u32) else {
        return;
    };
    let mut canvas = Canvas {
        out,
        center: (cx0 * device - origin.0, cy0 * device - origin.1),
        unit: device,
    };
    let art = crate::icons::style_size(Icon::RecordFilled);
    let time = MOTION.with(|m| {
        let mut m = m.borrow_mut();
        if m.as_ref().is_none_or(|m| m.started != started) {
            *m = Some(Motion {
                started,
                last: Instant::now(),
                time: 0.,
                blobs: Blobs::new(BLOB_MAX_LEVEL),
                blob_target: 0.,
                gulp: 0.,
                gulp_target: 0.,
            });
        }
        let Some(m) = m.as_mut() else {
            return 0.;
        };
        let now = Instant::now();
        let passed = now.duration_since(m.last).as_secs_f32();
        m.last = now;
        let dt = if crate::repaint::paused() {
            0.
        } else {
            passed.min(0.1)
        };
        m.time += dt;
        m.gulp += (m.gulp_target - m.gulp) * (1. - (1. - GULP_EASE).powf(dt * 60.));
        m.blobs.set_level(m.blob_target);
        m.blobs.update(dt * 1000.);
        let breath = 1. + BUTTON_BREATH * (PI * m.time).sin() - BUTTON_GULP * m.gulp;
        let radius = (art.0 + 2. * ART_PADDING) * breath / 2.;
        canvas.bars(m.time, colors.accent);
        canvas.button(&m.blobs, radius, colors.accent);
        let counts = canvas.dust(m.time, colors.accent);
        m.blob_target = (counts.arriving as f32 / GRAINS_PER_LEVEL).min(BLOB_LEVEL_LIMIT);
        m.gulp_target = (counts.swallowing as f32 / GULP_GRAINS).min(1.);
        canvas.sparks(m.time, m.blob_target, colors.accent);
        canvas.mic(colors.art, MIC_SCALE * breath);
        m.time
    });
    crate::repaint::after_ms(33);

    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        // `paintText`: the tape moving right from the button.
        let font = scale::font(HEADER_FONT);
        let text_left = cx0 + TEXT_START;
        let text_top = oy + ((h - font.height) / 2.).floor();
        let run = gpui::TextRun {
            len: SAMPLE.len(),
            font: gpui::font(super::FONT_FAMILY),
            color: with_alpha(colors.accent, TEXT_OPACITY).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(SAMPLE.into(), font.size, &[run], None);
        let advance = f32::from(line.width);
        let text_rect = rect(text_left, text_top, ox + w - text_left, font.height);
        if advance > 0. {
            let offset = (time * SPEED).rem_euclid(advance);
            window.with_content_mask(Some(gpui::ContentMask { bounds: text_rect }), |window| {
                let mut x = text_left + offset - advance;
                while x < ox + w {
                    let _ = line.paint(
                        gpui::point(gpui::px(x), gpui::px(text_top)),
                        font.line_height(),
                        window,
                        cx,
                    );
                    x += advance;
                }
            });
        }
        // The fades of the tape's ends.
        let clear = with_alpha(colors.bg, 0.);
        let fade = |window: &mut Window, b: Bounds<Pixels>, from: gpui::Rgba, to: gpui::Rgba| {
            window.paint_quad(gpui::fill(
                b,
                gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(from, 0.),
                    gpui::linear_color_stop(to, 1.),
                ),
            ));
        };
        let tw = f32::from(text_rect.size.width);
        fade(
            window,
            rect(text_left, text_top, tw * TEXT_FADE_IN, font.height),
            colors.bg,
            clear,
        );
        fade(
            window,
            rect(
                text_left + tw * TEXT_FADE_OUT,
                text_top,
                tw * (1. - TEXT_FADE_OUT) + 1.,
                font.height,
            ),
            clear,
            colors.bg,
        );
        crate::vector::paint_animated("dictation-header", origin, &canvas.out, window);
    });
}
