//! Where the picture in picture stands (`Media::View::PipPanel`): it keeps the video's
//! proportions, sticks to the screen's edges and is resized by its own. Device pixels.

use crate::scale::device;

/// `pipDefaultSize`, `pipMinimalSize`, `pipBorderSkip`, `pipBorderSnapArea`.
const DEFAULT: f32 = 320.;
const MINIMAL: f32 = 120.;
const SKIP: f32 = 20.;
const SNAP: f32 = 16.;
/// `pipResizeArea`, where there is no shadow to take.
const RESIZE: f32 = 10.;
/// `callShadow.extend`: left, top, right, bottom.
const SHADOW: [f32; 4] = [9., 8., 9., 10.];

/// Sides (`RectPart`); a corner is two of them, the middle none.
pub const LEFT: u8 = 1;
pub const TOP: u8 = 2;
pub const RIGHT: u8 = 4;
pub const BOTTOM: u8 = 8;
pub const CENTER: u8 = 0;

fn px(value: f32) -> i32 {
    device(value) as i32
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    fn right(&self) -> i32 {
        self.x + self.w
    }

    fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// A screen and its part without the taskbar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub whole: Rect,
    pub work: Rect,
}

/// The screen under a point, or the first one (the primary).
pub fn screen_at(screens: &[Screen], at: (i32, i32)) -> Option<Screen> {
    let under = screens.iter().find(|s| s.whole.contains(at));
    under.or(screens.first()).copied()
}

/// What is kept between runs (`videoPipGeometry`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Saved {
    attached: u8,
    snapped: u8,
    screen: Rect,
    inner: Rect,
}

impl Saved {
    pub fn decode(text: &str) -> Option<Saved> {
        let v: Vec<i32> = (text.split_whitespace())
            .map(|s| s.parse().ok())
            .collect::<Option<_>>()?;
        let [attached, snapped, sx, sy, sw, sh, x, y, w, h] = v[..] else {
            return None;
        };
        let sides = |v: i32| u8::try_from(v).ok().filter(|v| *v < 16);
        (sw > 0 && sh > 0 && w > 0 && h > 0).then_some(Saved {
            attached: sides(attached)?,
            snapped: sides(snapped)?,
            screen: Rect::new(sx, sy, sw, sh),
            inner: Rect::new(x, y, w, h),
        })
    }

    pub fn encode(&self) -> String {
        let (s, r) = (self.screen, self.inner);
        format!(
            "{} {} {} {} {} {} {} {} {} {}\n",
            self.attached, self.snapped, s.x, s.y, s.w, s.h, r.x, r.y, r.w, r.h
        )
    }
}

/// `QSize::scaled`: as large as fits into `to`, or as small as covers it.
fn scaled(ratio: (i32, i32), to: (i32, i32), cover: bool) -> (i32, i32) {
    let (rw, rh) = (i64::from(ratio.0.max(1)), i64::from(ratio.1.max(1)));
    let by_height = i64::from(to.1) * rw / rh;
    let use_height = if cover {
        by_height >= i64::from(to.0)
    } else {
        by_height <= i64::from(to.0)
    };
    if use_height {
        (by_height as i32, to.1)
    } else {
        (to.0, (i64::from(to.0) * rh / rw) as i32)
    }
}

/// `MaxAllowedSizeForScreen`: it never sticks to both opposite sides.
fn allowed(work: Rect) -> (i32, i32) {
    let skip = 3 * px(SKIP);
    ((work.w - skip).max(1), (work.h - skip).max(1))
}

/// The smallest and the largest size on a screen.
fn limits(ratio: (i32, i32), work: Rect) -> ((i32, i32), (i32, i32)) {
    let min = scaled(ratio, (px(MINIMAL), px(MINIMAL)), true);
    let max = scaled(ratio, allowed(work), false);
    (min, (max.0.max(min.0), max.1.max(min.1)))
}

