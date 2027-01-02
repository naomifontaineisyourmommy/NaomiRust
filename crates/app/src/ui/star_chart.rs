//! "Stars Balance" (`Info::BotEarn`): the chart of what came by days
//! (`Statistic::ChartWidget` with bars) and what is on the balance.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, StatefulInteractiveElement, Styled, Window, canvas, div,
    prelude::FluentBuilder,
};
use tdr_data::stars::{Amount, Stats, grouped};

use super::info::words::Run;
use super::{MainView, c, text_width};
use crate::anim::{Simple, ease_out_circ};
use crate::scale::{self, lg, px};

// statisticsLayerMargins, statisticsChartHeight, statisticsChartHeaderHeight.
const SIDE: f32 = 20.;
const HEADER: f32 = 41.;
const CHART: f32 = 160.;
/// The top line's caption goes over the chart.
const CAPTION_ROOM: f32 = 16.;
const RULER_SKIP: f32 = 4.;
const DAYS: f32 = 21.;
// statisticsChartFooter*.
const FOOTER_SKIP: f32 = 11.;
const FOOTER: f32 = 42.;
const HANDLE: f32 = 10.;
const HANDLE_RADIUS: f32 = 6.;
const SMALL: f32 = 10.;
const LEVELS: usize = 5;
/// `statisticsChartFooterBetweenSide`: between the handles at least.
const BETWEEN: f32 = 5.;
const ZOOM_DAYS: usize = 7;
const MAX_MS: f32 = 200.;

#[derive(Clone, Copy, PartialEq)]
enum Grip {
    Left,
    Right,
    Middle,
}

#[derive(Default)]
pub(super) struct Chart {
    /// Milliseconds of the days and what each brought.
    days: Vec<i64>,
    values: Vec<i64>,
    color: Option<u32>,
    /// The part shown, of the whole.
    from: f32,
    till: f32,
    selected: Option<usize>,
    drag: Option<(Grip, f32, f32, f32)>,
    /// The highest value shown, on its way.
    top: Option<(i64, Simple)>,
    plot: Rc<Cell<Bounds<Pixels>>>,
    foot: Rc<Cell<Bounds<Pixels>>>,
}

impl Chart {
    /// Reads the server's graph (`Statistic::StatisticalChartFromJSON`).
    pub(super) fn set(&mut self, json: Option<&str>) {
        *self = Self::default();
        let parsed: Option<serde_json::Value> = json.and_then(|j| serde_json::from_str(j).ok());
        let Some(json) = parsed else { return };
        for column in json["columns"].as_array().into_iter().flatten() {
            let Some(all) = column.as_array() else {
                continue;
            };
            let numbers = all.iter().skip(1).map(|v| {
                (v.as_i64())
                    .or_else(|| v.as_f64().map(|v| v.round() as i64))
                    .unwrap_or(0)
            });
            match all.first().and_then(|n| n.as_str()) {
                Some("x") => self.days = numbers.collect(),
                Some(name) if self.values.is_empty() => {
                    self.values = numbers.collect();
                    self.color = (json["colors"][name].as_str())
                        .and_then(|c| u32::from_str_radix(c.rsplit('#').next()?, 16).ok());
                }
                _ => {}
            }
        }
        let count = self.days.len().min(self.values.len());
        self.days.truncate(count);
        self.values.truncate(count);
        let zoom = json["subchart"]["defaultZoom"].as_array();
        let at = |i: usize| zoom.and_then(|z| z.get(i)?.as_i64());
        let index = |day: i64| self.days.iter().position(|d| *d >= day);
        let first = (at(0).and_then(index)).unwrap_or(count.saturating_sub(ZOOM_DAYS));
        let last = at(1).and_then(index).unwrap_or(count.saturating_sub(1));
        let of = count.max(1) as f32;
        (self.from, self.till) = (first as f32 / of, (last + 1).min(count.max(1)) as f32 / of);
    }

    /// How far the handles go: the part shown is between them (`xPercentageLimits`).
    fn between(&self) -> f32 {
        (f32::from(self.foot.get().size.width) - 2. * lg(HANDLE)).max(1.)
    }

