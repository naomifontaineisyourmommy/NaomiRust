//! The character in the About box (our own addition, the author's sketch): a
//! picture at the box's bottom right, its apple a layer of its own that can
//! be dragged by the tip of its stem. The tip follows the mouse on a spring
//! (it lags and catches up instead of sticking to the pointer) and the apple
//! hangs from it like a pendulum: held still it hangs straight down, dragged
//! sideways it swings the other way. Released, it springs back home, turning
//! back to its place and slowing down as it gets there.
//!
//! The picture is `assets/about/kira.png` as it is; the apple is cut out of
//! it when it is first shown: the island of the picture's alpha around
//! `APPLE_SEED` (the picture's other pixels nearby stay).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    AnyElement, Bounds, Context, Corners, DevicePixels, InteractiveElement, IntoElement,
    MouseButton, Pixels, RenderImage, Styled, Window, canvas, div, point, size,
};

use super::MainView;
use crate::scale::{self, lg};

const PICTURE: &[u8] = include_bytes!("../../../../assets/about/kira.png");
const PICTURE_SIZE: (u32, u32) = (700, 964);
/// A pixel inside the apple, and the tip of its stem (the picture's pixels).
const APPLE_SEED: (u32, u32) = (610, 450);
const STEM_TIP: (f32, f32) = (679.5, 409.);

/// The About box made wider and taller for the picture (its text stays where
/// it is in `aboutWidth`).
pub(super) const BOX_WIDTH: f32 = 520.;
pub(super) const BOX_EXTRA_BOTTOM: f32 = 12.;
/// The picture's width, its top in the box and its distance from the box's
/// right edge (it is cut by the box's bottom).
const WIDTH: f32 = 168.;
const TOP: f32 = 92.;
const RIGHT: f32 = 12.;

/// The springs' angular frequencies (critically damped): the stem's tip
/// following the mouse, the apple going home.
const FOLLOW: f32 = 16.;
const HOME: f32 = 8.;
/// The pendulum: its own angular frequency (a swing of about 0.7 s), its
/// damping ratio, how much the tip's acceleration swings it, how much the
/// air holds it back (it leans against the way it is dragged, per px/s), and
/// the farthest it swings from straight down (radians).
const SWING: f32 = 9.;
const SWING_DAMPING: f32 = 0.15;
const INERTIA: f32 = 0.5;
const AIR: f32 = 1.6;
const MAX_SWING: f32 = 1.3;

/// The picture and the apple at a scale: device-pixel images.
struct Images {
    scale: f32,
    picture: Arc<RenderImage>,
    picture_size: (u32, u32),
    /// The apple alone, premultiplied, and its rectangle in the scaled picture
    /// (device pixels).
    apple: image::RgbaImage,
    apple_rect: (u32, u32, u32, u32),
    /// The stem's tip in the apple's image, and the apple's center of mass
    /// from it (device pixels).
    tip: (f32, f32),
    to_center: (f32, f32),
    /// The side of the square images turned around the tip, centered on it.
    side: u32,
    /// The apple turned by whole degrees (lazily).
    turned: RefCell<HashMap<i32, Arc<RenderImage>>>,
}

thread_local! {
    static IMAGES: RefCell<Option<Rc<Images>>> = const { RefCell::new(None) };
}

fn images() -> Option<Rc<Images>> {
    let s = scale::get();
    IMAGES.with(|cell| {
        if let Some(found) = cell.borrow().as_ref().filter(|i| i.scale == s) {
            return Some(found.clone());
        }
        let made = Rc::new(make(s)?);
        *cell.borrow_mut() = Some(made.clone());
        Some(made)
    })
}

/// Premultiplied, so that scaling does not darken the edges.
fn premultiply(img: &mut image::RgbaImage) {
    for p in img.pixels_mut() {
        let a = u32::from(p.0[3]);
        for c in &mut p.0[..3] {
            *c = ((u32::from(*c) * a + 127) / 255) as u8;
        }
    }
}

/// Back to straight alpha and BGRA (GPUI's order).
fn finish(mut img: image::RgbaImage) -> Arc<RenderImage> {
    for p in img.pixels_mut() {
        let a = u32::from(p.0[3]);
        for c in &mut p.0[..3] {
            if let Some(v) = (u32::from(*c) * 255 + a / 2).checked_div(a) {
                *c = v.min(255) as u8;
            }
        }
        p.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        img
    )]))
}

/// The pixels of the alpha island around `seed` (8-connected).
fn island(img: &image::RgbaImage, seed: (u32, u32)) -> Vec<(u32, u32)> {
    let (w, h) = img.dimensions();
    let mut seen = vec![false; (w * h) as usize];
    let mut stack = vec![seed];
    let mut found = Vec::new();
    seen[(seed.1 * w + seed.0) as usize] = true;
    while let Some((x, y)) = stack.pop() {
        found.push((x, y));
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let i = (ny as u32 * w + nx as u32) as usize;
                if !seen[i] && img.get_pixel(nx as u32, ny as u32).0[3] > 0 {
                    seen[i] = true;
                    stack.push((nx as u32, ny as u32));
                }
            }
        }
    }
    found
}

