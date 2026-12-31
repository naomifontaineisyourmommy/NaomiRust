//! What stands round the card of the QR code: a gift's models with its symbols
//! (`PeerQrGiftField`) or emoji (`PeerQrEmojiField`) on an endless plane that drifts,
//! is dragged and gets smaller towards the sides (`PeerQrLayerFalloff`,
//! `PeerQrLayerMotion`). Points here are in style pixels, the box's top left is (0, 0).

use std::f32::consts::{PI, SQRT_2, TAU};
use std::sync::LazyLock;
use std::time::Instant;

const FALLOFF_MIN: f32 = 0.15;
const TABLE: usize = 64;
/// `peerQrLayerBand`.
const BAND: f32 = 98.;
const DRIFT_SPEED: f32 = 6.;
const HEADING: f32 = 225.;
const GLIDE_BRAKE: f32 = 9.;
const GLIDE_MAX: f32 = 900.;
const SCALE_CUTOFF: f32 = 0.05;
const CARD_SHRINK: f32 = 0.03;

const MODEL: f32 = 78.;
const MODEL_SKIP: (f32, f32) = (150., 132.);
const MODEL_OFFSET: f32 = 16.;
const MODEL_TILT: f32 = 11.;
const MODEL_SCALE: (f32, f32) = (0.93, 1.07);
const SYMBOL: f32 = 20.;
const SYMBOL_SKIP: (f32, f32) = (39., 33.);
const SYMBOL_JITTER: (f32, f32) = (17., 14.);
const SYMBOL_EMPTY: f32 = 0.39;
pub(super) const SYMBOL_ALPHA: f32 = 0.37;
const CLEARANCE: f32 = 0.8;

const EMOJI: f32 = 32.;
const EMOJI_SKIP: (f32, f32) = (80., 66.);
const EMOJI_OFFSET: (f32, f32) = (3., 10.);
const EMOJI_BOB: f32 = 3.;
const EMOJI_EMPTY: f32 = 0.2;
const EMOJI_TIERS: (f32, f32) = (1.17, 0.9);

/// The largest a model, a symbol and an emoji get.
pub(super) const LARGEST: (f32, f32, f32) =
    (MODEL * MODEL_SCALE.1, SYMBOL * 1.25, EMOJI * 1.17 * 1.08);

fn hash(mut v: u32) -> u32 {
    v ^= v >> 16;
    v = v.wrapping_mul(0x7FEB_352D);
    v ^= v >> 15;
    v = v.wrapping_mul(0x846C_A68B);
    v ^ (v >> 16)
}

/// `PeerQrNodeHash`, 0..1: the same for a node always.
fn random(row: i32, column: i32, salt: u32) -> f32 {
    let seeded = hash(salt.wrapping_mul(0x9E37_79B9).wrapping_add(row as u32));
    let node = hash(seeded ^ (column as u32).wrapping_mul(0x85EB_CA6B));
    (f64::from(node) / 4_294_967_296.) as f32
}

fn factor(t: f32) -> f32 {
    let u = t.clamp(0., 1.);
    FALLOFF_MIN + (1. - FALLOFF_MIN) * u * u * (3. - 2. * u)
}

static INTEGRALS: LazyLock<[f32; TABLE + 1]> = LazyLock::new(|| {
    let mut out = [0.; TABLE + 1];
    let step = 1. / TABLE as f32;
    for i in (1..=TABLE).rev() {
        let till = i as f32 * step;
        let from = till - step;
        let sum = 1. / factor(from) + 4. / factor(from + step / 2.) + 1. / factor(till);
        out[i - 1] = out[i] + sum * step / 6.;
    }
    out
});

fn integral(t: f32) -> f32 {
    let at = t.clamp(0., 1.) * TABLE as f32;
    let i = (at as usize).min(TABLE - 1);
    let table = &*INTEGRALS;
    table[i] + (table[i + 1] - table[i]) * (at - i as f32)
}

fn integral_inverse(value: f32) -> f32 {
    let table = &*INTEGRALS;
    let till = table.partition_point(|v| *v > value).clamp(1, TABLE);
    let from = till - 1;
    let span = table[from] - table[till];
    let part = if span > 0. {
        (table[from] - value) / span
    } else {
        0.
    };
    (from as f32 + part.clamp(0., 1.)) / TABLE as f32
}

fn flat_of(d: f32) -> f32 {
    if d >= BAND {
        BAND - d
    } else if d >= 0. {
        BAND * integral(d / BAND)
    } else {
        BAND * INTEGRALS[0] - d / FALLOFF_MIN
    }
}

