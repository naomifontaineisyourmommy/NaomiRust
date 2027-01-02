//! Where the viewer's picture stands: fitting the window, zooming, dragging and turning
//! (`OverlayWidget::resizeContentByScreenSize`, `setZoomLevel`, `snapXY`,
//! `contentGeometry`).

/// `kMaxZoomLevel`: x8 and 1/8.
const MAX_ZOOM: i32 = 7;
/// `kZoomToScreenLevel`: the whole picture in the window.
pub const TO_SCREEN: i32 = 1024;
/// `mediaviewCaptionMargin.height()`.
const TOP_MARGIN: f32 = 11.;

pub type Rect = (f32, f32, f32, f32);

/// What is drawn: the picture's rectangle before it is turned by `angle` degrees about
/// its center.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub rect: Rect,
    pub angle: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Geometry {
    /// The window.
    w: f32,
    h: f32,
    /// The picture at its own size, turned (`_width`, `_height`).
    own: (f32, f32),
    /// Kept free under it: the video's controls.
    bottom: f32,
    /// A video over the whole window (`_fullScreenVideo`).
    whole: bool,
    skip_top: f32,
    available: f32,
    zoom: i32,
    /// The zoom that fits it into the window (`_zoomToDefault`).
    fit: f32,
    x: f32,
    y: f32,
    cw: f32,
    ch: f32,
}

/// How many times larger a zoom level draws it.
fn factor(zoom: f32) -> f32 {
    if zoom >= 0. {
        zoom + 1.
    } else {
        1. / (1. - zoom)
    }
}

impl Geometry {
    /// The picture as it is shown first: its own size, or smaller to fit.
    pub fn new(window: (f32, f32), own: (f32, f32), bottom: f32) -> Self {
        let mut g = Self {
            w: window.0,
            h: window.1,
            own: (own.0.max(1.), own.1.max(1.)),
            bottom,
            ..Self::default()
        };
        g.measure();
        g.fit_in();
        g
    }

    /// A video stretched over the whole window.
    pub fn whole(window: (f32, f32), own: (f32, f32)) -> Self {
        let mut g = Self {
            whole: true,
            ..Self::new(window, own, 0.)
        };
        g.fit_in();
        g
    }

    fn measure(&mut self) {
        // `recountSkipTop`.
        self.skip_top = TOP_MARGIN
            .max(self.h - self.own.1 - self.bottom)
            .min(self.bottom);
        self.available = (self.h - self.bottom - self.skip_top).max(1.);
        let scale = (self.w / self.own.0).min(self.available / self.own.1);
        self.fit = if scale >= 1. {
            scale - 1.
        } else {
            1. - 1. / scale.max(0.001)
        };
    }

    fn fit_in(&mut self) {
        let larger = self.whole || self.own.0 > self.w || self.own.1 > self.available;
        self.zoom = if larger { TO_SCREEN } else { 0 };
        let by = if larger { factor(self.fit) } else { 1. };
        (self.cw, self.ch) = ((self.own.0 * by).round(), (self.own.1 * by).round());
        self.x = (self.w - self.cw) / 2.;
        self.y = self.skip_top + (self.available - self.ch) / 2.;
    }

    /// The window changed its size: fitted again.
    pub fn resized(&mut self, window: (f32, f32), bottom: f32) -> bool {
        if (self.w, self.h, self.bottom) == (window.0, window.1, bottom) {
            return false;
        }
        *self = if self.whole {
            Self::whole(window, self.own)
        } else {
            Self::new(window, self.own, bottom)
        };
        true
    }

    pub fn rect(&self) -> Rect {
        (self.x, self.y, self.cw, self.ch)
    }

    pub fn contains(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.cw && y < self.y + self.ch
    }

    /// It is larger than the window: it can be dragged.
    pub fn draggable(&self) -> bool {
        self.cw > self.w || self.ch > self.h
    }

    fn level(&self) -> f32 {
        if self.zoom == TO_SCREEN {
            self.fit
        } else {
            self.zoom as f32
        }
    }

