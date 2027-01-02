//! `Ui::StarsRating`: the badge before a profile's status and the box that says
//! what it is made of.

use crate::ui::ProfileLayer;
use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div,
    prelude::FluentBuilder,
};
use tdr_data::profile::Rating;
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;

use super::Place;
use super::words::{self, Lines, Run};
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
const BUBBLE_H: f32 = 32.;
/// `starRatingBubble`: the tail with its round tip, the paddings, the skips before the
/// number and after it, the fonts.
const TAIL: (f32, f32) = (14., 6.);
const TAIL_RADIUS: f32 = 3.;
const BUBBLE_PAD: (f32, f32) = (7., 11.);
const BUBBLE_SKIP: f32 = 2.;
const NUMBER_FONT: f32 = 16.;
const NEXT_FONT: f32 = 14.;
/// `widthLimit`: a wider bubble leans less.
const WIDE: f32 = 80.;
/// `premium_bubble.cpp`: the slide, the scale, the fade, the tilt and its way back, ms.
const SLIDE: f32 = 500.;
const SCALE: f32 = 400.;
const FADE: f32 = 100.;
const TILT: f32 = 150.;
const BOUNCE: f32 = 200.;
const SETTLE: f32 = 150.;
const BOUNCE_ANGLE: f32 = 0.04;
const BAR_H: f32 = 28.;
const BAR_RADIUS: f32 = 5.;
const BAR_TEXT: f32 = 11.;
/// What the box leaves over the bubble's row, how much the bubble leans at most
/// (`kNarrowTilt`), the skips round it (`boostBubble.skip`, `premiumLineTextSkip`).
const TOP: f32 = 8.;
const LEAN: f32 = 0.26;
const SKIP: f32 = 5.;
const LINE_SKIP: f32 = 11.;
/// `boostTextSkip`, `boostBottomSkip`, half of `boostTitleSkip`.
const TEXT_SKIP: f32 = 5.;
const BOTTOM_SKIP: f32 = 6.;
const TITLE_SKIP: f32 = 15.;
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

