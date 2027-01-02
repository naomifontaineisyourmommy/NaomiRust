//! The album in the "Send files" box (`AlbumPreview`): its pictures are dragged to other
//! places; pictures under spoilers.

use std::ops::Range;

use gpui::{DispatchPhase, MouseMoveEvent, MouseUpEvent, Point};

use super::*;
use crate::anim::{self, Simple, mix};

/// kShrinkDuration, kDragDuration.
const SHRINK_DURATION: f32 = 150.;
const DRAG_DURATION: f32 = 200.;
/// The side a picture is made this small of before it is blurred.
const BLUR_SIDE: f32 = 32.;

type Rect = (f32, f32, f32, f32);

/// A picture of an album under the mouse (`_draggedThumb`).
pub(super) struct Dragging {
    block: Range<usize>,
    /// Its place in the album and the one it goes to (`_suggestedThumb`).
    at: usize,
    to: usize,
    start: Point<Pixels>,
    now: Point<Pixels>,
    shrink: Simple,
    /// Where the others give way: -1, 0 or 1 (`_suggestedMove`).
    shifts: Vec<Simple>,
}

/// Released: everything goes to its place (`_finishDragAnimation`).
pub(super) struct Settling {
    block: Range<usize>,
    from: Vec<Rect>,
    height: f32,
    /// The one drawn above (`_paintedAbove`).
    above: usize,
    shrink: Simple,
    moved: Simple,
}

/// `_shrinkSize`.
fn shrink_size() -> f32 {
    (lg(RADIUS_LARGE) / 1.4).ceil()
}

fn still(value: f32) -> Simple {
    Simple::new(value, value, 0., anim::linear)
}

/// `updateSuggestedDrag`: where the picture `at` goes when the mouse is at `point`.
fn suggested(cells: &[Rect], at: usize, (x, y): (f32, f32)) -> usize {
    let holds = |r: &Rect| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3;
    let middle = |r: &Rect| (r.0 + r.2 / 2., r.1 + r.3 / 2.);
    let distance = |r: &Rect| {
        let (mx, my) = middle(r);
        (mx - x).powi(2) + (my - y).powi(2)
    };
    let mut closest = cells.iter().position(holds).unwrap_or_else(|| {
        let mut best = at;
        for (i, cell) in cells.iter().enumerate() {
            if distance(cell) < distance(&cells[best]) {
                best = i;
            }
        }
        best
    });
    let after = x > middle(&cells[closest]).0;
    if closest < at && after {
        closest += 1;
    } else if closest > at && !after {
        closest -= 1;
    }
    closest
}

/// How the others give way to the picture going from `at` to `to`.
fn shifts(count: usize, at: usize, to: usize) -> Vec<f32> {
    let mut all = vec![0.; count];
    if to < at {
        all[to] = 1.;
        if to > 0 {
            all[to - 1] = -1.;
        }
    } else if to > at {
        all[to] = -1.;
        if to + 1 < count {
            all[to + 1] = 1.;
        }
    }
    all
}

impl SendBox {
    /// The files have changed: nothing is dragged any more.
    pub(super) fn cancel_drag(&mut self) {
        self.dragging = None;
        self.settling = None;
    }

    fn cells(&self, block: &Range<usize>) -> (Vec<(Rect, super::super::media::Sides)>, f32) {
        let sizes: Vec<(f32, f32)> = (self.files[block.clone()].iter())
            .map(|f| (f.shown.0.max(1) as f32, f.shown.1.max(1) as f32))
            .collect();
        let (cells, height) = sizes_layout(&sizes, lg(PREVIEW));
        let cells = cells.into_iter();
        (
            cells.map(|(x, y, w, h, s)| ((x, y, w, h), s)).collect(),
            height,
        )
    }

    /// Where the pictures of an album are now, before they are shrunk.
    fn places(&self, block: &Range<usize>, cells: &[Rect]) -> Vec<Rect> {
        if let Some(d) = self.dragging.as_ref().filter(|d| d.block == *block) {
            let shrink = d.shrink.value() * shrink_size();
            let by = d.now - d.start;
            let place = |(i, (x, y, w, h)): (usize, &Rect)| {
                if i == d.at {
                    (x + f32::from(by.x), y + f32::from(by.y), *w, *h)
                } else {
                    (x + (d.shifts[i].value() * shrink).round(), *y, *w, *h)
                }
            };
            return cells.iter().enumerate().map(place).collect();
        }
        if let Some(s) = self.settling.as_ref().filter(|s| s.block == *block) {
            let t = s.moved.value();
            let place = |(a, b): (&Rect, &Rect)| {
                (
                    mix(a.0, b.0, t),
                    mix(a.1, b.1, t),
                    mix(a.2, b.2, t),
                    mix(a.3, b.3, t),
                )
            };
            return s.from.iter().zip(cells).map(place).collect();
        }
        cells.to_vec()
    }

