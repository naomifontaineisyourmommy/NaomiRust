//! Speed without a change of pitch (what FFmpeg's `atempo` does for tdesktop):
//! WSOLA. Pieces of the sound are laid over each other closer or wider than
//! they were, each moved a little to where it continues the previous one best.

use crate::Frame;

/// The sound by its absolute frames.
pub trait Input {
    /// The frame `at`, silence outside.
    fn frame(&self, at: i64) -> Frame;
}

pub struct Stretch {
    /// Frames given per piece: half of its length (pieces overlap by half).
    hop: usize,
    /// How far a piece may be moved either way.
    reach: i64,
    /// Where the next piece is due.
    due: f64,
    /// Where the last piece goes on: the next frames if the speed were 1.
    tail: Option<i64>,
    /// The fade-in of a piece (`1 - fade` is the fade-out of the previous one).
    fade: Vec<f32>,
}

/// The coarse search looks at every fourth frame.
const STEP: usize = 4;

impl Stretch {
    /// Starts at the frame `at`.
    pub fn new(rate: u32, at: i64) -> Stretch {
        // As `atempo`: a piece is 1/24 s.
        let hop = (rate as usize / 48).max(64);
        let fade = (0..hop)
            .map(|i| {
                let t = (i as f32 + 0.5) / hop as f32;
                0.5 - 0.5 * (t * std::f32::consts::PI).cos()
            })
            .collect();
        Stretch {
            hop,
            reach: hop as i64 / 2,
            due: at as f64,
            tail: None,
            fade,
        }
    }

    pub fn hop(&self) -> usize {
        self.hop
    }

    /// The frame playing on from here at speed 1.
    pub fn next(&self) -> i64 {
        self.tail.unwrap_or(self.due.round() as i64)
    }

    /// The frame the next piece stands for.
    pub fn due(&self) -> f64 {
        self.due
    }

    /// The input must be there up to this frame for the next piece.
    pub fn needs(&self) -> i64 {
        self.due.ceil() as i64 + self.reach + 2 * self.hop as i64
    }

    /// And nothing before this one is looked at.
    pub fn keeps(&self) -> i64 {
        (self.due as i64 - self.reach).min(self.next())
    }

    /// Appends the next `hop` frames at a speed.
    pub fn piece(&mut self, input: &impl Input, speed: f64, out: &mut Vec<Frame>) {
        let hop = self.hop as i64;
        let from = match self.tail {
            None => {
                let from = self.due.round() as i64;
                out.extend((from..from + hop).map(|i| input.frame(i)));
                from
            }
            Some(tail) => {
                let from = self.best(input, tail);
                out.extend(self.fade.iter().enumerate().map(|(i, &fade)| {
                    let a = input.frame(tail + i as i64);
                    let b = input.frame(from + i as i64);
                    [a[0] + (b[0] - a[0]) * fade, a[1] + (b[1] - a[1]) * fade]
                }));
                from
            }
        };
        self.tail = Some(from + hop);
        self.due += self.hop as f64 * speed;
    }

    /// The start near `due` whose sound is the most like the one at `tail`.
    fn best(&self, input: &impl Input, tail: i64) -> i64 {
        let mono = |from: i64, n: usize| -> Vec<f32> {
            (from..from + n as i64)
                .map(|i| {
                    let f = input.frame(i);
                    f[0] + f[1]
                })
                .collect()
        };
        let first = self.due.round() as i64 - self.reach;
        let want = mono(tail, self.hop);
        let have = mono(first, self.hop + 2 * self.reach as usize + 1);
        let likeness = |at: usize, step: usize| {
            let (mut product, mut energy) = (0f32, 1e-6f32);
            for (a, b) in want.iter().zip(&have[at..]).step_by(step) {
                product += a * b;
                energy += b * b;
            }
            product / energy.sqrt()
        };
        let pick = |places: &mut dyn Iterator<Item = usize>, step: usize, start: usize| {
            let mut best = (start, likeness(start, step));
            for at in places {
                let like = likeness(at, step);
                if like > best.1 {
                    best = (at, like);
                }
            }
            best.0
        };
        let last = 2 * self.reach as usize;
        let middle = self.reach as usize;
        let near = pick(&mut (0..=last).step_by(STEP), STEP, middle);
        let around = near.saturating_sub(STEP)..=(near + STEP).min(last);
        first + pick(&mut around.into_iter(), 1, near) as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tone(f64);

    impl Input for Tone {
        fn frame(&self, at: i64) -> Frame {
            let v = (at as f64 * self.0 * std::f64::consts::TAU / 48_000.).sin() as f32 * 0.5;
            [v, v]
        }
    }

    #[test]
    fn keeps_the_pitch() {
        for speed in [0.5, 0.8, 1.2, 1.7, 2.5] {
            for hz in [110., 440., 1234.] {
                let mut s = Stretch::new(48_000, 1000);
                let mut out = Vec::new();
                while out.len() < 48_000 {
                    s.piece(&Tone(hz), speed, &mut out);
                }
                // It moved on as much as the speed says.
                let moved = s.due() - 1000.;
                assert!((moved / out.len() as f64 - speed).abs() < 1e-6);
                let ups = out.windows(2).filter(|w| w[0][0] < 0. && w[1][0] >= 0.);
                let got = ups.count() as f64 * 48_000. / out.len() as f64;
                assert!(
                    (got - hz).abs() < hz * 0.02 + 1.,
                    "{got} Hz of {hz} at {speed}"
                );
                // And it is as loud, without clicks.
                let peak = out.iter().fold(0f32, |m, f| m.max(f[0].abs()));
                assert!((0.45..0.52).contains(&peak), "{peak} at {speed}");
                let most = (hz * std::f64::consts::TAU / 48_000. * 0.5 * 1.6) as f32 + 0.01;
                let jump = out.windows(2).map(|w| (w[1][0] - w[0][0]).abs());
                let jump = jump.fold(0f32, f32::max);
                assert!(jump < most, "a jump of {jump} at {speed}, {hz} Hz");
            }
        }
    }
}
