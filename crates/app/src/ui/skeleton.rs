//! Placeholder rows while a chat list loads (not in tdesktop, which shows the
//! list empty; the look follows its `Ui::SkeletonAnimation`: shapes in
//! `windowSubTextFg` half opaque, breathing every `kFullDuration`), and the
//! real rows fading in when they come.

use std::time::{Duration, Instant};

use gpui::{AnyElement, IntoElement, ParentElement, Styled, Window, div};

use super::{MainView, c};
use crate::scale::{lg, px};

/// `kSlideDuration + kWaitDuration`.
const PERIOD: f32 = 2.;
/// Frames of the breathing (it is slow: a few a second are enough).
const FRAME: Duration = Duration::from_millis(50);
/// How long loaded rows take to appear.
pub(super) const APPEAR: Duration = Duration::from_millis(30);

/// Where a row's parts are (style pixels).
pub(super) struct RowShape {
    pub height: f32,
    /// The userpic: left, top, size.
    pub photo: (f32, f32, f32),
    pub text_left: f32,
    pub name_top: f32,
    pub text_top: f32,
}

impl MainView {
    /// Enough placeholder rows for `height` logical pixels.
    pub(super) fn skeleton_rows(
        &self,
        shape: &RowShape,
        width: f32,
        height: f32,
        started: Instant,
        _window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let t = started.elapsed().as_secs_f32();
        // `kBaseAlpha`, dimmed in the middle of each period.
        let phase = (t % PERIOD) / PERIOD;
        let breath = 0.5 - 0.25 * (std::f32::consts::PI * 2. * phase).sin().max(0.);
        crate::repaint::at(Instant::now() + FRAME);
        let mut color = c(p.window_sub_text_fg);
        color.a *= breath;
        let bar_h = (lg(13.) / 2.).round();
        let count = (height / lg(shape.height)).ceil().max(1.) as usize;
        let room = (width - lg(shape.text_left) - lg(16.)).max(lg(20.));
        let mut column = div().flex().flex_col().w_full();
        for i in 0..count {
            // Varied lengths, the same each frame.
            let name_share = [0.45, 0.6, 0.35, 0.55, 0.4][i % 5];
            let text_share = [0.8, 0.65, 0.9, 0.7, 0.85][i % 5];
            let (x, y, size) = shape.photo;
            column = column.child(
                div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .h(px(shape.height))
                    .child(
                        div()
                            .absolute()
                            .left(px(x))
                            .top(px(y))
                            .size(px(size))
                            .rounded_full()
                            .bg(color),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(shape.text_left))
                            .top(gpui::px(lg(shape.name_top) + lg(4.)))
                            .w(gpui::px((room * name_share).round()))
                            .h(gpui::px(bar_h))
                            .rounded(gpui::px(bar_h / 2.))
                            .bg(color),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(shape.text_left))
                            .top(gpui::px(lg(shape.text_top) + lg(4.)))
                            .w(gpui::px((room * text_share).round()))
                            .h(gpui::px(bar_h))
                            .rounded(gpui::px(bar_h / 2.))
                            .bg(color),
                    ),
            );
        }
        column.into_any_element()
    }
}

/// The opacity of rows that came `since` (fully shown after [`APPEAR`]).
pub(super) fn appear_opacity(since: Option<Instant>) -> f32 {
    since.map_or(1., |s| {
        (s.elapsed().as_secs_f32() / APPEAR.as_secs_f32()).min(1.)
    })
}
