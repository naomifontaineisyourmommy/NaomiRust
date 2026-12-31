//! `Ui::StarsRating`: the badge before a profile's status and the box that says
//! what it is made of.

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div,
};
use tdr_data::profile::Rating;
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;

use super::Place;
use super::gifts::centered_words;
use crate::bridge::profile::ProfileKey;
use crate::icons::{Icon, icon};
use crate::present;
use crate::scale::{self, lg, px};
use crate::ui::layers::LayerBox;
use crate::ui::{MainView, c, text_width};

/// A level's shape: `level*_inner-26x26`, the text's font, how much of the width it
/// takes in the status line (`levelMargin`).
const SHAPE: f32 = 26.;
const FONT: f32 = 9.;
pub(super) const WIDTH: f32 = 24.;
const SHIFT: (f32, f32) = (-4., -4.);

/// The box: `boxWideWidth`, its bubble, its bar, its features.
const BOX: f32 = 364.;
const SIDE: f32 = 24.;
const BUBBLE_TOP: f32 = 40.;
const BUBBLE_H: f32 = 32.;
const TAIL: f32 = 7.;
const BAR_TOP: f32 = 119.;
const BAR_H: f32 = 28.;
const BAR_RADIUS: f32 = 5.;
const BAR_TEXT: f32 = 11.;
const TITLE_TOP: f32 = 162.;
const FEATURE_LEFT: f32 = 46.;

/// `SelectShape`: the last of the thresholds the level has reached.
fn shape(level: i32) -> u8 {
    match level {
        ..=1 => 1,
        2..=9 => level as u8,
        10..=89 => 9 + (level / 10) as u8,
        _ => 18,
    }
}

/// `countForScale`: "9,999", "12.3K", "4,155K", "12M".
fn short(n: i64) -> String {
    let grouped = |n: i64| present::count_decimal(n.clamp(0, i32::MAX as i64) as i32);
    if n < 10_000 {
        grouped(n)
    } else if n < 10_000_000 {
        let tenths = n / 100 % 10;
        let whole = grouped(n / 1000);
        if n < 100_000 && tenths > 0 {
            format!("{whole}.{tenths}K")
        } else {
            format!("{whole}K")
        }
    } else {
        format!("{}M", grouped(n / 1_000_000))
    }
}

/// How far a level has gone.
fn progress(r: &Rating) -> f32 {
    let Some(next) = r.next_level.filter(|n| *n > r.this_level) else {
        return 1.;
    };
    let done = (r.stars - r.this_level) as f64 / (next - r.this_level) as f64;
    done.clamp(0., 1.) as f32
}

