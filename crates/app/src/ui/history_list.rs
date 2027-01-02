//! The list of messages: what came into it, what is seen and read, its place.

use super::*;

/// A slide of new messages in (`Ui::ItemRevealAnimation`): how many at the
/// end, since when, their height.
pub(super) struct ItemReveal {
    /// The messages coming in, oldest first.
    pub(super) ids: Vec<i32>,
    pub(super) start: Option<Instant>,
    /// How much of them is shown.
    pub(super) shown: f32,
    /// Ours sent from the field: it follows the flight.
    pub(super) flight: bool,
}

/// `itemRevealDuration`; more messages at once just appear.
pub(super) const ITEM_REVEAL: std::time::Duration = std::time::Duration::from_millis(150);

pub(super) const ITEM_REVEAL_MAX: usize = 3;

impl MainView {
    /// A chat's message list: loads older messages near its top, newer ones (in a
    /// window around an older message) at its bottom.
    pub(super) fn new_messages_state(cx: &mut Context<Self>) -> ListState {
        let state = ListState::new(0, ListAlignment::Bottom, px(600.));
        let view = cx.entity().downgrade();
        state.set_scroll_handler(move |event, _window, cx| {
            let near_top = event.visible_range.start <= LOAD_OLDER_THRESHOLD;
            let at_bottom = event.visible_range.end >= event.count;
            // At the very end now (`visible_range` is of the position before
            // this scroll: from the bottom the first step up still "reaches"
            // the end, and an update then threw the chat back down).
            let at_end_now = !event.is_scrolled;
            let visible_end = event.visible_range.end;
            let view = view.clone();
            cx.defer(move |cx| {
                let _ = view.update(cx, |v, cx| {
                    v.stick_to_bottom = at_end_now && !v.newer_available;
                    let (_, _, offset) = v.scroll_metrics(Area::History);
                    if offset > v.scan_offset + 0.5
                        && let Some(state) = v.selected.and_then(|p| v.pinned.get_mut(&p))
                    {
                        state.clicked = None;
                    }
                    v.stop_scroll_anim(Area::History);
                    v.scrolled(Area::History, cx);
                    v.mark_read(visible_end);
                    if near_top {
                        v.load_older();
                    }
                    if at_bottom {
                        v.load_newer();
                    }
                });
            });
        });
        state
    }

    pub(super) fn load_newer(&mut self) {
        if self.loading_newer || !self.newer_available {
            return;
        }
        if let Some(peer) = self.selected {
            self.loading_newer = true;
            let _ = self.commands.send(Command::LoadNewer(peer));
        }
    }

    /// The open chat at its newest messages again (from a window around an older one).
    pub(super) fn jump_to_latest(&mut self) {
        if let Some(peer) = self.selected {
            self.stick_to_bottom = true;
            self.newer_available = false;
            let root = self.thread.as_ref().and_then(|t| t.root);
            let _ = self.commands.send(match root {
                Some(root) => Command::OpenThread {
                    peer,
                    root,
                    msg_id: None,
                },
                None => Command::OpenChat(peer),
            });
        }
    }

