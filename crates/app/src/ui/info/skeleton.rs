//! What stands in a profile's place while parts of it load (ours: tdesktop shows
//! nothing; the shapes are its `TabSkeleton`'s).

use std::time::{Duration, Instant};

use gpui::{Div, ParentElement, Styled, div};

use super::Entry;
use super::body::{ROW_LEFT, SKIP};
use crate::bridge::profile::ProfileView;
use crate::scale::{lg, px};
use crate::ui::{MainView, c};

/// The answer may never come: then nothing is promised any more.
const PATIENCE: Duration = Duration::from_secs(12);
/// What comes this soon needs no placeholder: it only takes the room.
const WAIT_MS: f32 = 90.;
const APPEAR_MS: f32 = 180.;
const PERIOD: f32 = 1.6;
const FRAME: Duration = Duration::from_millis(50);
const DETAIL_H: f32 = 54.;
const ROW_H: f32 = 38.;
const BAR: f32 = 10.;
const SMALL_BAR: f32 = 8.;
const GLYPH: f32 = 22.;

/// What of a profile isn't known yet: its details, its rows.
pub(super) fn missing(view: Option<&ProfileView>, topic: bool) -> (bool, bool) {
    match view {
        None => (true, true),
        Some(v) => (!v.info.full && !topic && !v.deleted, !v.counted),
    }
}

impl MainView {
    /// The placeholders for what is still on its way, block by block.
    pub(super) fn profile_skeleton(
        &self,
        entry: &Entry,
        (details, rows): (bool, bool),
        width: f32,
    ) -> Vec<Div> {
        let since = entry.since.elapsed();
        if since > PATIENCE || !(details || rows) {
            return Vec::new();
        }
        let ms = since.as_secs_f32() * 1000.;
        let shown = ((ms - WAIT_MS) / APPEAR_MS).clamp(0., 1.);
        crate::repaint::at(Instant::now() + FRAME);
        let phase = (since.as_secs_f32() % PERIOD) / PERIOD;
        let wave = |i: usize| {
            // The light goes down the rows.
            let at = (phase * 1.6 - i as f32 * 0.09).clamp(0., 1.);
            0.55 + 0.45 * (std::f32::consts::PI * at).sin()
        };
        let mut color = c(self.palette().window_sub_text_fg);
        color.a *= 0.22 * shown;
        let bar = |x: f32, y: f32, w: f32, h: f32, i: usize| {
            div()
                .absolute()
                .left(gpui::px(x))
                .top(gpui::px(y))
                .w(gpui::px(w))
                .h(gpui::px(h))
                .rounded(gpui::px(h / 2.))
                .bg(color)
                .opacity(wave(i))
        };
        let block = || div().flex_none().py(px(SKIP)).flex().flex_col();
        let mut out = Vec::new();
        let mut line = 0;
        if details {
            let left = lg(23.);
            let room = width - 2. * left;
            out.push(block().children((0..2).map(|_| {
                line += 1;
                let share = [0.42, 0.6][line % 2];
                div()
                    .relative()
                    .w_full()
                    .h(px(DETAIL_H))
                    .child(bar(left, lg(13.), room * share, lg(BAR), line))
                    .child(bar(left, lg(33.), room * 0.2, lg(SMALL_BAR), line))
            })));
        }
        if rows {
            let left = lg(ROW_LEFT);
            let room = width - left - lg(40.);
            out.push(block().children((0..5).map(|i| {
                line += 1;
                let share = [0.38, 0.3, 0.46, 0.34, 0.42][i];
                let glyph = lg(GLYPH);
                div()
                    .relative()
                    .w_full()
                    .h(px(ROW_H))
                    .child(bar(lg(25.), lg(8.), glyph, glyph, line).rounded(px(6.)))
                    .child(bar(left, lg(14.), room * share, lg(BAR), line))
            })));
        }
        out
    }
}