fn distance_of(value: f32) -> f32 {
    let edge = BAND * INTEGRALS[0];
    if value <= 0. {
        BAND - value
    } else if value <= edge {
        BAND * integral_inverse(value / BAND)
    } else {
        (edge - value) * FALLOFF_MIN
    }
}

/// Where a point of the plane is on the screen, and how much smaller.
fn map_axis(flat: f32, center: f32, half: f32) -> (f32, f32) {
    let shift = flat - center;
    let d = distance_of(shift.abs() + flat_of(half));
    let distance = half - d;
    (
        center + distance.copysign(shift),
        if d >= 0. {
            factor(d / BAND)
        } else {
            FALLOFF_MIN
        },
    )
}

/// The box and the card in it.
#[derive(Clone, Copy)]
pub(super) struct Area {
    pub size: (f32, f32),
    /// Left, top, width, height.
    pub card: (f32, f32, f32, f32),
    /// The plane's middle.
    pub origin: (f32, f32),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Item {
    pub center: (f32, f32),
    pub size: f32,
    /// Degrees.
    pub rotation: f32,
    /// When it appears, a part of the stagger.
    pub delay: f32,
    /// Which of the emoji.
    pub pick: usize,
}

impl Area {
    fn place(&self, flat: (f32, f32), size: f32) -> Option<((f32, f32), f32)> {
        let (w, h) = self.size;
        let (x, fx) = map_axis(flat.0, w / 2., w / 2.);
        let (y, fy) = map_axis(flat.1, h / 2., h / 2.);
        let scale = fx * fy;
        if scale < SCALE_CUTOFF {
            return None;
        }
        let extent = size * scale / SQRT_2;
        let inside = x + extent > 0. && x - extent < w && y + extent > 0. && y - extent < h;
        inside.then_some(((x, y), scale))
    }

    /// Hidden behind the card whole (`PeerQrCovered`).
    fn covered(&self, center: (f32, f32), size: f32) -> bool {
        let (left, top, w, h) = self.card;
        let radius = size / SQRT_2;
        let half = |v: f32| v * (1. - CARD_SHRINK) / 2.;
        let x = ((center.0 - left - w / 2.).abs() + radius) / half(w);
        let y = ((center.1 - top - h / 2.).abs() + radius) / half(h);
        x * x + y * y <= 1.
    }

    /// Rows and columns that can be seen, by the skips between them.
    fn nodes(&self, skip: (f32, f32), margin: f32) -> impl Iterator<Item = (i32, i32, f32)> {
        let half = |size: f32| flat_of(0.) - flat_of(size / 2.) + margin;
        let (w, h) = self.size;
        let (x, y) = (half(w), half(h));
        let (cx, cy) = (w / 2. - self.origin.0, h / 2. - self.origin.1);
        let rows = ((cy - y) / skip.1).ceil() as i32..=((cy + y) / skip.1).floor() as i32;
        rows.flat_map(move |row| {
            let shift = if row & 1 != 0 { 0.5 } else { 0. };
            let from = ((cx - x) / skip.0 - shift).ceil() as i32;
            let till = ((cx + x) / skip.0 - shift).floor() as i32;
            (from..=till).map(move |column| (row, column, shift))
        })
    }

    fn item(&self, flat: (f32, f32), size: f32) -> Option<Item> {
        let (center, scale) = self.place(flat, size)?;
        let size = size * scale;
        (!self.covered(center, size)).then_some(Item {
            center,
            size,
            rotation: 0.,
            delay: 0.,
            pick: 0,
        })
    }

    fn model(&self, row: i32, column: i32) -> ((f32, f32), f32) {
        let r = |salt| random(row, column, salt);
        let shift = if row & 1 != 0 { 0.5 } else { 0. };
        let radius = MODEL_OFFSET * r(101);
        let angle = TAU * r(102);
        let flat = (
            self.origin.0 + (column as f32 + shift) * MODEL_SKIP.0 + radius * angle.cos(),
            self.origin.1 + row as f32 * MODEL_SKIP.1 + radius * angle.sin(),
        );
        let scale = MODEL_SCALE.0 + (MODEL_SCALE.1 - MODEL_SCALE.0) * r(103);
        (flat, MODEL * scale)
    }

    pub fn models(&self) -> Vec<Item> {
        (self.nodes(MODEL_SKIP, MODEL_OFFSET + MODEL * MODEL_SCALE.1 / SQRT_2))
            .filter_map(|(row, column, _)| {
                let (flat, size) = self.model(row, column);
                let mut item = self.item(flat, size)?;
                item.rotation = MODEL_TILT * (2. * random(row, column, 104) - 1.);
                item.delay = random(row, column, 105);
                Some(item)
            })
            .collect()
    }

