//! Pinned messages: the bar over the history (`HistoryView::PinnedBar` on
//! `Ui::MessageBar`, which one it shows as `PinnedTracker` with
//! `HistoryWidget::updatePinnedViewer`), pinning and unpinning
//! (`PinMessageBox`).

use crate::ui::MessageLayer;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, canvas, div,
};
use tdr_data::describe::PeerKind;
use tdr_data::tdr_storage::PeerKey;

use super::layers::LayerBox;
use super::{Area, MainView, c};
use crate::bridge::{Command, DialogItem, PinnedItem};
use crate::icons::Icon;
use crate::one_line::one_line;
use crate::scale::{self, lg, px};

/// `historyReplyHeight`, `msgReplyBarSkip`, `msgReplyBarPos`, `msgReplyBarSize`,
/// `msgReplyPadding` (top, right), `historyReplyPreview`.
const BAR_HEIGHT: f32 = 49.;
const BAR_SKIP: f32 = 10.;
const BAR_POS: (f32, f32) = (1., 0.);
const BAR_SIZE: (f32, f32) = (2., 36.);
const PADDING_TOP: f32 = 6.;
const PADDING_RIGHT: f32 = 11.;
const PREVIEW: f32 = 32.;
/// `historyReplyCancel`: the button at the right.
const BUTTON: f32 = 49.;
/// `defaultMessageBar.duration`.
const SWITCH: Duration = Duration::from_millis(160);

/// An animated scroll to a message (`animatedScrollToItem`): the view's top
/// against the message's top goes from `from_delta` past the place where the
/// message is in the middle to that place.
pub(super) struct ItemScroll {
    pub id: i32,
    pub from_delta: f32,
    /// `None` for a frame while a far message is laid out first.
    pub start: Option<Instant>,
    /// After a jump the end eases out (`easeOutCubic`), else `sineInOut`.
    pub ease_out: bool,
}

/// The pinned messages of a chat (oldest first) and which one the bar shows.
pub(super) struct Pinned {
    pub list: Vec<PinnedItem>,
    /// `lessThanId`: the message at the view's bottom edge, plus one.
    pub around: i32,
    /// `_pinnedClickedId`: the bar was clicked on it (it then shows the one
    /// pinned before) until the view is scrolled past it or down.
    pub clicked: Option<i32>,
    /// The index shown, and the switch from the one before (`tweenTo`).
    pub shown: usize,
    pub anim: Option<(usize, Instant)>,
}

impl Pinned {
    /// `PinnedTracker::trackAround(min(lessThanId, lastClickedId))`: the
    /// newest pinned before that, else the oldest; after a click on the
    /// oldest, the newest again.
    fn index(&self) -> usize {
        let n = self.list.len();
        if n == 0 {
            return 0;
        }
        if let Some(clicked) = self.clicked
            && self.list[0].id >= clicked
        {
            return n - 1;
        }
        let less = self.around.min(self.clicked.unwrap_or(i32::MAX));
        self.list.iter().rposition(|m| m.id < less).unwrap_or(0)
    }

    fn retarget(&mut self) {
        let index = self.index();
        if index != self.shown {
            self.anim = Some((
                self.shown.min(self.list.len().saturating_sub(1)),
                Instant::now(),
            ));
            self.shown = index;
        }
    }

    /// The switch's progress, if it runs.
    fn progress(&self) -> Option<(usize, f32)> {
        let (from, start) = self.anim?;
        let t = start.elapsed().as_secs_f32() / SWITCH.as_secs_f32();
        (t < 1. && from < self.list.len()).then_some((from, t))
    }
}

impl MainView {
    pub(super) fn set_pinned(&mut self, peer: PeerKey, list: Vec<PinnedItem>) {
        let (around, clicked) = self
            .pinned
            .get(&peer)
            .map_or((i32::MAX, None), |s| (s.around, s.clicked));
        let mut state = Pinned {
            list,
            around,
            clicked,
            shown: 0,
            anim: None,
        };
        state.shown = state.index();
        self.pinned.insert(peer, state);
    }

