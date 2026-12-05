//! The live text's animations (tdesktop's `LiveTextEffects` and
//! `LiveTextRebuild`, `history_view_voice_live_effects.cpp`):
//!
//! - recognized words fade in one after another (40 ms apart, at most five
//!   steps), tinted in the accent color first, the tint going away after
//!   300 ms; words the recognizer revised start from 0.8;
//! - a text that replaced the shown one (another first word) crossfades;
//! - "Enhance" and "Restore Original" sweep a diagonal front over the field:
//!   the old text crumbles away behind it (grains fly off), the new one lands
//!   (grains converge) in the accent color fading to the text's, a soft light
//!   moves with the front.
//!
//! tdesktop paints images of the text; here the text is painted with colors
//! per character range (`rich_text::TextState::tints`), and the grains start
//! at random points of the characters' boxes instead of sampled ink.

use std::ops::Range;
use std::time::Instant;

use gpui::Hsla;

use crate::rich_text::Layout;

/// `kFadeDuration`, `kWordStagger`, `kStaggerSteps`.
const FADE_MS: f32 = 360.;
const WORD_STAGGER_MS: f32 = 40.;
const STAGGER_STEPS: usize = 5;
/// `kTintHold`, `kTintDuration`.
const TINT_HOLD_MS: f32 = 300.;
const TINT_MS: f32 = 1500.;
/// `kCrossDuration`, `kRevisedOpacity`.
const CROSS_MS: f32 = 220.;
const REVISED_OPACITY: f32 = 0.8;
/// The sweep's curve (`kCurveX1`..`kCurveY2`), slope and front.
const CURVE: ((f32, f32), (f32, f32)) = ((0.42, 0.), (0.22, 1.));
const SLOPE: f32 = 0.9;
const FRONT_FROM: f32 = -0.35;
const FRONT_TILL: f32 = 1.35;
/// `kRevealLag`, `kLightAlpha`.
const REVEAL_LAG_MS: f32 = 60.;
const LIGHT_ALPHA: f32 = 0.14;
/// `kOldGrains`, `kNewGrains` and their lives.
const OLD_GRAINS: usize = 360;
const NEW_GRAINS: usize = 300;
const CRUMB_LIFE_MS: f32 = 260.;
const CRUMB_LIFE_SPREAD_MS: f32 = 300.;
const LAND_LIFE_MS: f32 = 100.;
const LAND_LIFE_SPREAD_MS: f32 = 80.;
/// `textRevealGradient`.
pub const SOFT: f32 = 24.;
/// `kRebuildBase`, `kRebuildLine`, `kRebuildMin`, `kRebuildMax`.
const REBUILD_BASE_MS: f32 = 700.;
const REBUILD_LINE_MS: f32 = 70.;
const REBUILD_MIN_MS: f32 = 800.;
const REBUILD_MAX_MS: f32 = 1200.;

fn ms(since: Instant, now: Instant) -> f32 {
    now.checked_duration_since(since).map_or_else(
        || -(since.duration_since(now).as_secs_f32() * 1000.),
        |d| d.as_secs_f32() * 1000.,
    )
}

fn progress(passed: f32, duration: f32) -> f32 {
    (passed / duration).clamp(0., 1.)
}

fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// `FadeOpacity`.
fn fade_opacity(from: f32, elapsed: f32) -> f32 {
    from + (1. - from) * ease_out_cubic(progress(elapsed, FADE_MS))
}

/// `FadeTint`: 0 is the accent, 1 the text's color.
fn fade_tint(elapsed: f32) -> f32 {
    let t = progress(elapsed - TINT_HOLD_MS, TINT_MS - TINT_HOLD_MS);
    t * t * (3. - 2. * t)
}

fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let a = gpui::Rgba::from(a);
    let b = gpui::Rgba::from(b);
    gpui::Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
    .into()
}

fn with_alpha(mut c: Hsla, alpha: f32) -> Hsla {
    c.a *= alpha.clamp(0., 1.);
    c
}

