//! Deleted messages fall apart into particles (tdesktop's `ThanosEffect`)
//! while the messages above come down (`ThanosEffectController`).
//!
//! The picture of a message is what the shown frame painted for its row
//! (GPUI patch 11, `Window::capture_rendered`): alone, without the chat's
//! background. The particles follow tdesktop's shaders; they are drawn by the
//! CPU into one image a frame, as everything random in their motion is known
//! at the start and the rest depends on a particle's column only.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnyElement, Bounds, DevicePixels, IntoElement, ParentElement, Pixels, Styled, Window, canvas,
    div, point, size,
};
use tdr_data::tdr_storage::PeerKey;

use super::MainView;
use crate::bridge::MessageItem;

/// `kMaxPhaseDuration`, `kPhaseSpeed`, `kTimeStepMultiplier`.
const MAX_PHASE: f32 = 6.;
const PHASE_SPEED: f32 = 1.65;
const TIME_STEP: f32 = 1.65;
/// `kAccelerationStartPhase`, `...RampPhase`, `...MaxMultiplier`.
const ACCELERATION_START: f32 = 1.;
const ACCELERATION_RAMP: f32 = 2.5;
const ACCELERATION_MAX: f32 = 2.2;
/// `kDisappearStartPhase`.
const DISAPPEAR_START: f32 = MAX_PHASE * 0.15;
/// `kMaxParticleCount`.
const MAX_PARTICLES: usize = 120_000;
/// `thanos_update.comp`: the wave from left to right.
const EASE_IN: f32 = 0.8;
const GRAVITY: f32 = 80.;
/// `kBaseDuration`, `kPerPixelDuration`, `kMaxDuration` of the collapse, ms.
const COLLAPSE_BASE: f32 = 400.;
const COLLAPSE_PER_PIXEL: f32 = 0.15;
const COLLAPSE_MAX: f32 = 600.;
/// A deletion that waited longer for a frame (a minimized window) just goes.
const PENDING_MAX_MS: u128 = 500;

/// Where a message was painted in the shown frame.
#[derive(Clone, Default)]
struct Painted {
    /// `Window::paint_position` before and after its body.
    range: Range<usize>,
    body: Bounds<Pixels>,
}

/// The space of deleted messages, closing (`CollapseGap`).
struct Gap {
    /// The message under it (`None`: it is at the end).
    under: Option<i32>,
    start: f32,
    current: f32,
}

/// The chat (and its thread) all of this is about.
type Place = Option<(PeerKey, Option<i32>)>;

#[derive(Default)]
pub(super) struct Dissolve {
    place: Place,
    /// Deleted, still to leave the list (`itemsAboutToBeDestroyed`).
    deleted: HashSet<i32>,
    /// Those the last change of the list took away.
    taken: Vec<i32>,
    painted: Rc<RefCell<HashMap<i32, Painted>>>,
    /// Left the list, their pictures not taken yet.
    pending: Vec<Painted>,
    pending_since: Option<Instant>,
    items: Vec<Rc<RefCell<Particles>>>,
    gaps: Vec<Gap>,
    collapse: Option<(Instant, f32)>,
}

impl Dissolve {
    pub(super) fn deleted(&mut self, ids: impl IntoIterator<Item = i32>) {
        self.deleted.extend(ids);
    }

    fn is_deleted(&self, id: i32) -> bool {
        self.deleted.contains(&id)
    }

    /// The change of the list going on takes `id` away for good.
    pub(super) fn was_deleted(&self, id: i32) -> bool {
        self.taken.contains(&id)
    }

    /// How much space is over message `id` (at the list's end with `None`).
    fn gap(&self, under: Option<i32>) -> Option<f32> {
        (self.gaps.iter())
            .find(|g| g.under == under)
            .map(|g| g.current)
    }

    fn add_gap(&mut self, under: Option<i32>, height: f32) {
        match self.gaps.iter_mut().find(|g| g.under == under) {
            Some(gap) => gap.current += height,
            None => self.gaps.push(Gap {
                under,
                start: height,
                current: height,
            }),
        }
        for gap in &mut self.gaps {
            gap.start = gap.current;
        }
        let total: f32 = self.gaps.iter().map(|g| g.current).sum();
        self.collapse = Some((Instant::now(), collapse_ms(total)));
    }

