//! The window as a whole, drawn of its parts.

use super::*;
use crate::ui::MessageLayer;

impl MainView {
    pub(super) fn render_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // The sent text's flight, over the whole window.
        let mut flight_el: Option<AnyElement> = None;
        // Every size below is converted for this scale as tdesktop does.
        if scale::get() != window.scale_factor() {
            scale::set(window.scale_factor());
            self.scale_changed();
        }
        self.update_quote_color(cx);
        // Custom emoji: last frame's replaced images leave the GPU atlas; the next
        // animation frame (or a look at a loading emoji) is a timer, not every
        // vsync.
        crate::repaint::begin();
        self.step_send_actions();
        crate::repaint::set_paused(!window.is_window_active());
        crate::custom_emoji::begin_frame(window);
        crate::emoji::begin_frame(window);
        crate::spoiler::begin_frame(window);
        self.trim_userpics(window);
        crate::video::drop_replaced(window);
        self.record_tick(window, cx);
        self.player_tick(window, cx);
        self.trim_text_cache();
        crate::vector::begin_frame(window);
        self.flush_media(window);
        self.update_emoji_suggest(window, cx);
        self.update_bot_commands(window, cx);
        self.update_emoji_preview(window);
        // Custom emoji painted in the last frame and not known yet.
        let wanted = crate::custom_emoji::take_wanted();
        if !wanted.is_empty() {
            let _ = self.commands.send(Command::LoadCustomEmoji(wanted));
        }
        if !self.first_list_frame_logged && !self.dialogs.is_empty() {
            self.first_list_frame_logged = true;
            tracing::info!(
                elapsed = ?crate::STARTED.elapsed(),
                chats = self.dialogs.len(),
                "first frame with the chat list"
            );
        }
        self.window_w = f32::from(window.viewport_size().width);
        // The one-column slide: back to the list closes the chat when done; out of
        // one column there is nothing to slide.
        if let Some(slide) = self.column_slide
            && (slide.start.elapsed() >= SLIDE_DURATION || !self.one_column())
        {
            self.column_slide = None;
            if !slide.to_chat && self.selected.is_some() {
                self.close_chat(window, cx);
            }
        }
        self.tick_scroll_anim(window, cx);
        if let Some((peer, msg_id)) = self.text_ui.pending_open.take() {
            self.go_to_original(peer, msg_id, window, cx);
        }
        self.hide_spoilers_on_chat_change();
        #[cfg(windows)]
        crate::tray_menu::DARK.store(self.dark, std::sync::atomic::Ordering::Relaxed);
        if self.tick_code_hint() | self.tick_ripple() | self.tick_reaction_fx() | self.tick_corner()
        {
            window.request_animation_frame();
        }
        self.tick_chrome(window);
        if self
            .text_ui
            .toast
            .as_ref()
            .is_some_and(|t| t.level().is_none())
        {
            self.text_ui.toast = None;
        }
        if self
            .slide
            .as_ref()
            .is_some_and(|s| s.start.elapsed() >= SLIDE_DURATION)
        {
            self.slide = None;
        }
        if self.highlight.is_some() {
            if self.highlight_opacity().is_some() {
                window.request_animation_frame();
            } else {
                self.highlight = None;
                self.highlight_query = None;
            }
        }
        // A jumped-to message goes to the middle once it is laid out
        // (`itemTopForHighlight`).
        if let Some(ix) = self.center_on
            && let Some(item) = self.messages_state.bounds_for_item(ix)
        {
            self.center_on = None;
            let viewport = self.messages_state.viewport_bounds();
            let target = viewport.top() + (viewport.size.height - item.size.height) / 2.;
            let delta = item.top() - target;
            if delta.abs() > gpui::px(1.) {
                self.messages_state.scroll_by(delta);
            }
        }
        // A dragged scrollbar keeps its thumb under the mouse as the list grows.
        for area in [
            Area::History,
            Area::Dialogs,
            Area::Settings,
            Area::Emoji,
            Area::Status,
            Area::Search,
            Area::Share,
            Area::Info,
        ] {
            let (_, max, _) = self.scroll_metrics(area);
            if self
                .bar(area)
                .drag
                .as_ref()
                .is_some_and(|d| (d.applied_max - max).abs() > 0.5)
            {
                self.apply_scrollbar_drag(area);
            }
        }
        let bars_busy = self.history_bar.tick()
            | self.dialogs_bar.tick()
            | self.settings_bar.tick()
            | self.search_bar.tick()
            | self.share_bar.tick()
            | self.info_bar.tick();
        // The floating date: shown while scrolling, hidden a second later, fading.
        let date_on = self
            .history_bar
            .last_scroll
            .is_some_and(|t| t.elapsed() < SCROLL_DATE_HIDE_AFTER);
        self.scroll_date.set(if date_on { 1. } else { 0. });
        if bars_busy
            || self.pin_drag.as_ref().is_some_and(PinDrag::animating)
            || self.scroll_date.animating()
            || self.to_down_shown.animating()
            || self.reactions_button_shown.animating()
            || self.to_up_shown.animating()
        {
            window.request_animation_frame();
        }
        self.row_shifts
            .retain(|_, (_, start)| start.elapsed() < PINNED_SHIFT_DURATION);
        if !self.row_shifts.is_empty() {
            window.request_animation_frame();
        }
        let p = self.palette();
        let border = c(p.shadow_fg);
        let dialogs_width = self.dialogs_width(window);
        let narrow = self.narrow(window);