    fn near_model(&self, flat: (f32, f32), size: f32) -> bool {
        let y = flat.1 - self.origin.1;
        let row_near = (y / MODEL_SKIP.1).round() as i32;
        (row_near - 1..=row_near + 1).any(|row| {
            let shift = if row & 1 != 0 { 0.5 } else { 0. };
            let near = ((flat.0 - self.origin.0) / MODEL_SKIP.0 - shift).round() as i32;
            (near - 1..=near + 1).any(|column| {
                let (model, model_size) = self.model(row, column);
                let clear = CLEARANCE * (model_size + size) / 2.;
                (flat.0 - model.0).hypot(flat.1 - model.1) < clear
            })
        })
    }

    pub fn symbols(&self) -> Vec<Item> {
        (self.nodes(SYMBOL_SKIP, SYMBOL_JITTER.0 + LARGEST.1 / 2.))
            .filter_map(|(row, column, shift)| {
                let r = |salt| random(row, column, salt);
                if r(106) < SYMBOL_EMPTY {
                    return None;
                }
                let flat = (
                    self.origin.0
                        + (column as f32 + shift) * SYMBOL_SKIP.0
                        + SYMBOL_JITTER.0 * (2. * r(107) - 1.),
                    self.origin.1
                        + row as f32 * SYMBOL_SKIP.1
                        + SYMBOL_JITTER.1 * (2. * r(108) - 1.),
                );
                let height = r(109);
                let size = SYMBOL * (0.75 + 0.5 * height * height);
                let mut item = self.item(flat, size)?;
                item.delay = r(110);
                (!self.near_model(flat, size)).then_some(item)
            })
            .collect()
    }

    /// `count` emoji at `seconds` from the start.
    pub fn emoji(&self, count: usize, seconds: f32) -> Vec<Item> {
        if count == 0 {
            return Vec::new();
        }
        let margin = EMOJI_OFFSET.1 + EMOJI_BOB + LARGEST.2 / 2.;
        (self.nodes(EMOJI_SKIP, margin))
            .filter_map(|(row, column, shift)| {
                let r = |salt| random(row, column, salt);
                if r(1) < EMOJI_EMPTY {
                    return None;
                }
                let radius = EMOJI_OFFSET.0 + (EMOJI_OFFSET.1 - EMOJI_OFFSET.0) * r(4);
                let angle = TAU * r(5);
                let bob = EMOJI_BOB * (0.45 * seconds + TAU * r(7)).sin();
                let flat = (
                    self.origin.0 + (column as f32 + shift) * EMOJI_SKIP.0 + radius * angle.cos(),
                    self.origin.1 + row as f32 * EMOJI_SKIP.1 + radius * angle.sin() + bob,
                );
                let tier = if row & 1 != 0 {
                    EMOJI_TIERS.1
                } else {
                    EMOJI_TIERS.0
                };
                let size = EMOJI * tier * (0.92 + 0.16 * r(2));
                let mut item = self.item(flat, size)?;
                let sway = 4. * (0.3 * seconds + TAU * r(6)).sin();
                item.rotation = 13. * (2. * r(3) - 1.) + sway;
                item.delay = r(8);
                // `PickIndex`: neighbours are different.
                let q = column - (row - (row & 1)) / 2;
                item.pick = (q - row).rem_euclid(count as i32) as usize;
                Some(item)
            })
            .collect()
    }
}

struct Glide {
    from: (f32, f32),
    direction: (f32, f32),
    speed: f32,
    since: Instant,
    seconds: f32,
}

/// `PeerQrLayerMotion`: the plane drifts by itself; dragged, it goes on by inertia,
/// and drifts again a bit later.
pub(super) struct Motion {
    offset: (f32, f32),
    last: Instant,
    /// Seconds of the drift.
    drifted: f32,
    pressed: Option<((f32, f32), (f32, f32))>,
    samples: Vec<(Instant, (f32, f32))>,
    glide: Option<Glide>,
    rest: Option<Instant>,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            offset: (0., 0.),
            last: Instant::now(),
            drifted: 0.,
            pressed: None,
            samples: Vec::new(),
            glide: None,
            rest: None,
        }
    }
}

fn glide_rate() -> f32 {
    2f32.ln() / 0.25
}

impl Motion {
    pub fn press(&mut self, at: (f32, f32)) {
        self.advance(true);
        self.glide = None;
        self.pressed = Some((at, self.offset));
        self.samples = vec![(Instant::now(), at)];
    }