fn make(s: f32) -> Option<Images> {
    let mut picture = image::load_from_memory(PICTURE).ok()?.to_rgba8();
    if picture.dimensions() != PICTURE_SIZE {
        return None;
    }
    // The apple moves to a picture of its own.
    let mut apple = image::RgbaImage::new(PICTURE_SIZE.0, PICTURE_SIZE.1);
    let pixels = island(&picture, APPLE_SEED);
    let (mut l, mut t, mut r, mut b) = (u32::MAX, u32::MAX, 0, 0);
    let (mut mx, mut my, mut mass) = (0f64, 0f64, 0f64);
    for &(x, y) in &pixels {
        let p = *picture.get_pixel(x, y);
        apple.put_pixel(x, y, p);
        picture.put_pixel(x, y, image::Rgba([0, 0, 0, 0]));
        (l, t, r, b) = (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1));
        let a = f64::from(p.0[3]);
        (mx, my, mass) = (mx + x as f64 * a, my + y as f64 * a, mass + a);
    }
    if mass == 0. {
        return None;
    }
    let center = ((mx / mass) as f32 + 0.5, (my / mass) as f32 + 0.5);
    premultiply(&mut picture);
    premultiply(&mut apple);
    let w = (WIDTH * s).round().max(1.) as u32;
    let h = ((PICTURE_SIZE.1 as f32) * w as f32 / PICTURE_SIZE.0 as f32).round() as u32;
    let filter = image::imageops::FilterType::Lanczos3;
    let picture = image::imageops::resize(&picture, w, h, filter);
    let apple = image::imageops::resize(&apple, w, h, filter);
    let k = w as f32 / PICTURE_SIZE.0 as f32;
    let rect = (
        ((l as f32 * k).floor() as u32).saturating_sub(1),
        ((t as f32 * k).floor() as u32).saturating_sub(1),
        ((r as f32 * k).ceil() as u32 + 1).min(w),
        ((b as f32 * k).ceil() as u32 + 1).min(h),
    );
    let apple = image::imageops::crop_imm(&apple, rect.0, rect.1, rect.2 - rect.0, rect.3 - rect.1)
        .to_image();
    let tip = (
        STEM_TIP.0 * k - rect.0 as f32,
        STEM_TIP.1 * k - rect.1 as f32,
    );
    let to_center = (
        center.0 * k - rect.0 as f32 - tip.0,
        center.1 * k - rect.1 as f32 - tip.1,
    );
    // Big enough for the apple turned any way around the tip.
    let (aw, ah) = apple.dimensions();
    let reach = [
        (0., 0.),
        (aw as f32, 0.),
        (0., ah as f32),
        (aw as f32, ah as f32),
    ]
    .iter()
    .map(|(x, y)| (x - tip.0).hypot(y - tip.1))
    .fold(0f32, f32::max);
    let side = 2 * (reach.ceil() as u32 + 2);
    Some(Images {
        scale: s,
        picture: finish(picture),
        picture_size: (w, h),
        apple,
        apple_rect: rect,
        tip,
        to_center,
        side,
        turned: RefCell::new(HashMap::new()),
    })
}

impl Images {
    /// The apple turned by `degrees` (clockwise on screen) around the stem's
    /// tip: a `side` square whose middle pixel corner is the tip rounded.
    fn turned(&self, degrees: i32) -> Arc<RenderImage> {
        if let Some(found) = self.turned.borrow().get(&degrees) {
            return found.clone();
        }
        let half = (self.side / 2) as f32;
        let origin = (self.tip.0.round() - half, self.tip.1.round() - half);
        let (sin, cos) = (degrees as f32).to_radians().sin_cos();
        let (aw, ah) = self.apple.dimensions();
        let sample = |x: i32, y: i32| -> [f32; 4] {
            if x < 0 || y < 0 || x >= aw as i32 || y >= ah as i32 {
                return [0.; 4];
            }
            self.apple.get_pixel(x as u32, y as u32).0.map(f32::from)
        };
        let mut out = image::RgbaImage::new(self.side, self.side);
        for (i, j, p) in out.enumerate_pixels_mut() {
            // The destination pixel's center, turned back around the tip.
            let dx = origin.0 + i as f32 + 0.5 - self.tip.0;
            let dy = origin.1 + j as f32 + 0.5 - self.tip.1;
            let sx = self.tip.0 + dx * cos + dy * sin - 0.5;
            let sy = self.tip.1 - dx * sin + dy * cos - 0.5;
            let (x0, y0) = (sx.floor(), sy.floor());
            let (fx, fy) = (sx - x0, sy - y0);
            let (x0, y0) = (x0 as i32, y0 as i32);
            let corners = [
                (sample(x0, y0), (1. - fx) * (1. - fy)),
                (sample(x0 + 1, y0), fx * (1. - fy)),
                (sample(x0, y0 + 1), (1. - fx) * fy),
                (sample(x0 + 1, y0 + 1), fx * fy),
            ];
            let mut v = [0f32; 4];
            for (c, weight) in corners {
                for k in 0..4 {
                    v[k] += c[k] * weight;
                }
            }
            p.0 = v.map(|c| c.round().clamp(0., 255.) as u8);
        }
        let made = finish(out);
        self.turned.borrow_mut().insert(degrees, made.clone());
        made
    }

