//! The character in the About box (our own addition, the author's sketch): a
//! picture at the box's bottom right, its apple a layer of its own that can
//! be dragged. The apple follows the mouse on a spring (it lags and catches
//! up instead of sticking to the pointer) and, released, springs back home,
//! slowing down as it gets there.
//!
//! The picture is `assets/about/kira.png` as it is; the apple is cut out of
//! it when it is first shown (its pixels are a separate island of the
//! picture's alpha, inside `APPLE`).

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    AnyElement, Bounds, Context, Corners, DevicePixels, ImageSource, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Pixels, RenderImage, Styled, Window, canvas, div,
    point, size,
};

use super::MainView;
use crate::scale::{self, lg};

const PICTURE: &[u8] = include_bytes!("../../../../assets/about/kira.png");
/// The picture's pixels and the apple's rectangle in them (left, top, right,
/// bottom, exclusive).
const PICTURE_SIZE: (u32, u32) = (700, 964);
const APPLE: (u32, u32, u32, u32) = (543, 376, 684, 513);

/// The About box made wider for the picture (its text stays as wide as in
/// `aboutWidth`).
pub(super) const BOX_WIDTH: f32 = 472.;
/// The picture's width and its top in the box (it goes to the box's right edge
/// and is cut by its bottom).
const WIDTH: f32 = 168.;
const TOP: f32 = 92.;

/// The springs' angular frequencies (critically damped): following the mouse,
/// going home.
const FOLLOW: f32 = 16.;
const HOME: f32 = 8.;

/// The picture and the apple at a scale: device-pixel images.
struct Images {
    scale: f32,
    picture: Arc<RenderImage>,
    picture_size: (u32, u32),
    apple: Arc<RenderImage>,
    /// The apple's rectangle in the scaled picture (device pixels).
    apple_rect: (u32, u32, u32, u32),
}

thread_local! {
    static IMAGES: RefCell<Option<Rc<Images>>> = const { RefCell::new(None) };
}

use std::rc::Rc;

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

fn make(s: f32) -> Option<Images> {
    let mut picture = image::load_from_memory(PICTURE).ok()?.to_rgba8();
    if picture.dimensions() != PICTURE_SIZE {
        return None;
    }
    // The apple moves to a picture of its own.
    let mut apple = image::RgbaImage::new(PICTURE_SIZE.0, PICTURE_SIZE.1);
    let (l, t, r, b) = APPLE;
    for y in t..b {
        for x in l..r {
            let p = *picture.get_pixel(x, y);
            apple.put_pixel(x, y, p);
            picture.put_pixel(x, y, image::Rgba([0, 0, 0, 0]));
        }
    }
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
    Some(Images {
        scale: s,
        picture: finish(picture),
        picture_size: (w, h),
        apple: finish(apple),
        apple_rect: rect,
    })
}

/// The apple: where it is from its place (logical pixels), its speed, and the
/// drag.
pub(super) struct Apple {
    offset: (f32, f32),
    velocity: (f32, f32),
    /// While dragged: the mouse and the apple's offset at the press.
    drag: Option<((f32, f32), (f32, f32))>,
    /// Where the apple goes (the mouse's place while dragged).
    target: (f32, f32),
    last: Option<Instant>,
}

impl Default for Apple {
    fn default() -> Self {
        Self {
            offset: (0., 0.),
            velocity: (0., 0.),
            drag: None,
            target: (0., 0.),
            last: None,
        }
    }
}

impl Apple {
    pub(super) fn dragged(&self) -> bool {
        self.drag.is_some()
    }

    fn moving(&self) -> bool {
        let (dx, dy) = (self.target.0 - self.offset.0, self.target.1 - self.offset.1);
        self.drag.is_some()
            || dx.abs() > 0.05
            || dy.abs() > 0.05
            || self.velocity.0.abs() > 0.5
            || self.velocity.1.abs() > 0.5
    }