    pub fn dragged(&self) -> bool {
        self.pressed.is_some()
    }

    pub fn drag(&mut self, at: (f32, f32)) {
        let Some((from, offset)) = self.pressed else {
            return;
        };
        self.offset = (offset.0 + at.0 - from.0, offset.1 + at.1 - from.1);
        let now = Instant::now();
        self.samples.push((now, at));
        self.samples
            .retain(|(t, _)| now.duration_since(*t).as_millis() < 100);
    }

    pub fn release(&mut self) {
        if self.pressed.take().is_none() {
            return;
        }
        let now = Instant::now();
        self.rest = Some(now);
        let (Some(first), Some(last)) = (self.samples.first(), self.samples.last()) else {
            return;
        };
        let seconds = last.0.duration_since(first.0).as_secs_f32();
        if seconds <= 0. || now.duration_since(last.0).as_millis() > 40 {
            return;
        }
        let v = (
            (last.1.0 - first.1.0) / seconds,
            (last.1.1 - first.1.1) / seconds,
        );
        let speed = v.0.hypot(v.1);
        if speed <= 0. {
            return;
        }
        let start = speed.min(GLIDE_MAX);
        let rate = glide_rate();
        self.glide = Some(Glide {
            from: self.offset,
            direction: (v.0 / speed, v.1 / speed),
            speed: start,
            since: now,
            seconds: (1. + rate * start / GLIDE_BRAKE).ln() / rate,
        });
    }

    fn drift_scale(&self, now: Instant) -> f32 {
        if self.pressed.is_some() || self.glide.is_some() {
            return 0.;
        }
        let Some(rest) = self.rest else { return 1. };
        let passed = now.duration_since(rest).as_secs_f32() - 1.7;
        let t = (passed / 0.5).clamp(0., 1.);
        (1. - (PI * t).cos()) / 2.
    }

    /// Moves to now; true while it has to be drawn often.
    pub fn advance(&mut self, still: bool) -> bool {
        let now = Instant::now();
        if let Some(g) = &self.glide {
            let rate = glide_rate();
            let terminal = GLIDE_BRAKE / rate;
            let t = now.duration_since(g.since).as_secs_f32().min(g.seconds);
            let way = (g.speed + terminal) * (1. - (-rate * t).exp()) / rate - terminal * t;
            self.offset = (
                g.from.0 + g.direction.0 * way,
                g.from.1 + g.direction.1 * way,
            );
            if t >= g.seconds {
                self.glide = None;
                self.rest = Some(now);
            }
        }
        // After a pause of the repaints it goes on from where it was.
        let step = now.duration_since(self.last).as_secs_f32().min(0.2);
        self.last = now;
        if !still {
            let middle = self.drifted + step / 2.;
            let wander = 1.2 * (0.025 * middle).sin() + 0.6 * (0.016 * middle + 1.).sin();
            let heading = HEADING.to_radians() + wander;
            let way = DRIFT_SPEED * step * self.drift_scale(now);
            self.offset.0 += heading.cos() * way;
            self.offset.1 += heading.sin() * way;
            self.drifted += step;
        }
        self.pressed.is_some() || self.glide.is_some()
    }

    pub fn offset(&self) -> (f32, f32) {
        self.offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Area = Area {
        size: (390., 498.),
        card: (51., 76., 288., 308.),
        origin: (195., 230.),
    };

    #[test]
    fn the_middle_is_not_moved_and_sides_are_smaller() {
        let (x, scale) = map_axis(195., 195., 195.);
        assert!((x - 195.).abs() < 0.01 && (scale - 1.).abs() < 0.01);
        let (x, scale) = map_axis(195. + 400., 195., 195.);
        assert!(x < 420. && scale < 0.4, "{x} {scale}");
        let back = distance_of(flat_of(40.));
        assert!((back - 40.).abs() < 0.5, "{back}");
    }

    #[test]
    fn items_are_round_the_card() {
        let models = AREA.models();
        assert!((6..40).contains(&models.len()), "{}", models.len());
        assert!(!AREA.symbols().is_empty());
        for item in models {
            assert!(!AREA.covered(item.center, item.size));
        }
        assert!(AREA.emoji(3, 0.).iter().any(|i| i.pick == 2));
        assert!(AREA.emoji(0, 0.).is_empty());
    }

    #[test]
    fn a_drag_moves_the_plane() {
        let mut motion = Motion::default();
        motion.press((10., 10.));
        motion.drag((30., 5.));
        assert_eq!(motion.offset(), (20., -5.));
        assert!(motion.advance(false));
        motion.release();
        assert!(!motion.dragged());
    }
}