    fn drag(&mut self, now: Point<Pixels>, origin: Point<Pixels>) {
        let Some(block) = self.dragging.as_ref().map(|d| d.block.clone()) else {
            return;
        };
        let cells: Vec<Rect> = self.cells(&block).0.iter().map(|(r, _)| *r).collect();
        let Some(d) = self.dragging.as_mut() else {
            return;
        };
        d.now = now;
        let at = now - origin;
        let to = suggested(&cells, d.at, (at.x.into(), at.y.into()));
        if to != d.to {
            d.to = to;
            for (shift, to) in d.shifts.iter_mut().zip(shifts(cells.len(), d.at, to)) {
                if shift.to() != to {
                    *shift = Simple::new(shift.value(), to, SHRINK_DURATION, anim::linear);
                }
            }
        }
    }

    /// `finishDrag`.
    fn drop_dragged(&mut self) {
        let Some(block) = self.dragging.as_ref().map(|d| d.block.clone()) else {
            return;
        };
        let (cells, height) = self.cells(&block);
        let cells: Vec<Rect> = cells.iter().map(|(r, _)| *r).collect();
        let mut from = self.places(&block, &cells);
        let Some(d) = self.dragging.take() else {
            return;
        };
        let place = from.remove(d.at);
        from.insert(d.to, place);
        let (at, to) = (block.start + d.at, block.start + d.to);
        let file = self.files.remove(at);
        self.files.insert(to, file);
        let picture = self.pictures.remove(at);
        self.pictures.insert(to, picture);
        self.settling = Some(Settling {
            block,
            from,
            height,
            above: d.to,
            shrink: Simple::new(d.shrink.value(), 0., SHRINK_DURATION, anim::linear),
            moved: Simple::new(0., 1., DRAG_DURATION, anim::linear),
        });
    }

    /// Whether a file is hidden: only photos and videos are.
    pub(super) fn hides(&self, i: usize) -> bool {
        let media = matches!(self.files[i].kind, FileType::Photo | FileType::Video);
        self.way.images_as_photos && self.files[i].spoiler && media
    }

    /// Hides a picture or shows it again.
    pub(super) fn set_spoiler(&mut self, i: usize, on: bool) {
        let Some(file) = self.files.get_mut(i) else {
            return;
        };
        file.spoiler = on;
        if let Some((image, _)) = self.pictures[i].as_ref().filter(|_| on)
            && !self.blurred.contains_key(&image.id)
            && let Some(blurred) = blurred(image)
        {
            self.blurred.insert(image.id, blurred);
        }
    }

    /// A picture of the box, under its spoiler.
    pub(super) fn thumb(&self, i: usize, picture: &Shown, corners: Corners<Pixels>) -> AnyElement {
        let hidden = self.hides(i).then(|| self.blurred.get(&picture.0.id));
        let Some(blurred) = hidden.flatten() else {
            return cover(picture, corners);
        };
        let size = blurred.size(0);
        let shown = (blurred.clone(), (size.width.0 as u32, size.height.0 as u32));
        let particles = canvas(
            |_, _, _| {},
            |bounds, _, window, _| {
                let frame = crate::spoiler::current_frame();
                let white = tdr_theme::Color(0xffff_ffff);
                crate::spoiler::fill(bounds, bounds.origin, white, frame, window);
                crate::spoiler::schedule();
            },
        );
        div()
            .relative()
            .size_full()
            .child(cover(&shown, corners))
            .child(particles.absolute().top_0().left_0().size_full())
            .into_any_element()
    }
}

/// A picture blurred beyond knowing.
pub(in crate::ui) fn blurred(image: &Arc<RenderImage>) -> Option<Arc<RenderImage>> {
    let size = image.size(0);
    let (w, h) = (size.width.0 as u32, size.height.0 as u32);
    let pixels = image::RgbaImage::from_raw(w, h, image.as_bytes(0)?.to_vec())?;
    let factor = (BLUR_SIDE / w.max(h).max(1) as f32).min(1.);
    let side = |v: u32| ((v as f32 * factor).round() as u32).max(1);
    let filter = image::imageops::FilterType::Triangle;
    let small = image::imageops::resize(&pixels, side(w), side(h), filter);
    Some(super::super::media::blur_rgba(small, false))
}