    /// The days that are (even partly) on the chart.
    fn shown(&self) -> std::ops::Range<usize> {
        let of = self.days.len() as f32;
        let from = (self.from * of + 0.001).floor() as usize;
        let till = (self.till * of - 0.001).ceil() as usize;
        from.min(self.days.len())..till.min(self.days.len())
    }

    fn highest(&self) -> i64 {
        let values = self.values.get(self.shown()).unwrap_or_default();
        values.iter().copied().max().unwrap_or(0).max(1)
    }

    /// The highest line; it goes to a new one smoothly.
    fn retop(&mut self) {
        let to = self.highest();
        let now = match &self.top {
            Some((own, _)) if *own == to => return,
            Some((_, anim)) => anim.value(),
            None => to as f32,
        };
        self.top = Some((to, Simple::new(now, to as f32, MAX_MS, ease_out_circ)));
    }

    fn pull(&mut self, x: f32) {
        let Some((grip, start, from, till)) = self.drag else {
            return;
        };
        let width = self.between();
        let by = (x - start) / width;
        let least = (lg(BETWEEN) / width).min(1.);
        match grip {
            Grip::Left => self.from = (from + by).clamp(0., (till - least).max(0.)),
            Grip::Right => self.till = (till + by).clamp((from + least).min(1.), 1.),
            Grip::Middle => {
                let by = by.clamp(-from, 1. - till);
                (self.from, self.till) = (from + by, till + by);
            }
        }
        self.selected = None;
        self.retop();
    }

    fn day_at(&self, x: f32) -> Option<usize> {
        let plot = self.plot.get();
        let part = (x - f32::from(plot.origin.x)) / f32::from(plot.size.width).max(1.);
        let at = (self.from + part * (self.till - self.from)) * self.days.len() as f32;
        let at = at.floor().max(0.) as usize;
        self.shown().contains(&at).then_some(at)
    }
}

/// A day of the chart: its times are of UTC.
fn day(ms: i64, format: &str) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map_or_else(String::new, |d| d.format(format).to_string())
}

/// `Info::ChannelEarn::ToUsd`.
fn to_usd(stars: f64, rate: f64, digits: usize) -> String {
    format!("\u{2248}${:.digits$}", stars * rate)
}

fn level(top: f32, i: usize) -> i64 {
    (top * i as f32 / LEVELS as f32).floor() as i64
}

impl MainView {
    pub(super) fn stats_opened(&mut self) {
        self.stars.stats = None;
        self.stars.stats_failed = false;
        self.stars.chart.set(None);
        let dark = self.dark;
        self.ask_stars(crate::bridge::stars::Request::Stats { dark });
    }