    pub fn zoom_in(&mut self, anchor: Option<(f32, f32)>) -> bool {
        let full = self.fit;
        let zoom = self.zoom;
        let new = if zoom == TO_SCREEN {
            let next = full.ceil() as i32;
            if next <= MAX_ZOOM { next } else { zoom }
        } else if (zoom as f32) < full
            && (zoom as f32 + 1. > full || (full > MAX_ZOOM as f32 && zoom == MAX_ZOOM))
        {
            TO_SCREEN
        } else {
            (zoom + 1).min(MAX_ZOOM)
        };
        self.zoom_to(new, anchor)
    }

    pub fn zoom_out(&mut self, anchor: Option<(f32, f32)>) -> bool {
        let full = self.fit;
        let zoom = self.zoom;
        let new = if zoom == TO_SCREEN {
            let next = full.floor() as i32;
            if next >= -MAX_ZOOM { next } else { zoom }
        } else if zoom as f32 > full
            && ((zoom as f32 - 1.) < full || (full < -MAX_ZOOM as f32 && zoom == -MAX_ZOOM))
        {
            TO_SCREEN
        } else {
            (zoom - 1).max(-MAX_ZOOM)
        };
        self.zoom_to(new, anchor)
    }

    /// The middle button: its own size, or the whole of it.
    pub fn zoom_reset(&mut self) -> bool {
        let new = if self.zoom != 0 {
            0
        } else if self.fit.floor() == self.fit.ceil() && self.fit.abs() <= MAX_ZOOM as f32 {
            self.fit.round() as i32
        } else {
            TO_SCREEN
        };
        // To the middle first.
        let by = factor(self.level());
        self.x = (-self.own.0 / 2. * by).round() + self.w / 2.;
        self.y = ((self.skip_top - self.own.1 / 2.) * by).round() + self.available / 2.;
        self.zoom_to(new, None)
    }

    fn zoom_to(&mut self, mut new: i32, anchor: Option<(f32, f32)>) -> bool {
        if new != TO_SCREEN {
            // Never thinner than a pixel.
            while new < 0 && (-new as f32 + 1. > self.cw || -new as f32 + 1. > self.ch) {
                new += 1;
            }
        }
        if new == self.zoom || self.whole {
            return false;
        }
        let (ax, ay) = anchor.unwrap_or((self.w / 2., self.available / 2.));
        let was = factor(self.level());
        self.zoom = new;
        let by = factor(self.level());
        (self.cw, self.ch) = ((self.own.0 * by).round(), (self.own.1 * by).round());
        self.x = ((self.x - ax) / was * by + ax).round();
        self.y = ((self.y - ay) / was * by + ay).round();
        self.snap();
        true
    }

    /// `snapXY`: no gap at a side while it is larger than the window, in the middle
    /// while it is smaller.
    fn snap(&mut self) {
        let middle_x = (self.w - self.cw) / 2.;
        let middle_y = self.skip_top + (self.available - self.ch) / 2.;
        let (x0, x1) = ((self.w - self.cw).min(middle_x), middle_x.max(0.));
        let (y0, y1) = ((self.h - self.ch).min(middle_y), middle_y.max(0.));
        self.x = self.x.max(x0).min(x1);
        self.y = self.y.max(y0).min(y1);
    }

    pub fn drag_to(&mut self, x: f32, y: f32) {
        (self.x, self.y) = (x, y);
        self.snap();
    }

    /// The picture's rectangle before its turn.
    pub fn shown(&self, rotation: i32) -> Shown {
        let (x, y, w, h) = self.rect();
        let rect = if rotation % 180 == 0 {
            (x, y, w, h)
        } else {
            (x + (w - h) / 2., y + (h - w) / 2., h, w)
        };
        Shown {
            rect,
            angle: rotation as f32,
        }
    }
}