impl MainView {
    /// `AlbumPreview::paintAlbum`.
    pub(super) fn render_files_album(
        &self,
        b: &SendBox,
        block: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (cells, mut height) = b.cells(&block);
        let rects: Vec<Rect> = cells.iter().map(|(r, _)| *r).collect();
        let places = b.places(&block, &rects);
        let dragging = b.dragging.as_ref().filter(|d| d.block == block);
        let settling = b.settling.as_ref().filter(|s| s.block == block);
        let mut shrink = 0.;
        let mut above = None;
        if let Some(d) = dragging {
            (shrink, above) = (d.shrink.value(), Some(d.at));
            if d.shrink.animating() || d.shifts.iter().any(Simple::animating) {
                window.request_animation_frame();
            }
        } else if let Some(s) = settling {
            shrink = s.shrink.value();
            height = mix(s.height, height, s.moved.value());
            if s.moved.animating() {
                above = Some(s.above);
                window.request_animation_frame();
            }
        }
        let shrink = (shrink * shrink_size()).round();
        let mut order: Vec<usize> = (0..places.len()).filter(|i| Some(*i) != above).collect();
        order.extend(above);
        let mut root = div().relative().flex_none().w(px(PREVIEW)).h(gpx(height));
        for local in order {
            let i = block.start + local;
            let Some(picture) = &b.pictures[i] else {
                continue;
            };
            let (x, y, w, h) = places[local];
            let corners = cells[local].1.corners(px(RADIUS_LARGE));
            let inner = div()
                .absolute()
                .left(gpx(shrink))
                .top(gpx(shrink))
                .w(gpx((w - 2. * shrink).max(0.)))
                .h(gpx((h - 2. * shrink).max(0.)))
                .child(b.thumb(i, picture, corners));
            let video = b.files[i].kind == FileType::Video && !b.hides(i);
            let play = video.then(|| self.render_play((w, h), window));
            let whole = block.clone();
            root = root.child(
                div()
                    .id(("send-files-thumb", i))
                    .absolute()
                    .left(gpx(x))
                    .top(gpx(y))
                    .w(gpx(w))
                    .h(gpx(h))
                    .cursor(if dragging.is_some() {
                        gpui::CursorStyle::ClosedHand
                    } else {
                        gpui::CursorStyle::PointingHand
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                            if let Some(b) = this.send_files.open.as_mut().filter(|b| !b.sent) {
                                b.settling = None;
                                b.dragging = Some(Dragging {
                                    at: local,
                                    to: local,
                                    start: e.position,
                                    now: e.position,
                                    shrink: Simple::new(0., 1., SHRINK_DURATION, anim::linear),
                                    shifts: vec![still(0.); whole.len()],
                                    block: whole.clone(),
                                });
                            }
                            cx.notify();
                        }),
                    )
                    .child(inner)
                    .children(play)
                    .children(self.render_controls((i, false), (w, h), window, cx)),
            );
        }
        // The mouse is followed wherever it goes.
        let capture = dragging.is_some().then(|| {
            let me = cx.weak_entity();
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let origin = bounds.origin;
                    let up = me.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let held = e.pressed_button == Some(MouseButton::Left);
                            let _ = me.update(cx, |this, cx| {
                                if let Some(b) = &mut this.send_files.open {
                                    if held {
                                        b.drag(e.position, origin);
                                    } else {
                                        b.drop_dragged();
                                    }
                                }
                                cx.notify();
                            });
                        }
                    });
                    window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                            let _ = up.update(cx, |this, cx| {
                                if let Some(b) = &mut this.send_files.open {
                                    b.drop_dragged();
                                }
                                cx.notify();
                            });
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        root.children(capture).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three in a row, 100 wide.
    const ROW: [Rect; 3] = [
        (0., 0., 100., 100.),
        (100., 0., 100., 100.),
        (200., 0., 100., 100.),
    ];

    #[test]
    fn a_dragged_picture_goes_where_the_mouse_is() {
        assert_eq!(suggested(&ROW, 0, (20., 50.)), 0);
        // Past the middle of the next one, and not yet.
        assert_eq!(suggested(&ROW, 0, (160., 50.)), 1);
        assert_eq!(suggested(&ROW, 0, (140., 50.)), 0);
        assert_eq!(suggested(&ROW, 2, (40., 50.)), 0);
        assert_eq!(suggested(&ROW, 2, (60., 50.)), 1);
        // Outside: the nearest.
        assert_eq!(suggested(&ROW, 0, (290., 300.)), 2);
    }

    #[test]
    fn neighbours_give_way() {
        assert_eq!(shifts(3, 2, 1), [-1., 1., 0.]);
        assert_eq!(shifts(3, 0, 1), [0., -1., 1.]);
        assert_eq!(shifts(3, 1, 1), [0., 0., 0.]);
        assert_eq!(shifts(3, 0, 2), [0., 0., -1.]);
    }
}