fn first_word(text: &str) -> &str {
    text.split(char::is_whitespace).next().unwrap_or("")
}

/// `LiveTextEffects::Replaced`: not a continuation, and another first word.
pub fn replaced(before: &str, after: &str) -> bool {
    !after.starts_with(before)
        && first_word(before).to_lowercase() != first_word(after).to_lowercase()
}

/// `RebuildDuration`.
pub fn rebuild_duration(lines: usize) -> f32 {
    (REBUILD_BASE_MS + REBUILD_LINE_MS * lines as f32).clamp(REBUILD_MIN_MS, REBUILD_MAX_MS)
}

/// A word fading in (`Cell`, a cell per word here).
struct Cell {
    range: Range<usize>,
    start: Instant,
    opacity: f32,
}

/// What `LiveTextEffects` keeps.
#[derive(Default)]
pub struct Effects {
    cells: Vec<Cell>,
    /// The replaced text, crossfading out (`_captured`, `_replacing`).
    replace: Option<(String, Instant)>,
    rebuild: Option<Rebuild>,
    /// The text shown last (`_marked`).
    last: Option<String>,
}

impl Effects {
    /// `animateText`: the shown text is now `text`.
    pub fn update(&mut self, text: &str, animate: bool, now: Instant) {
        if self.last.as_deref() == Some(text) {
            return;
        }
        let before = self.last.replace(text.to_string()).unwrap_or_default();
        if self.rebuild.is_some() {
            return;
        }
        if !animate || text.is_empty() {
            self.clear_words();
            return;
        }
        if replaced(&before, text) {
            self.cells.clear();
            self.replace = (!before.is_empty()).then_some((before, now));
        } else {
            self.recognized(&before, text, now);
        }
    }

    /// The text changed without animation (the field, a trim).
    pub fn settle(&mut self, text: &str) {
        self.last = Some(text.to_string());
        self.clear_words();
    }

    fn clear_words(&mut self) {
        self.cells.clear();
        self.replace = None;
    }

    pub fn clear(&mut self) {
        self.clear_words();
        self.rebuild = None;
    }

    /// `recognized`: the words after the common start fade in.
    fn recognized(&mut self, before: &str, after: &str, arrived: Instant) {
        let inside = if after.starts_with(before) {
            1.
        } else {
            REVISED_OPACITY
        };
        // `CommonPrefix`, back to the start of its word.
        let mut position = before
            .char_indices()
            .zip(after.char_indices())
            .find(|((_, a), (_, b))| a != b)
            .map_or(before.len().min(after.len()), |((i, _), _)| i);
        while position > 0 {
            let previous = after[..position].chars().next_back();
            if previous.is_none_or(char::is_whitespace) {
                break;
            }
            position -= previous.map_or(1, char::len_utf8);
        }
        let mut words = Vec::new();
        let mut at = position;
        while at < after.len() {
            let rest = &after[at..];
            let start = at + (rest.len() - rest.trim_start().len());
            let word_len = after[start..]
                .find(char::is_whitespace)
                .unwrap_or(after.len() - start);
            if word_len == 0 {
                break;
            }
            let step = words.len().min(STAGGER_STEPS) as f32;
            words.push(Cell {
                range: start..start + word_len,
                start: arrived + std::time::Duration::from_secs_f32(WORD_STAGGER_MS * step / 1000.),
                opacity: if start < before.len() { inside } else { 0. },
            });
            at = start + word_len;
        }
        let boundary = words.first().map_or(after.len(), |w| w.range.start);
        // Earlier words still tinted stay.
        let mut cells: Vec<Cell> = std::mem::take(&mut self.cells)
            .into_iter()
            .filter(|c| c.range.end <= boundary && ms(c.start, arrived) < TINT_MS)
            .collect();
        cells.extend(words);
        self.cells = cells;
        self.replace = None;
    }

