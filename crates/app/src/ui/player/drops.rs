//! What opens from the player's bar while the mouse is over its buttons
//! (`Media::Player::Dropdown`, `WithDropdownController`): the volume, the songs' order,
//! the speed, and the songs' list (`panel`).

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Pixels, ScrollWheelEvent, Stateful, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};

use super::bar::{BUTTON_HEIGHT, Drag, HEIGHT, Held, bounds_of};
use super::panel::Panel;
use super::{Kind, MainView};
use crate::icons::{Icon, icon};
use crate::player::{Order, settings, speed_changes};
use crate::scale::{self, lg, px};
use crate::ui::layers::box_shadow;
use crate::ui::{Fade, c, text_width};

/// `defaultInnerDropdown.duration`.
const FADE: Duration = Duration::from_millis(150);
/// It stays so long after the mouse left it, and the songs' list waits so long to open.
const LEAVE: Duration = Duration::from_millis(300);
/// On the way from the bar to what opened under it.
const CROSS: Duration = Duration::from_millis(60);
const RADIUS: f32 = 8.;
/// `mediaPlayerVolumeSize` with `mediaPlayerPanelPlayback` standing in it.
const VOLUME: (f32, f32) = (27., 100.);
const VOLUME_LINE: f32 = 3.;
const SEEK: f32 = 9.;
/// A turn of the wheel.
const WHEEL: f32 = 0.05;
/// `mediaPlayerMenu`: above and below its rows; `mediaPlayerMenuPosition`.
const MENU_MARGIN: f32 = 6.;
const MENU_SHIFT: (f32, f32) = (-2., -1.);
/// `mediaPlayerOrderMenu`.
const ORDER_PADDING: [f32; 4] = [49., 9., 17., 11.];
const ORDER_ICON: (f32, f32) = (13., 8.);
const ORDER_FONT: f32 = 14.;
/// `mediaPlayerSpeedMenuInner`, `menuWithIcons.itemIconPosition`.
const SPEED_PADDING: [f32; 4] = [54., 7., 54., 9.];
const SPEED_ICON: (f32, f32) = (15., 5.);
const SPEED_FONT: f32 = 13.;
const CHECK_SKIP: f32 = 8.;
const SEPARATOR: (f32, f32) = (4., 6.);
/// `mediaPlayerSpeedMenu.slider*`.
const SLIDER_PADDING: [f32; 4] = [50., 8., 12., 8.];
const SLIDER_WIDTH: f32 = 122.;
const SLIDER_FONT: f32 = 12.;
const SLIDER_LINE: f32 = 6.;
/// `kSpeedDebounceTimeout`.
const SETTLE: Duration = Duration::from_secs(1);
/// `kSpeedBoostHoldDelay`, `kSpeedBoostValue`, `mediaPlayerSpeedBoostDragPerUnit`.
const BOOST_AFTER: Duration = Duration::from_millis(200);
const BOOST: f64 = 2.;
const BOOST_DRAG: f32 = 300.;
/// `kSpeedStickedValues`, each this near.
const STICKS: [f64; 7] = [0.8, 1., 1.2, 1.5, 1.7, 2., 2.2];
const STICK: f64 = 0.05;
const SPEEDS: [(f64, &str, Icon); 6] = [
    (0.5, "Slow", Icon::PlayerSpeedSlow),
    (1., "Normal", Icon::PlayerSpeedNormal),
    (1.2, "Medium", Icon::PlayerSpeedMedium),
    (1.5, "Fast", Icon::PlayerSpeedFast),
    (1.7, "Very fast", Icon::PlayerSpeedVeryFast),
    (2., "Super fast", Icon::PlayerSpeedSuperFast),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Drop {
    Volume(Kind),
    Order,
    Speed(Kind),
    /// The songs, from the name of the one played.
    List,
}

impl Drop {
    fn index(self) -> usize {
        match self {
            Self::List => 0,
            Self::Order => 1,
            Self::Volume(Kind::Song) => 2,
            Self::Volume(Kind::Voice) => 3,
            Self::Speed(Kind::Song) => 4,
            Self::Speed(Kind::Voice) => 5,
        }
    }

    /// Whose bar it is of.
    fn kind(self) -> Kind {
        match self {
            Self::List | Self::Order => Kind::Song,
            Self::Volume(kind) | Self::Speed(kind) => kind,
        }
    }
}

struct Open {
    which: Drop,
    fade: Fade,
    /// The mouse isn't over it or its button any more.
    leave: Option<Instant>,
}

/// The button of the speed is held.
struct Hold {
    kind: Kind,
    since: Instant,
    x: f32,
    speed: Option<f64>,
}

#[derive(Default)]
pub(super) struct Drops {
    over_button: Option<Drop>,
    over_drop: bool,
    /// The mouse was over what is open last, not over its button.
    from_drop: bool,
    open: Option<Open>,
    closing: Option<(Drop, Fade)>,
    /// Since when the mouse is over the song's name.
    soon: Option<Instant>,
    /// The mouse over the name.
    pub list_x: f32,
    places: [Rc<Cell<Bounds<Pixels>>>; 6],
    hold: Option<Hold>,
    /// The press of the button was a hold: no click.
    held: bool,
    /// The speed under the slider and when it is taken.
    sliding: Option<(f64, Instant)>,
    /// Whose speed that is.
    slides: Option<Kind>,
    slider_w: Cell<f32>,
    pub panel: Panel,
}

impl Drops {
    pub fn open(&self) -> Option<Drop> {
        self.open.as_ref().map(|o| o.which)
    }

    /// Something is open from the bar with `kind`.
    pub fn open_of(&self, kind: Kind) -> bool {
        self.open().is_some_and(|which| which.kind() == kind)
    }

    pub fn over(&self, which: Drop) -> bool {
        self.over_button == Some(which)
    }

    fn close(&mut self) {
        if let Some(mut open) = self.open.take() {
            open.fade.set(0.);
            self.closing = Some((open.which, open.fade));
        }
        self.over_drop = false;
        self.soon = None;
    }

    fn show(&mut self, which: Drop) {
        // The one before goes at once (`hideFast`).
        self.open = None;
        self.closing = None;
        self.over_drop = false;
        let mut fade = Fade::new(0., FADE);
        fade.set(1.);
        self.open = Some(Open {
            which,
            fade,
            leave: None,
        });
        self.soon = None;
    }
}

/// `SliderValueToSpeed` with the slider's sticky values.
fn slider_speed(part: f32) -> f64 {
    let (min, max) = (tdr_audio::SPEED_MIN, tdr_audio::SPEED_MAX);
    let speed = min + f64::from(part.clamp(0., 1.)) * (max - min);
    let near = STICKS.iter().find(|s| (speed - **s).abs() < STICK);
    near.map_or((speed * 10.).round() / 10., |s| *s)
}

impl MainView {
    /// The mouse came over what opens `which` or left it.
    pub(super) fn drop_hovered(&mut self, which: Drop, over: bool, x: f32, cx: &mut Context<Self>) {
        let drops = &mut self.player.bar.drops;
        if over {
            drops.over_button = Some(which);
            if drops.open() != Some(which) {
                drops.list_x = x;
            }
        } else if drops.over_button == Some(which) {
            drops.over_button = None;
            drops.from_drop = false;
        }
        cx.notify();
    }

    /// `button` opens `which` under the mouse.
    pub(super) fn drops_from(
        &self,
        which: Drop,
        button: Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(("player-drops-from", which.index()))
            .relative()
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                this.drop_hovered(which, *over, 0., cx);
            }))
            .child(button)
            .child(bounds_of(
                self.player.bar.drops.places[which.index()].clone(),
            ))
            .into_any_element()
    }

    /// Before a frame: what opens and closes by now.
    pub(super) fn drops_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.boost_tick(cx);
        let now = Instant::now();
        let layer = self.layers.any();
        let there = |kind: Kind| self.in_bar(kind).filter(|_| !layer);
        let (song, voice) = (there(Kind::Song).is_some(), there(Kind::Voice).is_some());
        let speed = |kind| there(kind).is_some_and(|p| speed_changes(&p.track.doc));
        let (song_speed, voice_speed) = (speed(Kind::Song), speed(Kind::Voice));
        let songs = self.player.bar.drops.panel.len() > 1;
        let can = |which: Drop| match which {
            Drop::Volume(Kind::Song) | Drop::Order => song,
            Drop::Volume(Kind::Voice) => voice,
            Drop::Speed(Kind::Song) => song_speed,
            Drop::Speed(Kind::Voice) => voice_speed,
            Drop::List => song && songs,
        };
        let held = self.player.bar.held;
        let drops = &mut self.player.bar.drops;
        if let (Some((speed, at)), Some(kind)) = (drops.sliding, drops.slides) {
            if now >= at {
                // Held still: taken already.
                drops.sliding = Some((speed, now + SETTLE));
                self.take_speed(kind, speed);
            } else {
                Self::wake_after(at - now, cx);
            }
        }
        let drops = &mut self.player.bar.drops;
        let moving = |f: &Fade| f.animating();
        if drops.open.as_ref().is_some_and(|o| moving(&o.fade))
            || drops.closing.as_ref().is_some_and(|c| moving(&c.1))
        {
            window.request_animation_frame();
        }
        drops.closing.take_if(|c| !c.1.animating());
        drops.over_button.take_if(|which| !can(*which));
        if drops.open().is_some_and(|which| !can(which)) {
            drops.open = None;
            drops.over_drop = false;
        }
        let open = drops.open();
        let holds = matches!(held, Some(Held::Volume | Held::Speed | Held::List));
        let wanted = (drops.over_button).or(open.filter(|_| drops.over_drop || holds));
        match wanted {
            Some(which) if open == Some(which) => {
                if let Some(open) = &mut drops.open {
                    open.leave = None;
                }
            }
            Some(Drop::List) => {
                let since = *drops.soon.get_or_insert(now);
                if now >= since + LEAVE {
                    drops.show(Drop::List);
                    self.panel_opened();
                    window.request_animation_frame();
                } else {
                    Self::wake_after(since + LEAVE - now, cx);
                    self.drop_left(CROSS, now, cx);
                }
            }
            Some(which) => {
                drops.show(which);
                window.request_animation_frame();
            }
            None => {
                drops.soon = None;
                let after = match open {
                    Some(Drop::List) if !drops.from_drop => CROSS,
                    _ => LEAVE,
                };
                self.drop_left(after, now, cx);
            }
        }
    }

    /// The mouse isn't over what is open: it closes `after` a while.
    fn drop_left(&mut self, after: Duration, now: Instant, cx: &mut Context<Self>) {
        let drops = &mut self.player.bar.drops;
        let Some(open) = &mut drops.open else {
            return;
        };
        let at = *open.leave.get_or_insert(now) + after;
        if now >= at {
            drops.close();
            cx.notify();
        } else {
            Self::wake_after(at - now, cx);
        }
    }

    /// The button opens its menu by a click as well.
    pub(super) fn order_clicked(&mut self) {
        if self.player.bar.drops.open() != Some(Drop::Order) {
            self.player.bar.drops.show(Drop::Order);
        }
    }

    pub(super) fn volume_dragged(&mut self, up: f32) {
        let (_, h) = VOLUME;
        let skip = (VOLUME.0 - SEEK) / 2.;
        let run = h - 2. * skip - SEEK;
        settings::set_volume(((up * h - skip - SEEK / 2.) / run).clamp(0., 1.));
        self.player_tuned();
    }

    pub(super) fn volume_wheel(
        &mut self,
        e: &ScrollWheelEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        // (Three lines a turn.)
        let line = window.line_height();
        let lines = e.delta.pixel_delta(line).y / line / 3.;
        settings::set_volume((settings::volume() + lines * WHEEL).clamp(0., 1.));
        self.player_tuned();
        cx.notify();
    }

    fn take_speed(&mut self, kind: Kind, speed: f64) {
        settings::set_speed(kind, speed);
        self.player_tuned();
    }

    pub(super) fn speed_dragged(&mut self, x: f32, drag: Drag) {
        let drops = &mut self.player.bar.drops;
        if drag == Drag::Start {
            drops.slides = drops.open().map(Drop::kind);
        }
        let Some(kind) = drops.slides else {
            return;
        };
        let w = drops.slider_w.get().max(lg(SLIDER_WIDTH));
        let line = lg(SLIDER_LINE);
        let speed = slider_speed((x * w - line / 2.) / (w - line));
        if drag == Drag::End {
            drops.sliding = None;
            self.take_speed(kind, speed);
        } else if drops.sliding.is_none_or(|s| s.0 != speed) {
            drops.sliding = Some((speed, Instant::now() + SETTLE));
        }
    }

    pub(super) fn boost_pressed(&mut self, kind: Kind, x: f32, cx: &mut Context<Self>) {
        let drops = &mut self.player.bar.drops;
        drops.held = false;
        drops.hold = Some(Hold {
            kind,
            since: Instant::now(),
            x,
            speed: None,
        });
        Self::wake_after(BOOST_AFTER, cx);
        cx.notify();
    }

    fn boost_tick(&mut self, cx: &mut Context<Self>) {
        let drops = &mut self.player.bar.drops;
        let Some(hold) = &mut drops.hold else {
            return;
        };
        if hold.speed.is_none() {
            let left = BOOST_AFTER.saturating_sub(hold.since.elapsed());
            if left.is_zero() {
                hold.speed = Some(BOOST);
                let kind = hold.kind;
                drops.held = true;
                self.boost(kind, Some(BOOST));
            } else {
                Self::wake_after(left, cx);
            }
        }
    }

    fn boost(&mut self, kind: Kind, speed: Option<f64>) {
        if let Some(playing) = self.slot(kind) {
            playing.boost = speed;
        }
        self.player_tuned();
    }

    /// The mouse with the speed's button held: `up` lets it go.
    fn boost_moved(&mut self, x: f32, up: bool, cx: &mut Context<Self>) {
        let drops = &mut self.player.bar.drops;
        let Some(hold) = &mut drops.hold else {
            return;
        };
        let moved = (x - std::mem::replace(&mut hold.x, x)) / lg(BOOST_DRAG);
        let (boosted, kind) = (hold.speed.is_some(), hold.kind);
        if up {
            drops.hold = None;
            if boosted {
                self.boost(kind, None);
            }
        } else if let Some(speed) = &mut hold.speed {
            *speed = (*speed + f64::from(moved)).clamp(tdr_audio::SPEED_MIN, tdr_audio::SPEED_MAX);
            let speed = *speed;
            self.boost(kind, Some(speed));
        }
        cx.notify();
    }

    pub(super) fn speed_clicked(&mut self, kind: Kind, cx: &mut Context<Self>) {
        cx.notify();
        if std::mem::take(&mut self.player.bar.drops.held) {
            return;
        }
        settings::toggle_speed(kind);
        self.player_tuned();
    }

    /// What is open, over the window.
    pub(in crate::ui) fn render_player_drops(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let drops = &self.player.bar.drops;
        let closing = drops.closing.as_ref().map(|(w, f)| (*w, f.value(), false));
        let open = (drops.open.as_ref()).map(|o| (o.which, o.fade.value(), true));
        let mut out: Vec<AnyElement> = [closing, open]
            .into_iter()
            .flatten()
            .filter_map(|(which, opacity, live)| self.render_drop(which, opacity, live, window, cx))
            .collect();
        if self.player.bar.drops.hold.is_some() {
            out.push(self.hold_zone());
        }
        out
    }

    /// Follows the mouse while the speed's button is held.
    fn hold_zone(&self) -> AnyElement {
        let me = self.me.clone();
        gpui::canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let view = me.clone();
                window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Capture {
                        let x = f32::from(e.position.x);
                        let _ = view.update(cx, |this, cx| this.boost_moved(x, false, cx));
                    }
                });
                window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Capture {
                        let x = f32::from(e.position.x);
                        let _ = me.update(cx, |this, cx| this.boost_moved(x, true, cx));
                    }
                });
            },
        )
        .absolute()
        .into_any_element()
    }

    fn render_drop(
        &self,
        which: Drop,
        opacity: f32,
        live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette();
        let drops = &self.player.bar.drops;
        let button = drops.places[which.index()].get();
        let (left, top) = (f32::from(button.left()), f32::from(button.top()));
        // Under a button its right edges meet (`al_topright`).
        let menu_at = |w: f32| {
            (
                f32::from(button.right()) + lg(MENU_SHIFT.0) - w,
                top + lg(BUTTON_HEIGHT) + lg(MENU_SHIFT.1),
            )
        };
        let ((x, y), (w, h), content) = match which {
            Drop::Volume(_) => {
                // It hangs from the bar: over its lowest part as well.
                let above = lg(HEIGHT) - lg(BUTTON_HEIGHT);
                let w = lg(VOLUME.0);
                let x = left + ((f32::from(button.size.width) - w) / 2.).round();
                let content = div()
                    .pt(gpui::px(above))
                    .child(self.volume_slider())
                    .into_any_element();
                let at = (x, top + lg(BUTTON_HEIGHT));
                (at, (w, lg(VOLUME.1) + above), content)
            }
            Drop::Order => {
                let (size, content) = self.order_menu(window, cx);
                (menu_at(size.0), size, content)
            }
            Drop::Speed(kind) => {
                let (size, content) = self.speed_menu(kind, window, cx);
                (menu_at(size.0), size, content)
            }
            Drop::List => self.render_song_list(window, cx)?,
        };
        let hangs = matches!(which, Drop::Volume(_) | Drop::List);
        Some(
            div()
                .id(("player-drop", which.index()))
                .absolute()
                .left(gpui::px(x))
                .top(gpui::px(y))
                .w(gpui::px(w))
                .h(gpui::px(h))
                .opacity(opacity)
                .rounded_b(px(RADIUS))
                .when(!hangs, |d| d.rounded_t(px(RADIUS)))
                .bg(c(p.menu_bg))
                .shadow(box_shadow())
                .when(live, |d| {
                    d.occlude()
                        .on_hover(cx.listener(|this, over: &bool, _, cx| {
                            this.player.bar.drops.over_drop = *over;
                            this.player.bar.drops.from_drop = true;
                            cx.notify();
                        }))
                })
                .when(matches!(which, Drop::Volume(_)), |d| {
                    d.on_scroll_wheel(cx.listener(|this, e, window, cx| {
                        this.volume_wheel(e, window, cx);
                    }))
                })
                .child(content)
                .into_any_element(),
        )
    }

    fn volume_slider(&self) -> AnyElement {
        let p = self.palette();
        let (w, h) = (lg(VOLUME.0), lg(VOLUME.1));
        let (line, seek) = (lg(VOLUME_LINE), lg(SEEK));
        let skip = ((w - seek) / 2.).floor();
        // The middle of the knob, from below.
        let at = skip + seek / 2. + (h - 2. * skip - seek) * settings::volume();
        let bar = |bottom: f32, high: f32, color| {
            div()
                .absolute()
                .left(gpui::px(((w - line) / 2.).round()))
                .w(gpui::px(line))
                .bottom(gpui::px(bottom))
                .h(gpui::px(high.max(0.)))
                .rounded(gpui::px(line / 2.))
                .bg(c(color))
        };
        div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .child(bar(skip, h - 2. * skip, p.media_player_inactive_fg))
            .child(bar(skip, at - skip, p.media_player_active_fg))
            .child(
                div()
                    .absolute()
                    .left(gpui::px(skip))
                    .bottom(gpui::px(at - seek / 2.))
                    .size(gpui::px(seek))
                    .rounded_full()
                    .bg(c(p.media_player_active_fg)),
            )
            .child(self.drag_zone(Held::Volume))
            .into_any_element()
    }

    fn order_menu(&self, window: &Window, cx: &mut Context<Self>) -> ((f32, f32), AnyElement) {
        let p = self.palette();
        let rows = [
            (Order::Reverse, "Reverse order", Icon::PlayerOrder),
            (Order::Shuffle, "Shuffle", Icon::PlayerShuffle),
        ];
        let [pl, pt, pr, pb] = ORDER_PADDING.map(lg);
        let font = scale::font(ORDER_FONT);
        let text = |label| text_width(window, label, ORDER_FONT, FontWeight::NORMAL).ceil();
        let w = pl + pr + rows.iter().map(|r| text(r.1)).fold(0., f32::max);
        let row_h = pt + font.height + pb;
        let chosen = settings::rules(Kind::Song).order;
        let list = rows.into_iter().map(|(order, label, glyph)| {
            let fg = if order == chosen {
                p.window_active_text_fg
            } else {
                p.window_fg
            };
            div()
                .id(label)
                .relative()
                .w(gpui::px(w))
                .h(gpui::px(row_h))
                .cursor_pointer()
                .hover(|s| s.bg(c(p.window_bg_over)))
                .child(
                    div()
                        .absolute()
                        .left(px(ORDER_ICON.0))
                        .top(px(ORDER_ICON.1))
                        .child(icon(glyph, fg, window)),
                )
                .child(
                    div()
                        .absolute()
                        .left(gpui::px(pl))
                        .top(gpui::px(pt))
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .whitespace_nowrap()
                        .text_color(c(fg))
                        .child(label),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    settings::toggle_order(order);
                    this.player.bar.drops.close();
                    this.player.bar.drops.over_button = None;
                    this.ask_more(Kind::Song);
                    cx.notify();
                }))
        });
        let margin = lg(MENU_MARGIN);
        let content = div().py(gpui::px(margin)).children(list);
        ((w, 2. * row_h + 2. * margin), content.into_any_element())
    }

    fn speed_menu(
        &self,
        kind: Kind,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> ((f32, f32), AnyElement) {
        let p = self.palette();
        let now = (self.player.bar.drops.sliding).map_or(settings::speed(kind), |s| s.0);
        let [pl, pt, pr, pb] = SPEED_PADDING.map(lg);
        let font = scale::font(SPEED_FONT);
        let text = |label| text_width(window, label, SPEED_FONT, FontWeight::NORMAL).ceil();
        let rows_w = pl + pr + SPEEDS.iter().map(|s| text(s.1)).fold(0., f32::max);
        let [sl, st, sr, sb] = SLIDER_PADDING.map(lg);
        let w = rows_w.max(sl + lg(SLIDER_WIDTH) + sr);
        let row_h = pt + font.height + pb;

        // The slider with its value at the left.
        let slider_font = scale::font(SLIDER_FONT);
        let slider_h = st + font.height + sb;
        let slider_w = w - sl - sr;
        self.player.bar.drops.slider_w.set(slider_w);
        let (min, max) = (tdr_audio::SPEED_MIN, tdr_audio::SPEED_MAX);
        let part = ((now - min) / (max - min)).clamp(0., 1.) as f32;
        let line = lg(SLIDER_LINE);
        let played = line + (slider_w - line) * part;
        let bar = |w: f32, color| {
            div()
                .absolute()
                .left_0()
                .top(gpui::px(((font.height - line) / 2.).round()))
                .w(gpui::px(w))
                .h(gpui::px(line))
                .rounded(gpui::px(line / 2.))
                .bg(c(color))
        };
        let slider = div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(slider_h))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(gpui::px(pt))
                    .w(gpui::px(sl))
                    .flex()
                    .justify_center()
                    .text_size(slider_font.size)
                    .line_height(slider_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_fg))
                    .child(format!("{now:.1}x")),
            )
            .child(
                div()
                    .absolute()
                    .left(gpui::px(sl))
                    .top(gpui::px(st))
                    .w(gpui::px(slider_w))
                    .h(gpui::px(font.height))
                    .child(bar(slider_w, p.window_bg_over))
                    .child(bar(played, p.media_player_active_fg))
                    .child(self.drag_zone(Held::Speed)),
            );
        let separator = div()
            .py(px(SEPARATOR.0))
            .child(div().h(px(SEPARATOR.1)).bg(c(p.menu_separator_fg)));
        let separator_h = 2. * lg(SEPARATOR.0) + lg(SEPARATOR.1);

        let rows = SPEEDS.into_iter().map(|(speed, label, glyph)| {
            let chosen = settings::same_speed(speed, now);
            let active = p.media_player_active_fg;
            let (fg, glyph_fg) = if chosen {
                (active, active)
            } else {
                (p.window_fg, p.window_bold_fg)
            };
            div()
                .id(label)
                .relative()
                .w(gpui::px(w))
                .h(gpui::px(row_h))
                .when(!chosen, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(c(p.window_bg_over)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.take_speed(kind, speed);
                            this.player.bar.drops.close();
                            this.player.bar.drops.over_button = None;
                            cx.notify();
                        }))
                })
                .child(
                    div()
                        .absolute()
                        .left(px(SPEED_ICON.0))
                        .top(px(SPEED_ICON.1))
                        .child(icon(glyph, glyph_fg, window)),
                )
                .child(
                    div()
                        .absolute()
                        .left(gpui::px(pl))
                        .top(gpui::px(pt))
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .whitespace_nowrap()
                        .text_color(c(fg))
                        .child(label),
                )
                .when(chosen, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .right(px(CHECK_SKIP))
                            .h_full()
                            .flex()
                            .items_center()
                            .child(icon(Icon::PlayerCheck, active, window)),
                    )
                })
        });
        let margin = lg(MENU_MARGIN);
        let content = div()
            .py(gpui::px(margin))
            .child(slider)
            .child(separator)
            .children(rows);
        let h = 2. * margin + slider_h + separator_h + SPEEDS.len() as f32 * row_h;
        ((w, h), content.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slider_sticks_to_usual_speeds() {
        assert_eq!(slider_speed(0.), 0.5);
        assert_eq!(slider_speed(1.), 2.5);
        // 1.04 and 1.67.
        assert_eq!(slider_speed(0.27), 1.);
        assert_eq!(slider_speed(0.585), 1.7);
        assert_eq!(slider_speed(0.4), 1.3);
    }
}
