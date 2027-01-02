//! The bar over the chat (`Media::Player::Widget`): what plays, its time and buttons, for
//! a song the line to seek by. In one column it is over the chat list too.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, Bounds, Context, CursorStyle, DispatchPhase, FontWeight, HitboxBehavior,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder,
};
use resvg::tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;

use super::drops::{Drop, Drops};
use super::{Kind, MainView, Playing};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::player::both::State;
use crate::player::{Order, Repeat, settings, speed_changes, voice_date};
use crate::scale::{self, lg, px};
use crate::ui::media_list::{document_title, semibold_part};
use crate::ui::record_bar::sk_color;
use crate::ui::{Fade, c, text_width};

/// `mediaPlayerHeight` with the line under it.
pub(super) const HEIGHT: f32 = 36.;
/// `mediaPlayerWideWidth`: a narrower bar shows its right buttons under the mouse only.
const WIDE: f32 = 460.;
const PADDING: f32 = 8.;
const PLAY_LEFT: f32 = 9.;
const PLAY_SKIP: f32 = 1.;
const PLAY_WIDTH: f32 = 24.;
pub(super) const BUTTON_HEIGHT: f32 = 30.;
/// The baseline of its texts (`mediaPlayerNameTop`).
const BASELINE: f32 = 22.;
const FONT: f32 = 13.;
const CLOSE_WIDTH: f32 = 39.;
const BUTTON_WIDTH: f32 = 30.;
const VOLUME_WIDTH: f32 = 34.;
const SPEED_FONT: f32 = 11.;
/// The right buttons fade out to the left over the name.
const FADE_WIDTH: f32 = 16.;
/// `mediaPlayerPlayback`.
const LINE: f32 = 2.;
const LINE_OVER: f32 = 6.;
/// `slideWrapDuration`, `mediaPlayerPlayIcon.duration`, `mediaPlayerPlayback.duration`.
const SLIDE: Duration = Duration::from_millis(150);
const MORPH: Duration = Duration::from_millis(200);

/// What the mouse holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Held {
    Song,
    Volume,
    Speed,
    /// The scrollbar of the songs' list.
    List,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Drag {
    Start,
    Move,
    End,
}

/// What the bar shows: also while it slides away, when nothing plays any more.
#[derive(Clone, PartialEq, Debug)]
struct Shown {
    kind: Kind,
    name: String,
    /// So much of the name is semibold.
    bold: usize,
    time: String,
    pause: bool,
    progress: f32,
    speed: Option<f64>,
    /// The previous and the next ones, when there is any.
    steps: Option<(bool, bool)>,
    /// A click on the name shows the message.
    message: Option<(u32, PeerKey, i32)>,
}

/// One bar: where it is and what is under the mouse.
struct Line {
    slide: Fade,
    shown: Option<Shown>,
    /// The play button's shape: 1 is a pause.
    play: Fade,
    /// The line of the song under the mouse.
    line: Fade,
    line_over: bool,
    controls: Fade,
    over: bool,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            slide: Fade::new(0., SLIDE),
            shown: None,
            play: Fade::new(0., MORPH),
            line: Fade::new(0., SLIDE),
            line_over: false,
            controls: Fade::new(1., SLIDE),
            over: false,
        }
    }
}

/// The bars. By default only the first is there, for whatever plays; with our setting
/// it is the music's and the second one the voice messages'.
#[derive(Default)]
pub(super) struct Bar {
    lines: [Line; 2],
    /// The setting was changed: the bars follow at once.
    at_once: bool,
    pub held: Option<Held>,
    pub drops: Drops,
    /// The message to show once its account is.
    pub open_message: Option<(PeerKey, i32)>,
}

impl Bar {
    /// In another view: nothing is under the mouse or held.
    pub fn moved(&mut self) {
        for line in &mut self.lines {
            line.over = false;
        }
        self.held = None;
        self.drops = Drops::default();
    }

    pub fn switched(&mut self) {
        self.moved();
        self.at_once = true;
    }
}

/// The ids of a bar's parts.
#[derive(Clone, Copy)]
struct Ids {
    bar: &'static str,
    labels: &'static str,
    previous: &'static str,
    play: &'static str,
    next: &'static str,
    speed: &'static str,
    volume: &'static str,
    close: &'static str,
}