    /// Moves the apple on its spring up to now (critically damped, small
    /// steps); true while it still moves.
    fn step(&mut self) -> bool {
        let now = Instant::now();
        let dt = self
            .last
            .map_or(0., |l| now.duration_since(l).as_secs_f32())
            .min(0.1);
        self.last = Some(now);
        let omega = if self.drag.is_some() { FOLLOW } else { HOME };
        let steps = (dt / 0.004).ceil().max(1.) as usize;
        let h = dt / steps as f32;
        for _ in 0..steps {
            for axis in 0..2 {
                let (x, v, t) = match axis {
                    0 => (&mut self.offset.0, &mut self.velocity.0, self.target.0),
                    _ => (&mut self.offset.1, &mut self.velocity.1, self.target.1),
                };
                let a = omega * omega * (t - *x) - 2. * omega * *v;
                *v += a * h;
                *x += *v * h;
            }
        }
        if !self.moving() {
            self.offset = self.target;
            self.velocity = (0., 0.);
            self.last = None;
            return false;
        }
        true
    }
}

impl MainView {
    /// The picture and the apple, children of the About box (`box_w` wide).
    pub(super) fn render_kira(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(images) = images() else {
            return Vec::new();
        };
        let s = scale::get();
        let (pw, ph) = images.picture_size;
        let (disp_w, disp_h) = (pw as f32 / s, ph as f32 / s);
        let left = lg(BOX_WIDTH) - disp_w;
        let top = lg(TOP);
        let radius = lg(super::layers::BOX_RADIUS);
        let picture = images.picture.clone();
        let painted = canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, _, window, _| {
                // Cut by the box's bottom, its corner rounded with the box's.
                let shown_h = f32::from(bounds.size.height).min(disp_h);
                let src_h = ((shown_h * s).round() as i32).clamp(1, ph as i32);
                let target = Bounds::new(bounds.origin, size(bounds.size.width, gpui::px(shown_h)));
                let _ = window.paint_image_cropped(
                    target,
                    Corners {
                        bottom_right: gpui::px(radius),
                        ..Corners::default()
                    },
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

        // The apple, where its spring has it now.
        let moving = self.layers.apple.borrow_mut().step();
        if moving {
            window.request_animation_frame();
        }
        let apple = self.layers.apple.borrow();
        let (l, t, r, b) = images.apple_rect;
        let apple_w = (r - l) as f32 / s;
        let apple_h = (b - t) as f32 / s;
        let x = left + l as f32 / s + apple.offset.0;
        let y = top + t as f32 / s + apple.offset.1;
        let dragged = apple.dragged();
        drop(apple);
        let apple_image = images.apple.clone();
        let view = cx.entity().downgrade();
        let apple = div()
            .id("about-apple")
            .absolute()
            .left(gpui::px(x))
            .top(gpui::px(y))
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
                    apple.drag = Some((mouse, apple.offset));
                    apple.target = apple.offset;
                    apple.last = Some(Instant::now());
                    drop(apple);
                    cx.notify();
                });
            })
            .child(
                gpui::img(ImageSource::Render(apple_image))
                    .w(gpui::px(apple_w))
                    .h(gpui::px(apple_h)),
            );
        vec![painted.into_any_element(), apple.into_any_element()]
    }

    /// The mouse moved while the apple is held: it goes where the mouse is.
    pub(super) fn apple_moved(&mut self, position: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let mut apple = self.layers.apple.borrow_mut();
        if let Some((start, from)) = apple.drag {
            apple.target = (
                from.0 + f32::from(position.x) - start.0,
                from.1 + f32::from(position.y) - start.1,
            );
            drop(apple);
            cx.notify();
        }
    }

    /// Released: the apple goes home.
    pub(super) fn apple_released(&mut self, cx: &mut Context<Self>) {
        let mut apple = self.layers.apple.borrow_mut();
        if apple.drag.take().is_some() {
            apple.target = (0., 0.);
            apple.last = Some(Instant::now());
            drop(apple);
            cx.notify();
        }
    }
}