    /// The colors of the words fading in now.
    pub fn tints(&self, now: Instant, fg: Hsla, accent: Hsla) -> Option<Vec<(Range<usize>, Hsla)>> {
        if self.cells.is_empty() {
            return None;
        }
        Some(
            self.cells
                .iter()
                .map(|c| {
                    let elapsed = ms(c.start, now);
                    let color = mix(accent, fg, fade_tint(elapsed));
                    (
                        c.range.clone(),
                        with_alpha(color, fade_opacity(c.opacity, elapsed)),
                    )
                })
                .collect(),
        )
    }

    /// The replaced text and how much of it is left (`paintReplace`).
    pub fn replacing(&self, now: Instant) -> Option<(&str, f32)> {
        let (text, at) = self.replace.as_ref()?;
        let left = 1. - progress(ms(*at, now), CROSS_MS);
        (left > 0.).then_some((text.as_str(), left))
    }

    pub fn rebuild(&mut self) -> Option<&mut Rebuild> {
        self.rebuild.as_mut()
    }

    /// `swapText`: the shown `old` text sweeps into what comes next.
    pub fn start_rebuild(&mut self, old: String, lines: usize, now: Instant) {
        self.clear_words();
        self.rebuild = Some(Rebuild {
            old,
            started: now,
            duration: rebuild_duration(lines),
            sweep: None,
            grains: Vec::new(),
        });
    }

    /// Drops what has finished; whether anything still moves.
    pub fn tick(&mut self, now: Instant) -> bool {
        self.cells.retain(|c| ms(c.start, now) < TINT_MS);
        if self
            .replace
            .as_ref()
            .is_some_and(|(_, at)| ms(*at, now) >= CROSS_MS)
        {
            self.replace = None;
        }
        if self
            .rebuild
            .as_ref()
            .is_some_and(|r| ms(r.started, now) >= r.duration)
        {
            self.rebuild = None;
        }
        !self.cells.is_empty() || self.replace.is_some() || self.rebuild.is_some()
    }
}

/// The field the sweep runs over: its size and where the text starts in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sweep {
    pub w: f32,
    pub h: f32,
    pub origin: (f32, f32),
    pub line: f32,
}

#[derive(Clone, Copy)]
pub struct Grain {
    from: (f32, f32),
    to: (f32, f32),
    start: f32,
    life: f32,
    converge: bool,
}

/// `LiveTextRebuild`.
pub struct Rebuild {
    pub old: String,
    started: Instant,
    duration: f32,
    sweep: Option<Sweep>,
    grains: Vec<Grain>,
}

/// A character's box (text coordinates) and its byte range.
fn characters(layout: &Layout, text: &str, line_h: f32) -> Vec<(Range<usize>, f32, f32, f32)> {
    let mut out = Vec::new();
    for line in &layout.lines {
        let end = line.range.end.min(text.len());
        let mut chars = text[line.range.start.min(end)..end]
            .char_indices()
            .peekable();
        while let Some((i, ch)) = chars.next() {
            let at = line.range.start + i;
            let next = chars.peek().map_or(end, |(j, _)| line.range.start + j);
            if ch.is_whitespace() {
                continue;
            }
            let x0 = layout.point_for_index(at).x;
            let x1 = if next < end {
                layout.point_for_index(next).x
            } else {
                line.x + line.width
            };
            let w = (x1 - x0).max(1.);
            out.push((at..next, x0, line.y, w));
        }
    }
    let _ = line_h;
    out
}

/// A small deterministic random sequence (`ParticlesRandom`'s role).
struct Random(u64);

impl Random {
    fn value(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / ((1u64 << 24) as f32)
    }
}

impl Rebuild {
    fn elapsed(&self, now: Instant) -> f32 {
        ms(self.started, now)
    }

    /// `distance`: along the sweep, in field coordinates.
    fn distance(sweep: &Sweep, x: f32, y: f32) -> f32 {
        x + SLOPE * (y - sweep.h / 2.)
    }