const IDS: [Ids; 2] = [
    Ids {
        bar: "player-bar",
        labels: "player-labels",
        previous: "player-previous",
        play: "player-play",
        next: "player-next",
        speed: "player-speed",
        volume: "player-volume",
        close: "player-close",
    },
    Ids {
        bar: "player2-bar",
        labels: "player2-labels",
        previous: "player2-previous",
        play: "player2-play",
        next: "player2-next",
        speed: "player2-speed",
        volume: "player2-volume",
        close: "player2-close",
    },
];

/// `SpeedText`.
fn speed_text(speed: f64) -> String {
    format!("{}X", (speed * 10.).round() / 10.)
}

type Quad = [(f32, f32); 4];

/// `PlayButtonLayout`: two quads and how round they are, from the play shape (0) to the
/// pause one (1).
fn play_shape(pause: f32) -> ([Quad; 2], f32) {
    // `PlayShape`: the triangle's corners moved in by the radius of its stroke.
    let unit = |(x, y): (f32, f32)| {
        let length = x.hypot(y);
        if length > 0. {
            (x / length, y / length)
        } else {
            (x, y)
        }
    };
    let minus = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0, a.1 - b.1);
    let inset = |previous, corner: (f32, f32), next, radius: f32| {
        let into = unit(minus(corner, previous));
        let out = unit(minus(next, corner));
        let cosine = into.0 * out.0 + into.1 * out.1;
        let sine = ((1. + cosine) / 2.).max(0.).sqrt();
        let to = unit(minus(out, into));
        (
            corner.0 + to.0 * radius / sine,
            corner.1 + to.1 * radius / sine,
        )
    };
    let (first, second, third) = ((7., 4.), (19., 12.), (7., 20.));
    let radius = 1.5;
    let one = inset(third, first, second, radius);
    let two = inset(first, second, third, radius);
    let three = inset(second, third, first, radius);
    let middle = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2., (a.1 + b.1) / 2.);
    let (upper, lower) = (middle(one, two), middle(three, two));
    let play = [[one, upper, lower, three], [upper, two, two, lower]];
    // `PauseShape`.
    let bar = |left: f32| [(left, 7.), (left + 2., 7.), (left + 2., 17.), (left, 17.)];
    let to = [bar(8.), bar(14.)];
    let mut out = play;
    for (quad, to) in out.iter_mut().zip(to) {
        for (at, to) in quad.iter_mut().zip(to) {
            at.0 = crate::anim::mix(at.0, to.0, pause);
            at.1 = crate::anim::mix(at.1, to.1, pause);
        }
    }
    (out, crate::anim::mix(radius, 1., pause))
}

/// The play button's icon at the top left of `bounds`.
fn paint_play(
    id: &'static str,
    pause: f32,
    bounds: Bounds<Pixels>,
    color: Color,
    window: &mut Window,
) {
    let side = scale::device(PLAY_WIDTH).max(1.) as u32;
    let Some(mut pixmap) = Pixmap::new(side, side) else {
        return;
    };
    let (quads, radius) = play_shape(pause);
    let mut paint = Paint {
        anti_alias: true,
        ..Default::default()
    };
    paint.set_color(sk_color(color, 1.));
    let stroke = Stroke {
        width: radius * 2.,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    };
    let s = scale::get();
    let scaled = Transform::from_scale(s, s);
    for quad in quads {
        let mut path = PathBuilder::new();
        for (i, (x, y)) in quad.into_iter().enumerate() {
            if i == 0 {
                path.move_to(x, y);
            } else if quad[i - 1] != (x, y) {
                path.line_to(x, y);
            }
        }
        path.close();
        if let Some(path) = path.finish() {
            pixmap.fill_path(&path, &paint, FillRule::Winding, scaled, None);
            pixmap.stroke_path(&path, &paint, &stroke, scaled, None);
        }
    }
    let factor = window.scale_factor();
    let corner = |v: Pixels| (f32::from(v) * factor).round();
    let origin = (corner(bounds.left()), corner(bounds.top()));
    crate::vector::paint_animated(id, origin, &pixmap, window);
}