/// `Transformed`: moved, or with the sides `by` moved.
fn transformed(
    from: Rect,
    (min, max): ((i32, i32), (i32, i32)),
    (dx, dy): (i32, i32),
    by: u8,
) -> Rect {
    let mut r = from;
    if by == CENTER {
        r.x += dx;
        r.y += dy;
        return r;
    }
    let (less_w, more_w) = ((from.w - min.0).max(0), (max.0 - from.w).max(0));
    let (less_h, more_h) = ((from.h - min.1).max(0), (max.1 - from.h).max(0));
    if by & LEFT != 0 {
        let d = dx.clamp(-more_w, less_w);
        r.x += d;
        r.w -= d;
    } else if by & RIGHT != 0 {
        r.w += dx.clamp(-less_w, more_w);
    }
    if by & TOP != 0 {
        let d = dy.clamp(-more_h, less_h);
        r.y += d;
        r.h -= d;
    } else if by & BOTTOM != 0 {
        r.h += dy.clamp(-less_h, more_h);
    }
    r
}

/// `Constrained`: with the video's proportions again, the opposite sides staying.
fn constrained(
    r: Rect,
    (min, max): ((i32, i32), (i32, i32)),
    ratio: (i32, i32),
    by: u8,
    attached: u8,
) -> Rect {
    if by == CENTER {
        return r;
    }
    let wider = i64::from(r.w) * i64::from(ratio.1) > i64::from(r.h) * i64::from(ratio.0);
    let (sideways, upright) = (by & (LEFT | RIGHT) != 0, by & (TOP | BOTTOM) != 0);
    let keep = (sideways && upright) || (upright && wider) || (sideways && !wider);
    let (w, h) = scaled(ratio, (r.w, r.h), !keep);
    let (w, h) = (w.clamp(min.0, max.0), h.clamp(min.1, max.1));
    let (left_w, left_h) = (r.w - w, r.h - h);
    let along = |near: u8, far: u8, left: i32| {
        if by & near != 0 {
            left
        } else if by & far != 0 || attached & near != 0 {
            0
        } else if attached & far != 0 {
            left
        } else {
            left / 2
        }
    };
    Rect::new(
        r.x + along(LEFT, RIGHT, left_w),
        r.y + along(TOP, BOTTOM, left_h),
        w,
        h,
    )
}

/// `ClampToEdges`: near to an edge it stands a little before it.
fn clamp_to_edges(work: Rect, r: Rect) -> (i32, i32) {
    let (skip, area) = (px(SKIP), px(SNAP));
    let near = |at: i32, edge: i32| at >= edge - area && at < edge + area;
    let along = |at: i32, size: i32, from: i32, length: i32| {
        let (first, last) = (from + skip, from + length - skip);
        let mut to = at;
        if near(to + size, last) {
            to = last - size;
        }
        if near(to, first) {
            to = first;
        }
        to
    };
    (
        along(r.x, r.w, work.x, work.w),
        along(r.y, r.h, work.y, work.h),
    )
}

/// The window: the video in it, and the room for the shadow around.
#[derive(Clone, Debug)]
pub struct Frame {
    ratio: (i32, i32),
    pub inner: Rect,
    attached: u8,
    snapped: u8,
    /// What is dragged, where it began.
    drag: Option<(u8, Rect)>,
}

/// What a drag asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    /// There at once.
    Put,
    /// It slides to this corner.
    Slide((i32, i32)),
}

impl Frame {
    /// Where it stood, or at the corner of the screen `parent` (`setPosition`).
    pub fn new(
        ratio: (i32, i32),
        saved: Option<Saved>,
        screens: &[Screen],
        parent: Screen,
    ) -> Frame {
        let mut frame = Frame {
            ratio: if ratio.0 > 0 && ratio.1 > 0 {
                ratio
            } else {
                (1, 1)
            },
            inner: Rect::default(),
            attached: 0,
            snapped: 0,
            drag: None,
        };
        let known = saved.and_then(|s| {
            let screen = screens.iter().find(|k| k.whole == s.screen)?;
            Some((s, *screen))
        });
        let (saved, screen) = known.unwrap_or((
            Saved {
                attached: 0,
                snapped: LEFT | TOP,
                screen: parent.whole,
                inner: Rect::new(0, 0, px(DEFAULT), px(DEFAULT)),
            },
            parent,
        ));
        frame.place(saved, screen);
        frame
    }