    /// Closes the gaps further; how much they lost (logical pixels).
    fn step_gaps(&mut self) -> f32 {
        let Some((started, ms)) = self.collapse else {
            return 0.;
        };
        let t = (started.elapsed().as_secs_f32() * 1000. / ms).min(1.);
        let left = 1. - half_sine(t);
        let mut closed = 0.;
        for gap in &mut self.gaps {
            let new = if t >= 1. {
                0.
            } else {
                (gap.start * left).round()
            };
            closed += gap.current - new;
            gap.current = new;
        }
        if t >= 1. {
            self.gaps.clear();
            self.collapse = None;
        }
        closed
    }
}

fn collapse_ms(total: f32) -> f32 {
    (COLLAPSE_BASE + total * COLLAPSE_PER_PIXEL).clamp(COLLAPSE_BASE, COLLAPSE_MAX)
}

/// `anim::halfSine`.
fn half_sine(t: f32) -> f32 {
    (t * std::f32::consts::FRAC_PI_2).sin()
}

impl MainView {
    fn dissolve_place(&self) -> Place {
        let root = self.thread.as_ref().and_then(|t| t.root);
        self.selected.map(|peer| (peer, root))
    }

    /// Before the list changes from `old` to `new`: the messages deleted from it
    /// get their effect and leave their space behind.
    pub(super) fn dissolve_removed(&mut self, old: &[MessageItem], new: &[MessageItem]) {
        self.dissolve.taken.clear();
        if self.dissolve.deleted.is_empty() {
            return;
        }
        if self.dissolve.place != self.dissolve_place() {
            self.dissolve.deleted.clear();
            return;
        }
        let kept: HashSet<i32> = new.iter().map(|m| m.id).collect();
        let groups: HashSet<i64> = new.iter().filter_map(|m| m.grouped_id).collect();
        let gone = |m: &MessageItem| self.dissolve.is_deleted(m.id) && !kept.contains(&m.id);
        let mut pictures = Vec::new();
        let mut gaps = Vec::new();
        let mut moved = Vec::new();
        for (i, m) in old.iter().enumerate() {
            if !gone(m) {
                continue;
            }
            let next = old[i + 1..].iter().find(|m| !gone(m));
            let under = next.map(|m| m.id);
            moved.push((m.id, under));
            // An album is drawn at its last message: with some of it left it
            // only changes.
            if m.service.is_some() || m.grouped_id.is_some_and(|g| groups.contains(&g)) {
                continue;
            }
            let painted = self.dissolve.painted.borrow();
            let Some(painted) = painted.get(&m.id) else {
                continue;
            };
            let height = f32::from(painted.body.size.height);
            if painted.range.is_empty() || height <= 0. {
                continue;
            }
            pictures.push(painted.clone());
            gaps.push((under, height));
        }
        let seen: Vec<i32> = moved.iter().map(|(id, _)| *id).collect();
        self.dissolve.deleted.retain(|id| !seen.contains(id));
        self.dissolve.taken = seen;
        // Gaps over messages that go too are now over the next one.
        for (id, under) in moved {
            if let Some(at) = (self.dissolve.gaps.iter()).position(|g| g.under == Some(id)) {
                let gap = self.dissolve.gaps.remove(at);
                gaps.push((under, gap.current));
            }
        }
        for (under, height) in gaps {
            self.dissolve.add_gap(under, height);
        }
        if !pictures.is_empty() {
            self.dissolve.pending.extend(pictures);
            self.dissolve.pending_since = Some(Instant::now());
        }
    }

