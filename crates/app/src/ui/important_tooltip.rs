//! `Ui::ImportantTooltip` (lib_ui's `ui/widgets/tooltip.cpp`): a plate in
//! `importantTooltipBg` with an arrow at an area, sliding `shift` towards it
//! as it fades in (`easeOutCirc`, `duration`). Its labels are
//! `MakeNiceTooltipLabel`'s: lines no wider than needed for as many lines as
//! the widest width gives (`FindNiceTooltipWidth`).

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use gpui::{
    AnyElement, Bounds, FontWeight, Hsla, IntoElement, ParentElement, Pixels, RenderImage, Styled,
    Window, anchored, canvas, deferred, div, point,
};

use crate::anim;
use crate::scale::{self, lg};

/// `style::ImportantTooltip`, in style pixels.
#[derive(Clone, Copy)]
pub(super) struct TipStyle {
    pub padding: f32,
    pub radius: f32,
    pub arrow: f32,
    pub arrow_skip_min: f32,
    pub arrow_skip: f32,
    pub margin: f32,
    pub shift: f32,
    pub duration: f32,
}

/// `historyRecordTooltip`.
pub(super) const RECORD: TipStyle = TipStyle {
    padding: 4.,
    radius: 11.,
    arrow: 6.,
    arrow_skip_min: 24.,
    arrow_skip: 66.,
    margin: 4.,
    shift: 12.,
    duration: 200.,
};

/// `historyAiComposeTooltip`.
pub(super) const AI_COMPOSE: TipStyle = TipStyle {
    arrow_skip_min: 11.,
    ..RECORD
};

/// `historyMessagesTTLLabel.minWidth`: the labels' widest width.
pub(super) const LABEL_MAX: f32 = 200.;
/// `ttlMediaImportantTooltipLabel`.
pub(super) const LABEL_FONT: f32 = 14.;
/// `importantTooltipHide`: the close button's width.
pub(super) const HIDE_WIDTH: f32 = 34.;
/// `defaultImportantTooltip.padding`.
pub(super) const WITH_CLOSE_PADDING: [f32; 4] = [10., 3., 10., 5.];

/// Where the plate is: over the area (its arrow down) or under it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Top,
    Bottom,
}

/// The shown state with its animation.
#[derive(Default)]
pub(super) struct Tip {
    visible: bool,
    anim: Option<anim::Simple>,
}

impl Tip {
    /// `toggleAnimated`.
    pub(super) fn toggle(&mut self, visible: bool, st: &TipStyle) {
        if self.visible != visible {
            let from = self.value();
            self.visible = visible;
            let to = if visible { 1. } else { 0. };
            self.anim = Some(anim::Simple::new(
                from,
                to,
                st.duration * (to - from).abs(),
                anim::ease_out_circ,
            ));
        }
    }

    /// `toggleFast`.
    pub(super) fn toggle_fast(&mut self, visible: bool) {
        self.visible = visible;
        self.anim = None;
    }

    pub(super) fn visible(&self) -> bool {
        self.visible
    }

    /// How much it is shown, 0..1.
    pub(super) fn value(&self) -> f32 {
        anim::value(&self.anim, if self.visible { 1. } else { 0. })
    }

    fn animating(&self) -> bool {
        self.anim.as_ref().is_some_and(anim::Simple::animating)
    }
}

/// A label's lines at its nice width, and that width.
pub(super) fn nice_lines(window: &Window, text: &str, size: f32, max: f32) -> (Vec<String>, f32) {
    let measure = |s: &str| super::text_width(window, s, size, FontWeight::NORMAL);
    let natural = measure(text).ceil();
    if natural <= max {
        return (vec![text.to_string()], natural);
    }
    let wrap = |width: f32| -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in text.split(' ') {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && measure(&candidate) > width {
                lines.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = candidate;
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    };
    let desired = wrap(max).len();
    let (mut lo, mut hi) = (1f32, max);
    while hi - lo > 1. {
        let middle = ((lo + hi) / 2.).floor();
        if wrap(middle).len() > desired {
            lo = middle;
        } else {
            hi = middle;
        }
    }
    let lines = wrap(hi);
    let width = lines.iter().map(|l| measure(l).ceil()).fold(0., f32::max);
    (lines, width)
}

/// The label's lines as an element (`importantTooltipFg`).
pub(super) fn label(lines: Vec<String>, size: f32, fg: Hsla) -> gpui::Div {
    let font = scale::font(size);
    div()
        .flex()
        .flex_col()
        .text_size(font.size)
        .line_height(font.line_height())
        .text_color(fg)
        .whitespace_nowrap()
        .children(lines.into_iter().map(|l| div().child(l)))
}

/// The arrow: a triangle `2 * arrow` wide, pointing down or up.
fn arrow_image(width: u32, height: u32, rgba: u32, down: bool) -> Arc<RenderImage> {
    use resvg::tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};
    type Arrows = HashMap<(u32, u32, u32, bool), Arc<RenderImage>>;
    static ARROWS: LazyLock<Mutex<Arrows>> = LazyLock::new(Default::default);
    let key = (width, height, rgba, down);
    if let Some(image) = ARROWS.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return image.clone();
    }
    let (w, h) = (width.max(1), height.max(1));
    let mut pixmap = Pixmap::new(w, h).expect("arrow pixmap");
    let mut pb = PathBuilder::new();
    let (wf, hf) = (w as f32, h as f32);
    if down {
        pb.move_to(0., 0.);
        pb.line_to(wf, 0.);
        pb.line_to(wf / 2., hf);
    } else {
        pb.move_to(0., hf);
        pb.line_to(wf, hf);
        pb.line_to(wf / 2., 0.);
    }
    pb.close();
    if let Some(path) = pb.finish() {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color_rgba8(
            (rgba >> 24) as u8,
            (rgba >> 16) as u8,
            (rgba >> 8) as u8,
            rgba as u8,
        );
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let image = crate::vector::to_image(&pixmap);
    ARROWS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, image.clone());
    image
}

