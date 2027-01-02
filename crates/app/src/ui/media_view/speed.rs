//! How fast a video plays and in which quality: the settings button of the bar with its
//! menu (`Player::SettingsButton`, `Player::SpeedController`), and twice the speed while the
//! space bar or the mouse is held (`OverlayWidget::startSpeedBoost`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, FontWeight, IntoElement, ParentElement, Pixels, Point, Radians,
    RenderImage, Styled, Window, canvas, div, point, size,
};
use resvg::tiny_skia;
use tdr_theme::{Color, Palette};

use super::controls::mix;
use super::quality::{self, Quality};
use super::{Over, Viewer};
use crate::anim::{Simple, ease_out_circ, linear};
use crate::icons::{self, Icon, icon};
use crate::one_line::one_line;
use crate::scale::{self, lg};
use crate::ui::{c, text_width};

/// `kSpeedMin`, `kSpeedMax`.
const MIN: f64 = 0.5;
const MAX: f64 = 2.5;
/// `kSpeedStickedValues`: the line stops at them.
const STOPS: [f64; 7] = [0.8, 1., 1.2, 1.5, 1.7, 2., 2.2];
const STOP: f64 = 0.05;
/// `kSpeedDebounceTimeout`: a speed held for so long is set.
const DEBOUNCE: Duration = Duration::from_millis(1000);

/// `mediaviewSpeedMenu`: `menuWithIcons` with its own paddings.
const ITEM_PADDING: (f32, f32) = (7., 9.);
const TEXT_LEFT: f32 = 54.;
const TEXT_RIGHT: f32 = 54.;
const QUALITY_LEFT: f32 = 17.;
const ICON_AT: (f32, f32) = (15., 5.);
const CHECK_RIGHT: f32 = 8.;
const SHORTCUT_SKIP: f32 = 6.;
const SCROLL_PADDING: f32 = 8.;
const SEPARATOR: (f32, f32) = (4., 6.);
const WIDTH: (f32, f32) = (156., 300.);
const RADIUS: f32 = 8.;
/// `sliderPadding`, `sliderWidth`, the line's own size.
const SLIDER: (f32, f32, f32, f32) = (50., 8., 12., 8.);
const SLIDER_WIDTH: f32 = 122.;
const SLIDER_LINE: f32 = 6.;
const SLIDER_FONT: f32 = 12.;
/// `menuPosition`.
const MENU_AT: (f32, f32) = (2., 31.);
/// It comes, goes, and waits for the mouse to return.
const SHOW_MS: f32 = 200.;
const HIDE_MS: f32 = 150.;
const LEAVE: Duration = Duration::from_millis(300);
/// The button: `mediaviewSpeedButton`, its turn while the menu is open.
const BADGE_FONT: f32 = 8.;
const TURN: f32 = 60.;

/// `mediaviewSpeedBoost*`.
const BOOST: f64 = 2.;
const HOLD: Duration = Duration::from_millis(200);
const BOOST_PER_UNIT: f32 = 300.;
const BOOST_PADDING: (f32, f32) = (12., 6.);
const BOOST_FONT: f32 = 16.;
const BOOST_TOP: f32 = 12.;
const BOOST_MS: (f32, f32) = (150., 200.);
const ARROW: (f32, f32) = (7., 9.);
const ARROW_STEP: f32 = 7.;
const ARROW_LEFT: f32 = 8.;
const ARROW_ROUND: f32 = 1.5;

const POINTS: [(f64, &str, Icon); 6] = [
    (0.5, "Slow", Icon::Speed05),
    (1.0, "Normal", Icon::Speed10),
    (1.2, "Medium", Icon::Speed12),
    (1.5, "Fast", Icon::Speed15),
    (1.7, "Very fast", Icon::Speed17),
    (2.0, "Super fast", Icon::Speed20),
];

/// `EqualSpeeds`.
fn same(a: f64, b: f64) -> bool {
    (a * 10.).round() == (b * 10.).round()
}