    /// `updatePinnedViewer` with the message at the view's bottom edge
    /// (`findViewForPinnedTracking`); `scrolled_down`: the user scrolled
    /// down (`checkLastPinnedClickedIdReset`).
    pub(super) fn track_pinned(&mut self, less_than: i32, scrolled_down: bool) {
        let Some(peer) = self.selected else { return };
        let animating = self.scroll_anim.is_some() || self.item_scroll.is_some();
        let Some(state) = self.pinned.get_mut(&peer) else {
            return;
        };
        state.around = less_than;
        if let Some(clicked) = state.clicked
            && (scrolled_down || (less_than <= clicked && !animating))
        {
            state.clicked = None;
        }
        state.retarget();
    }

    /// The pinned bar's height when the open chat shows it.
    pub(super) fn pinned_bar_height(&self) -> f32 {
        let shown = self.thread.is_none()
            && self.selected.is_some_and(|peer| {
                self.pinned.get(&peer).is_some_and(|s| {
                    s.list
                        .last()
                        .is_some_and(|newest| self.pinned_hidden.get(&peer) != Some(&newest.id))
                })
            });
        if shown { BAR_HEIGHT } else { 0. }
    }

    /// We may pin in this chat (`PeerData::canPinMessages`): our own and private
    /// chats, the groups and channels we manage.
    pub(super) fn can_pin(chat: &DialogItem) -> bool {
        use tdr_data::describe::PeerKind as K;
        match chat.kind {
            K::User | K::Bot => true,
            K::Group | K::Channel => chat.rights.creator || chat.rights.admin,
        }
    }

    /// Shows a message of the open chat: an animated scroll to it when it
    /// is in the list (`animatedScrollToItem`, to its place for the
    /// highlight), else the chat opens around it.
    pub(super) fn show_message(
        &mut self,
        peer: PeerKey,
        id: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.messages.iter().position(|m| m.id == id) else {
            self.go_to_original(peer, Some(id), window, cx);
            return;
        };
        self.highlight = Some((id, Instant::now()));
        self.scroll_to_loaded(ix, cx);
    }

    /// The same to a loaded message, without the highlight.
    pub(super) fn scroll_to_loaded(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(id) = self.messages.get(ix).map(|m| m.id) else {
            return;
        };
        self.stick_to_bottom = false;
        self.stop_scroll_anim(Area::History);
        // Where the view's top is against the message's top now, and where
        // it goes (the message in the middle). Farther than a screen (or not
        // laid out: the messages between may not be measured) it jumps to a
        // screen away first (`animatedScrollToY`'s `maxAnimatedDelta`).
        let viewport = self.messages_state.viewport_bounds();
        let height = f32::from(viewport.size.height);
        let top_ix = self.messages_state.logical_scroll_top().item_ix;
        let near = self.messages_state.bounds_for_item(ix).and_then(|item| {
            let free = (height - f32::from(item.size.height)).max(0.);
            let now = f32::from(viewport.top() - item.top());
            let delta = now + free / 2.;
            (delta.abs() <= height).then_some(delta)
        });
        let (from_delta, ease_out) = match near {
            Some(delta) => (delta, false),
            None if ix < top_ix => (height, true),
            None => (-height, true),
        };
        self.item_scroll = Some(ItemScroll {
            id,
            from_delta,
            start: near.map(|_| Instant::now()),
            ease_out,
        });
        cx.notify();
    }

    /// One frame of [`ItemScroll`]: placed against the message itself each
    /// frame (`scrollToAnimationCallback` follows its item), so heights
    /// measured meanwhile never throw it off.
    pub(super) fn step_item_scroll(&mut self, window: &mut Window) {
        let Some(a) = self.item_scroll.as_mut() else {
            return;
        };
        let Some(ix) = self.messages.iter().position(|m| m.id == a.id) else {
            self.item_scroll = None;
            return;
        };
        window.request_animation_frame();
        let Some(start) = a.start else {
            // A far message: laid out first (with its neighbours), then the
            // animation runs from a screen away.
            self.messages_state.scroll_to(gpui::ListOffset {
                item_ix: ix,
                offset_in_item: gpui::px(0.),
            });
            a.start = Some(Instant::now());
            return;
        };
        let viewport = self.messages_state.viewport_bounds();
        let height = f32::from(viewport.size.height);
        let item_h = self
            .messages_state
            .bounds_for_item(ix)
            .map_or(0., |b| f32::from(b.size.height));
        let to = -((height - item_h).max(0.) / 2.);
        let t = (start.elapsed().as_secs_f32() / super::SLIDE_DURATION.as_secs_f32()).min(1.);
        let eased = if a.ease_out {
            super::ease_out_cubic(t)
        } else {
            super::sine_in_out(t)
        };
        let offset = to + a.from_delta * (1. - eased);
        self.messages_state.scroll_to(gpui::ListOffset {
            item_ix: ix,
            offset_in_item: gpui::px(0.),
        });
        self.messages_state.scroll_by(gpui::px(offset));
        if t >= 1. {
            self.item_scroll = None;
        }
    }