impl MainView {
    /// What is in each of the two bars. Not a message played once.
    fn in_bars(&self) -> [Option<&Playing>; 2] {
        let mut both = self.both();
        if (self.player.voice.as_ref()).is_some_and(|v| v.track.doc.once) {
            both.voice = State::Gone;
        }
        let mut out = [None, None];
        for kind in both.bars() {
            let at = usize::from(both.separate && kind == Kind::Voice);
            out[at] = match kind {
                Kind::Voice => self.player.voice.as_ref(),
                Kind::Song => self.player.song.as_ref(),
            };
        }
        out
    }

    /// The song or the voice message, when it has a bar.
    pub(super) fn in_bar(&self, kind: Kind) -> Option<&Playing> {
        self.in_bars()
            .into_iter()
            .flatten()
            .find(|p| p.kind == kind)
    }

    /// How much of the bars is there (style pixels).
    pub(in crate::ui) fn player_bar_height(&self) -> f32 {
        let lines = &self.player.bar.lines;
        HEIGHT * lines.iter().map(|l| l.slide.value()).sum::<f32>()
    }

    fn bar_shows(&self, playing: &Playing) -> Shown {
        let track = &playing.track;
        let (name, bold) = match playing.kind {
            Kind::Song => {
                let name = document_title(&track.doc);
                let bold = semibold_part(&name, &track.doc.performer, &track.doc.title);
                (name, bold)
            }
            Kind::Voice => match &track.item {
                Some(item) => {
                    let name = format!("{} {}", track.from, voice_date(item.date));
                    (name, track.from.len())
                }
                None => ("Voice message".into(), "Voice message".len()),
            },
        };
        let (position, length) = playing.times();
        // Once stopped it shows how long it is.
        let time = match playing.seeking {
            Some(at) => f64::from(at) * length,
            None if playing.stopped() => length,
            None => position,
        };
        let rules = settings::rules(playing.kind);
        let steps = (
            playing.queue.can(track.id, false, rules),
            playing.queue.can(track.id, true, rules),
        );
        let other = playing.origin.account != self.player.account;
        Shown {
            kind: playing.kind,
            name,
            bold,
            time: crate::ui::format_duration(time.max(0.) as i64),
            pause: playing.runs() || playing.seeking.is_some(),
            progress: if playing.stopped() {
                0.
            } else {
                playing.progress()
            },
            speed: speed_changes(&track.doc).then(|| playing.speed()),
            steps: (steps.0 || steps.1).then_some(steps),
            message: (track.id > 0 && (playing.kind == Kind::Voice || other))
                .then(|| (playing.origin.account, playing.origin.list.peer(), track.id)),
        }
    }

    /// `below` under the bar.
    pub(in crate::ui) fn under_player(
        &self,
        bar: Option<AnyElement>,
        below: AnyElement,
    ) -> AnyElement {
        let Some(bar) = bar else {
            return below;
        };
        div()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(div().flex_1().min_h(px(0.)).flex().child(below))
            .into_any_element()
    }

    /// The bars, `width` wide.
    pub(in crate::ui) fn render_player_bar(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let now = self.in_bars().map(|playing| {
            let playing = playing?;
            if playing.runs() {
                let line = match playing.kind {
                    Kind::Song => width * window.scale_factor(),
                    Kind::Voice => 1.,
                };
                crate::repaint::always_after_ms(playing.next_change(line));
            }
            Some(self.bar_shows(playing))
        });
        let at_once = std::mem::take(&mut self.player.bar.at_once);
        let mut bars = Vec::new();
        for (ix, now) in now.into_iter().enumerate() {
            if at_once {
                let there = if now.is_some() { 1. } else { 0. };
                self.player.bar.lines[ix] = Line {
                    slide: Fade::new(there, SLIDE),
                    ..Line::default()
                };
            }
            bars.extend(self.render_bar(ix, now, width, window, cx));
        }
        (!bars.is_empty()).then(|| {
            div()
                .flex_none()
                .w_full()
                .flex()
                .flex_col()
                .children(bars)
                .into_any_element()
        })
    }

