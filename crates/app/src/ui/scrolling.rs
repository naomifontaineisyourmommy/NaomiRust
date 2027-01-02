//! Scrollbars, dragged things and animated scrolling of the lists.

use super::*;

/// An animated scroll (`_scrollToAnimation`).
pub(super) struct ScrollAnim {
    pub(super) area: Area,
    pub(super) from: f32,
    pub(super) to: f32,
    pub(super) start: Instant,
    pub(super) ease_out: bool,
    /// Bound for the list's end: the end moves while rows get measured (their
    /// heights were estimates), so the animation follows it and sticks there.
    pub(super) to_end: bool,
}

/// The column edge being dragged: where it started.
pub(super) struct ColumnDrag {
    pub(super) start_mouse_x: Pixels,
    pub(super) start_width: f32,
}

/// Scrollbar drag in progress: where it started.
/// Unlike tdesktop, where the thumb moves by the mouse's movement (so once more
/// history loads and the thumb shrinks away, it can't be dragged further), the thumb
/// stays under the mouse: the grabbed point follows it, also when the list grows.
pub(super) struct ScrollDrag {
    /// Where in the thumb it was grabbed.
    pub(super) grab: f32,
    /// The mouse's last position (window coordinates).
    pub(super) mouse_y: Pixels,
    /// The scrollable height the position was last applied for.
    pub(super) applied_max: f32,
}

/// `ScrollArea::duration`: the scrollbar fades and its hover highlights.
pub(super) const SCROLL_FADE: Duration = Duration::from_millis(150);

/// `historyScrollDateHideTimeout`, `historyDateFadeDuration`.
pub(super) const SCROLL_DATE_HIDE_AFTER: Duration = Duration::from_millis(1000);

pub(super) const SCROLL_DATE_FADE: Duration = Duration::from_millis(200);

/// One overlay scrollbar, as lib_ui's `ScrollBar`: hidden until the mouse enters its
/// area or the area scrolls, then hidden again a second later (at once when the mouse
/// leaves the area), never while the mouse is over the bar; every change fades.
pub(super) struct Scrollbar {
    /// Shown (1) or hidden (0); `_a_opacity`.
    pub(super) opacity: Fade,
    /// When the hide timer fires (`_hideTimer`), and its interval (`_hideIn`).
    pub(super) hide_at: Option<Instant>,
    pub(super) hide_in: Duration,
    /// The mouse is over the bar's strip (`_over`), over the thumb (`_overbar`).
    pub(super) over: bool,
    pub(super) over_bar: bool,
    pub(super) over_fade: Fade,
    pub(super) bar_fade: Fade,
    /// The list last scrolled (the floating date goes with it).
    pub(super) last_scroll: Option<Instant>,
    pub(super) drag: Option<ScrollDrag>,
}

impl Default for Scrollbar {
    fn default() -> Self {
        Self {
            opacity: Fade::new(0., SCROLL_FADE),
            hide_at: None,
            hide_in: SCROLL_HIDE_AFTER,
            over: false,
            over_bar: false,
            over_fade: Fade::new(0., SCROLL_FADE),
            bar_fade: Fade::new(0., SCROLL_FADE),
            last_scroll: None,
            drag: None,
        }
    }
}

impl Scrollbar {
    pub(super) fn hiding(&self) -> bool {
        self.opacity.to == 0.
    }

    /// `ScrollBar::hideTimeout`: show now (unless `dt` is zero) and hide after `dt`.
    pub(super) fn hide_timeout(&mut self, dt: Duration) {
        if self.hiding() && !dt.is_zero() {
            self.opacity.set(1.);
        }
        self.hide_in = dt;
        if self.drag.is_none() {
            self.hide_at = Some(Instant::now() + dt);
        }
    }

    /// Fires the hide timer; true while something still animates or waits.
    pub(super) fn tick(&mut self) -> bool {
        if let Some(at) = self.hide_at
            && Instant::now() >= at
        {
            self.hide_at = None;
            if !self.over && self.drag.is_none() {
                self.opacity.set(0.);
            }
        }
        let moving = self.drag.is_some();
        self.over_fade
            .set(if self.over || moving { 1. } else { 0. });
        self.bar_fade
            .set(if self.over_bar || moving { 1. } else { 0. });
        self.opacity.animating() || self.over_fade.animating() || self.bar_fade.animating()
    }

