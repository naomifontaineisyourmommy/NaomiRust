//! `Ui::Animations::Simple` and lib_ui's easing functions (`anim::easeOutCirc`, ...).

use std::time::Instant;

pub type Ease = fn(f32) -> f32;

pub fn linear(t: f32) -> f32 {
    t
}

pub fn ease_out_circ(t: f32) -> f32 {
    let t = t - 1.;
    (1. - t * t).max(0.).sqrt()
}

/// `anim::sineInOut`.
/// `anim::easeOutQuint`.
pub fn ease_out_quint(t: f32) -> f32 {
    1. - (1. - t).powi(5)
}

/// A CSS-like cubic Bézier easing through (0, 0), `p1`, `p2`, (1, 1)
/// (`Ui::Premium::CubicBezier`): `t` is the time (x), the result its y.
pub fn cubic_bezier((x1, y1): (f32, f32), (x2, y2): (f32, f32), t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let at = |a: f32, b: f32, s: f32| {
        let u = 1. - s;
        3. * u * u * s * a + 3. * u * s * s * b + s * s * s
    };
    let slope = |a: f32, b: f32, s: f32| {
        let u = 1. - s;
        3. * u * u * a + 6. * u * s * (b - a) + 3. * s * s * (1. - b)
    };
    // The curve's parameter whose x is `t` (Newton, then bisection).
    let mut s = t;
    for _ in 0..8 {
        let dx = at(x1, x2, s) - t;
        let d = slope(x1, x2, s);
        if dx.abs() < 1e-5 || d.abs() < 1e-6 {
            break;
        }
        s = (s - dx / d).clamp(0., 1.);
    }
    if (at(x1, x2, s) - t).abs() > 1e-3 {
        let (mut lo, mut hi) = (0., 1.);
        for _ in 0..30 {
            s = (lo + hi) / 2.;
            if at(x1, x2, s) < t {
                lo = s;
            } else {
                hi = s;
            }
        }
    }
    at(y1, y2, s)
}

pub fn sine_in_out(t: f32) -> f32 {
    -((std::f32::consts::PI * t).cos() - 1.) / 2.
}

pub fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

pub fn ease_in_circ(t: f32) -> f32 {
    1. - (1. - t * t).max(0.).sqrt()
}

/// `anim::interpolate` for floats.
pub fn mix(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// A value going from `from` to `to` over `duration` milliseconds.
#[derive(Clone, Copy)]
pub struct Simple {
    from: f32,
    to: f32,
    start: Instant,
    duration: f32,
    ease: Ease,
}

impl Simple {
    pub fn new(from: f32, to: f32, duration: f32, ease: Ease) -> Self {
        Self {
            from,
            to,
            start: Instant::now(),
            duration,
            ease,
        }
    }

    /// Linear progress, 0 to 1.
    pub fn progress(&self) -> f32 {
        if self.duration <= 0. {
            return 1.;
        }
        (self.start.elapsed().as_secs_f32() * 1000. / self.duration).clamp(0., 1.)
    }

    pub fn value(&self) -> f32 {
        let t = self.progress();
        if t >= 1. {
            self.to
        } else {
            mix(self.from, self.to, (self.ease)(t))
        }
    }

    /// Where it ends.
    pub fn to(&self) -> f32 {
        self.to
    }

    pub fn animating(&self) -> bool {
        self.progress() < 1.
    }
}

/// `Simple::value(final)`: the animation's value while it runs, else `rest`.
pub fn value(anim: &Option<Simple>, rest: f32) -> f32 {
    match anim {
        Some(a) if a.animating() => a.value(),
        _ => rest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_ends() {
        for f in [linear as Ease, ease_out_circ, ease_in_circ] {
            assert!(f(0.).abs() < 1e-6);
            assert!((f(1.) - 1.).abs() < 1e-6);
        }
        // easeOutCirc runs ahead, easeInCirc behind.
        assert!(ease_out_circ(0.5) > 0.5);
        assert!(ease_in_circ(0.5) < 0.5);
    }
}