    /// `setPositionOnScreen`.
    fn place(&mut self, saved: Saved, screen: Screen) {
        let work = screen.work;
        let side = saved.inner.w.max(saved.inner.h);
        let (min, max) = limits(self.ratio, work);
        let (w, h) = scaled(self.ratio, (side, side), false);
        let (w, h) = if w > max.0 || h > max.1 { max } else { (w, h) };
        let (w, h) = (w.max(min.0), h.max(min.1));
        let skip = px(SKIP);
        let along = |near: u8, far: u8, at: i32, size: i32, from: i32, length: i32| {
            let last = from + length - size;
            if saved.attached & near != 0 || at < from {
                from
            } else if saved.attached & far != 0 || at > last {
                last
            } else if saved.snapped & near != 0 {
                from + skip
            } else if saved.snapped & far != 0 {
                last - skip
            } else {
                at
            }
        };
        // (The default one has no place of its own.)
        let (x, y) = if saved.snapped == LEFT | TOP {
            (work.x + skip, work.y + skip)
        } else {
            (saved.inner.x, saved.inner.y)
        };
        self.inner = Rect::new(
            along(LEFT, RIGHT, x, w, work.x, work.w),
            along(TOP, BOTTOM, y, h, work.y, work.h),
            w,
            h,
        );
        self.settle(screen);
    }

    /// The video's own proportions came, or it was turned. `true`: they are others.
    pub fn set_ratio(&mut self, ratio: (i32, i32), screens: &[Screen]) -> bool {
        let same = i64::from(ratio.0) * i64::from(self.ratio.1)
            - i64::from(ratio.1) * i64::from(self.ratio.0);
        if ratio.0 <= 0 || ratio.1 <= 0 || same == 0 {
            return false;
        }
        // (854x480 is 16:9 too.)
        let off = same.abs() as f64 / (f64::from(ratio.1) * f64::from(self.ratio.0));
        if off < 0.01 {
            return false;
        }
        self.ratio = ratio;
        if let Some(screen) = self.screen(screens) {
            let saved = self.saved(screen);
            self.place(saved, screen);
        }
        true
    }

    pub fn screen(&self, screens: &[Screen]) -> Option<Screen> {
        let r = self.inner;
        screen_at(screens, (r.x + r.w / 2, r.y + r.h / 2))
    }

    pub fn saved(&self, screen: Screen) -> Saved {
        Saved {
            attached: self.attached,
            snapped: self.snapped,
            screen: screen.whole,
            inner: self.inner,
        }
    }