    /// `setOver`: the mouse entered or left the bar's strip.
    pub(super) fn set_over(&mut self, over: bool) {
        if self.over == over {
            return;
        }
        self.over = over;
        if over {
            self.hide_at = None;
            if self.hiding() {
                self.opacity.set(1.);
            }
        } else {
            self.over_bar = false;
            if !self.hiding() && self.drag.is_none() {
                self.hide_at = Some(Instant::now() + self.hide_in);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Area {
    History,
    Dialogs,
    /// Settings (the layer or the section): every scrolled box of this kind.
    Settings,
    /// The emoji panel's list.
    Emoji,
    /// The emoji statuses' list.
    Status,
    /// The search over the chat list.
    Search,
    /// The chats of "Share to".
    Share,
    /// The profile in the third column.
    Info,
}

impl Area {
    /// The scrollbar's (width, corner radius).
    pub(super) fn bar_style(self) -> (f32, f32) {
        match self {
            Area::History => (12., 3.),
            // The emoji panel's too: tdesktop's `emojiScroll` (7 px, a 3 px bar)
            // is too thin to grab (docs/ARCHITECTURE.md).
            Area::Dialogs
            | Area::Settings
            | Area::Emoji
            | Area::Status
            | Area::Search
            | Area::Share
            | Area::Info => (10., 2.),
        }
    }
}

impl MainView {
    pub(super) fn dragging(&self) -> bool {
        self.layers.apple.borrow().dragged()
            || self.column_drag.is_some()
            || self.pin_drag.is_some()
            || self.history_bar.drag.is_some()
            || self.dialogs_bar.drag.is_some()
            || self.settings_bar.drag.is_some()
            || self.emoji_bar.drag.is_some()
            || self.status_bar.drag.is_some()
            || self.search_bar.drag.is_some()
            || self.share_bar.drag.is_some()
            || self.info_bar.drag.is_some()
            || self.table_drag.is_some()
            || self.record.held()
            || self.scale_held()
    }

    /// The mouse moved while something is dragged: wherever it is, like Qt's mouse grab
    /// in tdesktop.
    pub(super) fn drag_moved(
        &mut self,
        e: &gpui::MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if e.pressed_button.is_none() {
            // Released outside the window: no mouse up came.
            self.drag_ended(window, cx);
            return;
        }
        if self.pin_drag.is_some() {
            self.update_pin_drag(f32::from(e.position.y), cx);
        }
        self.apple_moved(e.position, cx);
        if let Some(drag) = &self.column_drag {
            let width = drag.start_width + f32::from(e.position.x - drag.start_mouse_x);
            // The width the column is shown in: without the folders (`MainWidget`).
            let body = f32::from(window.viewport_size().width) - self.filters_width();
            self.columns.drag_to(width, self.selected.is_none(), body);
            cx.notify();
        }
        self.drag_scrollbar(Area::History, e.position.y, cx);
        self.drag_scrollbar(Area::Dialogs, e.position.y, cx);
        self.drag_scrollbar(Area::Settings, e.position.y, cx);
        self.drag_scrollbar(Area::Search, e.position.y, cx);
        self.drag_scrollbar(Area::Share, e.position.y, cx);
        self.drag_scrollbar(Area::Info, e.position.y, cx);
        self.drag_scrollbar(Area::Emoji, e.position.y, cx);
        self.drag_scrollbar(Area::Status, e.position.y, cx);
        self.table_drag_moved(f32::from(e.position.x), cx);
        self.record_mouse_moved(e.position, cx);
        self.scale_moved(e.position.x, false, window, cx);
    }

    pub(super) fn drag_ended(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.table_drag = None;
        self.row_press = None;
        self.apple_released(cx);
        self.finish_pin_drag(cx);
        if self.column_drag.take().is_some() {
            let body = f32::from(window.viewport_size().width) - self.filters_width();
            self.columns.drag_finished(self.selected.is_none(), body);
            if let Some(path) = &self.columns_path {
                self.columns.save(path);
            }
            cx.notify();
        }
        self.end_drag(Area::History, cx);
        self.end_drag(Area::Dialogs, cx);
        self.end_drag(Area::Settings, cx);
        self.end_drag(Area::Search, cx);
        self.end_drag(Area::Share, cx);
        self.end_drag(Area::Info, cx);
        self.end_drag(Area::Emoji, cx);
        self.end_drag(Area::Status, cx);
        self.record_released(cx);
        self.scale_released(window, cx);
    }

    /// Scrolls `area` to `to` the way tdesktop does: from at most one screen away, in
    /// `slideDuration` (a longer way jumps first).
    pub(super) fn start_scroll_anim(&mut self, area: Area, to: f32) {
        let (viewport, max, offset) = self.scroll_metrics(area);
        let to_end = to >= max;
        let to = to.clamp(0., max.max(0.));
        let mut from = offset;
        let mut ease_out = false;
        if (to - from).abs() > viewport {
            from = if to > from {
                to - viewport
            } else {
                to + viewport
            };
            self.set_scroll(area, from);
            // The chat ends a jump with easeOutCubic, the chat list keeps sineInOut.
            ease_out = area == Area::History;
        }
        self.scroll_anim = Some(ScrollAnim {
            area,
            from,
            to,
            start: Instant::now(),
            ease_out,
            to_end,
        });
    }

    /// One frame of the scroll animation.
    pub(super) fn tick_scroll_anim(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(a) = &self.scroll_anim else { return };
        let t = (a.start.elapsed().as_secs_f32() / SLIDE_DURATION.as_secs_f32()).min(1.);
        let eased = if a.ease_out {
            ease_out_cubic(t)
        } else {
            sine_in_out(t)
        };
        let (area, to_end) = (a.area, a.to_end);
        let to = if to_end {
            self.scroll_metrics(area).1.max(a.to)
        } else {
            a.to
        };
        self.set_scroll(area, a.from + (to - a.from) * eased);
        self.bar_mut(area).last_scroll = Some(Instant::now());
        if t < 1. {
            window.request_animation_frame();
            return;
        }
        self.scroll_anim = None;
        if area == Area::History {
            let (_, max, _) = self.scroll_metrics(area);
            if (to_end || to >= max - 1.) && !self.messages.is_empty() {
                self.stick_to_bottom = true;
                // Past the last item: the bottom-aligned list follows its real
                // end whatever heights its items turn out to have (revealing
                // the last item used its estimated height and stopped short).
                self.messages_state.scroll_to(ListOffset {
                    item_ix: self.messages.len(),
                    offset_in_item: px(0.),
                });
                self.mark_read(self.messages.len());
            }
        }
        self.scrolled(area, cx);
    }

    /// The user scrolled `area` by hand: an animation there stops.
    pub(super) fn stop_scroll_anim(&mut self, area: Area) {
        if self.scroll_anim.as_ref().is_some_and(|a| a.area == area) {
            self.scroll_anim = None;
        }
        if area == Area::History {
            self.item_scroll = None;
        }
    }

    /// While dragging: one layer over the whole window takes the mouse (no hover effects
    /// underneath, the drag cursor everywhere), and window-level listeners follow the
    /// mouse even outside it.
    pub(super) fn render_drag_capture(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !self.dragging() {
            return None;
        }

        let view = cx.entity().downgrade();
        let cursor = if self.column_drag.is_some() {
            gpui::CursorStyle::ResizeLeftRight
        } else {
            gpui::CursorStyle::Arrow
        };
        Some(
            div()
                .id("drag-capture")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .cursor(cursor)
                .child(
                    canvas(
                        |_, _, _| {},
                        move |_, _, window, _| {
                            let moved = view.clone();
                            window.on_mouse_event(
                                move |e: &gpui::MouseMoveEvent, phase, window, cx| {
                                    if phase == gpui::DispatchPhase::Capture {
                                        let _ = moved
                                            .update(cx, |this, cx| this.drag_moved(e, window, cx));
                                    }
                                },
                            );
                            let released = view.clone();
                            window.on_mouse_event(
                                move |e: &gpui::MouseUpEvent, phase, window, cx| {
                                    if phase == gpui::DispatchPhase::Capture
                                        && matches!(
                                            e.button,
                                            MouseButton::Left | MouseButton::Right
                                        )
                                    {
                                        let _ = released
                                            .update(cx, |this, cx| this.drag_ended(window, cx));
                                    }
                                },
                            );
                        },
                    )
                    .size_full(),
                ),
        )
    }

    pub(super) fn bar_mut(&mut self, area: Area) -> &mut Scrollbar {
        match area {
            Area::History => &mut self.history_bar,
            Area::Dialogs => &mut self.dialogs_bar,
            Area::Settings => &mut self.settings_bar,
            Area::Emoji => &mut self.emoji_bar,
            Area::Status => &mut self.status_bar,
            Area::Search => &mut self.search_bar,
            Area::Share => &mut self.share_bar,
            Area::Info => &mut self.info_bar,
        }
    }

    pub(super) fn bar(&self, area: Area) -> &Scrollbar {
        match area {
            Area::History => &self.history_bar,
            Area::Dialogs => &self.dialogs_bar,
            Area::Settings => &self.settings_bar,
            Area::Emoji => &self.emoji_bar,
            Area::Status => &self.status_bar,
            Area::Search => &self.search_bar,
            Area::Share => &self.share_bar,
            Area::Info => &self.info_bar,
        }
    }

    /// A list scrolled: show its scrollbar (and the floating date) for a moment
    /// (`ScrollArea::scrolled` -> `hideTimeout(st.hiding)`).
    pub(super) fn scrolled(&mut self, area: Area, cx: &mut Context<Self>) {
        let bar = self.bar_mut(area);
        bar.last_scroll = Some(Instant::now());
        bar.hide_timeout(SCROLL_HIDE_AFTER);
        cx.notify();
        Self::wake_after(SCROLL_HIDE_AFTER, cx);
    }

    /// The mouse entered or left a list (`ScrollArea::enterEventHook/leaveEventHook`):
    /// its scrollbar shows for a second, or hides at once.
    pub(super) fn area_hovered(&mut self, area: Area, hovered: bool, cx: &mut Context<Self>) {
        let bar = self.bar_mut(area);
        if hovered {
            bar.hide_timeout(SCROLL_HIDE_AFTER);
            Self::wake_after(SCROLL_HIDE_AFTER, cx);
        } else if bar.drag.is_none() {
            bar.hide_timeout(Duration::ZERO);
        }
        cx.notify();
    }

    /// A render after `delay` (timers are checked while rendering).
    pub(super) fn wake_after(delay: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(delay + Duration::from_millis(20))
                .await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// Viewport height, scrollable height and offset of a list (the history counts
    /// loaded messages only, as in tdesktop).
    pub(super) fn scroll_metrics(&self, area: Area) -> (f32, f32, f32) {
        if let Some(polls) = self.polls_of(area) {
            let (viewport, max, offset) = polls.metrics();
            return (viewport, max, offset.clamp(0., max.max(0.)));
        }
        let (viewport, max, offset) = match area {
            Area::History => (
                f32::from(self.messages_state.viewport_bounds().size.height),
                f32::from(self.messages_state.max_offset_for_scrollbar().height),
                -f32::from(self.messages_state.scroll_px_offset_for_scrollbar().y),
            ),
            Area::Dialogs => {
                let base = &self.dialogs_scroll;
                (
                    f32::from(base.bounds().size.height),
                    f32::from(base.max_offset().height),
                    -f32::from(base.offset().y),
                )
            }
            Area::Settings => {
                let s = &self.layers.settings_scroll;
                (
                    f32::from(s.bounds().size.height),
                    f32::from(s.max_offset().height),
                    -f32::from(s.offset().y),
                )
            }
            Area::Share => {
                // Of the community's box, when it is open.
                let s = match &self.share_box {
                    Some(b) => b.scroll.0.borrow().base_handle.clone(),
                    None => self.box_scroll().clone(),
                };
                (
                    f32::from(s.bounds().size.height),
                    f32::from(s.max_offset().height),
                    -f32::from(s.offset().y),
                )
            }
            Area::Info => {
                let s = self.info.side_scroll();
                (
                    f32::from(s.bounds().size.height),
                    f32::from(s.max_offset().height),
                    -f32::from(s.offset().y),
                )
            }
            Area::Search => {
                let s = self.search_scroll();
                (
                    f32::from(s.bounds().size.height),
                    f32::from(s.max_offset().height),
                    -f32::from(s.offset().y),
                )
            }
            Area::Emoji | Area::Status => {
                let s = if area == Area::Emoji {
                    self.panel_scroll()
                } else {
                    &self.status.scroll
                };
                (
                    f32::from(s.bounds().size.height),
                    f32::from(s.max_offset().height),
                    -f32::from(s.offset().y),
                )
            }
        };
        (viewport, max, offset.clamp(0., max.max(0.)))
    }

    pub(super) fn set_scroll(&mut self, area: Area, target: f32) {
        if let Some(polls) = self.polls_of(area) {
            polls
                .list
                .set_offset_from_scrollbar(point(px(0.), px(-target)));
            return;
        }
        match area {
            Area::History => {
                self.messages_state
                    .set_offset_from_scrollbar(point(px(0.), px(-target)));
            }
            Area::Dialogs => {
                self.dialogs_scroll.set_offset(point(px(0.), px(-target)));
            }
            Area::Info => {
                let scroll = self.info.side_scroll();
                scroll.set_offset(point(px(0.), px(-target)));
            }
            Area::Search => {
                self.search_scroll().set_offset(point(px(0.), px(-target)));
            }
            Area::Share => {
                if let Some(b) = &self.share_box {
                    let base = b.scroll.0.borrow().base_handle.clone();
                    base.set_offset(point(px(0.), px(-target)));
                } else {
                    let scroll = self.box_scroll();
                    scroll.set_offset(point(px(0.), px(-target)));
                }
            }
            Area::Emoji => {
                self.panel_scroll().set_offset(point(px(0.), px(-target)));
            }
            Area::Status => self.status.scroll.set_offset(point(px(0.), px(-target))),
            Area::Settings => {
                self.layers
                    .settings_scroll
                    .set_offset(point(px(0.), px(-target)));
            }
        }
    }

    /// The list of the box on top that scrolls: a gift's traits, a community.
    pub(super) fn box_scroll(&self) -> &gpui::ScrollHandle {
        match self.layers.current() {
            Some(layers::LayerBox::Gift(GiftLayer::Traits)) => self.info.traits_scroll(),
            _ => &self.layers.community_scroll,
        }
    }

    /// An overlay scrollbar (`historyScroll` in the chat, the default `ScrollArea` style
    /// in the chat list): shown while scrolling and on hover.
    pub(super) fn render_scrollbar(
        &self,
        area: Area,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let p = self.palette();
        let (viewport, max, offset) = self.scroll_metrics(area);
        if max <= 1. || viewport <= 0. {
            return None;
        }
        let bar_state = self.bar(area);
        let opacity = bar_state.opacity.value();
        let (bg, bg_over, bar_bg, bar_bg_over) = match area {
            Area::History => (
                p.history_scroll_bg,
                p.history_scroll_bg_over,
                p.history_scroll_bar_bg,
                p.history_scroll_bar_bg_over,
            ),
            Area::Dialogs
            | Area::Settings
            | Area::Emoji
            | Area::Status
            | Area::Search
            | Area::Share
            | Area::Info => (
                p.scroll_bg,
                p.scroll_bg_over,
                p.scroll_bar_bg,
                p.scroll_bar_bg_over,
            ),
        };
        let track_color = mix(c(bg), c(bg_over), bar_state.over_fade.value(), opacity);
        let bar_color = mix(
            c(bar_bg),
            c(bar_bg_over),
            bar_state.bar_fade.value(),
            opacity,
        );
        // Each style size converted on its own, as tdesktop does: at 125 % the chat
        // list's bar is 12 - 2 * 4 = 4 px wide, not (10 - 6) * 1.25 = 5.
        let (width, round) = area.bar_style();
        let delta = lg(SCROLL_DELTA);
        let track = viewport - 2. * delta;
        let bar = (track * viewport / (viewport + max)).max(lg(SCROLL_MIN_BAR));
        let bar_top = delta + (track - bar) * (offset / max);
        let id = match area {
            Area::History => "history-scroll",
            Area::Dialogs => "dialogs-scroll",
            Area::Settings => "settings-scrollbar",
            Area::Emoji => "emoji-scrollbar",
            Area::Status => "status-scrollbar",
            Area::Search => "search-scrollbar",
            Area::Share => "share-scrollbar",
            Area::Info => "info-scrollbar",
        };
        Some(
            div()
                .id(id)
                .absolute()
                .top_0()
                .right_0()
                .w(px(width))
                .h_full()
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    this.bar_mut(area).set_over(*hovered);
                    let delay = this.bar(area).hide_in;
                    Self::wake_after(delay, cx);
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                        if matches!(area, Area::Search | Area::Share) {
                            // The field keeps the focus, else the search closes.
                            window.prevent_default();
                        }
                        let (_, bar, bar_top) = this.bar_geometry(area);
                        let local = f32::from(e.position.y) - this.area_top(area);
                        // On the thumb: hold it there; on the track: by its middle.
                        let grab = if (bar_top..=bar_top + bar).contains(&local) {
                            local - bar_top
                        } else {
                            bar / 2.
                        };
                        this.bar_mut(area).drag = Some(ScrollDrag {
                            grab,
                            mouse_y: e.position.y,
                            applied_max: -1.,
                        });
                        this.bar_mut(area).hide_at = None;
                        this.apply_scrollbar_drag(area);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .when(opacity > 0., |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(gpui::px(delta))
                            .left(gpui::px(delta))
                            .w(gpui::px(lg(width) - 2. * delta))
                            .h(gpui::px(track))
                            .rounded(px(round))
                            .bg(track_color),
                    )
                    .child(
                        div()
                            .id(match area {
                                Area::History => "history-scroll-bar",
                                Area::Dialogs => "dialogs-scroll-bar",
                                Area::Settings => "settings-scroll-bar",
                                Area::Emoji => "emoji-scroll-bar",
                                Area::Status => "status-scroll-bar",
                                Area::Search => "search-scroll-bar",
                                Area::Share => "share-scroll-bar",
                                Area::Info => "info-scroll-bar",
                            })
                            .absolute()
                            .top(gpui::px(bar_top))
                            .left(gpui::px(delta))
                            .w(gpui::px(lg(width) - 2. * delta))
                            .h(gpui::px(bar))
                            .rounded(px(round))
                            .bg(bar_color)
                            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                this.bar_mut(area).over_bar = *hovered;
                                cx.notify();
                            })),
                    )
                }),
        )
    }