    pub(super) fn stats_content(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let font = scale::font(13.);
        let skip = || div().flex_none().h(px(6.));
        let content = div().flex().flex_col();
        let Some(stats) = &self.stars.stats else {
            let text = match self.stars.stats_failed {
                true => "The statistics are not available.",
                false => "Loading...",
            };
            return content.child(
                div()
                    .h(px(300.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(font.size)
                    .text_color(c(p.window_sub_text_fg))
                    .child(text),
            );
        };
        let withdraw = [
            Run::new("You can withdraw from 10 Stars using Fragment. "),
            self.url_link("Learn more \u{203a}", super::stars::TERMS, cx),
        ];
        let about = Run::new(
            "Stars from your total balance can be used for ads or withdrawn as rewards 21 days \
             after they are earned.",
        );
        let chart = (self.stars.chart.days.len() > 1).then(|| {
            div()
                .child(self.render_chart(stats, width, window, cx))
                .child(skip())
                .child(self.settings_divider())
        });
        let big = scale::font(18.);
        content
            .children(chart)
            .child(skip())
            .child(self.subsection("Proceeds overview"))
            .child(self.proceeds(stats.available, stats.rate, "Available balance", window))
            .child(self.proceeds(stats.current, stats.rate, "Total balance", window))
            .child(self.proceeds(stats.overall, stats.rate, "Total lifetime proceeds", window))
            .child(self.divider_runs("stats-about", &[about], width, window))
            .child(skip())
            .child(self.subsection("Available balance"))
            .child(
                div()
                    .flex_none()
                    .pt(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .text_size(big.size)
                    .line_height(big.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_bold_fg))
                    .child(self.star_sign(28., window))
                    .child(stats.available.text()),
            )
            .child(
                div()
                    .flex_none()
                    .h(px(44.))
                    .flex()
                    .justify_center()
                    .text_size(font.size)
                    .text_color(c(p.window_sub_text_fg))
                    .when(!stats.available.is_zero(), |d| {
                        d.child(to_usd(stats.available.value(), stats.rate, 3))
                    }),
            )
            .child(self.divider_runs("stats-withdraw", &withdraw, width, window))
            .child(skip())
    }

    /// `addOverview`.
    fn proceeds(&self, amount: Amount, rate: f64, name: &'static str, window: &Window) -> Div {
        let p = self.palette();
        let (major, minor) = (scale::font(15.), scale::font(13.));
        div()
            .flex_none()
            .px(px(24.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(self.star_sign(20., window))
                    .child(
                        div()
                            .text_size(major.size)
                            .line_height(major.line_height())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.window_bold_fg))
                            .child(amount.text()),
                    )
                    .children((!amount.is_zero()).then(|| {
                        div()
                            .text_size(minor.size)
                            .line_height(minor.line_height())
                            .text_color(c(p.window_sub_text_fg))
                            .child(to_usd(amount.value(), rate, 3))
                    })),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(minor.size)
                    .line_height(minor.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .child(name),
            )
    }

    fn render_chart(
        &self,
        stats: &Stats,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        let chart = &self.stars.chart;
        let own = width - 2. * lg(SIDE);
        let (title, dates, small) = (scale::font(14.), scale::font(12.), scale::font(SMALL));
        let shown = chart.shown();
        let (first, last) = (chart.days[shown.start], chart.days[shown.end - 1]);
        let (first, last) = (day(first, "%-d %b %Y"), day(last, "%-d %b %Y"));
        let period = if first == last {
            first
        } else {
            format!("{first} \u{2014} {last}")
        };
        let header = div()
            .h(px(HEADER))
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(title.size)
                    .line_height(title.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_active_text_fg))
                    .child("Revenue"),
            )
            .child(
                div()
                    .text_size(dates.size)
                    .line_height(dates.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .child(period),
            );
        let top = match &chart.top {
            Some((_, anim)) if anim.animating() => {
                window.request_animation_frame();
                anim.value()
            }
            _ => chart.highest() as f32,
        };
        // The bars and the lines over them.
        let plot_h = lg(CHART);
        let bars: Vec<(usize, i64)> = shown.clone().map(|i| (i, chart.values[i])).collect();
        let (from, till, count) = (chart.from, chart.till, chart.days.len() as f32);
        let color = chart.color.map_or_else(|| c(p.credits_bg2), gpui::rgb);
        let (line, selected, place) = (c(p.box_text_fg), chart.selected, chart.plot.clone());
        // `kRulerLineAlpha`.
        let line = gpui::Rgba { a: 0.06, ..line };
        let plot = canvas(
            move |bounds, _, _| place.set(bounds),
            move |bounds, _, window, _| {
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let one = 1. / window.scale_factor();
                let step = w / ((till - from) * count);
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    for (i, value) in bars {
                        let left = ((i as f32 / count - from) * count * step).floor();
                        let right = (((i + 1) as f32 / count - from) * count * step).floor();
                        let high = (value as f32 / top * h).round();
                        let faded = selected.is_some_and(|s| s != i);
                        let fill = gpui::Rgba {
                            a: if faded { 0.5 } else { 1. },
                            ..color
                        };
                        window.paint_quad(gpui::fill(
                            Bounds {
                                origin: bounds.origin
                                    + gpui::point(gpui::px(left), gpui::px(h - high)),
                                size: gpui::size(gpui::px(right - left), gpui::px(high)),
                            },
                            fill,
                        ));
                    }
                });
                for i in 0..=LEVELS {
                    let y = (h * (1. - i as f32 / LEVELS as f32)).round();
                    window.paint_quad(gpui::fill(
                        Bounds {
                            origin: bounds.origin + gpui::point(gpui::px(0.), gpui::px(y)),
                            size: gpui::size(bounds.size.width, gpui::px(one)),
                        },
                        line,
                    ));
                }
            },
        )
        .absolute()
        .top(px(CAPTION_ROOM))
        .left_0()
        .w(gpui::px(own))
        .h(gpui::px(plot_h));
        let caption_h = f32::from(small.line_height());
        // Few stars have fewer lines than levels.
        let mut known = Vec::new();
        let captions = (0..=LEVELS).filter_map(|i| {
            let value = level(top, i);
            if known.contains(&value) {
                return None;
            }
            known.push(value);
            let y = plot_h * (1. - i as f32 / LEVELS as f32) + lg(CAPTION_ROOM)
                - caption_h
                - lg(RULER_SKIP - 2.);
            Some(
                div()
                    .absolute()
                    .top(gpui::px(y))
                    .left_0()
                    .w(gpui::px(own))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(1.))
                            .child(self.star_sign(14., window))
                            .child(grouped(value)),
                    )
                    .child(to_usd(value as f64, stats.rate, 2)),
            )
        });
        // The days under it, as many as fit.
        let step = own / ((till - from) * count);
        let label_w = text_width(window, "30 May", SMALL, FontWeight::NORMAL) + lg(24.);
        let every = ((label_w / step).ceil() as usize).max(2);
        let caption = |i: usize, forced: bool| {
            let text = day(chart.days[i], "%-d %b");
            let w = text_width(window, &text, SMALL, FontWeight::NORMAL);
            let x = (i as f32 + 0.5 - from * count) * step - w / 2.;
            let fits = x >= 0. && x + w <= own;
            (fits || forced).then(|| {
                div()
                    .absolute()
                    .left(gpui::px(x.clamp(0., (own - w).max(0.))))
                    .top(px(6.))
                    .whitespace_nowrap()
                    .child(text)
            })
        };
        let mut days: Vec<_> = (shown.clone())
            .filter(|i| i % every == every / 2)
            .filter_map(|i| caption(i, false))
            .collect();
        // A piece of a day or two still says which ones they are.
        if days.is_empty() {
            let middle = ((from + till) / 2. * count) as usize;
            days.extend(caption(middle.min(chart.days.len() - 1), true));
        }
        let details = selected.filter(|i| shown.contains(i)).map(|i| {
            let value = chart.values[i];
            let x = (i as f32 + 0.5 - from * count) * step;
            self.chart_details(chart.days[i], value, stats.rate, (x, own), window)
        });
        let area = div()
            .id("stars-chart")
            .relative()
            .w(gpui::px(own))
            .h(gpui::px(plot_h + lg(CAPTION_ROOM)))
            .text_size(small.size)
            .line_height(small.line_height())
            .text_color(c(p.window_sub_text_fg))
            .child(plot)
            .children(captions)
            .children(details)
            .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, _, cx| {
                let chart = &mut this.stars.chart;
                let at = chart.day_at(f32::from(e.position.x));
                if chart.drag.is_none() && at != chart.selected {
                    chart.selected = at;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered {
                    this.stars.chart.selected = None;
                    cx.notify();
                }
            }));
        div()
            .flex_none()
            .px(px(SIDE))
            .pt(px(11.))
            .pb(px(16.))
            .flex()
            .flex_col()
            .child(header)
            .child(area)
            .child(
                div()
                    .relative()
                    .w(gpui::px(own))
                    .h(px(DAYS))
                    .text_size(small.size)
                    .line_height(small.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .children(days),
            )
            .child(self.chart_footer(own, color, cx))
    }

    /// The plate beside the day under the mouse (`PointDetailsWidget`).
    fn chart_details(
        &self,
        at: i64,
        value: i64,
        rate: f64,
        (x, room): (f32, f32),
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(12.);
        let date = day(at, "%a, %-d %b %Y");
        let (stars, usd) = (grouped(value), to_usd(value as f64, rate, 2));
        let wide = |text: &str| text_width(window, text, 12., FontWeight::SEMIBOLD);
        let row = wide("Revenue") + lg(36.) + wide(&stars);
        let w = (wide(&date).max(row).max(wide(&usd)) + 2. * lg(12.)).ceil();
        // At the side with more room, not over the day itself.
        let left = if x > room / 2. {
            x - w - lg(24.)
        } else {
            x + lg(24.)
        };
        div()
            .absolute()
            .top(px(CAPTION_ROOM))
            .left(gpui::px(left.clamp(0., (room - w).max(0.))))
            .w(gpui::px(w))
            .px(px(12.))
            .pt(px(8.))
            .pb(px(11.))
            .rounded(px(6.))
            .bg(c(p.box_bg))
            .shadow(super::layers::box_shadow())
            .flex()
            .flex_col()
            .gap(px(4.))
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.box_text_fg))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(date))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child("Revenue")
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.star_sign(14., window))
                            .child(stars),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .text_color(c(p.window_sub_text_fg))
                    .child(usd),
            )
            .into_any_element()
    }

    /// The whole period in small, with the part shown (`ChartWidget::Footer`).
    fn chart_footer(&self, own: f32, color: gpui::Rgba, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let chart = &self.stars.chart;
        let values = chart.values.clone();
        let highest = values.iter().copied().max().unwrap_or(0).max(1) as f32;
        let (from, till, place) = (chart.from, chart.till, chart.foot.clone());
        let me = cx.entity().downgrade();
        let small = canvas(
            move |bounds, _, _| place.set(bounds),
            move |bounds, _, window, _| {
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let count = values.len().max(1) as f32;
                for (i, value) in values.iter().enumerate() {
                    let left = (i as f32 / count * w).floor();
                    let right = ((i + 1) as f32 / count * w).floor();
                    let high = (*value as f32 / highest * h).round();
                    window.paint_quad(gpui::fill(
                        Bounds {
                            origin: bounds.origin + gpui::point(gpui::px(left), gpui::px(h - high)),
                            size: gpui::size(gpui::px(right - left), gpui::px(high)),
                        },
                        color,
                    ));
                }
                // A handle follows the mouse out of the chart too.
                let moved = me.clone();
                window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _, cx| {
                    if phase != gpui::DispatchPhase::Capture {
                        return;
                    }
                    let _ = moved.update(cx, |this, cx| {
                        if this.stars.chart.drag.is_some() {
                            this.stars.chart.pull(f32::from(e.position.x));
                            cx.notify();
                        }
                    });
                });
                window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Capture {
                        let _ = me.update(cx, |this, cx| {
                            if this.stars.chart.drag.take().is_some() {
                                cx.notify();
                            }
                        });
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let handle = lg(HANDLE);
        let between = own - 2. * handle;
        let left = (from * between).round();
        let right = (till * between).round() + 2. * handle;
        let shade = |x: f32, w: f32| {
            div()
                .absolute()
                .top_0()
                .left(gpui::px(x))
                .w(gpui::px(w.max(0.)))
                .h_full()
                .bg(gpui::Rgba {
                    a: 0.6,
                    ..c(p.box_bg)
                })
        };
        let grip = c(p.window_sub_text_fg);
        let side = |x: f32, at_left: bool| {
            let round = px(HANDLE_RADIUS);
            div()
                .absolute()
                .top_0()
                .left(gpui::px(x))
                .w(gpui::px(handle))
                .h_full()
                .bg(gpui::Rgba { a: 0.6, ..grip })
                .when(at_left, |d| d.rounded_l(round))
                .when(!at_left, |d| d.rounded_r(round))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px(2.))
                        .h(px(10.))
                        .rounded_full()
                        .bg(gpui::rgb(0xffffff)),
                )
        };
        let frame = div()
            .absolute()
            .top_0()
            .left(gpui::px(left))
            .w(gpui::px(right - left))
            .h_full()
            .rounded(px(HANDLE_RADIUS))
            .border_1()
            .border_color(gpui::Rgba { a: 0.6, ..grip });
        div()
            .relative()
            .mt(px(FOOTER_SKIP))
            .w(gpui::px(own))
            .h(px(FOOTER))
            .overflow_hidden()
            .cursor_pointer()
            .child(small)
            .child(shade(0., left))
            .child(shade(right, own - right))
            .child(frame)
            .child(side(left, true))
            .child(side(right - handle, false))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                    let chart = &mut this.stars.chart;
                    let x = f32::from(e.position.x);
                    let at = x - f32::from(chart.foot.get().origin.x);
                    let width = chart.between();
                    let (left, right) = (chart.from * width, chart.till * width + 2. * handle);
                    // A handle is easier to take than it is wide.
                    let reach = lg(6.);
                    if at < left - reach || at > right + reach {
                        let half = (chart.till - chart.from) / 2.;
                        let middle = (at - handle) / width;
                        let middle = middle.clamp(half, (1. - half).max(half));
                        (chart.from, chart.till) = (middle - half, middle + half);
                        chart.retop();
                    }
                    let (left, right) = (chart.from * width, chart.till * width + 2. * handle);
                    let grip = if (at - left).abs() < handle + reach && at < (left + right) / 2. {
                        Grip::Left
                    } else if (right - at).abs() < handle + reach {
                        Grip::Right
                    } else {
                        Grip::Middle
                    };
                    chart.drag = Some((grip, x, chart.from, chart.till));
                    chart.selected = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(days: usize, zoom: &str) -> Chart {
        let list = |f: &dyn Fn(usize) -> i64| {
            let all: Vec<_> = (0..days).map(|i| f(i).to_string()).collect();
            all.join(",")
        };
        let json = format!(
            r##"{{"columns":[["x",{}],["y0",{}]],"colors":{{"y0":"GOLDEN#eba52d"}}{zoom}}}"##,
            list(&|i| i as i64 * 86_400_000),
            list(&|i| i as i64),
        );
        let mut chart = Chart::default();
        chart.set(Some(&json));
        chart
    }

    #[test]
    fn the_last_week_is_shown_first() {
        let c = chart(30, "");
        assert_eq!(c.shown(), 23..30);
        assert_eq!(c.highest(), 29);
        assert_eq!(c.color, Some(0xeba52d));
        assert_eq!(chart(3, "").shown(), 0..3);
    }

    #[test]
    fn the_server_may_choose_the_days() {
        let zoom = r#","subchart":{"defaultZoom":[172800000,518400000]}"#;
        assert_eq!(chart(30, zoom).shown(), 2..7);
    }

    #[test]
    fn handles_come_close_but_do_not_meet() {
        let mut c = chart(30, "");
        c.foot.set(Bounds {
            origin: gpui::point(gpui::px(0.), gpui::px(0.)),
            size: gpui::size(gpui::px(300.), gpui::px(40.)),
        });
        c.drag = Some((Grip::Left, 230., c.from, c.till));
        c.pull(900.);
        assert_eq!(c.shown(), 29..30);
        assert!(((c.till - c.from) * c.between() - lg(BETWEEN)).abs() < 0.01);
        c.drag = Some((Grip::Middle, 280., c.from, c.till));
        c.pull(-500.);
        assert_eq!(c.shown(), 0..1);
    }

    #[test]
    fn broken_graphs_are_empty() {
        let mut c = Chart::default();
        c.set(Some("{}"));
        assert!(c.days.is_empty());
        c.set(Some("nothing"));
        assert!(c.days.is_empty());
    }

    #[test]
    fn levels_are_as_in_the_original() {
        let all: Vec<_> = (0..=LEVELS).map(|i| level(43., i)).collect();
        assert_eq!(all, [0, 8, 17, 25, 34, 43]);
    }
}