    /// The square's top left from the tip, logical pixels.
    fn square_from_tip(&self, s: f32) -> (f32, f32) {
        let half = (self.side / 2) as f32;
        (
            (self.tip.0.round() - half - self.tip.0) / s,
            (self.tip.1.round() - half - self.tip.1) / s,
        )
    }
}

/// The apple: where its stem's tip is from its place (logical pixels), its
/// speed, how much it is turned and how fast, and the drag.
pub(super) struct Apple {
    offset: (f32, f32),
    velocity: (f32, f32),
    /// Clockwise on screen, radians.
    angle: f32,
    spin: f32,
    dragged: bool,
    /// Where the tip goes (the mouse while dragged), from its place.
    target: (f32, f32),
    last: Option<Instant>,
    /// The tip's place in the window (logical pixels), set when painted.
    home: Rc<Cell<(f32, f32)>>,
}

impl Default for Apple {
    fn default() -> Self {
        Self {
            offset: (0., 0.),
            velocity: (0., 0.),
            angle: 0.,
            spin: 0.,
            dragged: false,
            target: (0., 0.),
            last: None,
            home: Rc::new(Cell::new((0., 0.))),
        }
    }
}

impl Apple {
    pub(super) fn dragged(&self) -> bool {
        self.dragged
    }

    fn moving(&self) -> bool {
        let (dx, dy) = (self.target.0 - self.offset.0, self.target.1 - self.offset.1);
        self.dragged
            || dx.abs() > 0.05
            || dy.abs() > 0.05
            || self.velocity.0.abs() > 0.5
            || self.velocity.1.abs() > 0.5
            || self.angle.abs() > 0.002
            || self.spin.abs() > 0.01
    }

    /// Moves the apple up to now (small steps); true while it still moves.
    /// `to_center` is the apple's center of mass from the tip, unturned
    /// (logical pixels).
    fn step(&mut self, to_center: (f32, f32)) -> bool {
        let now = Instant::now();
        let dt = self
            .last
            .map_or(0., |l| now.duration_since(l).as_secs_f32())
            .min(0.1);
        self.last = Some(now);
        let omega = if self.dragged { FOLLOW } else { HOME };
        let length = to_center.0.hypot(to_center.1).max(1.);
        // The pendulum's angle from straight down (towards +x) unturned.
        let rest = to_center.0.atan2(to_center.1);
        let steps = (dt / 0.004).ceil().max(1.) as usize;
        let h = dt / steps as f32;
        for _ in 0..steps {
            let mut accel = [0f32; 2];
            for (axis, a) in accel.iter_mut().enumerate() {
                let (x, v, t) = match axis {
                    0 => (&mut self.offset.0, &mut self.velocity.0, self.target.0),
                    _ => (&mut self.offset.1, &mut self.velocity.1, self.target.1),
                };
                *a = omega * omega * (t - *x) - 2. * omega * *v;
                *v += *a * h;
                *x += *v * h;
            }
            let spin_accel = if self.dragged {
                // A pendulum on a moving pivot: gravity pulls it down, the
                // pivot's acceleration swings it the other way.
                let psi = rest - self.angle;
                let gravity = SWING * SWING * length;
                let (sin, cos) = psi.sin_cos();
                let ax = INERTIA * accel[0] + AIR * self.velocity.0;
                let ay = INERTIA * accel[1] + AIR * self.velocity.1;
                let psi_accel = (-ax * cos - (gravity - ay) * sin) / length
                    + 2. * SWING_DAMPING * SWING * self.spin;
                -psi_accel
            } else {
                HOME * HOME * -self.angle - 2. * HOME * self.spin
            };
            self.spin += spin_accel * h;
            self.angle += self.spin * h;
            if self.dragged {
                let psi = rest - self.angle;
                if psi.abs() > MAX_SWING {
                    self.angle = rest - MAX_SWING.copysign(psi);
                    self.spin *= -0.3;
                }
            }
        }
        if !self.moving() {
            self.offset = self.target;
            self.velocity = (0., 0.);
            self.angle = 0.;
            self.spin = 0.;
            self.last = None;
            return false;
        }
        true
    }
}

