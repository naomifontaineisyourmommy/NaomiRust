//! How a wallet's card comes out of the balance's pill and goes back
//! (`Wallet::CardViewMotion`), and its picture drawn askew on the way.
//! Everything is in device pixels and milliseconds.

use resvg::tiny_skia::{Pixmap, PremultipliedColorU8};

const LIFT: f32 = 100.;
const SLIDE: f32 = 180.;
const TURN: f32 = 370.;
const TURN_PEAK: f32 = 205.;
const GLIDE: f32 = 205.;
const DIM: f32 = 350.;
const BLUR_DELAY: f32 = 350.;
const BLUR: f32 = 290.;
const FALLBACK: f32 = 200.;
const CLOSE_BLUR: f32 = 100.;
const CLOSE_DIM: f32 = 310.;
const CLOSE_LABEL: f32 = CLOSE_BLUR + CLOSE_DIM;
const CLOSE_CARD_DELAY: f32 = 80.;
const CLOSE_FLIGHT: f32 = 175.;
const CLOSE_SLIDE: f32 = 105.;
const LIFT_RETURN: f32 = 60.;
/// The longest way to close.
pub(in crate::ui) const CLOSING: f32 = 430.;
const OPENED: f32 = BLUR_DELAY + BLUR;
const OVERSHOOT: f32 = 0.037;
const GROWTH: f32 = 1.02;
const FREE_END: f32 = 1.41;
const SLOT_ANGLE: f32 = -90.;
const FALLBACK_SCALE: f32 = 0.9;

/// Left, top, width, height.
pub(super) type Rect = (f32, f32, f32, f32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pose {
    pub center: (f32, f32),
    /// Degrees, clockwise.
    pub angle: f32,
    /// Its size along and across, of its own.
    pub length: f32,
    pub height: f32,
    /// How much wider the end out of the pill is.
    pub lean: f32,
    pub opacity: f32,
}

/// `CardViewFrame`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    pub card: Pose,
    /// The card is cut at the pill it comes from.
    pub slot: Option<Rect>,
    slide: f32,
    glide: f32,
    pub lift: f32,
    pub dim: f32,
    pub blur: f32,
    pub label: f32,
    pub finished: bool,
}

struct Slot {
    rect: Rect,
    height: f32,
    scale: f32,
    length: f32,
    end: f32,
}

fn ramp(time: f32, start: f32, duration: f32) -> f32 {
    if time >= start + duration {
        1.
    } else if time <= start {
        0.
    } else {
        (time - start) / duration
    }
}

fn ease_out(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(2)
}

/// `Turn`: a damped spring.
fn turn(time: f32) -> f32 {
    use std::f32::consts::PI;
    let damping = -OVERSHOOT.ln();
    let zeta = damping / (PI * PI + damping * damping).sqrt();
    let root = (1. - zeta * zeta).sqrt();
    let w = PI / TURN_PEAK;
    1. - (-zeta * w / root * time).exp() * ((w * time).cos() + zeta / root * (w * time).sin())
}

/// Where the card stands and the pill it comes from.
#[derive(Clone, Copy)]
pub(super) struct Places {
    pub rest: Rect,
    pub pill: Option<Rect>,
}

impl Places {
    /// `ComputeSlot`.
    fn slot(&self) -> Option<Slot> {
        let rect = self.pill?;
        let opening = rect.2 - rect.3 / 2.;
        if opening <= 0. || self.rest.2 <= 0. || self.rest.3 <= 0. {
            return None;
        }
        let height = opening / self.rest.3;
        let scale = height * (1. + FREE_END) / 2.;
        let length = scale * self.rest.2;
        let end = -rect.3 / length;
        (1. + (end - 1.) * (FREE_END - 1.) > 0.).then_some(Slot {
            rect,
            height,
            scale,
            length,
            end,
        })
    }

    fn pose(&self) -> Pose {
        let (x, y, w, h) = self.rest;
        Pose {
            center: (x + w / 2., y + h / 2.),
            angle: 0.,
            length: 1.,
            height: 1.,
            lean: 0.,
            opacity: 1.,
        }
    }
}

