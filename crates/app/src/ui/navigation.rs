//! Opening and leaving chats, the way back, the slides between them.

use super::*;

/// basic.style: slideShift, how far the chat underneath moves while another slides in.
pub(super) const SLIDE_SHIFT: f32 = 100.;

/// A chat set aside, with its list and scroll position: in the back stack
/// (`SessionController`'s section stack), or drawn while another slides over it.
#[derive(Clone)]
pub(super) struct SavedPane {
    pub(super) peer: PeerKey,
    pub(super) messages: Vec<MessageItem>,
    pub(super) state: ListState,
    pub(super) history_complete: bool,
    pub(super) stick_to_bottom: bool,
    pub(super) unread_bar: Option<i32>,
    pub(super) read_till: i32,
    pub(super) newer_available: bool,
    pub(super) thread: Option<threads::ThreadView>,
}

/// A chat sliding in from the right (forward) or out to the right (back), as
/// `Window::SlideAnimation` does.
pub(super) struct Slide {
    /// The other chat: under the arriving one, or the one leaving.
    pub(super) pane: SavedPane,
    pub(super) forward: bool,
    pub(super) start: Instant,
}

/// `MainWindow::setupIntro` / `setupMain` with an animation: the login screens
/// arrive over the account ("Add Account"), or the account over the leaving ones
/// (back, logged in).
pub(crate) struct IntroSlide {
    pub start: Instant,
    pub leaving: Option<Entity<crate::intro::IntroView>>,
}

/// One column: the chat coming over the chat list, or going back
/// (`Window::SlideAnimation`, as `MainWidget` shows a chat in one column).
/// The chat list changing folders from the tabs (`startChatsFilterSlide`,
/// `Ui::SlideAnimation`): the old list's rows as they were shown.
pub(super) struct FolderSlide {
    pub(super) start: Instant,
    pub(super) old: Vec<DialogItem>,
    pub(super) old_skip: usize,
    pub(super) old_offset: f32,
    /// The new folder stands left of the old one: the lists move right.
    pub(super) left: bool,
}

/// `dialogsFilterSlideDuration`.
pub(super) const FOLDER_SLIDE_DURATION: f32 = 200.;

#[derive(Clone, Copy)]
pub(super) struct ColumnSlide {
    pub(super) start: Instant,
    pub(super) to_chat: bool,
}

/// `slideDuration`: the "scroll to top" / "scroll down" animations.
pub(super) const SLIDE_DURATION: Duration = Duration::from_millis(240);

impl MainView {
    /// A chat's list row, or its header data when it is not in the loaded list.
    pub(super) fn chat_item(&self, peer: PeerKey) -> Option<&DialogItem> {
        self.dialogs
            .iter()
            .find(|d| d.peer == peer)
            .or_else(|| self.extra_chats.get(&peer))
    }

    /// `InnerWidget::scrollToEntry`: the chat list scrolls just enough to show the
    /// open chat's row.
    pub(super) fn reveal_in_list(&mut self, peer: PeerKey) {
        let narrow = self.forum.is_some();
        let Some((top, height)) = self.chat_row_place(peer, narrow) else {
            self.reveal_pending = Some(peer);
            return;
        };
        self.reveal_pending = None;
        let (viewport, _, offset) = self.scroll_metrics(Area::Dialogs);
        if viewport <= 0. {
            return;
        }
        if top < offset {
            self.set_scroll(Area::Dialogs, top);
        } else if top + height > offset + viewport {
            self.set_scroll(Area::Dialogs, top + height - viewport);
        }
    }

    /// The open chat, set aside with its list (a fresh list takes its place).
    pub(super) fn take_current_pane(&mut self, cx: &mut Context<Self>) -> Option<SavedPane> {
        let peer = self.selected?;
        let state = std::mem::replace(&mut self.messages_state, Self::new_messages_state(cx));
        Some(SavedPane {
            peer,
            messages: std::mem::take(&mut self.messages),
            state,
            history_complete: self.history_complete,
            stick_to_bottom: self.stick_to_bottom,
            unread_bar: self.unread_bar.take(),
            read_till: self.read_till,
            newer_available: self.newer_available,
            thread: self.thread.take(),
        })
    }