    /// At a frame's start: takes the pictures of deleted messages from the
    /// frame still shown, moves the gaps.
    pub(super) fn step_dissolve(&mut self, window: &mut Window) {
        let place = self.dissolve_place();
        if self.dissolve.place != place {
            self.dissolve = Dissolve {
                place,
                ..Default::default()
            };
            return;
        }
        let late = (self.dissolve.pending_since.take())
            .is_some_and(|t| t.elapsed().as_millis() > PENDING_MAX_MS);
        let pending = std::mem::take(&mut self.dissolve.pending);
        if !late {
            let viewport = self.messages_state.viewport_bounds();
            for painted in pending {
                if let Some(item) = capture(&painted, viewport, window) {
                    self.dissolve.items.push(Rc::new(RefCell::new(item)));
                }
            }
        }
        self.dissolve.painted.borrow_mut().clear();
        (self.dissolve.items).retain(|i| i.borrow().phase < MAX_PHASE);
        let closed = self.dissolve.step_gaps();
        // What is under a gap stays, what is over it comes down; at the list's
        // end the list does it by itself.
        if closed > 0. && !self.stick_to_bottom {
            self.messages_state.scroll_by(gpui::px(-closed));
        }
        if self.dissolve.collapse.is_some() || !self.dissolve.items.is_empty() {
            window.request_animation_frame();
        }
    }