    pub fn attached(&self) -> u8 {
        self.attached
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The room for the shadow: left, top, right, bottom; none at the screen's edge.
    pub fn padding(&self) -> [i32; 4] {
        let sides = [LEFT, TOP, RIGHT, BOTTOM];
        std::array::from_fn(|k| {
            if self.attached & sides[k] != 0 {
                0
            } else {
                px(SHADOW[k])
            }
        })
    }

    /// The whole window.
    pub fn outer(&self) -> Rect {
        let [l, t, r, b] = self.padding();
        let i = self.inner;
        Rect::new(i.x - l, i.y - t, i.w + l + r, i.h + t + b)
    }

    /// `countPosition`, `updateDecorations`: which edges it stands at.
    fn settle(&mut self, screen: Screen) {
        let (r, work, skip) = (self.inner, screen.work, px(SKIP));
        let (mut attached, mut snapped) = (0, 0);
        if !matches!(self.drag, Some((CENTER, _))) {
            let mut along = |near: u8, far: u8, a: i32, b: i32, from: i32, till: i32| {
                if a == from {
                    attached |= near;
                } else if b == till {
                    attached |= far;
                } else if a == from + skip {
                    snapped |= near;
                } else if b == till - skip {
                    snapped |= far;
                }
            };
            along(LEFT, RIGHT, r.x, r.right(), work.x, work.right());
            along(TOP, BOTTOM, r.y, r.bottom(), work.y, work.bottom());
        }
        (self.attached, self.snapped) = (attached, snapped);
    }

    /// `updateOverState`: which sides the mouse would drag, from the window's corner.
    pub fn sides_at(&self, (x, y): (i32, i32)) -> u8 {
        let fixed = self.attached | self.snapped;
        let padding = self.padding();
        let take = |side: u8, k: usize| match padding[k] {
            _ if fixed & side != 0 => 0,
            0 => px(RESIZE),
            padding => padding,
        };
        let outer = self.outer();
        let mut sides = 0;
        if x < take(LEFT, 0) {
            sides |= LEFT;
        } else if x >= outer.w - take(RIGHT, 2) {
            sides |= RIGHT;
        }
        if y < take(TOP, 1) {
            sides |= TOP;
        } else if y >= outer.h - take(BOTTOM, 3) {
            sides |= BOTTOM;
        }
        sides
    }

    pub fn start_drag(&mut self, sides: u8, screens: &[Screen]) {
        self.drag = Some((sides, self.inner));
        if let Some(screen) = self.screen(screens) {
            self.settle(screen);
        }
    }

    /// `processDrag`: the mouse is at `at`, `by` from where it was pressed.
    pub fn drag(&mut self, at: (i32, i32), by: (i32, i32), screens: &[Screen]) -> Move {
        let Some((sides, from)) = self.drag else {
            return Move::Put;
        };
        let screen = if sides == CENTER {
            screen_at(screens, at)
        } else {
            self.screen(screens)
        };
        let Some(screen) = screen else {
            return Move::Put;
        };
        let limits = limits(self.ratio, screen.work);
        let moved = transformed(from, limits, by, sides);
        let valid = constrained(moved, limits, self.ratio, sides, self.attached);
        if sides == CENTER {
            let to = clamp_to_edges(screen.work, valid);
            if to != (valid.x, valid.y) {
                return Move::Slide(to);
            }
        }
        self.inner = valid;
        Move::Put
    }

    /// `finishDrag`: it must not hang over the edge; `to` is where it slides now.
    pub fn finish_drag(
        &mut self,
        at: (i32, i32),
        to: Option<(i32, i32)>,
        screens: &[Screen],
    ) -> Move {
        self.drag = None;
        let (x, y) = to.unwrap_or((self.inner.x, self.inner.y));
        let Some(screen) = screen_at(screens, at) else {
            return Move::Put;
        };
        let work = screen.work;
        let inside = (
            x.min(work.right() - self.inner.w).max(work.x),
            y.min(work.bottom() - self.inner.h).max(work.y),
        );
        if inside != (self.inner.x, self.inner.y) {
            return Move::Slide(inside);
        }
        self.settle(screen);
        Move::Put
    }

    /// It slid to its place.
    pub fn landed(&mut self, screens: &[Screen]) {
        if self.drag.is_none()
            && let Some(screen) = self.screen(screens)
        {
            self.settle(screen);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: (i32, i32) = (1280, 720);

    fn screen() -> Screen {
        Screen {
            whole: Rect::new(0, 0, 1920, 1080),
            work: Rect::new(0, 0, 1920, 1040),
        }
    }

    fn frame() -> Frame {
        Frame::new(WIDE, None, &[screen()], screen())
    }

    #[test]
    fn it_begins_in_the_corner() {
        let f = frame();
        let (skip, side) = (px(SKIP), px(DEFAULT));
        assert_eq!(f.inner, Rect::new(skip, skip, side, side * 9 / 16));
        assert_eq!((f.attached, f.snapped), (0, LEFT | TOP));
        let tall = Frame::new((720, 1280), None, &[screen()], screen());
        assert_eq!((tall.inner.w, tall.inner.h), (side * 9 / 16, side));
    }

    #[test]
    fn its_place_is_kept() {
        let mut f = frame();
        f.start_drag(CENTER, &[screen()]);
        assert_eq!(f.drag((600, 500), (500, 400), &[screen()]), Move::Put);
        assert_eq!(f.finish_drag((600, 500), None, &[screen()]), Move::Put);
        let saved = f.saved(screen());
        assert_eq!(Saved::decode(&saved.encode()), Some(saved));
        let again = Frame::new(WIDE, Some(saved), &[screen()], screen());
        assert_eq!(again.inner, f.inner);
        // Its screen is not there anymore.
        let other = Screen {
            whole: Rect::new(0, 0, 800, 600),
            work: Rect::new(0, 0, 800, 600),
        };
        let moved = Frame::new(WIDE, Some(saved), &[other], other);
        assert_eq!(moved.snapped, LEFT | TOP);
        assert_eq!(Saved::decode("1 2 3"), None);
        assert_eq!(Saved::decode("99 0 0 0 9 9 0 0 9 9"), None);
    }

    #[test]
    fn it_sticks_to_the_edges() {
        let mut f = frame();
        f.start_drag(CENTER, &[screen()]);
        // A little to the right: it goes back.
        let to = f.drag((105, 300), (5, 300), &[screen()]);
        assert_eq!(to, Move::Slide((px(SKIP), px(SKIP) + 300)));
        // Over the edge it is put at it, without a shadow there.
        assert_eq!(f.drag((20, 300), (-80, 300), &[screen()]), Move::Put);
        let y = f.inner.y;
        assert_eq!(
            f.finish_drag((20, 300), None, &[screen()]),
            Move::Slide((0, y))
        );
        f.inner.x = 0;
        f.landed(&[screen()]);
        assert_eq!((f.attached, f.padding()[0]), (LEFT, 0));
        assert_eq!(f.outer().x, 0);
        assert_eq!(f.sides_at((0, f.outer().h / 2)), CENTER);
    }

    #[test]
    fn it_is_resized_in_proportion() {
        let mut f = frame();
        f.start_drag(CENTER, &[screen()]);
        f.drag((700, 500), (500, 400), &[screen()]);
        f.finish_drag((700, 500), None, &[screen()]);
        let outer = f.outer();
        assert_eq!(f.sides_at((0, 0)), LEFT | TOP);
        assert_eq!(f.sides_at((outer.w - 1, outer.h - 1)), RIGHT | BOTTOM);
        assert_eq!(f.sides_at((outer.w / 2, outer.h / 2)), CENTER);
        let was = f.inner;
        f.start_drag(LEFT | TOP, &[screen()]);
        f.drag((0, 0), (-160, -90), &[screen()]);
        assert_eq!(
            (f.inner.right(), f.inner.bottom()),
            (was.right(), was.bottom())
        );
        assert!(f.inner.w > was.w);
        let off = f.inner.w * 9 - f.inner.h * 16;
        assert!(off.abs() <= 16, "{:?}", f.inner);
        // Not smaller than the smallest, not larger than the largest.
        f.drag((0, 0), (3000, 3000), &[screen()]);
        assert_eq!(f.inner.h, px(MINIMAL));
        f.drag((0, 0), (-9000, -9000), &[screen()]);
        assert!(f.inner.w <= 1920 - 3 * px(SKIP) && f.inner.h <= 1040 - 3 * px(SKIP));
    }

    #[test]
    fn another_proportion_keeps_the_place() {
        let mut f = frame();
        assert!(!f.set_ratio((854, 480), &[screen()]));
        assert!(f.set_ratio((720, 1280), &[screen()]));
        assert!(f.inner.h > f.inner.w);
        assert_eq!((f.inner.x, f.inner.y), (px(SKIP), px(SKIP)));
    }
}