    /// `PinnedBar`: "Pinned message" (or "Previous message", "#N"), the
    /// message's line and picture, the bar of parts at the left; a click shows
    /// the message, and the bar the one pinned before it.
    pub(super) fn render_pinned_bar(
        &self,
        chat: &DialogItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let peer = chat.peer;
        let state = self.pinned.get(&peer)?;
        let count = state.list.len();
        let index = state.shown.min(count.checked_sub(1)?);
        let item = state.list.get(index)?.clone();
        // Hidden (the close button for those who can't unpin) until a newer pin.
        let newest = state.list.last().map(|m| m.id)?;
        if self.pinned_hidden.get(&peer) == Some(&newest) {
            return None;
        }
        let p = self.palette();
        let title_of = |index: usize| {
            if index + 1 >= count {
                "Pinned message".to_string()
            } else if count == 2 {
                "Previous message".to_string()
            } else {
                format!("Pinned message #{}", index + 1)
            }
        };
        let font = scale::font(13.);
        let progress = state.progress();
        if progress.is_some() {
            window.request_animation_frame();
        }
        let has_image = |m: &PinnedItem| m.image.is_some();
        let image_of = |m: &PinnedItem, shift: f32, opacity: f32| {
            m.image.as_ref().map(|image| {
                div()
                    .absolute()
                    .left(px(2. * BAR_SKIP))
                    .top(gpui::px(
                        ((lg(BAR_HEIGHT) - lg(PREVIEW)) / 2.).floor() + shift,
                    ))
                    .size(px(PREVIEW))
                    .opacity(opacity)
                    .child(self.reply_preview(image, window))
            })
        };
        let body_left =
            |m: &PinnedItem| 2. * BAR_SKIP + if has_image(m) { PREVIEW + BAR_SKIP } else { 0. };
        // `MessageBar::paint`: the old body slides out by `msgReplyBarSkip`
        // and fades, the new one comes from the other side.
        let body_of = |m: &PinnedItem, index: usize, shift: f32, opacity: f32| {
            div()
                .absolute()
                .left(px(body_left(m)))
                .right(px(PADDING_RIGHT))
                .top(gpui::px(lg(PADDING_TOP) + shift))
                .opacity(opacity)
                .text_size(font.size)
                .line_height(font.line_height())
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.window_active_text_fg))
                        .child(one_line(title_of(index))),
                )
                .child(
                    div().text_color(c(p.history_compose_area_fg)).child(
                        one_line(crate::bridge::without_objects(&m.text))
                            .colored_start(m.service, p.history_compose_area_fg_service),
                    ),
                )
        };
        let mut layers: Vec<AnyElement> = Vec::new();
        let bar_color = p.msg_in_reply_bar_color;
        let (bar_from, bar_t) = progress.unwrap_or((index, 1.));
        let bar_t = super::ease_out_cubic(bar_t);
        layers.push(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    paint_parts(bounds, count, (bar_from, index, bar_t), bar_color, window)
                },
            )
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .into_any_element(),
        );
        match progress {
            Some((from, t)) => {
                let full = lg(BAR_SKIP);
                // Newer (a higher index) comes from below, as tdesktop's
                // `RectPart::Top`.
                let up = index > from;
                let shift_to = if up {
                    full * (1. - t)
                } else {
                    -full * (1. - t)
                };
                let shift_from = if up { shift_to - full } else { shift_to + full };
                let old = &state.list[from];
                layers.extend(image_of(old, shift_from, 1. - t).map(|e| e.into_any_element()));
                layers.extend(image_of(&item, shift_to, t).map(|e| e.into_any_element()));
                layers.push(body_of(old, from, shift_from, 1. - t).into_any_element());
                layers.push(body_of(&item, index, shift_to, t).into_any_element());
            }
            None => {
                layers.extend(image_of(&item, 0., 1.).map(|e| e.into_any_element()));
                layers.push(body_of(&item, index, 0., 1.).into_any_element());
            }
        }
        let jump_to = item.id;
        let body = div()
            .id("pinned-bar")
            .relative()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_hidden()
            .cursor_pointer()
            .children(layers)
            .on_click(cx.listener(move |this, _, window, cx| {
                // `barClicks`: the message is shown, the bar goes on to the
                // one pinned before it.
                if let Some(state) = this.pinned.get_mut(&peer) {
                    state.clicked = Some(jump_to);
                    state.retarget();
                }
                this.show_message(peer, jump_to, window, cx);
            }));
        // `historyPinnedShowAll` with several (their list is not here yet:
        // it shows the newest), else the close button: unpin when we may,
        // else hide until a newer pin.
        let can_pin = Self::can_pin(chat);
        let (glyph, id) = if count > 1 {
            (Icon::PinnedShowAll, "pinned-all")
        } else {
            (Icon::BoxButtonClose, "pinned-close")
        };
        let button = self.icon_button(
            id,
            glyph,
            (BUTTON, BAR_HEIGHT),
            None,
            ((4., 4.), 40.),
            (p.history_reply_cancel_fg, p.history_reply_cancel_fg_over),
            window,
            cx,
            move |this, _, cx| {
                if count > 1 {
                    if let Some(state) = this.pinned.get_mut(&peer) {
                        state.clicked = None;
                        state.around = i32::MAX;
                        state.retarget();
                    }
                } else if can_pin {
                    this.show_pin_box(peer, jump_to, true);
                } else {
                    this.pinned_hidden.insert(peer, newest);
                }
                cx.notify();
            },
        );
        Some(
            div()
                .flex_none()
                .relative()
                .h(px(BAR_HEIGHT))
                .w_full()
                .flex()
                .bg(c(p.history_pinned_bg))
                .child(body)
                .child(button)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(gpui::px(lg(1.)))
                        .bg(c(p.shadow_fg)),
                )
                .into_any_element(),
        )
    }

    /// `PinMessageBox` / the unpin confirmation.
    /// Opens `PinMessageBox` (or the unpin confirmation) with its checkbox
    /// at its default: "Also pin for" off, "Notify all members" on.
    pub(super) fn show_pin_box(&mut self, peer: PeerKey, id: i32, unpin: bool) {
        self.pin_option = self
            .chat_item(peer)
            .is_some_and(|c| c.kind == PeerKind::Group);
        self.layers
            .show_layer(LayerBox::Message(MessageLayer::Pin { peer, id, unpin }));
    }

    /// `PinMessageBox`: older than the newest pin (`IsOldForPin`) it asks
    /// so; a private chat (not Saved Messages) offers "Also pin for", a
    /// group (pinning the newest) "Notify all members".
    pub(super) fn render_pin_box(
        &self,
        peer: PeerKey,
        id: i32,
        unpin: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(14.);
        let chat = self.chat_item(peer);
        let kind = chat.map(|c| c.kind);
        let group = kind == Some(PeerKind::Group);
        let old = self
            .pinned
            .get(&peer)
            .and_then(|s| s.list.iter().map(|i| i.id).max())
            .is_some_and(|top| id < top);
        let text = if unpin {
            "Would you like to unpin this message?"
        } else if old {
            "Do you want to pin an older message while leaving a more recent one pinned?"
        } else if group {
            "Pin this message in the group?"
        } else {
            "Would you like to pin this message?"
        };
        let option: Option<gpui::SharedString> = if unpin {
            None
        } else if matches!(kind, Some(PeerKind::User | PeerKind::Bot))
            && !chat.is_some_and(|c| c.is_saved)
        {
            let name = chat.map_or(String::new(), |c| {
                c.name.split_whitespace().next().unwrap_or("").to_string()
            });
            Some(format!("Also pin for {name}").into())
        } else if !old && group {
            Some("Notify all members".into())
        } else {
            None
        };
        let notify = option.as_ref().is_some_and(|_| group);
        let checked = self.pin_option;
        let body = div()
            .px(px(24.))
            .pt(px(24.))
            .pb(px(14.))
            .text_size(font.size)
            .line_height(px(22.))
            .text_color(c(p.box_text_fg))
            .child(text)
            .children(option.map(|label| {
                // `urlAuthCheckbox` under the text (`boxPadding` above).
                div().mt(px(10.)).ml(px(-22.)).child(
                    self.settings_checkbox("pin-option", label, checked, window, cx)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pin_option = !this.pin_option;
                            cx.notify();
                        })),
                )
            }));
        let has_option = !unpin && (notify || !group);
        let confirm = self.box_button(
            "pin-confirm",
            if unpin { "Unpin" } else { "Pin" },
            false,
            window,
            cx,
            move |this, _, cx| {
                this.layers.hide_layer();
                // Unchecked: `f_silent` in a group, `f_pm_oneside` in a
                // private chat.
                let off = has_option && !this.pin_option;
                let _ = this.commands.send(Command::Pin {
                    peer,
                    id,
                    unpin,
                    silent: off && group,
                    one_side: off && !group,
                });
                cx.notify();
            },
        );
        let cancel = self.box_button("pin-cancel", "Cancel", false, window, cx, |this, _, _| {
            this.layers.hide_layer();
        });
        self.box_frame(320., body, vec![confirm, cancel])
            .into_any_element()
    }
}