impl MainView {
    /// The badge, standing at the start of the status line.
    pub(super) fn rating_badge(
        &self,
        place: Place,
        peer: PeerKey,
        rating: Rating,
        (text, fill): (Color, Color),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id: SharedString = format!("info-rating-{}", place == Place::Side).into();
        let side = lg(SHAPE);
        let picture = if rating.level < 0 {
            div().absolute().left(px(6.)).top(px(5.)).child(icon(
                Icon::LevelWarning,
                self.palette().attention_button_fg,
                window,
            ))
        } else {
            let font = scale::font(FONT);
            div()
                .absolute()
                .top_0()
                .left_0()
                .size(gpui::px(side))
                .child(icon(Icon::Level(shape(rating.level)), fill, window))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(text))
                        .child(present::count_decimal(rating.level)),
                )
        };
        div()
            .id(id)
            .absolute()
            .left(px(SHIFT.0))
            .top(px(SHIFT.1))
            .size(gpui::px(side))
            .cursor_pointer()
            .child(picture)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.layers.show_layer(LayerBox::Rating(peer));
                cx.notify();
            }))
            .into_any_element()
    }

    /// `AboutRatingBox`.
    pub(in crate::ui) fn render_rating_box(
        &self,
        peer: PeerKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let width = lg(BOX);
        let frame = self.gift_frame(width, window);
        let view = self.info.views.get(&ProfileKey::of(peer));
        let Some((view, rating)) = view.and_then(|v| Some((v, v.info.rating?))) else {
            return frame.into_any_element();
        };
        let minus = rating.level < 0;
        let accent = if minus {
            p.attention_button_fg
        } else {
            p.window_bg_active
        };
        let bar_w = width - 2. * lg(SIDE);
        let semi = FontWeight::SEMIBOLD;
        let labels = match rating.next_level {
            _ if minus => ("Negative rating".to_string(), String::new()),
            Some(_) => (
                format!("Level {}", rating.level),
                format!("Level {}", rating.level + 1),
            ),
            None => (String::new(), format!("Level {}", rating.level)),
        };
        // The levels' names stay readable at both ends.
        let label_w = |t: &str| text_width(window, t, 13., semi).ceil() + 2. * lg(BAR_TEXT);
        let done = progress(&rating);
        let filled = if minus || rating.next_level.is_none() {
            bar_w
        } else {
            let (from, till) = (label_w(&labels.0), bar_w - label_w(&labels.1));
            (bar_w * done).clamp(from.min(till), till)
        };
        let font = scale::font(13.);
        let bar = div()
            .absolute()
            .left(px(SIDE))
            .top(px(BAR_TOP))
            .w(gpui::px(bar_w))
            .h(px(BAR_H))
            .rounded(px(BAR_RADIUS))
            .overflow_hidden()
            .bg(c(p.window_bg_over))
            .text_size(font.size)
            .font_weight(semi)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .w(gpui::px(filled))
                    .rounded_l(px(BAR_RADIUS))
                    .bg(c(accent)),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .px(px(BAR_TEXT))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_color(c(p.window_fg_active)).child(labels.0))
                    .child(
                        div()
                            .text_color(c(if filled >= bar_w {
                                p.window_fg_active
                            } else {
                                p.window_fg
                            }))
                            .child(labels.1),
                    ),
            );
        // The bubble with the points stands over the end of the filled part.
        let own = short(rating.stars.abs());
        let next = (rating.next_level.filter(|_| !minus))
            .map(|n| format!("/{}", short(n)))
            .unwrap_or_default();
        let count = scale::font(15.);
        let small = scale::font(13.);
        let bubble_w = lg(10. + 24. + 3. + 12.)
            + text_width(window, &own, 15., semi).ceil()
            + text_width(window, &next, 13., semi).ceil()
            + 2.;
        let end = lg(SIDE) + filled;
        let left = (end - bubble_w / 2.).clamp(lg(SIDE), width - lg(SIDE) - bubble_w);
        let tail = c(accent);
        let bubble = div()
            .absolute()
            .left(gpui::px(left.round()))
            .top(px(BUBBLE_TOP))
            .w(gpui::px(bubble_w))
            .h(px(BUBBLE_H))
            .rounded(px(BUBBLE_H / 2.))
            .bg(tail)
            .flex()
            .items_center()
            .pl(px(8.))
            .whitespace_nowrap()
            .font_weight(semi)
            .text_color(c(p.window_fg_active))
            .child(icon(Icon::RatingCrown, p.window_fg_active, window).mr(px(3.)))
            .child(div().text_size(count.size).child(own))
            .child(
                div()
                    .text_size(small.size)
                    .opacity(0.7)
                    .pt(px(1.))
                    .child(next),
            );
        let tail_at = end.clamp(
            left + lg(BUBBLE_H / 2.),
            left + bubble_w - lg(BUBBLE_H / 2.),
        );
        let tail = div()
            .absolute()
            .left(gpui::px((tail_at - lg(TAIL)).round()))
            .top(px(BUBBLE_TOP + BUBBLE_H - 1.))
            .w(px(2. * TAIL))
            .h(px(TAIL))
            .child(triangle(accent));

        let name = view.item.name.clone();
        let title = scale::font(17.);
        let room = width - 2. * lg(SIDE);
        let about = if view.me {
            vec![(
                "This rating reflects your activity on Telegram. What affects it:".to_string(),
                false,
            )]
        } else {
            vec![
                ("This rating reflects ".to_string(), false),
                (format!("{name}'s"), true),
                (" activity on Telegram. What affects it:".to_string(), false),
            ]
        };
        let feature = |glyph, title: &str, added: bool, text: &str| {
            self.rating_feature(glyph, title, added, text, room, window)
        };
        frame
            .child(
                div()
                    .id("rating-scroll")
                    .min_h(gpui::px(0.))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .flex()
                            .flex_col()
                            .pt(px(TITLE_TOP))
                            .child(bubble)
                            .child(tail)
                            .child(bar)
                            .child(
                                div()
                                    .flex()
                                    .justify_center()
                                    .text_size(title.size)
                                    .line_height(title.line_height())
                                    .font_weight(semi)
                                    .text_color(c(p.window_bold_fg))
                                    .child("Rating"),
                            )
                            .child(
                                div()
                                    .px(px(SIDE))
                                    .pt(px(5.))
                                    .pb(px(8.))
                                    .text_color(c(p.window_fg))
                                    .child(
                                        centered_words(&about, 13., 18., room * 0.8, window)
                                            .mx_auto(),
                                    ),
                            )
                            .child(feature(
                                Icon::RatingGifts,
                                "Gifts from Telegram",
                                true,
                                "100% of the Stars spent on gifts purchased from Telegram.",
                            ))
                            .child(feature(
                                Icon::RatingUsers,
                                "Gifts and Posts from Users",
                                true,
                                "20% of the Stars spent on resold gifts, paid messages and \
                                 channel posts.",
                            ))
                            .child(feature(
                                Icon::RatingRefund,
                                "Refunds and Conversions",
                                false,
                                "10x of refunded Stars and 85% of bought gifts converted to \
                                 Stars.",
                            )),
                    ),
            )
            .child(self.box_wide_button(
                "rating-ok",
                "Understood",
                Some(Icon::Understood),
                width,
                window,
                cx,
                |this, _, _| this.layers.hide_layer(),
            ))
            .into_any_element()
    }

    /// `MakeFeature`: an icon, a title and a text that begins with a badge.
    fn rating_feature(
        &self,
        glyph: Icon,
        title: &str,
        added: bool,
        text: &str,
        room: f32,
        window: &Window,
    ) -> Div {
        let p = self.palette();
        let font = scale::font(13.);
        let badge = if added { "ADDED" } else { "DEDUCTED" };
        let badge_font = scale::font(10.);
        let badge_w = text_width(window, badge, 10., FontWeight::SEMIBOLD).ceil() + 2. * lg(4.);
        // The first line is shorter by the badge.
        let own = room - lg(FEATURE_LEFT) + lg(8.);
        let mut lines: Vec<String> = vec![String::new()];
        for word in text.split(' ') {
            let taken = if lines.len() == 1 {
                badge_w + lg(5.)
            } else {
                0.
            };
            let last = lines.last_mut().expect("a line");
            let longer = if last.is_empty() {
                word.to_string()
            } else {
                format!("{last} {word}")
            };
            if last.is_empty()
                || text_width(window, &longer, 13., FontWeight::NORMAL) + taken <= own
            {
                *last = longer;
            } else {
                lines.push(word.to_string());
            }
        }
        let line_h = font.line_height();
        div()
            .relative()
            .flex_none()
            .ml(px(SIDE))
            .mt(px(8.))
            .mb(px(6.))
            .pl(px(FEATURE_LEFT))
            .w(gpui::px(room))
            .child(div().absolute().left(px(3.)).top(px(7.)).child(icon(
                glyph,
                p.window_bold_fg,
                window,
            )))
            .child(
                div()
                    .text_size(font.size)
                    .line_height(line_h)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_bold_fg))
                    .child(title.to_string()),
            )
            .children(lines.into_iter().enumerate().map(|(i, line)| {
                div()
                    .flex()
                    .items_center()
                    .mt(px(if i == 0 { 2. } else { 0. }))
                    .whitespace_nowrap()
                    .text_size(font.size)
                    .line_height(line_h)
                    .text_color(c(p.window_sub_text_fg))
                    .children((i == 0).then(|| {
                        div()
                            .flex_none()
                            .w(gpui::px(badge_w))
                            .h(px(15.))
                            .mr(px(5.))
                            .rounded(px(3.))
                            .bg(c(if added {
                                p.window_bg_active
                            } else {
                                p.window_sub_text_fg
                            }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(badge_font.size)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.window_fg_active))
                            .child(badge)
                    }))
                    .child(line)
            }))
    }
}