    /// The list's top in window coordinates.
    pub(super) fn area_top(&self, area: Area) -> f32 {
        if let Some(polls) = self.polls_of(area) {
            return f32::from(polls.list.viewport_bounds().origin.y);
        }
        match area {
            Area::History => f32::from(self.messages_state.viewport_bounds().origin.y),
            Area::Dialogs => f32::from(self.dialogs_scroll.bounds().origin.y),
            Area::Settings => f32::from(self.layers.settings_scroll.bounds().origin.y),
            Area::Emoji => f32::from(self.panel_scroll().bounds().origin.y),
            Area::Status => f32::from(self.status.scroll.bounds().origin.y),
            Area::Search => f32::from(self.search_scroll().bounds().origin.y),
            Area::Info => f32::from(self.info.side_scroll().bounds().origin.y),
            Area::Share => f32::from(match &self.share_box {
                Some(b) => b.scroll.0.borrow().base_handle.bounds().origin.y,
                None => self.layers.community_scroll.bounds().origin.y,
            }),
        }
    }

    /// The scrollbar's track height, thumb height and thumb top (in the list).
    pub(super) fn bar_geometry(&self, area: Area) -> (f32, f32, f32) {
        let (viewport, max, offset) = self.scroll_metrics(area);
        let delta = lg(SCROLL_DELTA);
        let track = viewport - 2. * delta;
        let bar = (track * viewport / (viewport + max)).max(lg(SCROLL_MIN_BAR));
        let top = delta + (track - bar) * if max > 0. { offset / max } else { 0. };
        (track, bar, top)
    }