/// The speed at a part of the line (`SliderValueToSpeed`), stopping where it should.
fn speed_at(part: f64) -> f64 {
    let speed = ((part.clamp(0., 1.) * (MAX - MIN) + MIN) * 10.).round() / 10.;
    let stop = STOPS.iter().find(|s| (speed - **s).abs() < STOP);
    stop.copied().unwrap_or(speed)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Line,
    Separator,
    Speed(f64, &'static str, Icon),
    /// `None`: "Auto".
    Quality(Option<Quality>),
}

/// The open menu.
pub struct Menu {
    rows: Vec<(Row, f32, f32)>,
    /// What the line shows, maybe not set yet, and since when.
    speed: f64,
    changed: Option<Instant>,
    shown: Instant,
    hiding: Option<Instant>,
    /// The mouse is away since then.
    left: Option<Instant>,
    over: Option<usize>,
    pressed: Option<usize>,
    /// From the window's corner, once it was drawn.
    bounds: Bounds<Pixels>,
}

impl Menu {
    fn new(speed: f64, qualities: &[Quality]) -> Menu {
        let mut rows = vec![Row::Line, Row::Separator];
        if qualities.is_empty() {
            rows.extend(POINTS.map(|(speed, name, icon)| Row::Speed(speed, name, icon)));
        } else {
            rows.push(Row::Quality(None));
            rows.extend(qualities.iter().map(|q| Row::Quality(Some(*q))));
        }
        let font = scale::font(13.).height;
        let mut top = lg(SCROLL_PADDING);
        let rows = (rows.into_iter())
            .map(|row| {
                let height = match row {
                    Row::Line => lg(SLIDER.1) + font + lg(SLIDER.3),
                    Row::Separator => lg(SEPARATOR.1) + 2. * lg(SEPARATOR.0),
                    _ => lg(ITEM_PADDING.0) + font + lg(ITEM_PADDING.1),
                };
                let placed = (row, top, height);
                top += height;
                placed
            })
            .collect();
        Menu {
            rows,
            speed,
            changed: None,
            shown: Instant::now(),
            hiding: None,
            left: None,
            over: None,
            pressed: None,
            bounds: Bounds::default(),
        }
    }

    fn height(&self) -> f32 {
        (self.rows.last()).map_or(0., |(_, top, height)| top + height) + lg(SCROLL_PADDING)
    }

    fn hide(&mut self) {
        self.hiding.get_or_insert_with(Instant::now);
    }

    fn open(&self) -> bool {
        self.hiding.is_none()
    }

    fn gone(&self) -> bool {
        (self.hiding).is_some_and(|t| t.elapsed().as_secs_f32() * 1000. >= HIDE_MS)
    }

    fn animating(&self) -> bool {
        self.hiding.is_some() || self.shown.elapsed().as_secs_f32() * 1000. < SHOW_MS
    }

    fn row_at(&self, at: Point<Pixels>) -> Option<usize> {
        if !self.bounds.contains(&at) {
            return None;
        }
        let y = f32::from(at.y - self.bounds.origin.y);
        (self.rows.iter()).position(|(_, top, height)| y >= *top && y < top + height)
    }

    /// Where the line is, from the window's corner: its left edge and width.
    fn line(&self) -> (f32, f32) {
        let left = f32::from(self.bounds.origin.x) + lg(SLIDER.0);
        let width = f32::from(self.bounds.size.width) - lg(SLIDER.0) - lg(SLIDER.2);
        (left, width.max(1.))
    }

    fn line_speed(&self, at: Point<Pixels>) -> f64 {
        let (left, width) = self.line();
        let knob = lg(SLIDER_LINE);
        let part = (f32::from(at.x) - left - knob / 2.) / (width - knob).max(1.);
        speed_at(f64::from(part))
    }
}

/// Twice the speed while something is held.
#[derive(Default)]
pub struct Boost {
    /// Held for less than it takes: a timer's number.
    holding: Option<usize>,
    timers: usize,
    mouse: bool,
    active: bool,
    speed: f64,
    from: Pixels,
    opacity: Option<Simple>,
    phase: f32,
    frame: Option<Instant>,
    arrow: Option<(u32, Arc<RenderImage>)>,
}

impl Viewer {
    /// The speed it plays with now.
    pub(super) fn playing_speed(&self) -> f64 {
        if self.boost.active {
            self.boost.speed
        } else {
            self.speed
        }
    }

    fn apply_speed(&mut self) {
        let speed = self.playing_speed();
        if let Some(movie) = self.movie() {
            movie.set_speed(speed);
        }
    }

    /// `playbackControlsSpeedChanged`.
    fn set_speed(&mut self, speed: f64) {
        self.speed = speed;
        crate::app_settings::set_video_speed(speed);
        self.apply_speed();
    }

    // ----- The menu -----

    pub(super) fn speed_menu_open(&self) -> bool {
        self.speed_menu.as_ref().is_some_and(Menu::open)
    }

    pub(super) fn show_speed_menu(&mut self) {
        if self.boost.active || self.speed_menu_open() || !self.has_bar() {
            return;
        }
        let qualities = (self.current().and_then(|i| i.film())).map(quality::offered);
        self.speed_menu = Some(Menu::new(self.speed, &qualities.unwrap_or_default()));
        let level = Simple::new(self.speed_turn.value(), 1., super::OVER_MS, linear);
        self.speed_turn = level;
    }

    pub(super) fn hide_speed_menu(&mut self) {
        if let Some(menu) = self.speed_menu.as_mut().filter(|m| m.open()) {
            menu.hide();
            self.speed_turn = Simple::new(self.speed_turn.value(), 0., super::OVER_MS, linear);
        }
    }

    /// The mouse moved: over the button the menu opens, away from both it goes.
    pub(super) fn speed_menu_moved(&mut self, at: Point<Pixels>) {
        if self.over == Over::Speed && self.pressed.is_none() && self.slide.is_none() {
            self.show_speed_menu();
        }
        let button = self.bar.as_ref().map(super::controls::Places::speed);
        let (over, held) = (self.over, self.slide.is_some());
        let Some(menu) = self.speed_menu.as_mut().filter(|m| m.open()) else {
            return;
        };
        // Between the button and the menu it stays too.
        let way = button.is_some_and(|b| {
            at.x >= b.origin.x
                && at.x < b.origin.x + b.size.width
                && at.y >= menu.bounds.origin.y
                && at.y < b.origin.y + b.size.height
        });
        menu.over = menu.row_at(at);
        if way || held || matches!(over, Over::Speed | Over::SpeedMenu) {
            menu.left = None;
        } else {
            menu.left.get_or_insert_with(Instant::now);
        }
    }

    /// Where the menu catches the mouse.
    pub(super) fn speed_menu_place(&self) -> Option<(Over, Bounds<Pixels>)> {
        let menu = self.speed_menu.as_ref().filter(|m| m.open())?;
        Some((Over::SpeedMenu, menu.bounds))
    }

    /// The mouse goes down in the menu. `true`: it holds the line.
    pub(super) fn speed_menu_pressed(&mut self, at: Point<Pixels>) -> bool {
        let Some(menu) = &mut self.speed_menu else {
            return false;
        };
        menu.pressed = menu.row_at(at);
        let line = (menu.pressed).is_some_and(|k| menu.rows[k].0 == Row::Line);
        if line {
            menu.pressed = None;
            self.speed_line_moved(at);
        }
        line
    }

    pub(super) fn speed_line_moved(&mut self, at: Point<Pixels>) {
        if let Some(menu) = &mut self.speed_menu {
            let speed = menu.line_speed(at);
            if !same(menu.speed, speed) {
                menu.speed = speed;
                menu.changed = Some(Instant::now());
            }
        }
    }

    /// The line is let go: what it shows is set.
    pub(super) fn speed_line_released(&mut self) {
        if let Some(menu) = &mut self.speed_menu {
            menu.changed = None;
            let speed = menu.speed;
            self.set_speed(speed);
        }
    }

    /// The mouse goes up in the menu; `false`: it did not go down there.
    pub(super) fn speed_menu_released(
        &mut self,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = &mut self.speed_menu else {
            return false;
        };
        let Some(pressed) = menu.pressed.take() else {
            return false;
        };
        if menu.row_at(at) != Some(pressed) {
            return true;
        }
        let row = menu.rows[pressed].0;
        if self.is_chosen(row) {
            return true;
        }
        match row {
            Row::Speed(speed, ..) => self.set_speed(speed),
            Row::Quality(quality) => {
                let quality = quality.unwrap_or_else(|| Quality::auto(0));
                self.set_quality(quality, cx);
            }
            Row::Line | Row::Separator => return true,
        }
        self.hide_speed_menu();
        true
    }

    /// The quality that plays (`playbackControlsCurrentQuality`).
    fn current_quality(&self) -> Option<Quality> {
        let doc = self.current()?.film()?;
        let chosen = self.film.as_ref().map_or(doc, |f| &f.chosen);
        Some(quality::current(doc, chosen, self.quality))
    }

    fn is_chosen(&self, row: Row) -> bool {
        match row {
            Row::Speed(speed, ..) => {
                let now = self.speed_menu.as_ref().map_or(self.speed, |m| m.speed);
                same(speed, now)
            }
            Row::Quality(quality) => self.current_quality().is_some_and(|now| match quality {
                Some(quality) => now == quality,
                None => !now.manual,
            }),
            Row::Line | Row::Separator => false,
        }
    }

    /// The menu over the bar's right end; drops it when it is gone.
    pub(super) fn speed_menu_element(
        &mut self,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let button = self.bar.as_ref().map(super::controls::Places::speed);
        if button.is_none() {
            self.speed_menu = None;
        }
        if self.speed_menu.as_ref().is_some_and(Menu::gone) {
            self.speed_menu = None;
            self.activate_controls(cx);
        }
        let menu = self.speed_menu.as_mut()?;
        let button = button?;
        if menu.left.is_some_and(|t| t.elapsed() >= LEAVE) {
            self.hide_speed_menu();
        } else if menu.changed.is_some_and(|t| t.elapsed() >= DEBOUNCE) {
            self.speed_line_released();
        }
        let waits = (self.speed_menu.as_ref())
            .is_some_and(|m| m.open() && (m.left.is_some() || m.changed.is_some()));
        if waits {
            self.tick_in(50, cx);
        }
        let font = scale::font(13.);
        let check = icons::icon_width(Icon::PlayerCheck, window);
        let auto = (self.current_quality().filter(|q| !q.manual))
            .map(|q| format!("{}p", q.height))
            .unwrap_or_default();
        let wide = |text: &str| text_width(window, text, 13., FontWeight::NORMAL).ceil();
        let label = |row: Row| match row {
            Row::Speed(_, name, _) => name.to_string(),
            Row::Quality(None) => "Auto".to_string(),
            Row::Quality(Some(q)) if q.original => format!("Original ({}p)", q.height),
            Row::Quality(Some(q)) => format!("{}p", q.height),
            Row::Line | Row::Separator => String::new(),
        };
        let menu = self.speed_menu.as_mut()?;
        let width = (menu.rows.iter())
            .map(|(row, ..)| match row {
                Row::Line => lg(SLIDER.0) + lg(SLIDER_WIDTH) + lg(SLIDER.2),
                Row::Separator => 0.,
                Row::Speed(..) => lg(TEXT_LEFT) + wide(&label(*row)) + lg(TEXT_RIGHT),
                Row::Quality(quality) => {
                    let shortcut = match quality {
                        None if !auto.is_empty() => lg(SHORTCUT_SKIP) + wide(&auto),
                        _ => 0.,
                    };
                    lg(QUALITY_LEFT) + wide(&label(*row)) + shortcut + lg(TEXT_RIGHT)
                }
            })
            .fold(lg(WIDTH.0), f32::max)
            .min(lg(WIDTH.1));
        let height = menu.height();
        let right = f32::from(button.origin.x + button.size.width) - lg(MENU_AT.0);
        let bottom = f32::from(button.origin.y) - lg(MENU_AT.1);
        menu.bounds = Bounds::new(
            point(
                gpui::px((right - width).round()),
                gpui::px((bottom - height).round()),
            ),
            size(gpui::px(width), gpui::px(height)),
        );
        let menu = self.speed_menu.as_ref()?;
        let (row_over, speed) = (menu.over.filter(|_| menu.open()), menu.speed);
        let link = p.mediaview_text_link_fg;
        let rows = menu.rows.iter().enumerate().map(|(k, (row, top, height))| {
            let chosen = self.is_chosen(*row);
            let base = div()
                .absolute()
                .left_0()
                .top(gpui::px(*top))
                .w(gpui::px(width))
                .h(gpui::px(*height));
            let fg = if chosen {
                link
            } else {
                p.group_call_members_fg
            };
            let text = |text: String, left: f32| {
                div()
                    .absolute()
                    .left(scale::px(left))
                    .top(scale::px(ITEM_PADDING.0))
                    .w(gpui::px(width - lg(left) - lg(CHECK_RIGHT)))
                    .text_color(c(fg))
                    .child(one_line(text))
            };
            let base = match row {
                Row::Line => base.child(line_element(speed, width, *height, p, window)),
                Row::Separator => base.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(scale::px(SEPARATOR.0))
                        .w(gpui::px(width))
                        .h(scale::px(SEPARATOR.1))
                        .bg(c(p.group_call_menu_bg_over)),
                ),
                Row::Speed(_, name, glyph) => {
                    let color = if chosen { link } else { p.mediaview_menu_fg };
                    base.child(text(name.to_string(), TEXT_LEFT)).child(
                        div()
                            .absolute()
                            .left(scale::px(ICON_AT.0))
                            .top(scale::px(ICON_AT.1))
                            .child(icon(*glyph, color, window)),
                    )
                }
                Row::Quality(quality) => {
                    let shortcut = (quality.is_none() && !auto.is_empty()).then(|| {
                        div()
                            .absolute()
                            .right(scale::px(TEXT_RIGHT))
                            .top(scale::px(ITEM_PADDING.0))
                            .text_color(c(p.group_call_member_not_joined_status))
                            .child(auto.clone())
                    });
                    base.child(text(label(*row), QUALITY_LEFT))
                        .children(shortcut)
                }
            };
            let plain = matches!(row, Row::Line | Row::Separator);
            let base = if row_over == Some(k) && !chosen && !plain {
                base.bg(c(p.group_call_menu_bg_over))
            } else {
                base
            };
            let tall = icons::icon_height(Icon::PlayerCheck, window);
            base.children(chosen.then(|| {
                div()
                    .absolute()
                    .left(gpui::px(width - lg(CHECK_RIGHT) - check))
                    .top(gpui::px(((height - tall) / 2.).round()))
                    .child(icon(Icon::PlayerCheck, link, window))
            }))
        });
        let content = div()
            .absolute()
            .right_0()
            .bottom_0()
            .w(gpui::px(width))
            .h(gpui::px(height))
            .text_size(font.size)
            .line_height(font.line_height())
            .children(rows);
        // `PanelAnimation` from the bottom right corner.
        let t = (menu.shown.elapsed().as_secs_f32() * 1000. / SHOW_MS).min(1.);
        let part = |from: f32, over: f32| from + (1. - from) * ease_out_circ((t / over).min(1.));
        let (w, h) = (width * part(0.5, 0.6), height * part(0.3, 0.9));
        let gone = (menu.hiding).map_or(0., |t| t.elapsed().as_secs_f32() * 1000. / HIDE_MS);
        let opacity = ease_out_circ((t / 0.3).min(1.)) * (1. - gone.min(1.));
        let corner = menu.bounds.origin + point(gpui::px(width - w), gpui::px(height - h));
        if menu.animating() {
            window.request_animation_frame();
        }
        Some(
            div()
                .absolute()
                .left(corner.x)
                .top(corner.y)
                .w(gpui::px(w))
                .h(gpui::px(h))
                .rounded(scale::px(RADIUS))
                .overflow_hidden()
                .bg(c(p.group_call_menu_bg))
                .opacity(opacity)
                .child(content)
                .into_any_element(),
        )
    }

    /// The button with the speed and the quality on it (`SettingsButton::paintEvent`).
    pub(super) fn speed_button(
        &self,
        place: Bounds<Pixels>,
        p: &Palette,
        window: &Window,
    ) -> AnyElement {
        let level = self.level(Over::Speed);
        let angle = self.speed_turn.value() * TURN;
        let factor = window.scale_factor();
        let side = |color: Color, opacity: f32| {
            let glyph = icons::tinted_image(Icon::PlayerSettings, color, factor)?;
            (opacity > 0.).then(|| {
                let (image, w, h, pad) = glyph;
                let turned = canvas(
                    |_, _, _| {},
                    move |area, _, window, _| {
                        let bounds = Bounds::new(
                            point(
                                area.origin.x + (area.size.width - gpui::px(w)) / 2.
                                    - gpui::px(pad),
                                area.origin.y + (area.size.height - gpui::px(h)) / 2.
                                    - gpui::px(pad),
                            ),
                            size(gpui::px(w + 2. * pad), gpui::px(h + 2. * pad)),
                        );
                        let _ = if angle > 0. {
                            window.paint_image_turned(bounds, image, Radians(angle.to_radians()))
                        } else {
                            window.paint_image(bounds, Default::default(), image, 0, false)
                        };
                    },
                )
                .size_full();
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .opacity(opacity)
                    .child(turned)
            })
        };
        let (fg, over) = (
            p.mediaview_playback_icon_fg,
            p.mediaview_playback_icon_fg_over,
        );
        let fill = mix(c(fg), c(over), level);
        let mut ground = c(p.mediaview_save_msg_bg);
        ground.a = 1.;
        let badge = |text: String| {
            let font = scale::font(BADGE_FONT);
            let w = text_width(window, &text, BADGE_FONT, FontWeight::BOLD).ceil() + 2. * lg(2.);
            // A thin line around it parts it from the icon.
            div()
                .absolute()
                .p(scale::px(0.5))
                .rounded(gpui::px(font.height / 3. + lg(0.5)))
                .bg(ground)
                .child(
                    div()
                        .w(gpui::px(w))
                        .h(font.line_height())
                        .rounded(gpui::px(font.height / 3.))
                        .bg(fill)
                        .pl(scale::px(2.))
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::BOLD)
                        .whitespace_nowrap()
                        .text_color(ground)
                        .child(text),
                )
        };
        let speed = (self.playing_speed() * 10.).round() as i32;
        let speed = (speed != 10).then(|| {
            badge(if speed % 10 == 0 {
                format!("{}X", speed / 10)
            } else {
                format!("{}.{}", speed / 10, speed % 10)
            })
            .left(scale::px(-0.5))
            .top(scale::px(1.5))
        });
        let quality = (self.current_quality())
            .map(Quality::badge)
            .filter(|text| !text.is_empty())
            .map(|text| {
                badge(text.to_string())
                    .right(scale::px(-0.5))
                    .bottom(scale::px(1.5))
            });
        div()
            .absolute()
            .left(place.origin.x)
            .top(place.origin.y)
            .w(place.size.width)
            .h(place.size.height)
            .children(side(fg, 1. - level))
            .children(side(over, level))
            .children(speed)
            .children(quality)
            .into_any_element()
    }

    // ----- Held -----

    /// The space bar or the mouse goes down: held for a while it speeds the video up.
    pub(super) fn boost_held(&mut self, mouse: Option<Pixels>, cx: &mut Context<Self>) {
        if self.boost.active || self.movie().is_none() {
            return;
        }
        self.boost.timers += 1;
        let timer = self.boost.timers;
        self.boost.holding = Some(timer);
        self.boost.mouse = mouse.is_some();
        self.boost.from = mouse.unwrap_or_default();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOLD).await;
            let _ = this.update(cx, |this, cx| {
                if this.boost.holding == Some(timer) {
                    this.start_boost();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn start_boost(&mut self) {
        self.boost.holding = None;
        if self.movie().is_none() {
            return;
        }
        self.hide_speed_menu();
        self.boost.active = true;
        self.boost.speed = BOOST;
        self.boost.phase = 0.;
        self.boost.frame = None;
        self.boost.opacity = Some(Simple::new(0., 1., BOOST_MS.0, linear));
        self.apply_speed();
    }

    /// What was held is let go (`mouse`: which of the two). `true`: it was held shortly,
    /// so it is a click.
    pub(super) fn boost_released(&mut self, mouse: bool) -> bool {
        if self.boost.mouse != mouse {
            return false;
        }
        let short = self.boost.holding.take().is_some();
        self.stop_boost();
        short
    }

    pub(super) fn stop_boost(&mut self) {
        self.boost.holding = None;
        if std::mem::take(&mut self.boost.active) {
            self.boost.opacity = Some(Simple::new(1., 0., BOOST_MS.1, linear));
            self.apply_speed();
        }
    }

    /// Held, the mouse goes sideways: faster or slower.
    pub(super) fn boost_moved(&mut self, x: Pixels) {
        if !self.boost.mouse {
            return;
        }
        let by = f32::from(x - self.boost.from) / lg(BOOST_PER_UNIT);
        self.boost.from = x;
        if self.boost.active {
            self.boost.speed = (self.boost.speed + f64::from(by)).clamp(MIN, MAX);
            self.apply_speed();
        }
    }

    /// "2.0×" with its two arrows (`paintSpeedBoostContent`).
    pub(super) fn boost_element(
        &mut self,
        w: f32,
        p: &Palette,
        window: &mut Window,
    ) -> Option<AnyElement> {
        if self.boost.active && !window.is_window_active() {
            // (The key goes up somewhere else.)
            self.stop_boost();
        }
        let shown = self.boost.opacity.as_ref()?.value();
        if shown <= 0. && !self.boost.active {
            self.boost.opacity = None;
            return None;
        }
        window.request_animation_frame();
        let now = Instant::now();
        let passed = (self.boost.frame.replace(now))
            .map_or(0., |t| (now - t).as_secs_f32())
            .min(0.05);
        self.boost.phase += passed * 1.5 * self.boost.speed as f32;
        let factor = scale::get();
        let (arrow, old) = match self.boost.arrow.take() {
            Some((size, image)) if size == factor.to_bits() => (image, None),
            old => (arrow_image(factor, p.mediaview_save_msg_fg), old),
        };
        self.dropped.extend(old.map(|o| o.1));
        self.boost.arrow = Some((factor.to_bits(), arrow.clone()));
        let grown = 0.6 + 0.4 * shown;
        let bold = FontWeight::SEMIBOLD;
        let most = text_width(window, "2.5\u{d7}", BOOST_FONT, bold).ceil();
        let text = format!("{:.1}\u{d7}", self.boost.speed);
        let own = text_width(window, &text, BOOST_FONT, bold).ceil();
        let font = scale::font(BOOST_FONT);
        let arrows = lg(ARROW_LEFT) + lg(ARROW_STEP) + lg(ARROW.0);
        let (width, height) = (
            2. * lg(BOOST_PADDING.0) + most + arrows,
            2. * lg(BOOST_PADDING.1) + font.height,
        );
        let left = (width - own - arrows) / 2.;
        let at = |v: f32| gpui::px(v * grown);
        let phase = self.boost.phase;
        let arrow = |k: usize| {
            let wave = ((phase + k as f32 * 0.17) * std::f32::consts::PI).sin() / 2. + 0.5;
            div()
                .absolute()
                .left(at(left + own + lg(ARROW_LEFT) + k as f32 * lg(ARROW_STEP)))
                .top(at((height - lg(ARROW.1)) / 2.))
                .w(at(lg(ARROW.0)))
                .h(at(lg(ARROW.1)))
                .opacity(0.2 + 0.75 * wave)
                .child(gpui::img(arrow.clone()).size_full())
        };
        Some(
            div()
                .absolute()
                .left(gpui::px((w - width * grown) / 2.))
                .top(gpui::px(lg(BOOST_TOP) + height * (1. - grown) / 2.))
                .w(at(width))
                .h(at(height))
                .rounded(at(lg(RADIUS)))
                .bg(c(p.mediaview_save_msg_bg))
                .opacity(shown)
                .child(
                    div()
                        .absolute()
                        .left(at(left))
                        .top(at(lg(BOOST_PADDING.1)))
                        .text_size(font.size * grown)
                        .line_height(font.line_height() * grown)
                        .font_weight(bold)
                        .whitespace_nowrap()
                        .text_color(c(p.mediaview_save_msg_fg))
                        .child(text),
                )
                .child(arrow(0))
                .child(arrow(1))
                .into_any_element(),
        )
    }
}

/// The line of the speed with its text at the left.
fn line_element(speed: f64, width: f32, height: f32, p: &Palette, window: &Window) -> AnyElement {
    let text = format!("{speed:.1}x");
    let font = scale::font(SLIDER_FONT);
    let own = text_width(window, &text, SLIDER_FONT, FontWeight::SEMIBOLD);
    let line = lg(SLIDER_LINE);
    let whole = (width - lg(SLIDER.0) - lg(SLIDER.2)).max(line);
    let part = ((speed - MIN) / (MAX - MIN)).clamp(0., 1.) as f32;
    let strip = |w: f32, color: Color| {
        div()
            .absolute()
            .left(scale::px(SLIDER.0))
            .top(gpui::px(((height - line) / 2.).round()))
            .w(gpui::px(w))
            .h(gpui::px(line))
            .rounded(gpui::px(line / 2.))
            .bg(c(color))
    };
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            div()
                .absolute()
                .left(gpui::px(((lg(SLIDER.0) - own) / 2.).round()))
                .top(scale::px(ITEM_PADDING.0))
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .text_color(c(p.group_call_members_fg))
                .child(text),
        )
        .child(strip(whole, p.mediaview_menu_bg_over))
        .child(strip(
            line + (whole - line) * part,
            p.mediaview_text_link_fg,
        ))
        .into_any_element()
}

/// An arrow with round corners, drawn once.
fn arrow_image(factor: f32, color: Color) -> Arc<RenderImage> {
    let (w, h) = (ARROW.0 * factor, ARROW.1 * factor);
    let round = ARROW_ROUND * factor;
    let size = (w.ceil().max(1.) as u32, h.ceil().max(1.) as u32);
    let mut pixmap = tiny_skia::Pixmap::new(size.0, size.1).expect("an arrow's size");
    let mut path = tiny_skia::PathBuilder::new();
    path.move_to(round, round);
    path.line_to(w - round, h / 2.);
    path.line_to(round, h - round);
    path.close();
    if let Some(path) = path.finish() {
        let [r, g, b, a] = color.0.to_be_bytes();
        let mut paint = tiny_skia::Paint::default();
        // (GPUI's order of the bytes.)
        paint.set_color_rgba8(b, g, r, a);
        paint.anti_alias = true;
        let whole = tiny_skia::Transform::identity();
        let stroke = tiny_skia::Stroke {
            width: round * 2.,
            line_cap: tiny_skia::LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Default::default()
        };
        pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, whole, None);
        pixmap.stroke_path(&path, &paint, &stroke, whole, None);
    }
    let bytes = (pixmap.pixels().iter())
        .flat_map(|px| {
            let px = px.demultiply();
            [px.red(), px.green(), px.blue(), px.alpha()]
        })
        .collect();
    let rgba = image::RgbaImage::from_raw(size.0, size.1, bytes).expect("the arrow's pixels");
    Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        rgba
    )]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_stops_at_round_speeds() {
        assert_eq!(speed_at(0.), 0.5);
        assert_eq!(speed_at(1.), 2.5);
        assert_eq!(speed_at(0.25), 1.);
        assert_eq!(speed_at(0.26), 1.);
        assert_eq!(speed_at(0.4), 1.3);
        assert_eq!(speed_at(7.), 2.5);
    }

    #[test]
    fn the_menu_offers_speeds_or_qualities() {
        let rows = |menu: &Menu| menu.rows.len();
        let speeds = Menu::new(1., &[]);
        assert_eq!(rows(&speeds), 2 + POINTS.len());
        let qualities = Menu::new(1., &[Quality::auto(720), Quality::auto(480)]);
        // "Auto" goes before them.
        assert_eq!(rows(&qualities), 2 + 3);
        assert_eq!(qualities.rows[2].0, Row::Quality(None));
        assert!(speeds.height() > qualities.height());
    }

    #[test]
    fn the_menu_knows_its_rows() {
        let mut menu = Menu::new(1., &[]);
        menu.bounds = Bounds::new(
            point(gpui::px(100.), gpui::px(50.)),
            size(gpui::px(200.), gpui::px(menu.height())),
        );
        let at = |k: usize| {
            let (_, top, height) = menu.rows[k];
            point(gpui::px(150.), gpui::px(50. + top + height / 2.))
        };
        for k in 0..menu.rows.len() {
            assert_eq!(menu.row_at(at(k)), Some(k));
        }
        assert_eq!(menu.row_at(point(gpui::px(10.), gpui::px(60.))), None);
        let (left, width) = menu.line();
        let y = at(0).y;
        assert_eq!(menu.line_speed(point(gpui::px(left), y)), 0.5);
        assert_eq!(menu.line_speed(point(gpui::px(left + width), y)), 2.5);
        let middle = point(gpui::px(left + width / 2.), y);
        assert_eq!(menu.line_speed(middle), 1.5);
    }
}