    /// A message's body, its place in the frame noted for its deletion.
    pub(super) fn note_painted(&self, id: i32, body: AnyElement) -> AnyElement {
        let start = self.dissolve.painted.clone();
        let end = self.dissolve.painted.clone();
        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let at = window.paint_position();
                        let painted = Painted {
                            range: at..at,
                            body: bounds,
                        };
                        start.borrow_mut().insert(id, painted);
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(body)
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        if let Some(painted) = end.borrow_mut().get_mut(&id) {
                            painted.range.end = window.paint_position();
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }

    /// The space deleted messages left over message `i` (and under the last).
    pub(super) fn with_gaps(&self, i: usize, element: AnyElement) -> AnyElement {
        if self.dissolve.gaps.is_empty() {
            return element;
        }
        let above = (self.messages.get(i)).and_then(|m| self.dissolve.gap(Some(m.id)));
        let below = (i + 1 == self.messages.len())
            .then(|| self.dissolve.gap(None))
            .flatten();
        if above.is_none() && below.is_none() {
            return element;
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .children(above.map(|h| div().w_full().flex_none().h(gpui::px(h))))
            .child(element)
            .children(below.map(|h| div().w_full().flex_none().h(gpui::px(h))))
            .into_any_element()
    }

    /// The particles, over the whole window.
    pub(super) fn render_dissolve(&self) -> Option<AnyElement> {
        if self.dissolve.items.is_empty() {
            return None;
        }
        let items = self.dissolve.items.clone();
        let layer = canvas(|_, _, _| {}, move |_, _, window, _| paint(&items, window))
            .absolute()
            .top_0()
            .left_0()
            .size_full();
        Some(layer.into_any_element())
    }
}

fn capture(painted: &Painted, viewport: Bounds<Pixels>, window: &mut Window) -> Option<Particles> {
    let scale = window.scale_factor();
    let whole = window.viewport_size();
    let shown = (painted.body)
        .intersect(&viewport)
        .intersect(&Bounds::new(point(gpui::px(0.), gpui::px(0.)), whole));
    if shown.size.width <= gpui::px(0.) || shown.size.height <= gpui::px(0.) {
        return None;
    }
    let left = (f32::from(shown.left()) * scale).floor().max(0.) as i32;
    let top = (f32::from(shown.top()) * scale).floor().max(0.) as i32;
    let right = (f32::from(shown.right()) * scale)
        .ceil()
        .min((f32::from(whole.width) * scale).floor()) as i32;
    let bottom = (f32::from(shown.bottom()) * scale)
        .ceil()
        .min((f32::from(whole.height) * scale).floor()) as i32;
    let bounds = Bounds::new(
        point(DevicePixels(left), DevicePixels(top)),
        size(DevicePixels(right - left), DevicePixels(bottom - top)),
    );
    let pixels = window.capture_rendered(painted.range.clone(), bounds)?;
    Some(Particles::new(
        pixels,
        (left, top),
        ((right - left) as usize, (bottom - top) as usize),
        scale,
        std::time::UNIX_EPOCH
            .elapsed()
            .map_or(0, |t| t.subsec_nanos()),
    ))
}

struct Particle {
    x: u16,
    y: u16,
    /// Logical pixels a second, up is positive.
    vx: f32,
    vy: f32,
    life: f32,
}

/// `ThanosEffectRenderer::AnimatingItem`.
struct Particles {
    /// The message's picture: device pixels (BGRA, premultiplied), its place in
    /// the window.
    picture: Vec<u8>,
    origin: (i32, i32),
    size: (usize, usize),
    scale: f32,
    /// A particle's size, device pixels.
    step: (f32, f32),
    particles: Vec<Particle>,
    /// For every column: the time its particles moved for and the way their
    /// falling added (`thanos_update.comp`, the same for a whole column).
    columns: Vec<(f32, f32)>,
    phase: f32,
    last: Instant,
}

impl Particles {
    fn new(
        picture: Vec<u8>,
        origin: (i32, i32),
        size: (usize, usize),
        scale: f32,
        seed: u32,
    ) -> Self {
        let (count_x, count_y) = particle_counts(
            (size.0 as f32 / scale).round().max(1.) as usize,
            (size.1 as f32 / scale).round().max(1.) as usize,
        );
        let step = (
            size.0 as f32 / count_x as f32,
            size.1 as f32 / count_y as f32,
        );
        let mut particles = Vec::new();
        for y in 0..count_y {
            for x in 0..count_x {
                if is_empty(&picture, size, step, (x, y)) {
                    continue;
                }
                let s = ((y * count_x + x) as u32)
                    .wrapping_mul(3)
                    .wrapping_add(seed);
                let direction = hash(s) * std::f32::consts::TAU;
                let speed = (0.1 + hash(s.wrapping_add(1)) * 0.1) * 320.;
                particles.push(Particle {
                    x: x as u16,
                    y: y as u16,
                    vx: direction.cos() * speed,
                    vy: direction.sin() * speed,
                    life: 1.5 + hash(s.wrapping_add(2)) * 1.5,
                });
            }
        }
        Self {
            picture,
            origin,
            size,
            scale,
            step,
            particles,
            columns: vec![(0., 0.); count_x],
            phase: 0.,
            last: Instant::now(),
        }
    }

    fn advance(&mut self, dt: f32) {
        let dt = dt * speed_multiplier(self.phase);
        self.phase += dt * PHASE_SPEED;
        let step = dt * TIME_STEP;
        let fraction = self.phase.clamp(0., EASE_IN) / EASE_IN;
        let count = self.columns.len() as f32;
        for (i, (moved, fallen)) in self.columns.iter_mut().enumerate() {
            let own = step * ease_in_window(fraction, i as f32 / count);
            *fallen += GRAVITY * *moved * own;
            *moved += own;
        }
    }

    /// Draws the particles into `out`, as the GPU does: a pixel belongs to a
    /// particle that covers its center.
    fn draw(&self, out: &mut Layer) {
        let left = 1. - disappear_progress(self.phase);
        if left <= 0. {
            return;
        }
        let (step_x, step_y) = self.step;
        let (w, h) = (step_x * left, step_y * left);
        for p in &self.particles {
            let (moved, fallen) = self.columns[p.x as usize];
            let alpha = ((p.life - 0.6 * moved) / 0.6).clamp(0., 1.) * left;
            if alpha <= 0. {
                continue;
            }
            let at = (p.x as f32 * step_x, p.y as f32 * step_y);
            let x = self.origin.0 as f32 + at.0 + (step_x - w) / 2. + p.vx * moved * self.scale;
            let y = self.origin.1 as f32 + at.1 + (step_y - h) / 2.
                - (p.vy * moved + fallen) * self.scale;
            let (x0, x1) = ((x - 0.5).ceil() as i32, (x + w - 0.5).ceil() as i32);
            let (y0, y1) = ((y - 0.5).ceil() as i32, (y + h - 0.5).ceil() as i32);
            for py in y0.max(0)..y1.min(out.height as i32) {
                let v = (at.1 + (py as f32 + 0.5 - y) / left) as usize;
                for px in x0.max(0)..x1.min(out.width as i32) {
                    let u = (at.0 + (px as f32 + 0.5 - x) / left) as usize;
                    let from = (v.min(self.size.1 - 1) * self.size.0 + u.min(self.size.0 - 1)) * 4;
                    out.blend(
                        px as usize,
                        py as usize,
                        &self.picture[from..from + 4],
                        alpha,
                    );
                }
            }
        }
    }
}

/// `createAnimatingItem`: a particle for every logical pixel, fewer for a big
/// message.
fn particle_counts(w: usize, h: usize) -> (usize, usize) {
    if w * h <= MAX_PARTICLES {
        return (w, h);
    }
    let max = MAX_PARTICLES as f32;
    let y = ((max / (w as f32 / h as f32)).sqrt() as usize).max(1);
    (((max / y as f32) as usize).max(1), y)
}

fn is_empty(
    picture: &[u8],
    size: (usize, usize),
    step: (f32, f32),
    (x, y): (usize, usize),
) -> bool {
    let range = |at: usize, step: f32, max: usize| {
        (at as f32 * step) as usize..(((at + 1) as f32 * step).ceil() as usize).min(max)
    };
    range(y, step.1, size.1)
        .all(|py| range(x, step.0, size.0).all(|px| picture[(py * size.0 + px) * 4 + 3] == 0))
}

/// `hashFloat` of `thanos_init.comp`.
fn hash(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x45d9f3b);
    x ^= x >> 16;
    x = x.wrapping_mul(0x45d9f3b);
    x ^= x >> 16;
    x as f32 / u32::MAX as f32
}

/// `AnimationSpeedMultiplier`.
fn speed_multiplier(phase: f32) -> f32 {
    let t = ((phase - ACCELERATION_START) / ACCELERATION_RAMP).clamp(0., 1.);
    let smooth = t * t * t * (t * (t * 6. - 15.) + 10.);
    1. + (ACCELERATION_MAX - 1.) * smooth
}

/// `DisappearProgress`.
fn disappear_progress(phase: f32) -> f32 {
    let t = ((phase - DISAPPEAR_START) / (MAX_PHASE - DISAPPEAR_START)).clamp(0., 1.);
    1. - (1. - t).powi(3)
}

/// `easeInWindow`: how much a column at `t` (0..1) takes part.
fn ease_in_window(fraction: f32, t: f32) -> f32 {
    let position = (1. - fraction) * -EASE_IN + fraction;
    1. - (t - position).clamp(0., EASE_IN) / EASE_IN
}

/// The window's device pixels (BGRA, premultiplied), what was drawn on them.
#[derive(Default)]
struct Layer {
    width: usize,
    height: usize,
    data: Vec<u8>,
    /// Left, top, right, bottom.
    dirty: Option<(usize, usize, usize, usize)>,
}

impl Layer {
    fn blend(&mut self, x: usize, y: usize, from: &[u8], alpha: f32) {
        if from[3] == 0 {
            return;
        }
        let a = (alpha * 256.) as u32;
        let rest = 256 - ((from[3] as u32 * a) >> 8) * 256 / 255;
        let at = (y * self.width + x) * 4;
        for (to, from) in self.data[at..at + 4].iter_mut().zip(from) {
            *to = (((*from as u32 * a) + (*to as u32 * rest)) >> 8).min(255) as u8;
        }
        let d = self.dirty.get_or_insert((x, y, x + 1, y + 1));
        d.0 = d.0.min(x);
        d.1 = d.1.min(y);
        d.2 = d.2.max(x + 1);
        d.3 = d.3.max(y + 1);
    }