    /// Keeps a chat's place for when it is opened again, unless it was left at its
    /// bottom.
    pub(super) fn remember(&mut self, pane: SavedPane) {
        // A thread is not where its chat opens again.
        if pane.thread.is_some() {
            return;
        }
        if pane.stick_to_bottom {
            self.remembered.remove(&pane.peer);
        } else {
            self.remembered.insert(pane.peer, pane);
        }
    }

    /// The open chat is left (another one opens, or Esc): its place is kept.
    pub(super) fn leave_current(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.take_current_pane(cx) {
            self.remember(pane);
        }
        self.selected = None;
        // A jump still loading is dropped with the chat (tdesktop goes to it
        // anyway once it loads).
        self.pending_focus = None;
        self.item_scroll = None;
    }

    /// A set-aside chat open again, where it was scrolled.
    pub(super) fn restore_pane(&mut self, pane: SavedPane) {
        self.selected = Some(pane.peer);
        self.messages = pane.messages;
        self.messages_state = pane.state;
        self.history_complete = pane.history_complete;
        self.stick_to_bottom = pane.stick_to_bottom;
        self.unread_bar = pane.unread_bar;
        self.read_till = pane.read_till;
        self.newer_available = pane.newer_available;
        self.thread = pane.thread;
        self.unread_target = None;
        self.loading_older = false;
        self.loading_newer = false;
        self.pending_focus = None;
        self.highlight = None;
        self.center_on = None;
        self.scroll_anim = None;
        self.history_bar.drag = None;
    }

    /// The "go to original" button: the chat the message was saved from slides in,
    /// open at that message (`showPeerHistory(..., Way::Forward, msgId)`); the current
    /// one waits in the back stack.
    pub(super) fn go_to_original(
        &mut self,
        peer: PeerKey,
        msg_id: Option<i32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected == Some(peer) {
            if msg_id.is_some() {
                self.pending_focus = msg_id;
                self.stick_to_bottom = false;
                let _ = self.commands.send(Command::OpenChatAt { peer, msg_id });
                cx.notify();
            }
            return;
        }
        self.save_draft(cx);
        if let Some(pane) = self.take_current_pane(cx) {
            self.back_stack.push(pane.clone());
            self.slide = Some(Slide {
                pane,
                forward: true,
                start: Instant::now(),
            });
        }
        self.restore_draft(peer, cx);
        let read_till = self
            .dialogs
            .iter()
            .find(|d| d.peer == peer)
            .map_or(0, |d| d.read_inbox_max_id);
        self.selected = Some(peer);
        self.history_complete = false;
        self.loading_older = false;
        self.loading_newer = false;
        self.newer_available = false;
        self.stick_to_bottom = false;
        self.unread_target = None;
        self.unread_bar = None;
        self.read_till = read_till;
        self.pending_focus = msg_id;
        // At its latest messages when no message is asked for.
        self.stick_to_bottom = msg_id.is_none();
        self.highlight = None;
        self.scroll_anim = None;
        self.history_bar.drag = None;
        let _ = self.commands.send(Command::OpenChatAt { peer, msg_id });
        self.reveal_in_list(peer);
        self.focus_chat(window, cx);
        cx.notify();
    }