    /// `edge`: where the front is.
    fn edge(&self, sweep: &Sweep, elapsed: f32) -> f32 {
        let t = crate::anim::cubic_bezier(
            CURVE.0,
            CURVE.1,
            (elapsed / (self.duration - REVEAL_LAG_MS)).clamp(0., 1.),
        );
        sweep.w * (FRONT_FROM + (FRONT_TILL - FRONT_FROM) * t)
    }

    /// `reached`: when the front gets to `distance`.
    fn reached(&self, sweep: &Sweep, distance: f32) -> f32 {
        let p = ((distance / sweep.w - FRONT_FROM) / (FRONT_TILL - FRONT_FROM)).clamp(0., 1.);
        let (a, b) = CURVE;
        (self.duration - REVEAL_LAG_MS) * crate::anim::cubic_bezier((a.1, a.0), (b.1, b.0), p)
    }

    /// Lays the grains out once both texts are laid out (`prepareGrains`).
    pub fn prepare(
        &mut self,
        sweep: Sweep,
        old: (&Layout, &str),
        fresh: (&Layout, &str),
        soft: f32,
        scale: f32,
    ) {
        if self.sweep == Some(sweep) {
            return;
        }
        self.sweep = Some(sweep);
        self.grains.clear();
        let mut random = Random(0x5eed_1234_abcd);
        let duration = self.duration;
        let (ox, oy) = sweep.origin;
        let mut sample = |layout: &Layout, text: &str, count: usize, converge: bool| {
            let chars = characters(layout, text, sweep.line);
            if chars.is_empty() {
                return Vec::new();
            }
            let mut out = Vec::with_capacity(count);
            for k in 0..count {
                let (_, x, y, w) = chars[k * chars.len() / count];
                let px = ox + x + random.value() * w;
                let py = oy + y + sweep.line * (0.25 + 0.55 * random.value());
                let start = self.reached(&sweep, Self::distance(&sweep, px, py));
                let grain = if converge {
                    let offset = (
                        scale * (6. + random.value() * 16.),
                        scale * (random.value() * 14. - 7.),
                    );
                    Grain {
                        from: (px + offset.0, py + offset.1),
                        to: (px, py),
                        start,
                        life: (LAND_LIFE_MS + random.value() * LAND_LIFE_SPREAD_MS)
                            .min(duration - start),
                        converge,
                    }
                } else {
                    let life = (CRUMB_LIFE_MS + random.value() * CRUMB_LIFE_SPREAD_MS)
                        .min(duration - start);
                    let velocity = (
                        scale * (10. + random.value() * 34.),
                        -scale * (6. + random.value() * 20.),
                    );
                    Grain {
                        from: (px, py),
                        to: (
                            px + velocity.0 * life / 1000.,
                            py + velocity.1 * life / 1000.,
                        ),
                        start,
                        life,
                        converge,
                    }
                };
                out.push(grain);
            }
            out
        };
        let mut grains = sample(old.0, old.1, OLD_GRAINS, false);
        grains.extend(sample(fresh.0, fresh.1, NEW_GRAINS, true));
        let _ = soft;
        self.grains = grains;
    }

    /// The old text's characters as the front passes them (gone behind it).
    pub fn old_tints(
        &self,
        layout: &Layout,
        text: &str,
        fg: Hsla,
        soft: f32,
        now: Instant,
    ) -> Vec<(Range<usize>, Hsla)> {
        let Some(sweep) = self.sweep else {
            return Vec::new();
        };
        let front = self.edge(&sweep, self.elapsed(now));
        let (ox, oy) = sweep.origin;
        characters(layout, text, sweep.line)
            .into_iter()
            .map(|(r, x, y, w)| {
                let d = Self::distance(&sweep, ox + x + w / 2., oy + y + sweep.line / 2.);
                (r, with_alpha(fg, (d - front) / soft))
            })
            .collect()
    }