/// Between two places of the picture, turning the shorter way.
pub fn between(from: Shown, to: Shown, t: f32) -> Shown {
    let mix = |a: f32, b: f32| a + (b - a) * t;
    let delta = (to.angle - from.angle + 180.).rem_euclid(360.) - 180.;
    Shown {
        rect: (
            mix(from.rect.0, to.rect.0),
            mix(from.rect.1, to.rect.1),
            mix(from.rect.2, to.rect.2),
            mix(from.rect.3, to.rect.3),
        ),
        angle: from.angle + delta * t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: (f32, f32) = (1000., 800.);

    #[test]
    fn small_pictures_keep_their_size() {
        let g = Geometry::new(WINDOW, (400., 200.), 0.);
        assert_eq!(g.rect(), (300., 300., 400., 200.));
        assert!(!g.draggable());
    }

    #[test]
    fn large_pictures_fit() {
        let g = Geometry::new(WINDOW, (2000., 1000.), 0.);
        assert_eq!(g.rect(), (0., 150., 1000., 500.));
        assert_eq!(g.zoom, TO_SCREEN);
    }

    #[test]
    fn zooming_passes_through_the_fitting_size() {
        // Fits at 1/2.5: between -1 (a half) and -2 (a third).
        let mut g = Geometry::new(WINDOW, (2500., 1000.), 0.);
        assert!(g.zoom_in(None));
        assert_eq!((g.zoom, g.cw), (-1, 1250.));
        assert!(g.zoom_out(None));
        assert_eq!((g.zoom, g.cw), (TO_SCREEN, 1000.));
        assert!(g.zoom_out(None));
        assert_eq!((g.zoom, g.cw), (-2, 833.));
        assert!(g.zoom_in(None));
        assert_eq!(g.zoom, TO_SCREEN);
    }

    #[test]
    fn zoom_stops_at_its_limits() {
        let mut g = Geometry::new(WINDOW, (400., 200.), 0.);
        for _ in 0..20 {
            g.zoom_in(None);
        }
        assert_eq!((g.zoom, g.cw), (MAX_ZOOM, 3200.));
        assert!(!g.zoom_in(None));
    }

    #[test]
    fn the_point_under_the_mouse_stays() {
        let mut g = Geometry::new(WINDOW, (1000., 800.), 0.);
        g.zoom_in(Some((250., 200.)));
        // A quarter of the picture is still under it.
        assert_eq!(g.rect(), (-250., -200., 2000., 1600.));
        g.drag_to(100., -5000.);
        assert_eq!(g.rect(), (0., -800., 2000., 1600.));
    }

    #[test]
    fn reset_goes_between_own_and_fitting_sizes() {
        let mut g = Geometry::new(WINDOW, (2500., 1000.), 0.);
        g.zoom_reset();
        assert_eq!((g.zoom, g.cw), (0, 2500.));
        assert_eq!(g.x, -750.);
        g.zoom_reset();
        assert_eq!(g.zoom, TO_SCREEN);
        assert_eq!(g.rect(), (0., 200., 1000., 400.));
    }

    #[test]
    fn room_for_controls_is_kept_below() {
        let g = Geometry::new(WINDOW, (1000., 800.), 100.);
        assert_eq!((g.skip_top, g.available), (11., 689.));
        assert_eq!(g.ch, 689.);
        // A low one stands in the middle of the whole window.
        let g = Geometry::new(WINDOW, (400., 200.), 100.);
        assert_eq!(g.rect().1, 300.);
    }

    #[test]
    fn a_video_fills_the_whole_window() {
        let mut g = Geometry::whole(WINDOW, (400., 200.));
        assert_eq!(g.rect(), (0., 150., 1000., 500.));
        assert!(!g.zoom_in(None));
        assert!(g.resized((800., 800.), 0.));
        assert_eq!(g.rect(), (0., 200., 800., 400.));
    }

    #[test]
    fn turns_the_shorter_way() {
        let g = Geometry::new(WINDOW, (200., 400.), 0.);
        let to = g.shown(270);
        // Lying down it was 400 x 200 before its turn.
        assert_eq!(to.rect, (300., 300., 400., 200.));
        let from = Shown {
            rect: to.rect,
            angle: 0.,
        };
        assert_eq!(between(from, to, 0.5).angle, -45.);
        assert_eq!(between(from, to, 1.).angle, -90.);
    }
}