    fn render_bar(
        &mut self,
        ix: usize,
        now: Option<Shown>,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let bar = &mut self.player.bar;
        let line = &mut bar.lines[ix];
        line.slide.set(if now.is_some() { 1. } else { 0. });
        if let Some(now) = now {
            let pause = if now.pause { 1. } else { 0. };
            if line.shown.is_none() {
                line.play = Fade::new(pause, MORPH);
            }
            line.play.set(pause);
            line.shown = Some(now);
        } else if !line.slide.animating() {
            line.shown = None;
            line.over = false;
        }
        let shown = line.shown.clone()?;
        let wide_line = bar.held == Some(Held::Song) || (line.over && line.line_over);
        line.line.set(if wide_line { 1. } else { 0. });
        let over = line.over || bar.drops.open_of(shown.kind) || bar.held.is_some();
        let wide = width >= lg(WIDE);
        line.controls.set(if over || wide { 1. } else { 0. });
        let moving = [&line.slide, &line.play, &line.line, &line.controls];
        if moving.iter().any(|f| f.animating()) {
            window.request_animation_frame();
        }
        let slid = (lg(HEIGHT) * line.slide.value()).round();
        let content = self.render_bar_content(ix, &shown, width, window, cx);
        Some(
            div()
                .flex_none()
                .relative()
                .w_full()
                .h(gpui::px(slid))
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(gpui::px(slid - lg(HEIGHT)))
                        .child(content),
                )
                .into_any_element(),
        )
    }

    fn render_bar_content(
        &self,
        ix: usize,
        shown: &Shown,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let bar = &self.player.bar.lines[ix];
        let ids = IDS[ix];
        let kind = shown.kind;
        let active = p.media_player_active_fg;
        let font = scale::font(FONT);
        let text_top = lg(BASELINE) - font.ascent;

        let mut left = PLAY_LEFT;
        let mut buttons: Vec<gpui::Div> = Vec::new();
        let mut put = |w: f32, button: AnyElement| {
            buttons.push(div().absolute().top_0().left(px(left)).child(button));
            left += w;
        };
        let step = |forward: bool, can: bool, this: &Self, cx: &mut Context<Self>| {
            let (id, glyph) = if forward {
                (ids.next, Icon::PlayerNext)
            } else {
                (ids.previous, Icon::PlayerPrevious)
            };
            let fg = if can {
                active
            } else {
                p.media_player_inactive_fg
            };
            this.icon_button_rippled(
                id,
                glyph,
                (PLAY_WIDTH, BUTTON_HEIGHT),
                Some((0., 5.)),
                ((0., 5.), 24.),
                ((fg, fg), p.light_button_bg_over),
                window,
                cx,
                move |this, _, cx| {
                    if can {
                        this.step(kind, forward, cx);
                    }
                },
            )
            .when(!can, |d| d.cursor_default())
            .into_any_element()
        };
        if let Some((previous, _)) = shown.steps {
            put(PLAY_WIDTH + PLAY_SKIP, step(false, previous, self, cx));
        }
        put(PLAY_WIDTH, self.play_button(ix, kind, cx));
        if let Some((_, next)) = shown.steps {
            put(PLAY_SKIP, div().into_any_element());
            put(PLAY_WIDTH + PLAY_SKIP, step(true, next, self, cx));
        }

        // The name, up to the button that closes the bar.
        let name_left = lg(left) + lg(PADDING);
        let name_w = (width - name_left - lg(CLOSE_WIDTH) - lg(PADDING)).max(0.);
        let name = div()
            .absolute()
            .left(gpui::px(name_left))
            .top(gpui::px(text_top))
            .w(gpui::px(name_w))
            .h(font.line_height())
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.window_fg))
            .child(
                one_line(shown.name.clone())
                    .marked(std::iter::once(0..shown.bold).collect(), p.window_fg),
            );

        let (controls, controls_w, time_right) = self.bar_controls(ids, shown, window, cx);
        // Over the name and the time: the songs' list, or the message by a click.
        let labels_w = (width - name_left - lg(CLOSE_WIDTH) - time_right).max(0.);
        let message = shown.message;
        let labels = div()
            .id(ids.labels)
            .absolute()
            .left(gpui::px(name_left))
            .top_0()
            .w(gpui::px(labels_w))
            .h(px(HEIGHT - LINE_OVER))
            .when(kind == Kind::Song, |d| {
                d.on_hover(cx.listener(|this, over: &bool, window, cx| {
                    let at = f32::from(window.mouse_position().x);
                    this.drop_hovered(Drop::List, *over, at, cx);
                }))
            })
            .when_some(message, |d, (account, peer, id)| {
                d.cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_played(account, (peer, id), window, cx);
                    }))
            });

        let shown_controls = bar.controls.value();
        let controls = (shown_controls > 0.).then(|| {
            div()
                .absolute()
                .top_0()
                .right(px(CLOSE_WIDTH))
                .w(gpui::px(controls_w))
                .h(px(BUTTON_HEIGHT))
                .opacity(shown_controls)
                .child(controls)
        });
        let close = self
            .icon_button(
                ids.close,
                Icon::PlayerClose,
                (CLOSE_WIDTH, BUTTON_HEIGHT),
                Some((4., 6.)),
                ((4., 6.), 24.),
                (p.menu_icon_fg, p.menu_icon_fg_over),
                window,
                cx,
                move |this, _, cx| this.player_close(kind, cx),
            )
            .absolute()
            .top_0()
            .right_0();

        div()
            .id(ids.bar)
            .relative()
            .w(gpui::px(width))
            .h(px(HEIGHT))
            .bg(c(p.media_player_bg))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                this.player.bar.lines[ix].over = *over;
                cx.notify();
            }))
            .child(name)
            .children(buttons)
            .children(controls)
            .child(labels)
            .child(close)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(1.))
                    .bg(c(p.shadow_fg)),
            )
            .children((kind == Kind::Song).then(|| self.song_line(ix, shown.progress, width, cx)))
            .into_any_element()
    }

    fn play_button(&self, ix: usize, kind: Kind, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let id = IDS[ix].play;
        let (pause, color) = (
            self.player.bar.lines[ix].play.value(),
            p.media_player_active_fg,
        );
        let side = lg(PLAY_WIDTH);
        div()
            .id(id)
            .relative()
            .w(px(PLAY_WIDTH))
            .h(px(BUTTON_HEIGHT))
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(5.))
                    .size(gpui::px(side))
                    .children(self.ripple_layer(id, side, side, p.light_button_bg_over, true)),
            )
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| paint_play(id, pause, bounds, color, window),
                )
                .absolute()
                .left_0()
                .top(px(5.))
                .size(gpui::px(side)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.press_button(id.into(), (0., 0.));
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.release_buttons();
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.release_buttons();
                this.play_pause(kind, cx);
            }))
            .into_any_element()
    }

    /// The time and the buttons at the right with what fades under them, how wide they
    /// are, and how far the time is from their right.
    fn bar_controls(
        &self,
        ids: Ids,
        shown: &Shown,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, f32, f32) {
        let p = self.palette();
        let active = p.media_player_active_fg;
        let plain = (p.menu_icon_fg, p.menu_icon_fg_over);
        let (on, off) = (p.light_button_bg_over, p.window_bg_over);
        let mut right = 0.;
        let mut row = div().relative().size_full();
        // `mediaPlayerControlsFade`.
        let bg = c(p.media_player_bg);
        let clear = gpui::Rgba { a: 0., ..bg };
        row = row
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(px(FADE_WIDTH))
                    .h_full()
                    .bg(gpui::linear_gradient(
                        90.,
                        gpui::linear_color_stop(clear, 0.),
                        gpui::linear_color_stop(bg, 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(FADE_WIDTH))
                    .right_0()
                    .top_0()
                    .h_full()
                    .bg(bg),
            );
        let mut put = |w: f32, button: AnyElement| {
            let at = right;
            right += w;
            let button = div().absolute().top_0().right(px(at)).child(button);
            row = std::mem::replace(&mut row, div()).child(button);
        };
        if let Some(speed) = shown.speed {
            put(
                BUTTON_WIDTH,
                self.speed_button(ids.speed, speed, shown.kind, window, cx),
            );
        }
        if shown.kind == Kind::Song {
            let rules = settings::rules(Kind::Song);
            let (glyph, fg, ripple) = match rules.repeat {
                Repeat::None => (Icon::PlayerRepeat, plain, off),
                Repeat::One => (Icon::PlayerRepeatOne, (active, active), on),
                Repeat::All => (Icon::PlayerRepeat, (active, active), on),
            };
            put(
                BUTTON_WIDTH,
                self.icon_button_rippled(
                    "player-repeat",
                    glyph,
                    (BUTTON_WIDTH, BUTTON_HEIGHT),
                    Some((2., 5.)),
                    ((2., 6.), 24.),
                    (fg, ripple),
                    window,
                    cx,
                    |this, _, _| {
                        settings::next_repeat();
                        this.ask_more(Kind::Song);
                    },
                )
                .into_any_element(),
            );
            let (glyph, fg, ripple) = match rules.order {
                Order::Default => (Icon::PlayerOrder, plain, off),
                Order::Reverse => (Icon::PlayerOrder, (active, active), on),
                Order::Shuffle => (Icon::PlayerShuffle, (active, active), on),
            };
            let button = self.icon_button_rippled(
                "player-order",
                glyph,
                (BUTTON_WIDTH, BUTTON_HEIGHT),
                Some((2., 6.)),
                ((2., 6.), 24.),
                (fg, ripple),
                window,
                cx,
                |this, _, _| this.order_clicked(),
            );
            put(BUTTON_WIDTH, self.drops_from(Drop::Order, button, cx));
        }
        let volume = settings::volume();
        let glyph = if volume == 0. {
            Icon::PlayerVolumeOff
        } else if volume < 0.66 {
            Icon::PlayerVolumeHalf
        } else {
            Icon::PlayerVolumeFull
        };
        let button = self
            .icon_button_rippled(
                ids.volume,
                glyph,
                (VOLUME_WIDTH, BUTTON_HEIGHT),
                Some((5., 6.)),
                ((5., 6.), 24.),
                ((active, active), on),
                window,
                cx,
                |this, _, _| {
                    settings::toggle_mute();
                    this.player_tuned();
                },
            )
            .on_scroll_wheel(cx.listener(|this, e, window, cx| {
                this.volume_wheel(e, window, cx);
            }));
        put(
            VOLUME_WIDTH,
            self.drops_from(Drop::Volume(shown.kind), button, cx),
        );
        let font = scale::font(FONT);
        let time_right = lg(right) + lg(PADDING);
        let time_w = text_width(window, &shown.time, FONT, FontWeight::NORMAL).ceil();
        let row = row.child(
            div()
                .absolute()
                .right(gpui::px(time_right))
                .top(gpui::px(lg(BASELINE) - font.ascent))
                .w(gpui::px(time_w))
                .text_size(font.size)
                .line_height(font.line_height())
                .whitespace_nowrap()
                .text_color(c(p.window_sub_text_fg))
                .child(shown.time.clone()),
        );
        let w = time_right + time_w + lg(FADE_WIDTH);
        (row.into_any_element(), w, time_right)
    }

    /// `SpeedButton`.
    fn speed_button(
        &self,
        id: &'static str,
        speed: f64,
        kind: Kind,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let usual = settings::same_speed(speed, 1.);
        let over = self.player.bar.drops.over(Drop::Speed(kind));
        let (fg, ripple) = match (usual, over) {
            (false, _) => (p.media_player_active_fg, p.light_button_bg_over),
            (true, true) => (p.menu_icon_fg_over, p.window_bg_over),
            (true, false) => (p.menu_icon_fg, p.window_bg_over),
        };
        let font = scale::font(SPEED_FONT);
        let (w, h) = (lg(BUTTON_WIDTH), lg(24.));
        let layer = |child: AnyElement| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(child)
        };
        let button = div()
            .id(id)
            .relative()
            .w(px(BUTTON_WIDTH))
            .h(px(BUTTON_HEIGHT))
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(6.))
                    .w(gpui::px(w))
                    .h(gpui::px(h))
                    .rounded(px(4.))
                    .overflow_hidden()
                    .children(self.ripple_layer(id, w, h, ripple, false))
                    .child(layer(
                        icon(Icon::PlayerSpeed, fg, window).into_any_element(),
                    ))
                    .child(layer(
                        div()
                            .text_size(font.size)
                            .line_height(font.line_height())
                            .font_weight(FontWeight::BOLD)
                            .text_color(c(fg))
                            .child(speed_text(speed))
                            .into_any_element(),
                    )),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.press_button(id.into(), (w / 2., h / 2.));
                    this.boost_pressed(kind, f32::from(e.position.x), cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.release_buttons();
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.release_buttons();
                this.speed_clicked(kind, cx);
            }));
        self.drops_from(Drop::Speed(kind), button, cx)
    }

    /// The line of the song: wider under the mouse, a press seeks.
    fn song_line(
        &self,
        ix: usize,
        progress: f32,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let over = self.player.bar.lines[ix].line.value();
        let high = (lg(LINE) + (lg(LINE_OVER) - lg(LINE)) * over).round();
        let played = (width * progress).round();
        let part = |left: f32, w: f32, color: Color, opacity: f32| {
            div()
                .absolute()
                .bottom_0()
                .left(gpui::px(left))
                .w(gpui::px(w.max(0.)))
                .h(gpui::px(high))
                .opacity(opacity)
                .bg(c(color))
        };
        div()
            .id("player-line")
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(LINE_OVER))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                this.player.bar.lines[ix].line_over = *over;
                cx.notify();
            }))
            .child(part(0., played, p.media_player_active_fg, 1.))
            .child(part(
                played,
                width - played,
                p.media_player_inactive_fg,
                over,
            ))
            .child(self.drag_zone(Held::Song))
            .into_any_element()
    }

    /// Takes the mouse over the whole of its parent: a press holds it until the button is
    /// let go, wherever that is.
    pub(super) fn drag_zone(&self, which: Held) -> AnyElement {
        let me = self.me.clone();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
                let part = move |at: gpui::Point<Pixels>| {
                    (
                        (at.x - bounds.left()) / bounds.size.width.max(gpui::px(1.)),
                        (at.y - bounds.top()) / bounds.size.height.max(gpui::px(1.)),
                    )
                };
                let view = me.clone();
                window.on_mouse_event(move |e: &gpui::MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && e.button == MouseButton::Left
                        && hitbox.is_hovered(window)
                    {
                        cx.stop_propagation();
                        window.prevent_default();
                        let _ = view.update(cx, |this, cx| {
                            this.player.bar.held = Some(which);
                            this.dragged(which, Drag::Start, part(e.position), cx);
                        });
                    }
                });
                let view = me.clone();
                window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = view.update(cx, |this, cx| {
                            if this.player.bar.held == Some(which) {
                                this.dragged(which, Drag::Move, part(e.position), cx);
                            }
                        });
                    }
                });
                let view = me;
                window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                        let _ = view.update(cx, |this, cx| {
                            if this.player.bar.held == Some(which) {
                                this.player.bar.held = None;
                                this.dragged(which, Drag::End, part(e.position), cx);
                            }
                        });
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }

    fn dragged(&mut self, which: Held, drag: Drag, (x, y): (f32, f32), cx: &mut Context<Self>) {
        cx.notify();
        match which {
            Held::Song => {
                let at = x.clamp(0., 1.);
                match drag {
                    Drag::Start => self.seek_start(Kind::Song, at, cx),
                    Drag::Move => {
                        if let Some(song) = &mut self.player.song
                            && song.seeking.is_some()
                        {
                            song.seeking = Some(at);
                        }
                    }
                    Drag::End => self.seek_end(Kind::Song, cx),
                }
            }
            Held::Volume => self.volume_dragged(1. - y),
            Held::Speed => self.speed_dragged(x, drag),
            Held::List => self.panel_dragged(y, drag),
        }
    }

    /// The message of what plays, in its account.
    pub(super) fn show_played(
        &mut self,
        account: u32,
        (peer, id): (PeerKey, i32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if account == self.player.account {
            self.show_message(peer, id, window, cx);
            return;
        }
        self.player.bar.open_message = Some((peer, id));
        // The view is made anew while the accounts are updated: not within this one.
        let accounts = self.accounts.clone();
        cx.defer(move |cx| accounts.update(cx, |a, cx| a.activate(account, cx)));
    }
}

/// Where a button is: what opens from it stands by it.
pub(super) fn bounds_of(cell: Rc<Cell<Bounds<Pixels>>>) -> AnyElement {
    canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speed_in_the_button() {
        assert_eq!(speed_text(1.), "1X");
        assert_eq!(speed_text(1.5), "1.5X");
        assert_eq!(speed_text(0.66), "0.7X");
    }

    #[test]
    fn the_shapes_of_the_play_button() {
        // The corners of the triangle with its stroke are where the style puts them.
        let ([left, right], radius) = play_shape(0.);
        assert!((left[0].0 - radius - 7.).abs() < 0.01);
        assert!(right[1].0 < 19. && (right[1].1 - 12.).abs() < 0.01);
        // Two bars.
        let ([left, right], radius) = play_shape(1.);
        assert_eq!((left[0], left[2], radius), ((8., 7.), (10., 17.), 1.));
        assert_eq!((right[0], right[2]), ((14., 7.), (16., 17.)));
    }
}