        let top_bar = self.render_dialogs_header(dialogs_width, narrow, window, cx);

        let appear = skeleton::appear_opacity(self.list_appear);
        if appear < 1. {
            window.request_animation_frame();
        }
        let loading = self.list_loading();
        if !loading && self.list_appear.is_none() {
            self.list_wait = Instant::now();
        }
        let placeholders = loading.then(|| {
            self.skeleton_rows(
                &skeleton::RowShape {
                    height: DIALOG_ROW_HEIGHT,
                    photo: (DIALOG_PADDING_X, DIALOG_PADDING_Y, DIALOG_PHOTO),
                    text_left: DIALOG_NAME_LEFT,
                    name_top: DIALOG_NAME_TOP,
                    text_top: DIALOG_TEXT_TOP,
                },
                dialogs_width,
                f32::from(window.viewport_size().height),
                self.list_wait,
                window,
            )
        });
        let dialogs = div()
            .id("dialogs")
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.dialogs_scroll)
            .child(self.render_list_rows(appear, window, cx));

        // "Scroll to top" (`Dialogs::Widget::_scrollToTop`): once the list is scrolled
        // down by half of `historyToDownShownAfter`, and not at its very end; never in
        // the narrow column.
        let (dialogs_viewport, dialogs_max, dialogs_offset) = self.scroll_metrics(Area::Dialogs);
        // More chats when the end of the list is near (tdesktop preloads a few screens).
        if !self.dialogs.is_empty()
            && self.community_open.is_none()
            && dialogs_max - dialogs_offset < 2. * dialogs_viewport
            && self.more_dialogs_requested != self.dialogs.len()
        {
            self.more_dialogs_requested = self.dialogs.len();
            let _ = self.commands.send(Command::LoadMoreDialogs);
        }
        // The dragged pinned chat, over the list.
        let floating_row = self.pin_drag.as_ref().and_then(|drag| {
            let index = self.dialogs.iter().position(|d| d.peer == drag.peer)?;
            let item = self.dialogs[index].clone();
            let (top, _) = self.chat_row_place(item.peer, narrow)?;
            let top = top + drag.shown_yadd() - dialogs_offset;
            Some(
                div()
                    .absolute()
                    .left_0()
                    .top(px(top))
                    .w_full()
                    .child(self.render_dialog(&item, true, window, cx)),
            )
        });
        let show_to_up = !narrow
            && dialogs_offset > TO_DOWN_SHOWN_AFTER / 2.
            && dialogs_offset < dialogs_max - 0.5;
        if narrow {
            // `startScrollUpButtonAnimation`: no animation in the small column.
            self.to_up_shown = Fade::new(0., TO_DOWN_DURATION);
        } else {
            self.to_up_shown.set(if show_to_up { 1. } else { 0. });
        }
        let up_shown = self.to_up_shown.value();
        let to_up = (up_shown > 0.).then(|| {
            // `updateScrollUpPosition`: top = height - (button + margin) * shown.
            let slide = (lg(TO_DOWN_HEIGHT) + lg(TO_UP_BOTTOM)) * up_shown;
            self.render_jump_button("dialogs-to-up", Icon::UpArrow, 1., window, cx)
                .bottom(gpui::px(slide - lg(TO_DOWN_HEIGHT)))
                .on_click(cx.listener(|this, _, _, cx| {
                    // `scrollToDefaultChecked`: not again while it runs.
                    if this.scroll_anim.is_none() {
                        this.start_scroll_anim(Area::Dialogs, 0.);
                    }
                    cx.notify();
                }))
        });

        let dialogs = self.archive_row_slide_view(dialogs.into_any_element(), window, cx);
        let dialogs_area = div()
            .id("dialogs-area")
            .relative()
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.area_hovered(Area::Dialogs, *hovered, cx);
            }))
            .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                this.stop_scroll_anim(Area::Dialogs);
                this.scrolled(Area::Dialogs, cx);
            }))
            .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, _, cx| {
                this.row_press_moved(e.position.y, cx);
            }))
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, _, _, _| this.row_press = None),
            )
            .on_mouse_up_out(
                MouseButton::Right,
                cx.listener(|this, _, _, _| this.row_press = None),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.row_press = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.row_press = None),
            )
            .child(
                self.folder_slide_view(
                    match placeholders {
                        Some(rows) => div()
                            .size_full()
                            .overflow_hidden()
                            .child(rows)
                            .into_any_element(),
                        None => dialogs,
                    },
                    dialogs_width,
                    window,
                    cx,
                ),
            )
            .children(floating_row)
            .children(self.render_scrollbar(Area::Dialogs, cx))
            .children(to_up)
            .children(self.render_connecting(window, cx));

        let one_column = self.one_column();
        let sub_list = self.sub_list();
        let tabs = if sub_list.is_some() {
            None
        } else {
            self.render_folder_tabs(window, cx)
        };
        let tabs_height = if tabs.is_some() {
            lg(chrome::TABS_HEIGHT)
        } else {
            0.
        };
        let forum_shown = self.forum_shown();
        let forum_view = self
            .forum
            .clone()
            .or_else(|| self.forum_hiding.as_ref().map(|h| h.0.clone()));
        // Settled: the narrowed list and the topics side by side; else the topics
        // slide over the wide list.
        let forum_open = self.forum.is_some() && forum_shown >= 1.;
        let top_bar = if forum_open {
            self.render_forum_strip_header(sub_list, 1., window, cx)
        } else if self.archive_open {
            self.render_archive_bar(window, cx)
        } else if let Some(peer) = self.community_open {
            self.render_community_bar(peer, window, cx)
        } else {
            top_bar
        };
        let strip = lg(threads::FORUM_STRIP_WIDTH).min(dialogs_width);
        let searching_community = self.searching_community().is_some();
        let search_panel = if forum_open || sub_list.is_some() && !searching_community {
            None
        } else {
            self.render_search_panel(dialogs_width, window, cx)
        };
        let plain = !forum_open && !narrow && self.forum.is_none();
        let stories = (plain && forum_view.is_none() && self.community_open.is_none())
            .then(|| self.render_stories(self.archive_open, dialogs_width, window, cx))
            .flatten();
        // The stories open over the list, that goes down; under the opening
        // search it goes down too (`Widget::updateSuggestions`).
        let above = if stories.is_some() {
            self.stories_ui.height()
        } else {
            0.
        };
        let shift = if search_panel.is_some() {
            self.search_list_shift()
        } else {
            0.
        };
        // Not over a search that opens instead of the forum.
        let strip_rows = search_panel.is_none() && !loading;
        let live_list = div()
            .relative()
            .when(forum_open, |d| d.w(gpui::px(strip)).flex_none().h_full())
            .when(!forum_open, |d| d.size_full())
            .flex()
            .flex_col()
            .bg(c(p.dialogs_bg))
            .child(top_bar)
            .child(
                div()
                    .relative()
                    .bg(c(self.list_bg()))
                    .flex_1()
                    .min_h(gpui::px(0.))
                    .overflow_hidden()
                    .child(
                        div()
                            .relative()
                            .top(gpui::px(shift))
                            .size_full()
                            .pt(gpui::px(above))
                            .flex()
                            .flex_col()
                            .children(tabs.filter(|_| !forum_open))
                            .child(dialogs_area),
                    )
                    .children(search_panel),
            )
            .children(stories)
            .children(
                (!forum_open)
                    .then(|| self.render_place_menu(lg(TOP_BAR_HEIGHT), window, cx))
                    .flatten(),
            );
        let topics_width = (dialogs_width - strip).max(0.);
        let live_list = match forum_view {
            Some(forum) if forum_open => {
                let topics = self.render_topics_column(&forum, 1., topics_width, window, cx);
                div().size_full().flex().child(live_list).child(topics)
            }
            Some(forum) => {
                let topics =
                    self.render_topics_column(&forum, forum_shown, topics_width, window, cx);
                let view = chat_rows::RowsView {
                    narrow: self.forum.is_some(),
                    ratio: chat_rows::narrow_ratio(
                        dialogs_width,
                        strip,
                        lg(COLUMN_MIN_LEFT),
                        forum_shown,
                    ),
                    shown: forum_shown,
                };
                let strip_header = self.render_forum_strip_header(sub_list, view.ratio, window, cx);
                let rows = strip_rows.then(|| {
                    // The folders' tabs give their place to the list.
                    let top = lg(TOP_BAR_HEIGHT) + (tabs_height * (1. - view.ratio)).round();
                    self.render_strip_rows(view, strip, dialogs_width, window, cx)
                        .top(gpui::px(top))
                });
                div()
                    .relative()
                    .size_full()
                    .child(live_list)
                    .children(rows)
                    // The narrow top fades in over the wide one; the archive's back
                    // arrow only moves.
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(gpui::px(strip))
                            .when(sub_list.is_none(), |d| d.opacity(forum_shown))
                            .child(strip_header),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left(gpui::px(strip))
                            .h_full()
                            .child(topics),
                    )
            }
            None => live_list,
        };
        let list_content = self.archive_slide_view(live_list, dialogs_width, narrow, window, cx);
        let left = div()
            .w(gpui::px(dialogs_width))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c(p.dialogs_bg))
            .child(div().flex_1().min_h(gpui::px(0.)).child(list_content))
            .children(self.render_download_bar(window, cx));

        let day = {
            // Under the header and the pinned bar: the background stays
            // where it is when the bar comes or goes.
            let top = self.player_bar_height()
                + if self.selected.is_some() {
                    TOP_BAR_HEIGHT + self.pinned_bar_height()
                } else {
                    0.
                };
            self.chat_background(top, window, cx)
                .or_else(|| self.day_background(top, window, cx))
        };
        let right = match self.selected.and_then(|peer| self.chat_item(peer)) {
            None => self
                .with_chat_background(div(), day)
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                // Over the place of the message field, as in tdesktop.
                .pb(px(38.))
                .child(
                    div()
                        .px(px(12.))
                        .py(px(4.))
                        .rounded(px(12.))
                        .bg(c(p.msg_service_bg))
                        .text_color(c(p.msg_service_fg))
                        .child(
                            self.fatal
                                .clone()
                                .unwrap_or_else(|| "Select a chat to start messaging".into()),
                        ),
                ),
            Some(chat) => {
                let chat = chat.clone();
                let header =
                    self.render_header(&chat, border, !self.back_stack.is_empty(), window, cx);
                self.step_item_reveal(window);
                self.step_item_scroll(window);
                self.step_send_flight(window);
                self.step_transcripts();
                self.step_selection(window);
                self.scan_visible();
                let view = cx.entity();
                let weak = view.downgrade();
                let messages = list(self.messages_state.clone(), move |i, window, cx| {
                    view.read(cx).render_message(i, window, &weak)
                })
                .size_full()
                .pb(gpui::px(self.about_padding()));
                let userpics = self.render_userpics(&cx.weak_entity());
                let dates = self.render_dates(self.chat_width(window), &cx.weak_entity());
                let (_, max, offset) = self.scroll_metrics(Area::History);
                // `cornerButtonsDownShown`: hidden while the record bar's lock
                // (or its Play Once button) is up.
                let show_to_down = max - offset > TO_DOWN_SHOWN_AFTER && !self.record.active();
                self.to_down_shown.set(if show_to_down { 1. } else { 0. });
                let down_shown = self.to_down_shown.value();
                let to_down = (down_shown > 0.).then(|| {
                    let slide = (lg(TO_DOWN_HEIGHT) + lg(TO_DOWN_BOTTOM)) * down_shown;
                    // `JumpDownButton`: the chat's unread counter over the
                    // button (`chatListBadgesState().unreadCounter`), none in
                    // forums.
                    let unread = self
                        .selected
                        .and_then(|peer| self.chat_item(peer))
                        .filter(|d| !d.rights.forum)
                        .map_or(0, |d| d.unread);
                    let badge = (unread > 0).then(|| self.jump_badge(unread, window));
                    self.render_jump_button("history-to-down", Icon::DownArrow, 0., window, cx)
                        .children(badge)
                        .bottom(gpui::px(slide - lg(TO_DOWN_HEIGHT)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            // From a window around an older message: the newest ones.
                            if this.newer_available {
                                this.jump_to_latest();
                            } else {
                                this.start_scroll_anim(Area::History, f32::MAX);
                            }
                            cx.notify();
                        }))
                });
                let scrollbar = self.render_scrollbar(Area::History, cx);
                // Over the whole window: it starts over the field.
                flight_el = {
                    let weak = cx.entity().downgrade();
                    self.render_send_flight(Default::default(), window, &weak)
                        .or_else(|| self.render_media_flight(window))
                };
                let feed = self
                    .with_chat_background(div(), day)
                    .id("history")
                    .relative()
                    .overflow_hidden()
                    .flex_1()
                    .min_h(px(0.))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        this.area_hovered(Area::History, *hovered, cx);
                    }))
                    .child(
                        self.with_selection_mouse(
                            div().id("history-messages").relative().size_full(),
                            cx,
                        )
                        .child(messages),
                    )
                    .child(userpics)
                    .children(self.render_selection_layer(cx))
                    .child(dates);
                let feed = self
                    .with_autoscroll(feed, cx)
                    .children(scrollbar)
                    .children(to_down)
                    .children(self.render_unread_reactions_button(down_shown, window, cx))
                    .children(self.render_bot_commands(window, cx));
                let chat_h = f32::from(window.viewport_size().height)
                    - lg(TITLE_HEIGHT)
                    - lg(self.player_bar_height());
                let feed = feed.children(self.render_emoji_panel(chat_h, window, cx));
                let placeholder = self.field_placeholder();
                self.input
                    .update(cx, |i, cx| i.set_placeholder(placeholder, cx));
                let has_text = !self.input.read(cx).is_empty();
                self.update_send_state(has_text || self.sends_empty());
                let record_els = self.render_record(window, cx);
                let field_extras = self.render_field_extras(self.chat_width(window), window, cx);
                let listening = self.record.listening();
                let mut send_button =
                    Some(self.render_send(has_text || listening || self.sends_empty(), window, cx));
                let reply_bar = self.render_field_bar(window, cx);
                let reply_keyboard =
                    self.render_reply_keyboard(self.chat_width(window), window, cx);
                let replying = reply_bar.is_some();
                // `_botKeyboardHide` stands in the emoji button's place.
                let kb_shown = reply_keyboard.is_some();
                let composer = div()
                    .relative()
                    .flex_none()
                    .min_h(px(46.))
                    .flex()
                    .items_end()
                    .bg(c(p.history_compose_area_bg))
                    .text_color(c(p.history_compose_area_fg))
                    // The top line as a child under the others: GPUI paints a
                    // border over the children, across the raised record button.
                    .when(!replying, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .h(gpui::px(1.))
                                .bg(border),
                        )
                    })
                    .children(self.render_bot_menu_button(&chat, window, cx))
                    .child(self.render_attach(window, cx))
                    .children(self.render_send_as_button(cx))
                    .child(
                        div()
                            .id("composer-field")
                            .flex_1()
                            .min_w(px(0.))
                            // `historySendPadding` and the field's margin. The
                            // lines stand at the top: one line is a little higher
                            // against the buttons than the last of several.
                            .min_h(px(46.))
                            .py(gpui::px(lg(9.) + lg(FIELD_MARGIN)))
                            .px(px(FIELD_MARGIN))
                            .cursor(gpui::CursorStyle::IBeam)
                            // The whole field area takes presses, not just its text
                            // lines (tdesktop's field fills the composer's height). The
                            // default is prevented: the history's focus tracking would
                            // take the focus back.
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                                    window.prevent_default();
                                    window.focus(&this.input.focus_handle(cx));
                                    let (position, shift, count) =
                                        (e.position, e.modifiers.shift, e.click_count);
                                    this.input
                                        .update(cx, |i, cx| i.press_at(position, shift, count, cx));
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                                    window.prevent_default();
                                    window.focus(&this.input.focus_handle(cx));
                                    this.open_field_menu(e.position, cx);
                                }),
                            )
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.input.update(cx, |i, _| i.release());
                                }),
                            )
                            .child(self.input.clone()),
                    )
                    .children(self.render_bot_keyboard_toggle(window, cx))
                    .children(self.render_silent(
                        self.selected.and_then(|peer| self.chat_item(peer)),
                        window,
                        cx,
                    ))
                    .when(!kb_shown, |d| {
                        d.child(
                            // `TabbedPanel::eventFilter`: the panel follows the mouse over
                            // the button.
                            div()
                                .id("compose-emoji-hover")
                                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                    this.emoji_button_hovered(*hovered, cx);
                                }))
                                .child(self.render_emoji(window, cx)),
                        )
                    })
                    .when(!listening, |d| d.child(send_button.take().expect("send")))
                    .children(field_extras)
                    .children(record_els)
                    // `VoiceRecordBar` spans the whole width under the raised
                    // send button: while listening the button sends.
                    .children(send_button);
                let live = Self::follow_files(div(), false, cx)
                    .relative()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(header)
                    .children(
                        self.thread
                            .is_none()
                            .then(|| self.render_pinned_bar(&chat, window, cx))
                            .flatten(),
                    )
                    .child(feed)
                    .child(
                        self.render_topic_closed()
                            .or_else(|| {
                                (self.thread.is_none() || self.saved_from().is_some())
                                    .then(|| {
                                        self.render_compose_bar(
                                            &chat,
                                            self.chat_width(window),
                                            window,
                                            cx,
                                        )
                                    })
                                    .flatten()
                            })
                            .unwrap_or_else(|| {
                                div()
                                    .flex_none()
                                    .flex()
                                    .flex_col()
                                    .when(replying, |d| d.border_t_1().border_color(border))
                                    .children(reply_bar)
                                    .child(composer)
                                    .children(reply_keyboard)
                                    .into_any_element()
                            }),
                    )
                    .children(self.render_drop_areas(false, window, cx));
                self.with_slide(live, border, window, cx)
            }
        };
        // The player's bar: over the chat, in one column over everything.
        let player_bar = self.render_player_bar(self.chat_width(window), window, cx);
        // One column: the list or the chat, or both while one slides over the other.
        let main_columns: Vec<AnyElement> = if one_column {
            let columns = match self.column_slide {
                Some(slide) => {
                    let over = div().size_full().flex().child(right);
                    let width = f32::from(window.viewport_size().width) - self.filters_width();
                    vec![
                        self.column_slide_view(
                            div().size_full().child(left),
                            over,
                            slide,
                            width,
                            window,
                        )
                        .into_any_element(),
                    ]
                }
                None if self.selected.is_some() => vec![right.into_any_element()],
                None => vec![left.into_any_element()],
            };
            let columns = div()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .flex()
                .children(columns);
            vec![self.under_player(player_bar, columns.into_any_element())]
        } else {
            let body_h = f32::from(window.viewport_size().height) - lg(TITLE_HEIGHT);
            let right = self.under_player(player_bar, right.into_any_element());
            let mut columns = vec![left.into_any_element(), right];
            if let Some(section) = self.render_emoji_section(body_h, window, cx) {
                columns.push(section);
            }
            if let Some(column) = self.render_info_column(body_h, window, cx) {
                columns.push(column);
            }
            columns
        };
        let layers = self.render_layers(window, cx);
        let painted_end = self.wallet_frame_end();
        // The login screens and the account slide over each other
        // (`Window::SlideAnimation` from the right, `MainWindow::setupIntro` /
        // `setupMain`): the arriving one over, the other shifting under it.
        let slide = self
            .intro_slide
            .take()
            .filter(|s| s.start.elapsed() < SLIDE_DURATION);
        let intro_view = self.intro.as_ref().map(|(i, _)| i.clone());
        let leaving_intro = slide.as_ref().and_then(|s| s.leaving.clone());
        let show_main = intro_view.is_none() || slide.is_some();
        // Focus tracking stays below the title bar: a focusable element swallows mouse
        // downs (prevent_default), and GPUI then skips the native caption-button
        // handling (minimize / maximize / close / drag would do nothing).
        let main_body = if show_main {
            Some(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.))
                    .flex()
                    .track_focus(&self.focus)
                    // Enter sends a locked recording (the field is not focused then).
                    .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                        if this.record_key(e, cx) || this.zoom_key(e, window, cx) {
                            cx.stop_propagation();
                        } else if matches!(e.keystroke.key.as_str(), "delete" | "backspace")
                            && this.focus.is_focused(window)
                            && this.select.any()
                            && !this.layers.any()
                        {
                            // `HistoryInner::keyPressEvent`.
                            this.ask_delete_selected(window, cx);
                            cx.stop_propagation();
                        } else if this.stray_key(e, window, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .child(self.keep_focus_layer(dialogs_width + self.filters_width(), cx))
                    .children(self.render_folders(window, cx))
                    .children(main_columns)
                    .children(self.render_round_float(window))
                    // The column edge (`_firstColumnResizeArea`): at the chat's left
                    // side, under the line over the chat (`_sideShadow`).
                    .when(!one_column, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .left(gpui::px(dialogs_width + self.filters_width()))
                                .w(px(1.))
                                .h_full()
                                .bg(border),
                        )
                        .child(
                            div()
                                .id("column-resize")
                                .absolute()
                                .top_0()
                                .left(px(dialogs_width + self.filters_width()))
                                .w(px(RESIZE_WIDTH))
                                .h_full()
                                .cursor(gpui::CursorStyle::ResizeLeftRight)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                                        this.column_drag = Some(ColumnDrag {
                                            start_mouse_x: e.position.x,
                                            start_width: dialogs_width,
                                        });
                                        cx.stop_propagation();
                                        cx.notify();
                                    }),
                                ),
                        )
                    }),
            )
        } else {
            None
        };
        let intro_body = |intro: Entity<crate::intro::IntroView>| {
            div()
                .relative()
                .flex_1()
                .min_h(px(0.))
                .flex()
                .child(div().size_full().child(intro))
        };
        let width = f32::from(window.viewport_size().width);
        let body: AnyElement = match (intro_view, main_body, slide.as_ref()) {
            // "Add Account": the login over the account.
            (Some(intro), Some(main), Some(s)) => {
                let start = s.start;
                self.column_slide_view(
                    main,
                    intro_body(intro),
                    ColumnSlide {
                        start,
                        to_chat: true,
                    },
                    width,
                    window,
                )
                .into_any_element()
            }
            (Some(intro), _, _) => intro_body(intro).into_any_element(),
            // Back, or logged in: the account over the login screens.
            (None, Some(main), Some(s)) => match &leaving_intro {
                Some(old) => self
                    .column_slide_view(
                        intro_body(old.clone()),
                        main,
                        ColumnSlide {
                            start: s.start,
                            to_chat: true,
                        },
                        width,
                        window,
                    )
                    .into_any_element(),
                None => main.into_any_element(),
            },
            (None, Some(main), None) => main.into_any_element(),
            (None, None, _) => div().into_any_element(),
        };
        self.intro_slide = slide;

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family(FONT_FAMILY)
            .text_size(scale::font(FONT_SIZE).size)
            .line_height(scale::font(FONT_SIZE).line_height())
            .bg(c(p.window_bg))
            .text_color(c(p.window_fg))
            // On the root: with nothing focused, GPUI dispatches keys to the root only.
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(|this, _: &SearchHere, window, cx| {
                if !this.layers.any() {
                    this.search_in_open_chat(window, cx);
                }
            }))
            .on_modifiers_changed(cx.listener(
                |this, e: &gpui::ModifiersChangedEvent, window, cx| {
                    this.chat_switch_modifiers(e.modifiers, window, cx);
                },
            ))
            // The AI apply hotkey (and its recorder) before the field sees the keys.
            .capture_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                if this.ai_hotkey_key(e, window, cx) {
                    cx.stop_propagation();
                } else if e.keystroke.key == "enter"
                    && this.layers.current_box()
                        == Some(layers::LayerBox::Message(MessageLayer::Delete))
                {
                    this.delete_confirmed(window, cx);
                    cx.stop_propagation();
                } else if e.keystroke.key == "enter"
                    && this.layers.current_box()
                        == Some(layers::LayerBox::Message(MessageLayer::ForwardOptions))
                {
                    this.save_forward_options(cx);
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &crate::text_input::Copy, _, cx| {
                if !this.copy_selected_messages(cx) {
                    this.copy_selected_text(cx);
                }
            }))
            .child(self.render_title_bar(window, cx))
            .child(body)
            .children(self.render_chat_switch(window, cx))
            .children(flight_el)
            .children(self.render_player_drops(window, cx))
            .children(self.render_dissolve())
            .children(layers)
            .child(painted_end)
            // Over everything painted before (images included).
            .children(
                self.render_emoji_suggestions(window, cx)
                    .map(|e| gpui::deferred(e).with_priority(1)),
            )
            .children(
                self.render_box_emoji_panel(window, cx)
                    .map(|e| gpui::deferred(e).with_priority(1)),
            )
            .children(
                self.render_effect_preview(window, cx)
                    .map(|e| gpui::deferred(e).with_priority(1)),
            )
            .children(
                self.render_emoji_tooltip(window)
                    .map(|e| gpui::deferred(e).with_priority(2)),
            )
            .children(
                self.render_emoji_preview(window, cx)
                    .map(|e| gpui::deferred(e).with_priority(3)),
            )
            .children(self.render_drag_capture(cx))
            .children(self.render_status_panel(window, cx))
            .children(self.render_menu(window, cx))
            .children(self.render_dice_toast(window))
            .children(self.text_ui.toast.as_ref().and_then(|t| {
                let size = window.viewport_size();
                let title = lg(TITLE_HEIGHT);
                let view = cx.entity().downgrade();
                let whole = (
                    0.,
                    title,
                    f32::from(size.width),
                    f32::from(size.height) - title,
                );
                // About a message: at the top of the list it is in.
                let (left, top, w, h) = if t.at_top() {
                    self.messages_area().unwrap_or(whole)
                } else {
                    whole
                };
                crate::toast::render(
                    t,
                    p,
                    left,
                    top,
                    w,
                    h,
                    move |_, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.show_premium();
                            cx.notify();
                        });
                    },
                    window,
                )
            }))
            .into_any_element()
    }
}