    /// What was drawn, with its place; clean again.
    fn take(&mut self) -> Option<((usize, usize), image::RgbaImage)> {
        let (x0, y0, x1, y1) = self.dirty.take()?;
        let mut data = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
        for y in y0..y1 {
            let row = &mut self.data[(y * self.width + x0) * 4..(y * self.width + x1) * 4];
            for p in row.as_chunks::<4>().0 {
                let a = p[3] as u32;
                if a == 0 || a == 255 {
                    data.extend_from_slice(p);
                } else {
                    let straight = |v: u8| (v as u32 * 255 / a).min(255) as u8;
                    data.extend_from_slice(&[straight(p[0]), straight(p[1]), straight(p[2]), p[3]]);
                }
            }
            row.fill(0);
        }
        let image = image::RgbaImage::from_raw((x1 - x0) as u32, (y1 - y0) as u32, data)?;
        Some(((x0, y0), image))
    }
}

thread_local! {
    static LAYER: RefCell<Layer> = RefCell::default();
}

fn paint(items: &[Rc<RefCell<Particles>>], window: &mut Window) {
    let scale = window.scale_factor();
    let whole = window.viewport_size();
    let width = (f32::from(whole.width) * scale).round() as usize;
    let height = (f32::from(whole.height) * scale).round() as usize;
    let taken = LAYER.with_borrow_mut(|layer| {
        if (layer.width, layer.height) != (width, height) {
            *layer = Layer {
                width,
                height,
                data: vec![0; width * height * 4],
                dirty: None,
            };
        }
        let mut active = false;
        for item in items {
            let mut item = item.borrow_mut();
            // `render`: at most a 15 fps step, a slow frame moves nothing far.
            let dt = item.last.elapsed().as_secs_f32().clamp(0.001, 0.066);
            item.last = Instant::now();
            item.advance(dt);
            item.draw(layer);
            active |= item.phase < MAX_PHASE;
        }
        let taken = layer.take();
        if !active {
            *layer = Layer::default();
        }
        taken
    });
    if let Some((origin, image)) = taken {
        let origin = (origin.0 as f32, origin.1 as f32);
        crate::vector::paint_animated_image("dissolve", origin, image, window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize) -> Vec<u8> {
        let mut data = vec![0; w * h * 4];
        for y in 2..h - 2 {
            for x in 2..w - 2 {
                let at = (y * w + x) * 4;
                data[at..at + 4].copy_from_slice(&[(x % 250) as u8, (y % 250) as u8, 90, 255]);
            }
        }
        data
    }

    fn layer() -> Layer {
        Layer {
            width: 400,
            height: 300,
            data: vec![0; 400 * 300 * 4],
            dirty: None,
        }
    }

    #[test]
    fn starts_as_the_message_itself() {
        let source = picture(125, 50);
        let item = Particles::new(source.clone(), (100, 200), (125, 50), 1.25, 7);
        let mut out = layer();
        item.draw(&mut out);
        let ((x, y), image) = out.take().unwrap();
        assert_eq!((x, y), (102, 202));
        assert_eq!(image.dimensions(), (121, 46));
        for (px, py, p) in image.enumerate_pixels() {
            let at = ((py as usize + 2) * 125 + px as usize + 2) * 4;
            assert_eq!(p.0, source[at..at + 4], "{px} {py}");
        }
        assert!(out.data.iter().all(|&b| b == 0));
    }

    #[test]
    fn falls_apart_from_the_left_and_ends() {
        let mut item = Particles::new(picture(125, 50), (100, 200), (125, 50), 1.25, 7);
        item.advance(0.1);
        assert!(item.columns[0].0 > 0.);
        assert_eq!(item.columns.last().unwrap().0, 0.);
        let mut seconds = 0.1;
        while item.phase < MAX_PHASE {
            item.advance(0.016);
            seconds += 0.016;
        }
        // The window's pace: about two and a half seconds.
        assert!((1.5..3.).contains(&seconds), "{seconds}");
        let mut out = layer();
        item.draw(&mut out);
        assert!(out.take().is_none());
    }

    #[test]
    fn big_messages_get_fewer_particles() {
        assert_eq!(particle_counts(300, 200), (300, 200));
        let (x, y) = particle_counts(1000, 700);
        assert!(x * y <= MAX_PARTICLES && x * y > MAX_PARTICLES * 9 / 10);
    }

    #[test]
    fn gaps_join_and_close() {
        let mut d = Dissolve::default();
        d.add_gap(Some(5), 40.);
        d.add_gap(Some(5), 60.);
        d.add_gap(None, 30.);
        assert_eq!(d.gap(Some(5)), Some(100.));
        assert_eq!(collapse_ms(130.), 419.5);
        assert_eq!(collapse_ms(5000.), COLLAPSE_MAX);
        d.collapse = Some((Instant::now() - std::time::Duration::from_secs(1), 400.));
        assert_eq!(d.step_gaps(), 130.);
        assert!(d.gaps.is_empty() && d.collapse.is_none());
    }
}