/// `BubbleTextFactory`: "9,999", "12.3K", "4,155K", "12M"; `scale` says how short.
fn short(n: i64, scale: i64) -> String {
    let grouped = |n: i64| present::count_decimal(n.clamp(0, i32::MAX as i64) as i32);
    if scale < 10_000 {
        grouped(n)
    } else if scale < 10_000_000 {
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

/// The level as the bar shows it (`AdjustByReached`): the level at its left, where it
/// began, the points, where the next one begins.
fn reached(r: &Rating) -> (i32, i64, i64, i64) {
    match r.next_level.filter(|n| *n > 0) {
        None => {
            let stars = r.stars.max(r.this_level).max(1);
            (r.level - 1, 0, stars, stars)
        }
        Some(next) => {
            let stars = r.stars.max(r.this_level);
            (r.level, r.this_level, stars, next.max(stars + 1))
        }
    }
}

/// `FillRatingLimit`'s ratio: the first and the last points take as much as the levels'
/// names need, the others share what is left.
fn ratio((min, stars, max): (i64, i64, i64), room: f32, labels: (f32, f32)) -> f32 {
    let (count, index) = (max - min, stars - min);
    if index <= 0 {
        return 0.;
    } else if index >= count {
        return 1.;
    } else if count == 2 {
        return 0.5;
    }
    let average = room / count as f32;
    let (first, last) = (average.max(labels.0), average.max(labels.1));
    let other = f64::from(room - first - last) / (count - 2) as f64;
    (first + ((index - 1) as f64 * other) as f32) / room
}

/// `LimitSlideProgress`.
fn slide(t: f32) -> f32 {
    crate::anim::cubic_bezier((0.42, 0.), (0.58, 1.), t.clamp(0., 1.))
}

/// `BubbleRotation` at `ms`: it leans back while it goes, then swings.
fn rotation(ms: f32, tilt: f32) -> f32 {
    use crate::anim::{cubic_bezier, mix};
    let out = |t: f32| cubic_bezier((0., 0.), (0.58, 1.), t.clamp(0., 1.));
    let into = |t: f32| cubic_bezier((0.42, 0.), (1., 1.), t.clamp(0., 1.));
    if ms < SLIDE {
        mix(0., tilt, out(ms / TILT))
    } else if ms < SLIDE + BOUNCE {
        mix(tilt, BOUNCE_ANGLE, out((ms - SLIDE) / BOUNCE))
    } else {
        mix(BOUNCE_ANGLE, 0., into((ms - SLIDE - BOUNCE) / SETTLE))
    }
}

/// `BubbleWidget::resizeToBubble`: where a bubble `width` wide and the bar under it
/// stand: the row has room for the bubble that leans.
fn tops(width: f32) -> (f32, f32) {
    let height = BUBBLE_H + TAIL.1;
    let radius = width.min(BUBBLE_H) / 2.;
    let travel = (width - radius) * LEAN.sin();
    let above = (travel - (height - radius) * (1. - LEAN.cos())).ceil();
    let under = (travel + radius - (radius + TAIL.1) * LEAN.cos()).ceil();
    let bubble = TOP + above.max(SKIP);
    (bubble, bubble + height + under.max(SKIP) + LINE_SKIP)
}

/// "in 2 days": when the points are counted, at least a day.
fn days_left(date: i32, now: i32) -> i32 {
    (date.saturating_sub(now).saturating_add(43_200) / 86_400).max(1)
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
            // Over a colored header it is as the other shapes there (`setCustomColors`).
            let p = self.palette();
            let color = if fill == p.window_bg_active {
                p.attention_button_fg
            } else {
                fill
            };
            let glyph = icon(Icon::LevelWarning, color, window);
            div().absolute().left(px(6.)).top(px(5.)).child(glyph)
        } else {
            let font = scale::font(FONT);
            let level = present::count_decimal(rating.level);
            // In the middle of the shape, in whole pixels.
            let k = scale::get();
            let wide = text_width(window, &level, FONT, FontWeight::SEMIBOLD) * k;
            let high = f32::from(font.line_height()) * k;
            let left = ((side * k - wide) / 2.).round() / k;
            let top = ((side * k - high) / 2.).round() / k;
            div()
                .absolute()
                .top_0()
                .left_0()
                .size(gpui::px(side))
                .child(icon(Icon::Level(shape(rating.level)), fill, window))
                .child(
                    div()
                        .absolute()
                        .top(gpui::px(top))
                        .left(gpui::px(left))
                        .whitespace_nowrap()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(text))
                        .child(level),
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
                this.info.rating_ahead = None;
                this.layers
                    .show_layer(LayerBox::Profile(ProfileLayer::Rating(peer)));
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
        let Some((view, own)) = view.and_then(|v| Some((v, v.info.rating?))) else {
            return frame.into_any_element();
        };
        let pending = view.info.pending_rating.filter(|_| view.me);
        // "Preview" shows the rating that comes, "Back" ours again.
        let ahead = self.info.rating_ahead.filter(|_| pending.is_some());
        let (rating, before) = match (ahead, pending) {
            (Some((true, _)), Some((next, _))) => (next, Some(own)),
            (Some((false, _)), Some((next, _))) => (own, Some(next)),
            _ => (own, None),
        };
        // The box is about what we have now.
        let minus = own.level < 0;
        let accent = if minus {
            p.attention_button_fg
        } else {
            p.window_bg_active
        };
        let bar_w = width - 2. * lg(SIDE);
        let semi = FontWeight::SEMIBOLD;
        let names_of = |rating: &Rating| {
            let level = reached(rating).0;
            if minus {
                (String::new(), "Negative Rating".to_string())
            } else {
                (format!("Level {level}"), format!("Level {}", level + 1))
            }
        };
        let labels = names_of(&rating);
        let label_w =
            |t: &str| text_width(window, t, 13., FontWeight::NORMAL).round() + 2. * lg(BAR_TEXT);
        let ratio_of = |rating: &Rating| {
            if minus {
                return 0.5;
            }
            let (_, min, stars, max) = reached(rating);
            let names = names_of(rating);
            let names = (label_w(&names.0), label_w(&names.1));
            ratio((min, stars, max), bar_w, names)
        };
        let target = ratio_of(&rating);
        let from = before.map(|r| ratio_of(&r));
        let ms = match ahead {
            Some((_, at)) => at.elapsed().as_secs_f32() * 1000.,
            None => self.layers.layer_time(),
        };
        let bar_ratio = if minus {
            target
        } else {
            crate::anim::mix(from.unwrap_or(0.), target, slide(ms / SLIDE))
        };
        if ms < SLIDE + BOUNCE + SETTLE {
            crate::repaint::soon();
        }
        let filled = (bar_w * bar_ratio).round();
        let font = scale::font(13.);
        // The names are drawn twice: over the filled part in its color.
        let names = |color: Color| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(gpui::px(bar_w))
                .h(px(BAR_H))
                .px(px(BAR_TEXT))
                .flex()
                .items_center()
                .justify_between()
                .whitespace_nowrap()
                .text_color(c(color))
                .child(labels.0.clone())
                .child(labels.1.clone())
        };
        // The bubble with the points stands over the end of the filled part.
        // Another person's debt isn't told.
        let empty = minus && (rating.stars == 0 || !view.me);
        let scale_of = rating.stars.abs();
        let own_text = match (empty, rating.stars < 0) {
            (true, _) => String::new(),
            (_, true) => format!("-{}", short(scale_of, scale_of)),
            (_, false) => short(scale_of, scale_of),
        };
        let next = (rating.next_level.filter(|_| !minus))
            .map(|n| format!("/{}", short(n, rating.stars)))
            .unwrap_or_default();
        let bubble = Bubble {
            icon: if minus {
                Icon::LevelWarningLarge
            } else {
                Icon::RatingCrown
            },
            own_w: text_width(window, &own_text, NUMBER_FONT, semi).ceil(),
            next_w: text_width(window, &next, NEXT_FONT, semi).ceil(),
            own: own_text,
            next,
            ratio: target,
            from,
            bg: accent,
            fg: p.window_fg_active,
        };
        let (_, bar_top) = tops(bubble.width(1.));
        let bubble = bubble.element(bar_w, ms);
        // A debt fills the bar's right half.
        let (fill_left, fill_w) = if minus {
            (bar_w - filled, filled)
        } else {
            (0., filled)
        };
        let bar = div()
            .absolute()
            .left(px(SIDE))
            .top(px(bar_top))
            .w(gpui::px(bar_w))
            .h(px(BAR_H))
            .rounded(px(BAR_RADIUS))
            .overflow_hidden()
            .bg(c(p.window_bg_ripple))
            .text_size(font.size)
            .font_weight(semi)
            .child(names(p.window_fg))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(fill_left))
                    .h_full()
                    .w(gpui::px(fill_w))
                    .overflow_hidden()
                    .when(minus, |d| d.rounded_r(px(BAR_RADIUS)))
                    .when(!minus, |d| d.rounded_l(px(BAR_RADIUS)))
                    .when(filled >= bar_w, |d| d.rounded(px(BAR_RADIUS)))
                    .bg(c(accent))
                    .child(names(p.window_fg_active).left(gpui::px(-fill_left))),
            );
        let name = view.item.name.clone();
        let title = scale::font(17.);
        let room = width - 2. * lg(SIDE);
        let about = if view.me {
            vec![Run::new(
                "This rating reflects your activity on Telegram. It is based on:",
            )]
        } else {
            vec![
                Run::new("This rating reflects "),
                Run::new(format!("{name}'s")).bold(),
                Run::new(" activity on Telegram. It is based on:"),
            ]
        };
        let lines = Lines {
            size: 13.,
            height: 18.,
            room,
            centered: true,
            similar: true,
        };
        let warning = minus.then(|| {
            let runs = if view.me && own.stars < 0 {
                let count = -own.stars;
                let stars = if count == 1 { "Star" } else { "Stars" };
                vec![
                    Run::new(
                        "A negative rating indicates that your payments are unreliable. Spend ",
                    ),
                    Run::new(format!(
                        "{} {stars}",
                        present::count_decimal(count.min(i64::from(i32::MAX)) as i32)
                    ))
                    .bold(),
                    Run::new(" to fix this issue."),
                ]
            } else if view.me {
                vec![Run::new(
                    "A negative rating indicates that your payments are unreliable.",
                )]
            } else {
                vec![
                    Run::new("A negative rating indicates that "),
                    Run::new(format!("{name}'s")).bold(),
                    Run::new(" payments are unreliable."),
                ]
            };
            div()
                .px(px(SIDE))
                .pt(px(TEXT_SKIP))
                .pb(px(BOTTOM_SKIP))
                .text_color(c(p.attention_button_fg))
                .child(words::text("rating-minus", &runs, lines, window))
        });
        let forward = matches!(ahead, Some((true, _)));
        let soon = pending.map(|(next, date)| {
            let days = days_left(date, present::server_now() as i32);
            let days = format!("{days} {}", if days == 1 { "day" } else { "days" });
            let points = next.stars - own.stars;
            let count = present::count_decimal(points.unsigned_abs().min(i32::MAX as u64) as i32);
            let sign = if points < 0 { "-" } else { "" };
            let what = if points == 1 {
                "point is"
            } else {
                "points are"
            };
            let link = if forward {
                "Back \u{203a}"
            } else {
                "Preview \u{203a}"
            };
            let me = cx.weak_entity();
            let runs = [
                Run::new(format!(
                    "The rating will update in {days}.\n{sign}{count} {what} pending. "
                )),
                Run::new(link).link(c(p.window_active_text_fg), move |_, cx| {
                    let _ = me.update(cx, |this, cx| {
                        this.info.rating_ahead = Some((!forward, std::time::Instant::now()));
                        cx.notify();
                    });
                }),
            ];
            div()
                .px(px(SIDE))
                .pt(px(TEXT_SKIP))
                .pb(px(BOTTOM_SKIP))
                .text_color(c(p.window_sub_text_fg))
                .child(words::text("rating-pending", &runs, lines, window))
        });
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
                            .pt(px(bar_top + BAR_H))
                            .child(bubble)
                            .child(bar)
                            .children(warning)
                            .child(
                                div()
                                    .mt(px(TITLE_SKIP))
                                    .flex()
                                    .justify_center()
                                    .text_size(title.size)
                                    .line_height(title.line_height())
                                    .font_weight(semi)
                                    .text_color(c(p.window_bold_fg))
                                    .child(if forward { "Future Rating" } else { "Rating" }),
                            )
                            .children(soon)
                            .child(
                                div()
                                    .px(px(SIDE))
                                    .pt(px(5.))
                                    .pb(px(8.))
                                    .text_color(c(p.window_fg))
                                    .child(words::text("rating-about", &about, lines, window)),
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
                                "10x refunded Stars and 85% of gifts converted back to \
                                 Stars.",
                            )),
                    ),
            )
            .child(self.box_wide_button(
                "rating-ok",
                "Understood",
                Some(Icon::Understood),
                (width, (16., 12., 12.)),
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
        let own = room - lg(FEATURE_LEFT) + lg(2.);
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
                                p.active_button_bg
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

/// `Ui::Premium::Bubble`: a pill with a tail, an icon and the points.
struct Bubble {
    icon: Icon,
    own: String,
    next: String,
    own_w: f32,
    next_w: f32,
    ratio: f32,
    /// Where it goes from; `None`: it appears.
    from: Option<f32>,
    bg: Color,
    fg: Color,
}

/// One side of the tail (`ComputeTailSide`): near the bubble's end its corner gives way
/// to the tail.
struct TailSide {
    corner: f32,
    connection: f32,
    half: f32,
    taper: f32,
}

fn tail_side(position: f32, width: f32, radius: f32) -> TailSide {
    let distance = position.min(0.5);
    let taper = (distance / 0.27).min(1.);
    TailSide {
        corner: 90. * (distance - 0.15).max(0.) / 0.35,
        connection: radius * (distance - 0.35).max(0.) / 0.15,
        half: width / 2. * taper,
        taper,
    }
}

/// `TailFlankAngle`.
fn flank(side: &TailSide, horizontal: f32, height: f32, tip: f32) -> f32 {
    let radii = side.connection + tip;
    let vertical = height - radii;
    let distance = horizontal.hypot(vertical);
    if distance <= 0. {
        return 0.;
    }
    let angle = vertical.atan2(horizontal) + (radii / distance).min(1.).asin();
    angle.to_degrees().min(90.) * side.taper
}

/// An arc round `center`, degrees counterclockwise from the right, as `QPainterPath`'s.
fn arc(
    path: &mut resvg::tiny_skia::PathBuilder,
    (x, y): (f32, f32),
    r: f32,
    (from, till): (f32, f32),
) {
    let steps = ((till - from).abs() / 6.).ceil().max(1.) as usize;
    for i in 0..=steps {
        let a = (from + (till - from) * i as f32 / steps as f32).to_radians();
        path.line_to(x + r * a.cos(), y - r * a.sin());
        if r <= 0. {
            break;
        }
    }
}

/// `Bubble::bubblePath`: the body stands at zero, the tail's tip under `position`.
fn bubble_path(width: f32, k: f32, position: f32) -> Option<resvg::tiny_skia::Path> {
    let height = lg(BUBBLE_H) * k;
    let (tail_w, tail_h) = (lg(TAIL.0) * k, lg(TAIL.1) * k);
    let radius = width.min(height) / 2.;
    let tip = (lg(TAIL_RADIUS) * k).min(tail_h / 2.);
    let left = tail_side(position, tail_w, tip);
    let right = tail_side(1. - position, tail_w, tip);
    let x = width * position;
    let from = (x - left.half - left.connection).max(0.);
    let till = (x + right.half + right.connection).min(width);
    let left_angle = flank(&left, x - from, tail_h, tip);
    let right_angle = flank(&right, till - x, tail_h, tip);
    let mut path = resvg::tiny_skia::PathBuilder::new();
    let low = height - radius;
    path.move_to(0., low);
    arc(&mut path, (radius, low), radius, (180., 180. + left.corner));
    let shoulder = (from, height + left.connection);
    arc(
        &mut path,
        shoulder,
        left.connection,
        (90., 90. - left_angle),
    );
    let point = (x, height + tail_h - tip);
    arc(
        &mut path,
        point,
        tip,
        (-90. - left_angle, -90. + right_angle),
    );
    let shoulder = (till, height + right.connection);
    arc(
        &mut path,
        shoulder,
        right.connection,
        (90. + right_angle, 90.),
    );
    arc(
        &mut path,
        (width - radius, low),
        radius,
        (-right.corner, 0.),
    );
    arc(&mut path, (width - radius, radius), radius, (0., 90.));
    arc(&mut path, (radius, radius), radius, (90., 180.));
    path.close();
    path.finish()
}

impl Bubble {
    /// Its width with the number shown by `run`, without the pixel ratio.
    fn width(&self, run: f32) -> f32 {
        let text = !self.own.is_empty();
        let next_w = if self.next.is_empty() {
            0.
        } else {
            self.next_w + lg(BUBBLE_SKIP)
        };
        let pad_right = if text { BUBBLE_PAD.1 } else { BUBBLE_PAD.0 };
        let skip = if text { lg(BUBBLE_SKIP) } else { 0. };
        lg(BUBBLE_PAD.0) + skip + self.own_w * run + next_w + lg(pad_right) + self.mark_width()
    }

    fn mark_width(&self) -> f32 {
        lg(if self.icon == Icon::RatingCrown {
            24.
        } else {
            28.
        })
    }

    /// The bubble over a bar of `room`, `ms` after the box has opened.
    fn element(self, room: f32, ms: f32) -> AnyElement {
        let stays = match self.from {
            Some(from) => from == self.ratio,
            None => self.ratio < 0.1,
        };
        let still = ms >= SLIDE + BOUNCE + SETTLE || stays;
        let (_, bar_top) = tops(self.width(1.));
        // Room for the bubble that leans.
        let place = div()
            .absolute()
            .top_0()
            .left_0()
            .w(gpui::px(room + 2. * lg(SIDE)))
            .h(px(bar_top));
        place
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let k = scale::get();
                        if still {
                            let key = (
                                "rating-bubble",
                                (self.own.clone(), self.next.clone()),
                                (self.ratio.to_bits(), k.to_bits(), room.to_bits()),
                                (self.bg.rgba(), self.fg.rgba()),
                            );
                            let image = crate::vector::cached_drawing(&key, || {
                                self.draw(room, k, f32::MAX)
                            });
                            if let Some(image) = image {
                                let size = image.size(0);
                                let at = gpui::size(
                                    gpui::px(size.width.0 as f32 / k),
                                    gpui::px(size.height.0 as f32 / k),
                                );
                                let bounds = gpui::Bounds::new(bounds.origin, at);
                                let _ =
                                    window.paint_image(bounds, Default::default(), image, 0, false);
                            }
                        } else if let Some(pixmap) = self.draw(room, k, ms) {
                            let at = (
                                (f32::from(bounds.origin.x) * k).round(),
                                (f32::from(bounds.origin.y) * k).round(),
                            );
                            crate::vector::paint_animated("rating-bubble", at, &pixmap, window);
                        }
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }

    /// `BubbleWidget::animateTo` and `paintBubble`, in device pixels.
    fn draw(&self, room: f32, k: f32, ms: f32) -> Option<resvg::tiny_skia::Pixmap> {
        use resvg::tiny_skia::{FillRule, Paint, Pixmap, PixmapPaint, Transform};
        let size = |v: f32| (v * k).round().max(1.) as u32;
        let (bubble_top, bar_top) = tops(self.width(1.));
        let mut out = Pixmap::new(size(room + 2. * lg(SIDE)), size(lg(bar_top)))?;
        let mark = crate::icons::tinted_pixmap(self.icon, self.fg, k);
        let mark_w = self.mark_width() * k;
        let text = !self.own.is_empty();
        let skip = if text { lg(BUBBLE_SKIP) } else { 0. };
        let gone = slide(ms / SLIDE);
        // The number runs: the new one comes from below while the bubble goes.
        let run = if self.from.is_some() { 1. } else { gone };
        let width = self.width(run) * k;
        let room = room * k;
        let anchor = {
            let x = room * self.ratio;
            let left = (x - width / 2.).clamp(0., (room - width).max(0.));
            ((x - left) / width).clamp(0., 1.)
        };
        let ratio = crate::anim::mix(self.from.unwrap_or(0.), self.ratio, gone);
        let tilt = if width > lg(WIDE) * k { -0.20 } else { -0.26 };
        // It leans back from where it goes.
        let back = self.from.is_some_and(|from| from > self.ratio);
        let angle = rotation(ms, tilt) * if back { -1. } else { 1. };
        let (grown, opacity) = match self.from {
            Some(_) => (1., 1.),
            None => (0.1 + 0.9 * slide(ms / SCALE), slide(ms / FADE)),
        };
        let height = (lg(BUBBLE_H) + lg(TAIL.1)) * k;
        let tip = (
            lg(SIDE) * k + room * ratio,
            (lg(bubble_top) + lg(BUBBLE_H) + lg(TAIL.1)) * k,
        );
        let place = Transform::from_translate(tip.0, tip.1)
            .pre_rotate(angle.to_degrees())
            .pre_scale(grown, grown)
            .pre_translate(-width * anchor, -height);
        // At rest it stands on whole pixels.
        let place = if ms >= SLIDE + BOUNCE + SETTLE {
            Transform::from_translate((tip.0 - width * anchor).round(), (tip.1 - height).round())
        } else {
            place
        };
        let paint = |color: Color, alpha: f32| {
            let [r, g, b, a] = color.rgba().to_be_bytes();
            let mut paint = Paint {
                anti_alias: true,
                ..Default::default()
            };
            paint.set_color_rgba8(r, g, b, (f32::from(a) * alpha * opacity).round() as u8);
            paint
        };
        let path = bubble_path(width, k, anchor)?;
        out.fill_path(&path, &paint(self.bg, 1.), FillRule::Winding, place, None);
        let body = lg(BUBBLE_H) * k;
        let extra = (mark.height() as f32 - mark_w) / 2.;
        out.draw_pixmap(
            0,
            0,
            mark.as_ref(),
            &PixmapPaint {
                opacity,
                quality: resvg::tiny_skia::FilterQuality::Bilinear,
                ..Default::default()
            },
            place.pre_translate(
                (lg(BUBBLE_PAD.0) * k - extra).round(),
                ((body - mark.height() as f32) / 2.).round(),
            ),
            None,
        );
        if !text {
            return Some(out);
        }
        let font = scale::font(NUMBER_FONT);
        let high = f32::from(font.line_height());
        let baseline = (lg(BUBBLE_H) - high) / 2. + font.ascent;
        let left = lg(BUBBLE_PAD.0) * k + mark_w + skip * k;
        let number = lg(NUMBER_FONT) * k;
        crate::round_overlay::draw_text(
            &mut out,
            &self.own,
            number,
            &paint(self.fg, run),
            place.pre_translate(left, (baseline * k).round() + (1. - run) * high * k * 0.6),
        );
        if !self.next.is_empty() {
            crate::round_overlay::draw_text(
                &mut out,
                &self.next,
                lg(NEXT_FONT) * k,
                &paint(self.fg, 0.7),
                place.pre_translate(
                    left + (self.own_w * run + lg(BUBBLE_SKIP)) * k,
                    (baseline * k).round(),
                ),
            );
        }
        Some(out)
    }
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
    fn rows_have_room_for_the_bubble() {
        // An icon alone, a short number, a long one.
        assert_eq!(tops(42.), (14., 68.));
        assert!((tops(75.).1 - 82.).abs() <= 1.);
        assert!(tops(148.).1 > 110.);
        assert_eq!(days_left(100, 90), 1);
        assert_eq!(days_left(172_800, 0), 2);
    }

    #[test]
    fn points_are_short() {
        let own = |n| short(n, n);
        assert_eq!(own(9_999), "9,999");
        assert_eq!(own(12_340), "12.3K");
        assert_eq!(own(4_155_800), "4,155K");
        assert_eq!(own(12_000_000), "12M");
        // The next level is written as the points are.
        assert_eq!(short(12_000, 9_000), "12,000");
    }

    #[test]
    fn levels_fill_the_bar() {
        let of = |stars, next_level| {
            let (level, min, stars, max) = reached(&Rating {
                level: 3,
                this_level: 100,
                stars,
                next_level,
            });
            (level, ratio((min, stars, max), 316., (60., 60.)))
        };
        assert_eq!(of(100, Some(200)), (3, 0.));
        // The names of the levels take their part from both ends.
        let (_, half) = of(150, Some(200));
        assert!((half - 0.5).abs() < 0.01, "{half}");
        let (_, begun) = of(101, Some(200));
        assert!((begun - 60. / 316.).abs() < 0.01, "{begun}");
        // The last level: the one before it is full.
        assert_eq!(of(500, None), (2, 1.));
    }

    #[test]
    fn the_bubble_swings_and_stops() {
        assert_eq!(rotation(0., -0.2), 0.);
        assert!((rotation(300., -0.2) + 0.2).abs() < 0.001);
        assert!(rotation(700., -0.2) > 0.03);
        assert!(rotation(SLIDE + BOUNCE + SETTLE, -0.2).abs() < 0.001);
    }
}