    /// The new text's characters: shown behind the reveal, in the accent at
    /// its edge.
    pub fn fresh_tints(
        &self,
        layout: &Layout,
        text: &str,
        fg: Hsla,
        accent: Hsla,
        soft: f32,
        now: Instant,
    ) -> Vec<(Range<usize>, Hsla)> {
        let Some(sweep) = self.sweep else {
            return Vec::new();
        };
        let reveal = self.edge(&sweep, self.elapsed(now) - REVEAL_LAG_MS);
        let (ox, oy) = sweep.origin;
        characters(layout, text, sweep.line)
            .into_iter()
            .map(|(r, x, y, w)| {
                let d = Self::distance(&sweep, ox + x + w / 2., oy + y + sweep.line / 2.);
                let tint = ((d - (reveal - 2. * soft)) / (2. * soft)).clamp(0., 1.);
                let color = mix(fg, accent, tint);
                (r, with_alpha(color, (reveal - d) / soft))
            })
            .collect()
    }

    /// The light and the grains (field coordinates): the light as columns
    /// `(x, width, [(top, bottom, alpha at top, alpha at bottom)])`, the
    /// grains as `(x, y, opacity)`.
    pub fn overlay(&self, soft: f32, column: f32, now: Instant) -> Overlay {
        let mut out = Overlay::default();
        let Some(sweep) = self.sweep else {
            return out;
        };
        let elapsed = self.elapsed(now);
        let front = self.edge(&sweep, elapsed);
        // `_light`: transparent, the accent at 0.14, transparent across
        // 4 * soft along the sweep, as columns of two gradients.
        let half = 2. * soft;
        let mut x = 0.;
        while x < sweep.w {
            let w = column.min(sweep.w - x);
            let cx = x + w / 2.;
            // d = cx + SLOPE * (y - h/2): the peak's y and the band's ends.
            let y_at = |d: f32| sweep.h / 2. + (d - cx) / SLOPE;
            let (top, peak, bottom) = (y_at(front - half), y_at(front), y_at(front + half));
            let clamp = |y: f32| y.clamp(0., sweep.h);
            let alpha = |y: f32| {
                let d = Self::distance(&sweep, cx, y);
                LIGHT_ALPHA * (1. - ((d - front) / half).abs()).max(0.)
            };
            let mut parts = Vec::new();
            for (a, b) in [(top, peak), (peak, bottom)] {
                let (a, b) = (clamp(a), clamp(b));
                if b - a > 0.5 {
                    parts.push((a, b, alpha(a), alpha(b)));
                }
            }
            if !parts.is_empty() {
                out.light.push((x, w, parts));
            }
            x += column;
        }
        for g in &self.grains {
            let age = elapsed - g.start;
            if age < 0. || age >= g.life || g.life <= 0. {
                continue;
            }
            let t = age / g.life;
            let moved = if g.converge { ease_out_cubic(t) } else { t };
            out.grains.push((
                g.from.0 + (g.to.0 - g.from.0) * moved,
                g.from.1 + (g.to.1 - g.from.1) * moved,
                1. - t,
            ));
        }
        out
    }
}

/// A part of a light column: top, bottom and the alpha at each.
pub type LightPart = (f32, f32, f32, f32);

#[derive(Default)]
pub struct Overlay {
    pub light: Vec<(f32, f32, Vec<LightPart>)>,
    pub grains: Vec<(f32, f32, f32)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaced_needs_another_first_word() {
        assert!(!replaced("hello", "hello world"));
        assert!(!replaced("Hello wor", "hello world"));
        assert!(replaced("hello there", "yellow there"));
        assert!(!replaced("", "anything"));
    }

    #[test]
    fn new_words_stagger() {
        let mut fx = Effects::default();
        let now = Instant::now();
        fx.update("one", true, now);
        fx.update("one two three", true, now);
        let fg: Hsla = gpui::black();
        let accent: Hsla = gpui::white();
        let tints = fx.tints(now, fg, accent).expect("cells");
        let ranges: Vec<_> = tints.iter().map(|(r, _)| r.clone()).collect();
        // "one" (still tinted) and the two new words.
        assert_eq!(ranges, vec![0..3, 4..7, 8..13]);
        // New words start invisible.
        assert!(tints[1].1.a < 0.01);
    }
}