/// A bubble's tail: a rounded triangle pointing down.
fn triangle(color: Color) -> AnyElement {
    let (w, h) = (lg(2. * TAIL), lg(TAIL));
    let k = scale::get();
    let device = ((w * k).round() as u32, (h * k).round() as u32);
    let image = crate::vector::cached_drawing(&("rating-tail", device, color.rgba()), || {
        let (dw, dh) = (device.0 as f32, device.1 as f32);
        let mut pixmap = resvg::tiny_skia::Pixmap::new(device.0.max(1), device.1.max(1))?;
        let mut path = resvg::tiny_skia::PathBuilder::new();
        path.move_to(0., 0.);
        path.line_to(dw, 0.);
        path.line_to(dw * 0.6, dh * 0.8);
        path.quad_to(dw * 0.5, dh * 1.1, dw * 0.4, dh * 0.8);
        path.close();
        let [r, g, b, a] = color.rgba().to_be_bytes();
        let mut paint = resvg::tiny_skia::Paint::default();
        paint.set_color_rgba8(r, g, b, a);
        paint.anti_alias = true;
        pixmap.fill_path(
            &path.finish()?,
            &paint,
            resvg::tiny_skia::FillRule::Winding,
            Default::default(),
            None,
        );
        Some(pixmap)
    });
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if let Some(image) = image {
                let _ = window.paint_image(bounds, Default::default(), image, 0, false);
            }
        },
    )
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_of_levels() {
        assert_eq!(shape(0), 1);
        assert_eq!(shape(7), 7);
        assert_eq!(shape(10), 10);
        assert_eq!(shape(19), 10);
        assert_eq!(shape(84), 17);
        assert_eq!(shape(90), 18);
        assert_eq!(shape(250), 18);
    }

    #[test]
    fn points_are_short() {
        assert_eq!(short(9_999), "9,999");
        assert_eq!(short(12_340), "12.3K");
        assert_eq!(short(4_155_800), "4,155K");
        assert_eq!(short(12_000_000), "12M");
    }

    #[test]
    fn levels_fill_the_bar() {
        let of = |stars, next_level| {
            progress(&Rating {
                level: 3,
                this_level: 100,
                stars,
                next_level,
            })
        };
        assert_eq!(of(100, Some(200)), 0.);
        assert_eq!(of(150, Some(200)), 0.5);
        assert_eq!(of(500, None), 1.);
    }
}