/// `MessageBar::countBarState`: the top of the part `index` and the bar's
/// scroll (four parts shown at most, the bar scrolling to the shown one).
fn bar_state(count: usize, index: usize) -> (f32, f32, f32) {
    let line = lg(BAR_SIZE.0);
    let height = lg(BAR_SIZE.1);
    let shown = count.min(4) as f32;
    let size = (height - (shown - 1.) * line) / shown;
    let full = count as f32 * size + (count as f32 - 1.) * line;
    let top_of = |i: usize| i as f32 * (size + line);
    let scroll = if count < 5 || index < 2 {
        0.
    } else if index >= count - 2 {
        full - height
    } else {
        top_of(index) - (height - size) / 2.
    };
    (top_of(index), scroll, size)
}

/// `MessageBar::paintLeftBar`: a part per pinned message, the shown one
/// solid and moving to its place while the bar switches, the rest a third as
/// opaque.
fn paint_parts(
    bounds: gpui::Bounds<gpui::Pixels>,
    count: usize,
    (from, to, t): (usize, usize, f32),
    color: tdr_theme::Color,
    window: &mut Window,
) {
    let line = lg(BAR_SIZE.0);
    let height = lg(BAR_SIZE.1);
    let count = count.max(1);
    let (from_top, from_scroll, size) = bar_state(count, from);
    let (to_top, to_scroll, _) = bar_state(count, to);
    let scroll = from_scroll + (to_scroll - from_scroll) * t;
    let active_top = from_top + (to_top - from_top) * t;
    let x = f32::from(bounds.left()) + lg(BAR_SKIP) + lg(BAR_POS.0);
    let y0 = f32::from(bounds.top()) + lg(PADDING_TOP) + lg(BAR_POS.1);
    let active = super::c(color);
    let mut inactive = active;
    inactive.a /= 3.;
    let mut quad = |top: f32, color: gpui::Rgba| {
        let top = top - scroll;
        let bottom = top + size;
        if bottom <= 0. || top >= height {
            return;
        }
        let (from, till) = (top.max(0.), bottom.min(height));
        window.paint_quad(
            gpui::fill(
                gpui::Bounds::new(
                    gpui::point(gpui::px(x), gpui::px(y0 + from)),
                    gpui::size(gpui::px(line), gpui::px(till - from)),
                ),
                color,
            )
            .corner_radii(gpui::px(line / 2.)),
        );
    };
    for i in 0..count {
        quad(i as f32 * (size + line), inactive);
    }
    quad(active_top, active);
}