fn mix(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

fn between(from: Pose, to: Pose, t: f32) -> Pose {
    Pose {
        center: (
            mix(from.center.0, to.center.0, t),
            mix(from.center.1, to.center.1, t),
        ),
        angle: mix(from.angle, to.angle, t),
        length: mix(from.length, to.length, t),
        height: mix(from.height, to.height, t),
        lean: mix(from.lean, to.lean, t),
        opacity: mix(from.opacity, to.opacity, t),
    }
}

fn scaled(pose: Pose, scale: f32, opacity: f32) -> Pose {
    Pose {
        length: pose.length * scale,
        height: pose.height * scale,
        opacity: pose.opacity * opacity,
        ..pose
    }
}

fn slide_pose(slot: &Slot, out: f32) -> Pose {
    let (x, y, w, h) = slot.rect;
    let spread = FREE_END - 1.;
    Pose {
        center: (x + w / 2., y + h + (out - 0.5) * slot.length),
        angle: SLOT_ANGLE,
        length: slot.scale,
        height: slot.height * (1. + (out - 0.5) * spread),
        lean: spread / (2. + (2. * out - 1.) * spread),
        opacity: 1.,
    }
}

pub(super) fn opening(time: f32, places: &Places) -> Frame {
    let blur = ramp(time, BLUR_DELAY, BLUR);
    let mut out = Frame {
        card: places.pose(),
        slot: None,
        slide: 1.,
        glide: 1.,
        lift: 0.,
        dim: ramp(time, 0., DIM),
        blur,
        label: blur,
        finished: time >= OPENED,
    };
    let Some(slot) = places.slot() else {
        out.glide = ease_out(ramp(time, 0., FALLBACK));
        out.card = scaled(
            out.card,
            FALLBACK_SCALE + (1. - FALLBACK_SCALE) * out.glide,
            out.glide,
        );
        return out;
    };
    out.lift = ramp(time, 0., LIFT);
    out.slide = ramp(time, 0., SLIDE);
    if time < SLIDE {
        out.card = slide_pose(&slot, out.slide);
        out.slot = Some(slot.rect);
        out.glide = 0.;
    } else if time < SLIDE + TURN {
        let t = turn(time - SLIDE);
        out.glide = ease_out((time - SLIDE) / GLIDE);
        let (from, to) = (slide_pose(&slot, 1.), out.card);
        let mut scale = mix(slot.scale, 1., t);
        if t > 1. {
            scale = scale.min(GROWTH);
        }
        out.card = Pose {
            angle: SLOT_ANGLE * (1. - t),
            length: scale,
            height: scale,
            lean: from.lean * (1. - out.glide),
            ..between(from, to, out.glide)
        };
    }
    out
}

pub(super) fn closing(time: f32, from: &Frame, places: &Places) -> Frame {
    let blur_time = from.blur * CLOSE_BLUR;
    let dim_time = from.dim * CLOSE_DIM;
    let label_time = from.label * CLOSE_LABEL;
    let delay = if from.finished { CLOSE_CARD_DELAY } else { 0. };
    let mut out = Frame {
        dim: from.dim * (1. - ramp(time, blur_time, dim_time)),
        blur: from.blur * (1. - ramp(time, 0., blur_time)),
        label: from.label * (1. - ramp(time, 0., label_time)),
        ..*from
    };
    let mut end = (blur_time + dim_time).max(label_time);
    // It goes back to the pill only if it came from one.
    let Some(slot) = places.slot().filter(|_| from.lift > 0.) else {
        let t = ramp(time, delay, FALLBACK).powi(2);
        out.card = scaled(from.card, 1. - (1. - FALLBACK_SCALE) * t, 1. - t);
        out.finished = time >= end.max(delay + FALLBACK);
        return out;
    };
    let inside = from.slide < 1.;
    let start = if inside { from.slide } else { 1. };
    let back = if inside {
        0.
    } else {
        from.glide * CLOSE_FLIGHT
    };
    let insert_time = CLOSE_SLIDE * ((start - slot.end) / (1. - slot.end)).clamp(0., 1.);
    let insert = delay + back;
    let inserted = insert + insert_time;
    if time < insert {
        let t = ramp(time, delay, back);
        out.card = between(from.card, slide_pose(&slot, 1.), t * t * t);
        out.slot = None;
    } else {
        let at = mix(start, slot.end, ramp(time, insert, insert_time));
        out.card = slide_pose(&slot, at);
        out.slot = Some(slot.rect);
        if time >= inserted {
            out.card.opacity = 0.;
        }
    }
    let lifted = |at: f32| mix(from.lift, 1., ramp(at, 0., (1. - from.lift) * LIFT));
    let returning = (inserted - LIFT_RETURN).max(0.);
    out.lift = if time < returning {
        lifted(time)
    } else {
        lifted(returning) * (1. - ramp(time, returning, inserted - returning))
    };
    end = end.max(inserted);
    out.finished = time >= end;
    out
}

/// The card's corners in the window, from its top left one, clockwise
/// (`CardViewTransform`).
fn corners(pose: &Pose, (w, h): (f32, f32)) -> [(f32, f32); 4] {
    let half = w * pose.length / 2.;
    let side = h * pose.height / 2.;
    let (free, other) = (side * (1. + pose.lean), side * (1. - pose.lean));
    let (sin, cos) = pose.angle.to_radians().sin_cos();
    [(-half, -free), (half, -other), (half, other), (-half, free)].map(|(x, y)| {
        (
            pose.center.0 + x * cos - y * sin,
            pose.center.1 + x * sin + y * cos,
        )
    })
}

/// The matrix that takes the points of the quad `q` to a unit square.
fn to_square(q: [(f32, f32); 4]) -> Option<[f32; 9]> {
    let [(x0, y0), (x1, y1), (x2, y2), (x3, y3)] = q;
    let (dx1, dy1, dx2, dy2) = (x1 - x2, y1 - y2, x3 - x2, y3 - y2);
    let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
    let det = dx1 * dy2 - dx2 * dy1;
    if det.abs() < 1e-6 {
        return None;
    }
    let g = (sx * dy2 - dx2 * sy) / det;
    let h = (dx1 * sy - sx * dy1) / det;
    let m = [
        x1 - x0 + g * x1,
        x3 - x0 + h * x3,
        x0,
        y1 - y0 + g * y1,
        y3 - y0 + h * y3,
        y0,
        g,
        h,
        1.,
    ];
    // Its adjugate is the way back; the scale doesn't matter.
    let c = |a: usize, b: usize, c: usize, d: usize| m[a] * m[d] - m[b] * m[c];
    Some([
        c(4, 5, 7, 8),
        -c(1, 2, 7, 8),
        c(1, 2, 4, 5),
        -c(3, 5, 6, 8),
        c(0, 2, 6, 8),
        -c(0, 2, 3, 5),
        c(3, 4, 6, 7),
        -c(0, 1, 6, 7),
        c(0, 1, 3, 4),
    ])
}

fn sample(from: &Pixmap, x: f32, y: f32) -> [f32; 4] {
    let (w, h) = (from.width() as i32, from.height() as i32);
    let (x, y) = (x - 0.5, y - 0.5);
    let (left, top) = (x.floor(), y.floor());
    let (fx, fy) = (x - left, y - top);
    let mut out = [0.; 4];
    for (dx, dy, part) in [
        (0, 0, (1. - fx) * (1. - fy)),
        (1, 0, fx * (1. - fy)),
        (0, 1, (1. - fx) * fy),
        (1, 1, fx * fy),
    ] {
        let (px, py) = (left as i32 + dx, top as i32 + dy);
        if px < 0 || py < 0 || px >= w || py >= h {
            continue;
        }
        let at = (py * w + px) as usize * 4;
        for (o, v) in out.iter_mut().zip(&from.data()[at..at + 4]) {
            *o += f32::from(*v) * part;
        }
    }
    out
}

/// The card in this pose, and where its picture stands. Only what is inside of
/// `room` is drawn, and nothing over the pill it comes from (`SlotBand`: in the
/// pill it fades out upwards).
pub(super) fn askew(
    card: &Pixmap,
    pose: &Pose,
    slot: Option<Rect>,
    room: Rect,
) -> Option<(Pixmap, (f32, f32))> {
    let size = (card.width() as f32, card.height() as f32);
    let quad = corners(pose, size);
    let m = to_square(quad)?;
    let over = |f: fn(f32, f32) -> f32, from: f32, of: fn((f32, f32)) -> f32| {
        quad.iter().map(|p| of(*p)).fold(from, f)
    };
    let left = over(f32::min, f32::MAX, |p| p.0).floor() - 1.;
    let right = over(f32::max, f32::MIN, |p| p.0).ceil() + 1.;
    let top = over(f32::min, f32::MAX, |p| p.1).floor() - 1.;
    let bottom = over(f32::max, f32::MIN, |p| p.1).ceil() + 1.;
    let (left, right) = (left.max(room.0), right.min(room.0 + room.2));
    let mut top = top.max(room.1);
    let bottom = bottom.min(room.1 + room.3);
    if let Some(slot) = slot {
        top = top.max(slot.1.floor());
    }
    if right - left < 1. || bottom - top < 1. || pose.opacity <= 0. {
        return None;
    }
    let mut out = Pixmap::new((right - left) as u32, (bottom - top) as u32)?;
    let wide = out.width();
    for (i, pixel) in out.pixels_mut().iter_mut().enumerate() {
        let x = left + (i as u32 % wide) as f32 + 0.5;
        let y = top + (i as u32 / wide) as f32 + 0.5;
        let part = |n: usize| m[n] * x + m[n + 1] * y + m[n + 2];
        let depth = part(6);
        if depth.abs() < 1e-9 {
            continue;
        }
        let (u, v) = (part(0) / depth, part(3) / depth);
        if !(-0.01..=1.01).contains(&u) || !(-0.01..=1.01).contains(&v) {
            continue;
        }
        let mut shown = pose.opacity;
        if let Some((_, slot_top, _, slot_h)) = slot
            && y < slot_top + slot_h
        {
            let t = ((y - slot_top) / slot_h.max(1.)).clamp(0., 1.);
            shown *= t * t * (3. - 2. * t);
        }
        let [r, g, b, a] =
            sample(card, u * size.0, v * size.1).map(|v| (v * shown).round().clamp(0., 255.) as u8);
        if let Some(color) = PremultipliedColorU8::from_rgba(r.min(a), g.min(a), b.min(a), a) {
            *pixel = color;
        }
    }
    Some((out, (left, top)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACES: Places = Places {
        rest: (300., 300., 390., 238.),
        pill: Some((420., 200., 160., 28.)),
    };

    #[test]
    fn it_comes_out_of_the_pill_and_rests() {
        let start = opening(0., &PLACES);
        let slot = PLACES.slot().unwrap();
        // All of it is over the pill's lower edge at first.
        let low = corners(&start.card, (390., 238.)).map(|p| p.1);
        assert!(low.iter().all(|y| *y <= 228.5), "{low:?}");
        assert_eq!(start.slot, Some(slot.rect));
        let end = opening(1000., &PLACES);
        assert!(end.finished);
        assert_eq!(end.card, PLACES.pose());
        assert_eq!((end.dim, end.blur, end.slot), (1., 1., None));
    }

    #[test]
    fn it_goes_back() {
        let from = opening(1000., &PLACES);
        let begun = closing(0., &from, &PLACES);
        assert_eq!(begun.card, from.card);
        let end = closing(CLOSING, &from, &PLACES);
        assert!(end.finished);
        assert_eq!((end.card.opacity, end.dim, end.lift), (0., 0., 0.));
        // Without a pill it fades.
        let places = Places {
            pill: None,
            ..PLACES
        };
        let from = opening(1000., &places);
        let end = closing(CLOSING, &from, &places);
        assert!(end.finished && end.card.opacity == 0. && end.card.length < 0.91);
    }

    #[test]
    fn the_quad_is_mapped_back() {
        let quad = [(10., 20.), (90., 35.), (85., 70.), (15., 95.)];
        let m = to_square(quad).unwrap();
        for ((x, y), (u, v)) in quad
            .into_iter()
            .zip([(0., 0.), (1., 0.), (1., 1.), (0., 1.)])
        {
            let of = |n: usize| m[n] * x + m[n + 1] * y + m[n + 2];
            assert!((of(0) / of(6) - u).abs() < 0.001);
            assert!((of(3) / of(6) - v).abs() < 0.001);
        }
    }

    #[test]
    fn at_rest_it_is_itself() {
        let mut card = Pixmap::new(40, 20).unwrap();
        card.fill(resvg::tiny_skia::Color::WHITE);
        let pose = Pose {
            center: (120., 110.),
            angle: 0.,
            length: 1.,
            height: 1.,
            lean: 0.,
            opacity: 1.,
        };
        let (out, at) = askew(&card, &pose, None, (0., 0., 500., 500.)).unwrap();
        assert_eq!(at, (99., 99.));
        assert_eq!(out.pixel(0, 0).unwrap().alpha(), 0);
        assert_eq!(out.pixel(1, 1).unwrap().alpha(), 255);
        assert_eq!(out.pixel(40, 20).unwrap().alpha(), 255);
        assert_eq!(out.pixel(41, 21).unwrap().alpha(), 0);
    }
}