    /// Replaces the shown messages, keeping the scroll position (or the bottom). The
    /// first history of a chat with unread messages opens at the first unread one with
    /// the "Unread messages" bar, as in tdesktop.
    pub(super) fn set_messages(&mut self, new: Vec<MessageItem>) {
        let mut reveal = None;
        // A jumped-to message: shown in the middle, highlighted.
        if let Some(id) = self.pending_focus
            && let Some(ix) = new.iter().position(|m| m.id == id)
        {
            self.pending_focus = None;
            self.highlight = Some((id, Instant::now()));
            self.center_on = Some(ix);
            reveal = Some(ix);
        }
        if let Some(read_till) = self.unread_target
            && !new.is_empty()
        {
            self.unread_target = None;
            if let Some(ix) = new.iter().position(|m| m.id > read_till && !m.out) {
                self.unread_bar = Some(new[ix].id);
                self.stick_to_bottom = false;
                reveal = Some(ix);
            }
        }
        // `newItemAdded` at the bottom: the new messages slide in.
        let old_last = self.messages.last().map(|m| m.id);
        let appended = old_last
            .and_then(|id| new.iter().position(|m| m.id == id))
            .map_or(0, |at| new.len() - at - 1);
        self.update_list(new);
        let revealing = reveal.is_none()
            && self.stick_to_bottom
            && (1..=ITEM_REVEAL_MAX).contains(&appended)
            && self.messages.len() > appended
            && !crate::profile::off("reveal");
        if revealing {
            // Our message just sent flies from the field.
            // Only a text in its bubble: large emoji and media just appear.
            let last = (self.messages.last())
                .filter(|m| m.out && !m.text.is_empty() && self.media_plan(m, &[m]).is_none());
            let flight = match (&mut self.send_flight, last) {
                (Some(f), Some(m)) if f.matches(&m.text) || (f.msg_id.is_none() && !f.late()) => {
                    f.arrived(m.id);
                    true
                }
                _ => false,
            };
            let len = self.messages.len();
            self.item_reveal = Some(ItemReveal {
                ids: self.messages[len - appended..]
                    .iter()
                    .map(|m| m.id)
                    .collect(),
                start: None,
                shown: 0.,
                flight,
            });
            self.reveal_heights.borrow_mut().clear();
            self.messages_state.scroll_to(ListOffset {
                item_ix: len,
                offset_in_item: px(0.),
            });
            self.mark_read(len);
        }
        if revealing {
        } else if let Some(ix) = reveal {
            self.messages_state.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item: px(0.),
            });
        } else if self.stick_to_bottom && !self.messages.is_empty() {
            // Past the last item: the bottom-aligned list then follows its end, also
            // while the new items get their real heights (revealing the last item
            // would use its estimated height and cut it).
            self.messages_state.scroll_to(ListOffset {
                item_ix: self.messages.len(),
                offset_in_item: px(0.),
            });
            self.mark_read(self.messages.len());
        }
    }

    /// What the list showed at its last layout: posts there count as viewed
    /// (`markingAsViewed && hasViews`), and the pinned bar follows the
    /// message at the bottom edge (`findViewForPinnedTracking`).
    pub(super) fn scan_visible(&mut self) {
        let Some(peer) = self.selected else { return };
        let (_, _, offset) = self.scroll_metrics(Area::History);
        self.scan_offset = offset;
        let len = self.messages.len();
        let viewport = self.messages_state.viewport_bounds();
        if len == 0 || viewport.size.height <= gpui::px(0.) {
            return;
        }
        let first = self
            .messages_state
            .logical_scroll_top()
            .item_ix
            .min(len - 1);
        let mut views = Vec::new();
        let mut reactions_seen = Vec::new();
        let mut bottom_id = None;
        let mut polls = Vec::new();
        for ix in first..len {
            let Some(bounds) = self.messages_state.bounds_for_item(ix) else {
                break;
            };
            if bounds.top() >= viewport.bottom() {
                break;
            }
            let m = &self.messages[ix];
            if bounds.bottom() <= viewport.top() || m.id <= 0 {
                continue;
            }
            bottom_id = Some(m.id);
            if self.window_active
                && let Some(tdr_data::media::MediaView::Poll(p)) = m.media_view.as_deref()
            {
                polls.push((m.id, p.id));
            }
            // `withReaction`: read once the reactions (at the bubble's
            // bottom) are on screen.
            if self.window_active
                && m.reactions.as_ref().is_some_and(|r| r.unread)
                && bounds.bottom() <= viewport.bottom()
                && self.reactions_seen.insert((peer, m.id))
            {
                reactions_seen.push(m.id);
            }
            let has_views =
                m.views_text.is_some() || m.post.as_ref().is_some_and(|p| p.views.is_some());
            if has_views && self.window_active && self.viewed.insert((peer, m.id)) {
                views.push(m.id);
            }
        }
        for (id, poll) in polls {
            self.refresh_poll(peer, id, poll);
        }
        if !views.is_empty() {
            let _ = self
                .commands
                .send(Command::ViewMessages { peer, ids: views });
        }
        if !reactions_seen.is_empty() {
            if let Some(list) = self.unread_reactions.get_mut(&peer) {
                list.retain(|id| !reactions_seen.contains(id));
            }
            let _ = self.commands.send(Command::ReadContents {
                peer,
                ids: reactions_seen,
            });
        }
        if self.thread.is_none() {
            let less_than = bottom_id.map_or(i32::MAX, |id| id.saturating_add(1));
            self.track_pinned(less_than, false);
        }
    }

    /// `revealItemsCallback`: the list stays at its end less what is left of
    /// the new messages' height, so they rise from under the field. Their
    /// height is known once they were laid out.
    pub(super) fn step_item_reveal(&mut self, window: &mut Window) {
        let Some(reveal) = self.item_reveal.as_mut() else {
            return;
        };
        if !self.stick_to_bottom {
            self.item_reveal = None;
            return;
        }
        window.request_animation_frame();
        // The new messages' heights, measured inside their growing slots.
        let total: Option<f32> = {
            let heights = self.reveal_heights.borrow();
            reveal.ids.iter().map(|id| heights.get(id).copied()).sum()
        };
        if reveal.start.is_none() && total.is_some() {
            reveal.start = Some(Instant::now());
        }
        // `revealItemsCallback`: easeOutCirc over `itemRevealDuration`, or
        // the flight's own curve (`MessageSendingReveal`).
        let (progress, done) = if reveal.flight {
            match &self.send_flight {
                Some(f) => (f.reveal_progress().unwrap_or(0.), f.done()),
                None => (1., true),
            }
        } else {
            match reveal.start {
                Some(start) => {
                    let t = start.elapsed().as_secs_f32() / ITEM_REVEAL.as_secs_f32();
                    (crate::anim::ease_out_circ(t.min(1.)), t >= 1.)
                }
                None => (0., false),
            }
        };
        if done {
            self.item_reveal = None;
            self.reveal_heights.borrow_mut().clear();
        } else {
            reveal.shown = total.unwrap_or(0.) * progress;
        }
    }

    /// While new messages come in (`_itemsRevealHeight`): how much of message
    /// `id` the list shows, its height growing from nothing (the list stays
    /// at its end, so what is above moves up with it).
    pub(super) fn reveal_clip(&self, id: i32) -> Option<f32> {
        let reveal = self.item_reveal.as_ref()?;
        let at = reveal.ids.iter().position(|i| *i == id)?;
        let heights = self.reveal_heights.borrow();
        let before: f32 = reveal.ids[..at]
            .iter()
            .map(|i| heights.get(i).copied().unwrap_or(0.))
            .sum();
        let own = heights.get(&id).copied().unwrap_or(0.);
        Some((reveal.shown - before).clamp(0., own))
    }

    /// Tells the list exactly what changed: older messages prepended, new ones appended,
    /// edits in place. (A full reset would lose the position.) Neighbours of changed
    /// messages are re-measured too: grouping and date dividers depend on them.
    pub(super) fn update_list(&mut self, new: Vec<MessageItem>) {
        let old = std::mem::take(&mut self.messages);
        if let Some(peer) = self.selected {
            self.diff_reactions(peer, &old, &new);
        }
        self.dissolve_removed(&old, &new);
        // Scrolled up, the message at the top stays where it is, whatever comes
        // or goes around it (re-measuring it would put its top at the top, a
        // window of history dropping its oldest message would shift the rest).
        let top = self.messages_state.logical_scroll_top();
        // Deleted itself, its space is now over the next message.
        let anchor = (old.get(top.item_ix..).unwrap_or_default().iter())
            .find(|m| new.iter().any(|n| n.id == m.id))
            .map(|m| (m.id, top.offset_in_item));
        self.splice_list(old, new);
        if let Some((id, offset_in_item)) = anchor
            && let Some(ix) = self.messages.iter().position(|m| m.id == id)
        {
            self.messages_state.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item,
            });
        }
        self.forget_deleted_selected();
    }

    pub(super) fn splice_list(&mut self, mut old: Vec<MessageItem>, new: Vec<MessageItem>) {
        // Messages deleted from what is shown: the others keep their heights.
        if let (Some(first), Some(last)) = (new.first(), new.last()) {
            let kept: std::collections::HashSet<i32> = new.iter().map(|m| m.id).collect();
            let inside = first.id..=last.id.max(old.last().map_or(0, |m| m.id));
            for i in (0..old.len()).rev() {
                let id = old[i].id;
                if kept.contains(&id) || !inside.contains(&id) || !self.dissolve.was_deleted(id) {
                    continue;
                }
                self.messages_state.splice(i..i + 1, 0);
                old.remove(i);
                // Its neighbours' groups and dates change.
                for at in [i.checked_sub(1), Some(i)].into_iter().flatten() {
                    if at < old.len() {
                        self.messages_state.splice(at..at + 1, 1);
                    }
                }
            }
        }
        // The newest messages shown, a new one came: the oldest went away.
        if let Some(dropped) = new
            .first()
            .and_then(|first| old.iter().position(|m| m.id == first.id))
            .filter(|&d| d > 0)
            && new.len() >= old.len() - dropped
            && new.iter().zip(&old[dropped..]).all(|(a, b)| a.id == b.id)
        {
            self.messages_state.splice(0..dropped, 0);
            old.drain(..dropped);
            if !old.is_empty() {
                // The new first message gets its date and its own header.
                self.messages_state.splice(0..1, 1);
            }
        }
        let same_block = old.first().and_then(|first| {
            let k = new.iter().position(|m| m.id == first.id)?;
            let matches = new.len() >= k + old.len()
                && new[k..k + old.len()]
                    .iter()
                    .zip(&old)
                    .all(|(a, b)| a.id == b.id);
            matches.then_some(k)
        });
        match same_block {
            Some(prepended) => {
                let changed: Vec<usize> = (0..old.len())
                    .filter(|&i| new[prepended + i] != old[i])
                    .collect();
                let appended = new.len() - prepended - old.len();
                let old_len = old.len();
                self.messages = new;
                if prepended > 0 {
                    // The old first message may now be attached to the new previous one.
                    self.messages_state.splice(0..0, prepended);
                    self.messages_state.splice(prepended..prepended + 1, 1);
                }
                for i in changed {
                    let at = prepended + i;
                    self.messages_state.splice(at..at + 1, 1);
                }
                if appended > 0 {
                    let at = prepended + old_len;
                    // The old last message loses its avatar if the new one continues the group.
                    if at > 0 {
                        self.messages_state.splice(at - 1..at, 1);
                    }
                    self.messages_state.splice(at..at, appended);
                }
            }
            None => {
                let top = self.messages_state.logical_scroll_top();
                let at_bottom = top.item_ix >= old.len();
                let len = new.len();
                self.messages = new;
                self.messages_state.reset(len);
                // (`update_list` moves it to the same message when it is still there.)
                if !at_bottom && len > 0 {
                    self.messages_state.scroll_to(ListOffset {
                        item_ix: top.item_ix.min(len - 1),
                        offset_in_item: top.offset_in_item,
                    });
                }
            }
        }
    }

    /// The messages before `visible_end` were seen: tell the server (tdesktop's
    /// `readInboxTill`), if the window is active.
    pub(super) fn mark_read(&mut self, visible_end: usize) {
        let Some(peer) = self.selected else { return };
        if !self.window_active || visible_end == 0 {
            return;
        }
        if let Some(thread) = &self.thread {
            // `RepliesList::readTill`: comments and topics are read by
            // their own request.
            let Some(root) = thread.root.filter(|r| *r > 0) else {
                return;
            };
            let Some(last) = self.messages[..visible_end.min(self.messages.len())]
                .iter()
                .rev()
                .find(|m| m.id > 0)
            else {
                return;
            };
            let sent = match self.thread_read {
                Some((p, r, max)) if p == peer && r == root => max,
                _ => 0,
            };
            if last.id > sent {
                self.thread_read = Some((peer, root, last.id));
                let _ = self.commands.send(Command::ReadThread {
                    peer,
                    root,
                    max_id: last.id,
                });
            }
            return;
        }
        let Some(last) = self.messages.get(visible_end.min(self.messages.len()) - 1) else {
            return;
        };
        let has_unread = self.messages[..visible_end.min(self.messages.len())]
            .iter()
            .any(|m| !m.out && m.id > self.read_till);
        if last.id > self.read_till && has_unread {
            self.read_till = last.id;
            let _ = self.commands.send(Command::Read {
                peer,
                max_id: last.id,
            });
        }
    }

    pub(super) fn load_older(&mut self) {
        if self.loading_older || self.history_complete || self.messages.is_empty() {
            return;
        }
        if crate::profile::thread_log() {
            eprintln!("[thread] load older sent: n={}", self.messages.len());
        }
        if let Some(peer) = self.selected {
            self.loading_older = true;
            let _ = self.commands.send(Command::LoadOlder(peer));
        }
    }

    /// The counter over a corner button (`HistoryDownButton::setUnreadCount`,
    /// `ComputeUnreadBadgeText` with four digits).
    pub(super) fn jump_badge(&self, count: i32, window: &Window) -> gpui::Div {
        let p = self.palette();
        let count = count.to_string();
        let text = if count.len() > 5 {
            format!("..{}", &count[count.len() - 4..])
        } else {
            count
        };
        let font = scale::font(FONT_SIZE);
        let w = (text_width(window, &text, FONT_SIZE, FontWeight::SEMIBOLD).ceil()
            + 2. * lg(UNREAD_PADDING))
        .max(lg(TO_DOWN_BADGE_SIZE));
        div()
            .absolute()
            .top_0()
            .left(gpui::px(((lg(TO_DOWN_WIDTH) - w) / 2.).floor()))
            .w(gpui::px(w))
            .h(px(TO_DOWN_BADGE_SIZE))
            .rounded(px(TO_DOWN_BADGE_SIZE / 2.))
            .bg(c(p.dialogs_unread_bg))
            .text_color(c(p.dialogs_unread_fg))
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .items_center()
            .justify_center()
            .child(text)
    }

    /// `CornerButtons::_reactions` (`historyUnreadReactions`): over the
    /// "down" button while the chat has messages with reactions we have not
    /// seen, sliding in from the right; a click shows the oldest of them.
    pub(super) fn render_unread_reactions_button(
        &mut self,
        down_shown: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let peer = self.selected?;
        let count = self.chat_item(peer).map_or(0, |d| d.unread_reactions);
        let first = self
            .unread_reactions
            .get(&peer)
            .and_then(|ids| ids.first().copied());
        // `cornerButtonsUnreadMayBeShown`: not while the record bar's lock is up.
        let show = self.thread.is_none() && count > 0 && first.is_some() && !self.record.active();
        self.reactions_button_shown.set(if show { 1. } else { 0. });
        let shown = self.reactions_button_shown.value();
        if shown <= 0. {
            return None;
        }
        let first = first.or(self.reactions_button_last)?;
        self.reactions_button_last = Some(first);
        let right = lg(TO_DOWN_RIGHT) * shown - lg(TO_DOWN_WIDTH) * (1. - shown);
        let bottom =
            lg(TO_DOWN_BOTTOM) + (lg(TO_DOWN_HEIGHT) + lg(UNREAD_THINGS_SKIP)) * down_shown;
        Some(
            self.render_jump_button(
                "history-unread-reactions",
                Icon::HistoryUnreadReaction,
                0.,
                window,
                cx,
            )
            .children((count > 0).then(|| self.jump_badge(count, window)))
            .right(gpui::px(right))
            .bottom(gpui::px(bottom))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.show_message(peer, first, window, cx);
                cx.notify();
            })),
        )
    }

    /// The round "scroll down" button of the chat (`historyToDown`), or the chat list's
    /// "scroll to top" one (`dialogsToUp`: the same with the arrow flipped, 1 px lower).
    pub(super) fn render_jump_button(
        &self,
        id: &'static str,
        arrow: Icon,
        arrow_shift: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let hovered = self.jump_hovered == Some(id);
        let (bg, fg) = if hovered {
            (p.history_to_down_bg_over, p.history_to_down_fg_over)
        } else {
            (p.history_to_down_bg, p.history_to_down_fg)
        };
        let layer =
            |top: f32, element: gpui::Div| div().absolute().top(px(top)).left_0().child(element);
        div()
            .id(id)
            .absolute()
            .right(px(TO_DOWN_RIGHT))
            .w(px(TO_DOWN_WIDTH))
            .h(px(TO_DOWN_HEIGHT))
            // Clicks stay on the button; the wheel still scrolls the list under it.
            .block_mouse_except_scroll()
            .cursor_pointer()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.jump_hovered = Some(id);
                } else if this.jump_hovered == Some(id) {
                    this.jump_hovered = None;
                }
                cx.notify();
            }))
            .child(layer(
                TO_DOWN_ICON_TOP,
                icon(Icon::DownShadow, p.history_to_down_shadow, window),
            ))
            .child(layer(TO_DOWN_ICON_TOP, icon(Icon::DownCircle, bg, window)))
            .child(layer(
                TO_DOWN_ICON_TOP + arrow_shift,
                icon(arrow, fg, window),
            ))
    }
}