    pub(super) fn drag_scrollbar(&mut self, area: Area, mouse_y: Pixels, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.bar_mut(area).drag else {
            return;
        };
        drag.mouse_y = mouse_y;
        self.apply_scrollbar_drag(area);
        cx.notify();
    }

    /// Puts the grabbed point of the thumb under the mouse. Near the top of the chat
    /// older messages load (also while the mouse stands still: the next frames apply
    /// the position again as the list grows).
    pub(super) fn apply_scrollbar_drag(&mut self, area: Area) {
        let Some((grab, mouse_y)) = self.bar(area).drag.as_ref().map(|d| (d.grab, d.mouse_y))
        else {
            return;
        };
        let (_, max, _) = self.scroll_metrics(area);
        let (track, bar, _) = self.bar_geometry(area);
        let local = f32::from(mouse_y) - self.area_top(area);
        let movable = (track - bar).max(1.);
        let share = ((local - grab - lg(SCROLL_DELTA)) / movable).clamp(0., 1.);
        let target = share * max;
        self.set_scroll(area, target);
        if let Some(drag) = &mut self.bar_mut(area).drag {
            drag.applied_max = max;
        }
        if area == Area::History {
            self.stick_to_bottom = target >= max - 1.;
            if self.messages_state.logical_scroll_top().item_ix <= LOAD_OLDER_THRESHOLD {
                self.load_older();
            }
        }
        self.bar_mut(area).last_scroll = Some(Instant::now());
    }

    pub(super) fn end_drag(&mut self, area: Area, cx: &mut Context<Self>) {
        if self.bar_mut(area).drag.take().is_some() {
            let bar = self.bar_mut(area);
            if !bar.over {
                bar.hide_at = Some(Instant::now() + bar.hide_in);
                let delay = bar.hide_in;
                Self::wake_after(delay, cx);
            }
            cx.notify();
        }
    }
}