impl MainView {
    /// The picture and the apple, children of the About box.
    pub(super) fn render_kira(
        &self,
        box_w: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(images) = images() else {
            return Vec::new();
        };
        let s = scale::get();
        let (pw, ph) = images.picture_size;
        let (disp_w, disp_h) = (pw as f32 / s, ph as f32 / s);
        let left = box_w - lg(RIGHT) - disp_w;
        let top = lg(TOP);
        let picture = images.picture.clone();
        let (l, t, r, b) = images.apple_rect;
        let tip = ((l as f32 + images.tip.0) / s, (t as f32 + images.tip.1) / s);
        let home = self.layers.apple.borrow().home.clone();
        let painted = canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, _, window, _| {
                home.set((
                    f32::from(bounds.origin.x) + tip.0,
                    f32::from(bounds.origin.y) + tip.1,
                ));
                // Cut by the box's bottom.
                let shown_h = f32::from(bounds.size.height).min(disp_h);
                let src_h = ((shown_h * s).round() as i32).clamp(1, ph as i32);
                let target = Bounds::new(bounds.origin, size(bounds.size.width, gpui::px(shown_h)));
                let _ = window.paint_image_cropped(
                    target,
                    Corners::default(),
                    picture.clone(),
                    0,
                    Bounds::new(
                        point(DevicePixels(0), DevicePixels(0)),
                        size(DevicePixels(pw as i32), DevicePixels(src_h)),
                    ),
                );
            },
        )
        .absolute()
        .left(gpui::px(left))
        .top(gpui::px(top))
        .w(gpui::px(disp_w))
        .bottom_0();

        // The apple, where its springs have it now.
        let to_center = (images.to_center.0 / s, images.to_center.1 / s);
        let moving = self.layers.apple.borrow_mut().step(to_center);
        if moving {
            window.request_animation_frame();
        }
        let apple = self.layers.apple.borrow();
        let (offset, angle, dragged) = (apple.offset, apple.angle, apple.dragged);
        drop(apple);
        let tip_x = left + tip.0 + offset.0;
        let tip_y = top + tip.1 + offset.1;
        let turned = images.turned(angle.to_degrees().round() as i32);
        let from_tip = images.square_from_tip(s);
        let side = images.side as f32 / s;
        let drawn = canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, _, window, _| {
                let _ = window.paint_image(bounds, Corners::default(), turned.clone(), 0, false);
            },
        )
        .absolute()
        .left(gpui::px(tip_x + from_tip.0))
        .top(gpui::px(tip_y + from_tip.1))
        .size(gpui::px(side));

        // Pressed where the apple is at home (its rectangle, moved with it).
        let (apple_w, apple_h) = ((r - l) as f32 / s, (b - t) as f32 / s);
        let view = cx.entity().downgrade();
        let grab = div()
            .id("about-apple")
            .absolute()
            .left(gpui::px(left + l as f32 / s + offset.0))
            .top(gpui::px(top + t as f32 / s + offset.1))
            .w(gpui::px(apple_w))
            .h(gpui::px(apple_h))
            .cursor(if dragged {
                gpui::CursorStyle::ClosedHand
            } else {
                gpui::CursorStyle::OpenHand
            })
            .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                cx.stop_propagation();
                let mouse = (f32::from(e.position.x), f32::from(e.position.y));
                let _ = view.update(cx, |this, cx| {
                    let mut apple = this.layers.apple.borrow_mut();
                    apple.dragged = true;
                    let home = apple.home.get();
                    apple.target = (mouse.0 - home.0, mouse.1 - home.1);
                    apple.last = Some(Instant::now());
                    drop(apple);
                    cx.notify();
                });
            });
        vec![
            painted.into_any_element(),
            drawn.into_any_element(),
            grab.into_any_element(),
        ]
    }

    /// The mouse moved while the apple is held: the stem's tip goes there.
    pub(super) fn apple_moved(&mut self, position: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let mut apple = self.layers.apple.borrow_mut();
        if apple.dragged {
            let home = apple.home.get();
            apple.target = (
                f32::from(position.x) - home.0,
                f32::from(position.y) - home.1,
            );
            drop(apple);
            cx.notify();
        }
    }

    /// Released: the apple goes home.
    pub(super) fn apple_released(&mut self, cx: &mut Context<Self>) {
        let mut apple = self.layers.apple.borrow_mut();
        if std::mem::take(&mut apple.dragged) {
            apple.target = (0., 0.);
            apple.last = Some(Instant::now());
            drop(apple);
            cx.notify();
        }
    }
}