/// A `countPosition`: the plate's top left for its size.
pub(super) type Position = Box<dyn Fn(f32, f32) -> (f32, f32)>;

/// What to draw: the content of `size` (logical pixels), pointing at
/// `area` inside `parent` (window coordinates).
pub(super) struct Placement {
    pub area: Bounds<Pixels>,
    pub parent: Bounds<Pixels>,
    pub side: Side,
    /// `RectPart::Left` (the plate goes left of the arrow when it can).
    pub left: bool,
    /// A `countPosition` of the plate's top left for its size.
    pub position: Option<Position>,
}

/// The plate over everything (`deferred`), or `None` while hidden.
pub(super) fn render(
    st: &TipStyle,
    tip: &Tip,
    placement: Placement,
    content: AnyElement,
    (content_w, content_h): (f32, f32),
    bg: tdr_theme::Color,
    window: &Window,
) -> Option<AnyElement> {
    let shown = tip.value();
    if shown <= 0. {
        return None;
    }
    if tip.animating() {
        crate::repaint::after_ms(0);
    }
    let pad = lg(st.padding);
    let arrow = lg(st.arrow);
    let skip_min = lg(st.arrow_skip_min);
    let margin = lg(st.margin);
    let w = (content_w + 2. * pad).max(2. * (skip_min + arrow));
    let h = content_h + 2. * pad + arrow;
    let area = placement.area;
    let (ax, ay) = (f32::from(area.origin.x), f32::from(area.origin.y));
    let (aw, ah) = (f32::from(area.size.width), f32::from(area.size.height));
    let middle = ax + aw / 2.;
    let (left, top) = match &placement.position {
        Some(position) => position(w, h),
        None => {
            let parent = placement.parent;
            let parent_left = f32::from(parent.origin.x);
            let parent_right = parent_left + f32::from(parent.size.width);
            let mut left = if placement.left {
                middle + lg(st.arrow_skip) - w
            } else {
                middle - w / 2.
            };
            left = left.min(parent_right - margin - w);
            left = left.max(parent_left + margin);
            left = left.max(middle + arrow + skip_min - w);
            left = left.min(middle - arrow - skip_min);
            let top = match placement.side {
                Side::Top => ay - h,
                Side::Bottom => ay + ah,
            };
            (left.round(), top.round())
        }
    };
    let shift = lg(st.shift) * (1. - shown);
    let top = match placement.side {
        Side::Top => top - shift,
        Side::Bottom => top + shift,
    };
    let inner_top = match placement.side {
        Side::Top => 0.,
        Side::Bottom => arrow,
    };
    let device = |v: f32| (v * scale::get()).round() as u32;
    let image = arrow_image(
        device(2. * arrow),
        device(arrow),
        bg.rgba(),
        placement.side == Side::Top,
    );
    let arrow_left = (middle - arrow - left).round();
    let arrow_top = match placement.side {
        Side::Top => h - arrow,
        Side::Bottom => 0.,
    };
    let plate = div()
        .relative()
        .w(gpui::px(w))
        .h(gpui::px(h))
        .opacity(shown)
        .child(
            div()
                .absolute()
                .left_0()
                .top(gpui::px(inner_top))
                .w(gpui::px(w))
                .h(gpui::px(h - arrow))
                .rounded(gpui::px(lg(st.radius)))
                .bg(gpui::rgba(bg.rgba())),
        )
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let _ = window.paint_image(
                        bounds,
                        gpui::Corners::default(),
                        image.clone(),
                        0,
                        false,
                    );
                },
            )
            .absolute()
            .left(gpui::px(arrow_left))
            .top(gpui::px(arrow_top))
            .w(gpui::px(2. * arrow))
            .h(gpui::px(arrow)),
        )
        .child(
            div()
                .absolute()
                .left(gpui::px(pad))
                .top(gpui::px(inner_top + pad))
                .child(content),
        );
    let _ = window;
    Some(
        deferred(
            anchored()
                .position(point(gpui::px(left), gpui::px(top)))
                .snap_to_window()
                .child(plate),
        )
        .with_priority(2)
        .into_any_element(),
    )
}