    /// The header's back arrow (or Esc): the previous chat slides back in from the
    /// left, where it was, and this one leaves to the right.
    pub(super) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.step_back(true, cx) {
            self.focus_chat(window, cx);
        }
    }

    /// The previous pane again (`tell_data`: the data side goes back too; not
    /// when it never left, as for comments that failed to open).
    pub(super) fn step_back(&mut self, tell_data: bool, cx: &mut Context<Self>) -> bool {
        let Some(previous) = self.back_stack.pop() else {
            return false;
        };
        self.save_draft(cx);
        let closing = self.take_current_pane(cx);
        let peer = previous.peer;
        self.restore_pane(previous);
        if let Some(pane) = closing {
            self.remember(pane.clone());
            self.slide = Some(Slide {
                pane,
                forward: false,
                start: Instant::now(),
            });
        }
        self.restore_draft(peer, cx);
        // The data side gives back the same history: the list keeps its position.
        if tell_data {
            let _ = self.commands.send(Command::Back);
        }
        self.reveal_in_list(peer);
        cx.notify();
        true
    }

    /// In one column, the chat goes back to the list with the slide; the chat closes
    /// when it is done.
    pub(super) fn start_column_back(&mut self) {
        if self.column_slide.is_some_and(|s| !s.to_chat) {
            return;
        }
        self.column_slide = Some(ColumnSlide {
            start: Instant::now(),
            to_chat: false,
        });
    }

    /// The back arrow over the chat: the previous chat, else (one column) the list.
    pub(super) fn header_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.back_stack.is_empty() {
            self.go_back(window, cx);
        } else if self.one_column() {
            self.start_column_back();
            cx.notify();
        }
    }

    /// `unreadBadgeIgnoreOne`: the unread count of the other chats on the back arrow,
    /// and whether they are all muted.
    pub(super) fn others_unread_badge(
        &self,
        chat: &DialogItem,
        cx: &gpui::App,
    ) -> Option<(u32, bool)> {
        let state = self.accounts.read(cx).active().map(|s| s.state)?;
        let own = chat.unread.max(0) as u32;
        let count = state.unread.saturating_sub(own);
        (count > 0).then_some((count, state.unread_muted))
    }

    /// The chat list during a folder change from the tabs: `Ui::SlideAnimation`'s
    /// frame, the arriving list moving with `easeOutCirc` and appearing with
    /// `easeInCirc`, the departing one the other way round.
    pub(super) fn folder_slide_view(
        &mut self,
        live: AnyElement,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(slide) = self.folder_slide.take() else {
            return live;
        };
        let t = slide.start.elapsed().as_secs_f32() * 1000. / FOLDER_SLIDE_DURATION;
        if t >= 1. {
            return live;
        }
        window.request_animation_frame();
        let p = self.palette();
        let (out, inn) = (crate::anim::ease_out_circ(t), crate::anim::ease_in_circ(t));
        let (new_x, old_x) = if slide.left {
            (-width * (1. - out), width * inn)
        } else {
            (width * (1. - out), -width * inn)
        };
        let rows = self.render_old_rows(
            &slide.old,
            slide.old_skip > 0,
            slide.old_offset,
            false,
            window,
            cx,
        );
        self.folder_slide = Some(slide);
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(c(p.dialogs_bg))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(old_x))
                    .w(gpui::px(width))
                    .h_full()
                    .opacity(1. - out)
                    .children(rows),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(new_x))
                    .w(gpui::px(width))
                    .h_full()
                    .opacity(inn)
                    .child(live),
            )
            .into_any_element()
    }

    /// The list under, the chat over it sliding in from the right or out
    /// (`Window::SlideAnimation` without fade: the list shifts `slideShift` and
    /// darkens, the chat casts its shadow).
    pub(super) fn column_slide_view(
        &self,
        under: gpui::Div,
        over: gpui::Div,
        slide: ColumnSlide,
        width: f32,
        window: &mut Window,
    ) -> gpui::Div {
        let p = self.palette();
        let t = (slide.start.elapsed().as_secs_f32() / SLIDE_DURATION.as_secs_f32()).min(1.);
        let progress = if slide.to_chat {
            ease_out_circ(t)
        } else {
            1. - ease_out_circ(t)
        };
        let coord_over = width * (1. - progress);
        let coord_under = -lg(SLIDE_SHIFT) * progress;
        window.request_animation_frame();
        div()
            .relative()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(coord_under))
                    .w(gpui::px(width))
                    .h_full()
                    .flex()
                    .child(under),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(gpui::px(coord_over))
                    .h_full()
                    .bg(c(p.slide_fade_out_bg))
                    .opacity(progress),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(coord_over))
                    .w(gpui::px(width))
                    .h_full()
                    .flex()
                    .child(over),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(
                        coord_over - crate::icons::icon_width(Icon::SlideShadow, window),
                    ))
                    .h_full()
                    .opacity(progress)
                    .child(crate::icons::stretched(
                        Icon::SlideShadow,
                        p.slide_fade_out_shadow_fg,
                        window,
                    )),
            )
    }

    /// Esc: closes the main menu, or else the open chat (back to "Select a chat"), as
    /// in tdesktop.
    pub(super) fn escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.autoscroll_stop() {
            cx.notify();
            return;
        }
        if self.text_ui.menu.is_none() && (self.hide_effect() || self.hide_box_panel()) {
            cx.notify();
            return;
        }
        if self.text_ui.menu.is_none() && self.panel_search_escape(window, cx) {
            cx.notify();
            return;
        }
        if self.text_ui.menu.is_none() && self.status.shown() {
            self.hide_status_panel(window, cx);
            return;
        }
        // The field's emoji suggestions first (`SuggestionsController`'s Escape).
        if self.emoji_suggest.borrow().visible() {
            self.emoji_suggest.borrow_mut().hide();
            cx.notify();
            return;
        }
        if !self.layers.any() && self.hide_bot_commands(cx) {
            cx.notify();
            return;
        }
        if self.hide_menu() || (!self.layers.any() && self.hide_place_menu()) {
        } else if self.layers.any() {
            if !self.calendar_cancel_selection() && !self.info_escape(window, cx) {
                self.layers.hide_current();
            }
        } else if self.search_focused() {
            // `Widget::escape`: the search field has the focus.
            self.cancel_search(window, cx);
        } else if self.clear_messages_selection(window, cx)
            || self.clear_text_selection()
            || self.cancel_editing(cx)
            || self.cancel_forward()
        {
            // `HistoryWidget::escape`: the selection, then the field's bars.
        } else if self.record_escape() {
            // `VoiceRecordBar::showDiscardBox`.
        } else if let Some(peer) = self.selected
            && self.reply_to.remove(&peer).is_some()
        {
            // `HistoryWidget::escape`: the reply goes first (`cancelReply`).
        } else if !self.back_stack.is_empty() {
            self.go_back(window, cx);
            return;
        } else if self.selected.is_some() {
            if self.one_column() {
                self.start_column_back();
            } else {
                self.close_chat(window, cx);
            }
        } else if self.cancel_search(window, cx) {
            // The results that stayed without the focus.
        } else if self.forum.is_some() {
            self.close_forum(cx);
        } else if self.archive_open {
            // `Widget::escape` with an open folder: `closeFolder`.
            self.close_archive(cx);
        } else if self.community_open.is_some() {
            self.close_community(cx);
        } else {
            return;
        }
        cx.notify();
    }

    /// No chat open any more ("Select a chat", or the list in one column).
    pub(super) fn close_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_draft(cx);
        self.set_input_text(String::new(), cx);
        self.leave_current(cx);
        self.history_bar.drag = None;
        self.unread_target = None;
        let _ = self.commands.send(Command::CloseChat);
        // One column: the search in it took its place.
        if !self.search_focused() {
            window.focus(&self.focus);
        }
    }

    /// Selects a chat and asks for its history.
    pub(super) fn start_opening(&mut self, peer: PeerKey) {
        self.preload_panel_groups();
        if self.one_column() && self.selected.is_none() {
            self.column_slide = Some(ColumnSlide {
                start: Instant::now(),
                to_chat: true,
            });
        }
        let dialog = self.dialogs.iter().find(|d| d.peer == peer);
        let read_till = dialog.map_or(0, |d| d.read_inbox_max_id);
        self.unread_target = dialog.filter(|d| d.unread > 0).map(|_| read_till);
        self.unread_bar = None;
        self.read_till = read_till;
        self.selected = Some(peer);
        self.messages.clear();
        self.messages_state.reset(0);
        self.history_complete = false;
        self.loading_older = false;
        self.loading_newer = false;
        self.newer_available = false;
        self.pending_focus = None;
        self.highlight = None;
        self.stick_to_bottom = true;
        let _ = self.commands.send(Command::OpenChat(peer));
    }

    pub(super) fn open(&mut self, peer: PeerKey, window: &mut Window, cx: &mut Context<Self>) {
        // A forum shows its topics instead (`Widget::openForum`).
        if self.chat_item(peer).is_some_and(|c| c.rights.forum) {
            self.open_forum(peer, cx);
            return;
        }
        // So does a community with its chats.
        if (self.chat_item(peer)).is_some_and(|c| c.extra.community.is_some()) {
            self.toggle_community_list(peer, cx);
            return;
        }
        // From the chat list: the back stack is cleared (`Way::ClearStack`); its chats
        // keep their places like any chat left.
        for pane in std::mem::take(&mut self.back_stack) {
            self.remember(pane);
        }
        self.slide = None;
        if self.selected == Some(peer) {
            self.focus_chat(window, cx);
            return;
        }
        // Keep the unsent text of the chat we leave; restore the one of the chat we open.
        self.save_draft(cx);
        self.restore_draft(peer, cx);
        self.leave_current(cx);
        // Opened again: where it was (`showHistory` prefers the saved scroll state to
        // the unread bar), else at the first unread message or the end.
        match self.remembered.remove(&peer) {
            Some(pane) => {
                self.restore_pane(pane);
                let _ = self.commands.send(Command::ReopenChat(peer));
            }
            None => self.start_opening(peer),
        }
        self.focus_chat(window, cx);
        cx.notify();
    }

    /// The login screens over this view: for the first account (no way back) or for
    /// "Add Account" (`Main::Domain::addActivated`).
    pub fn show_intro(&mut self, can_back: bool, cx: &mut Context<Self>) {
        let accounts = self.accounts.read(cx);
        let (id, session) = accounts.new_account();
        let login = accounts
            .config()
            .filter(|_| !accounts.is_demo())
            .map(|config| crate::accounts::start_login(config.clone(), session, can_back));
        let palette = self.palette();
        let intro =
            cx.new(|cx| crate::intro::IntroView::new(palette, can_back, !can_back, login, cx));
        cx.subscribe(
            &intro,
            |this: &mut Self, _, event: &crate::intro::IntroEvent, cx| {
                match event {
                    crate::intro::IntroEvent::Back => {
                        if let Some((view, id)) = this.intro.take() {
                            this.intro_slide = Some(IntroSlide {
                                start: Instant::now(),
                                leaving: Some(view),
                            });
                            // A login left halfway leaves nothing behind.
                            let base = this.accounts.read(cx).base().to_path_buf();
                            if id != 1 && !crate::accounts::logged_in(&base, id) {
                                let _ = std::fs::remove_dir_all(crate::accounts::account_dir(
                                    &base, id,
                                ));
                            }
                        }
                        cx.notify();
                    }
                    crate::intro::IntroEvent::ChooseCountry => this.open_country_box(cx),
                    crate::intro::IntroEvent::Settings => {
                        this.layers.show_special(layers::Special::IntroSettings);
                        cx.notify();
                    }
                    crate::intro::IntroEvent::Done => {
                        if let Some((_, id)) = this.intro.as_ref() {
                            let id = *id;
                            this.accounts.update(cx, |a, cx| a.logged_in(id, cx));
                        }
                    }
                }
            },
        )
        .detach();
        self.intro = Some((intro, id));
        cx.notify();
    }

    pub(super) fn start_add_account(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.layers.reset();
        self.show_intro(true, cx);
        self.intro_slide = Some(IntroSlide {
            start: Instant::now(),
            leaving: None,
        });
    }

    /// The login view shown now (taken over by the next view of the window).
    pub(crate) fn intro_view(&self) -> Option<Entity<crate::intro::IntroView>> {
        self.intro.as_ref().map(|(i, _)| i.clone())
    }

    /// "Add Account" (the main menu, Settings' menu): the login, or the toast about
    /// the limit (`AccountsLimitBox`).
    pub(super) fn add_account_clicked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let accounts = self.accounts.read(cx);
        if accounts.slots.len() >= accounts.max_accounts() {
            self.show_toast("You have reached the limit of connected accounts.", None);
        } else {
            self.start_add_account(window, cx);
        }
    }

    /// The open chat's column during a slide (`Window::SlideAnimation`, without fade):
    /// the arriving chat comes from the right edge over the other one, which moves
    /// `slideShift` to the left and darkens (`slideFadeOutBg`), a shadow at the
    /// arriving chat's edge; going back plays it in reverse.
    pub(super) fn with_slide(
        &mut self,
        live: gpui::Div,
        border: Rgba,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let Some(slide) = &self.slide else {
            return live;
        };
        let t = (slide.start.elapsed().as_secs_f32() / SLIDE_DURATION.as_secs_f32()).min(1.);
        let forward = slide.forward;
        // Back animates from 1 to 0 with the same curve.
        let progress = if forward {
            ease_out_circ(t)
        } else {
            1. - ease_out_circ(t)
        };
        let peer = slide.pane.peer;
        let still_back = if forward {
            self.back_stack.len() > 1
        } else {
            true
        };
        let p = self.palette();
        let Some(other_chat) = self.chat_item(peer).cloned() else {
            return live;
        };
        let header = self.render_header(&other_chat, border, still_back, window, cx);
        let view = cx.entity();
        let weak = view.downgrade();
        let state = slide.pane.state.clone();
        let messages = list(state, move |i, window, cx| {
            view.read(cx).render_slide_message(i, window, &weak)
        })
        .size_full()
        .pb(px(LIST_PADDING));
        let day = self
            .chat_background(TOP_BAR_HEIGHT, window, cx)
            .or_else(|| self.day_background(TOP_BAR_HEIGHT, window, cx));
        let feed = self
            .with_chat_background(div(), day)
            .relative()
            .overflow_hidden()
            .flex_1()
            .min_h(px(0.))
            .child(messages);
        // The other chat's field, as it was (no caret, no typing).
        let composer = div()
            .flex_none()
            .min_h(px(46.))
            .flex()
            .items_center()
            .pl(px(chrome::COMPOSE_BUTTON_WIDTH))
            .bg(c(p.history_compose_area_bg))
            .border_t_1()
            .border_color(border)
            .text_color(c(p.history_compose_area_fg))
            .child(
                div().text_color(c(p.placeholder_fg)).child(
                    self.draft_of(peer)
                        .unwrap_or_else(|| "Write a message…".into()),
                ),
            );
        let still = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(c(p.window_bg))
            .child(header)
            .child(feed)
            .child(composer);
        let live = live.size_full();
        let (under, over) = if forward {
            (still.into_any_element(), live.into_any_element())
        } else {
            (live.into_any_element(), still.into_any_element())
        };
        let width = self.chat_width(window);
        let coord_over = width * (1. - progress);
        let coord_under = -lg(SLIDE_SHIFT) * progress;
        window.request_animation_frame();
        div()
            .relative()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(coord_under))
                    .w(gpui::px(width))
                    .h_full()
                    .child(under),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(gpui::px(coord_over))
                    .h_full()
                    .bg(c(p.slide_fade_out_bg))
                    .opacity(progress),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(coord_over))
                    .w(gpui::px(width))
                    .h_full()
                    .child(over),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(
                        coord_over - crate::icons::icon_width(Icon::SlideShadow, window),
                    ))
                    .h_full()
                    .opacity(progress)
                    .child(crate::icons::stretched(
                        Icon::SlideShadow,
                        p.slide_fade_out_shadow_fg,
                        window,
                    )),
            )
    }
}
