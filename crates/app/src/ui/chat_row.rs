//! A row of the chat list, and dragging the pinned ones.

use super::*;

/// `stickersRowDuration`: pinned chats sliding into place while one is dragged.
pub(super) const PINNED_SHIFT_DURATION: Duration = Duration::from_millis(200);

/// `kStartReorderThreshold`: how far a pressed pinned chat moves before it is dragged.
pub(super) const REORDER_THRESHOLD: f32 = 30.;

/// The pinned chats of `list` (its first rows) put in `order`.
pub(super) fn apply_pinned_order(list: &mut [DialogItem], order: &[PeerKey]) {
    let pinned = list.iter().take_while(|d| d.pinned).count();
    list[..pinned].sort_by_key(|d| {
        order
            .iter()
            .position(|p| *p == d.peer)
            .unwrap_or(usize::MAX)
    });
}

/// A chat row pressed (left or right button): it may become a pinned-chat drag.
pub(super) struct RowPress {
    pub(super) peer: PeerKey,
    pub(super) start_y: Pixels,
}

/// A pinned chat being dragged (`InnerWidget::_dragging`).
pub(super) struct PinDrag {
    pub(super) peer: PeerKey,
    /// The mouse position the row's slot corresponds to (moves with each swap).
    pub(super) start_y: f32,
    /// The row's offset from its slot, following the mouse.
    pub(super) yadd: f32,
    /// At the start the row slides from its slot to the mouse (`yadd` animated
    /// from `anim_from` since `anim_start`); swaps meanwhile keep it sliding.
    pub(super) anim_from: f32,
    pub(super) anim_start: Option<Instant>,
    pub(super) start_order: Vec<PeerKey>,
}

impl PinDrag {
    /// The offset drawn now.
    pub(super) fn shown_yadd(&self) -> f32 {
        match self.anim_start {
            Some(start) if start.elapsed() < PINNED_SHIFT_DURATION => {
                let t = start.elapsed().as_secs_f32() / PINNED_SHIFT_DURATION.as_secs_f32();
                self.anim_from + (self.yadd - self.anim_from) * sine_in_out(t)
            }
            _ => self.yadd,
        }
    }

    pub(super) fn animating(&self) -> bool {
        self.anim_start
            .is_some_and(|s| s.elapsed() < PINNED_SHIFT_DURATION)
    }
}

/// Where a chat's row stands.
#[derive(Clone, Copy)]
pub(super) enum RowUse<'a> {
    List,
    /// The search: our chat by the query.
    Filtered(&'a crate::bridge::search::SearchPeer),
    /// The search: a found message.
    Found(&'a crate::bridge::search::FoundItem),
    /// The open list of a community: a chat we are not in.
    Community,
    /// A row of the community's box.
    Boxed,
    /// Saved Messages: what was saved from the chat.
    Sublist,
}

impl MainView {
    pub(super) fn pinned_order(&self) -> Vec<PeerKey> {
        self.dialogs
            .iter()
            .take_while(|d| d.pinned)
            .map(|d| d.peer)
            .collect()
    }

    pub(super) fn row_pressed(&mut self, peer: PeerKey, y: Pixels) {
        self.row_press = Some(RowPress { peer, start_y: y });
        self.suppress_open = false;
    }

    /// `checkReorderPinnedStart`: a pressed pinned chat moved far enough vertically.
    pub(super) fn row_press_moved(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some(press) = &self.row_press else { return };
        if self.pin_drag.is_some()
            || self.community_open.is_some()
            || f32::from(y - press.start_y).abs() < REORDER_THRESHOLD
        {
            return;
        }
        let (peer, start_y) = (press.peer, f32::from(press.start_y));
        self.row_press = None;
        let order = self.pinned_order();
        if order.len() < 2 || !order.contains(&peer) {
            return;
        }
        // `startReorderPinned`: yadd animates from 0 to the mouse.
        self.pin_drag = Some(PinDrag {
            peer,
            start_y,
            yadd: 0.,
            anim_from: 0.,
            anim_start: Some(Instant::now()),
            start_order: order,
        });
        self.update_pin_drag(f32::from(y), cx);
    }

    /// The current offset of a row sliding into place.
    pub(super) fn row_shift(&self, peer: PeerKey) -> f32 {
        match self.row_shifts.get(&peer) {
            Some((from, start)) => {
                let t = start.elapsed().as_secs_f32() / PINNED_SHIFT_DURATION.as_secs_f32();
                if t >= 1. {
                    0.
                } else {
                    from * (1. - sine_in_out(t))
                }
            }
            None => 0.,
        }
    }

    /// `updateReorderPinned`: the dragged chat swaps places with a neighbour once it
    /// covers half of it; the neighbour slides into the freed slot.
    pub(super) fn update_pin_drag(&mut self, y: f32, cx: &mut Context<Self>) {
        let Some(mut drag) = self.pin_drag.take() else {
            return;
        };
        let pinned = self.dialogs.iter().take_while(|d| d.pinned).count();
        let Some(mut index) = self.dialogs[..pinned]
            .iter()
            .position(|d| d.peer == drag.peer)
        else {
            return;
        };
        // The dragged row's own height, and the one it jumps over (forums are higher).
        let narrow = f32::from(self.forum.is_some());
        let height = chat_rows::row_height(&self.dialogs[index], narrow);
        let now = Instant::now();
        let shown_was = drag.shown_yadd();
        let start_was = drag.start_y;
        while index > 0 {
            let over = chat_rows::row_height(&self.dialogs[index - 1], narrow);
            if drag.start_y - y < over / 2. {
                break;
            }
            self.dialogs.swap(index, index - 1);
            let displaced = self.dialogs[index].peer;
            let from = self.row_shift(displaced) - height;
            self.row_shifts.insert(displaced, (from, now));
            index -= 1;
            drag.start_y -= over;
        }
        while index + 1 < pinned {
            let over = chat_rows::row_height(&self.dialogs[index + 1], narrow);
            if y - drag.start_y < over / 2. {
                break;
            }
            self.dialogs.swap(index, index + 1);
            let displaced = self.dialogs[index].peer;
            let from = self.row_shift(displaced) + height;
            self.row_shifts.insert(displaced, (from, now));
            index += 1;
            drag.start_y += over;
        }
        drag.yadd = y - drag.start_y;
        // `yadd = anim::value(yaddWas - shiftHeight, ...)`: a running slide goes on
        // from where it was drawn.
        if drag.animating() {
            drag.anim_from = shown_was - (drag.start_y - start_was);
        }
        self.pin_drag = Some(drag);
        cx.notify();
    }

    /// The dragged chat is released: it slides into its slot, and a new order goes to
    /// the server (`savePinnedOrder`). No chat opens.
    pub(super) fn finish_pin_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.pin_drag.take() else {
            return;
        };
        self.row_shifts
            .insert(drag.peer, (drag.shown_yadd(), Instant::now()));
        self.suppress_open = true;
        let order = self.pinned_order();
        if order != drag.start_order {
            self.pinned_override = Some((order.clone(), Instant::now()));
            let _ = self.commands.send(Command::ReorderPinned(order));
        }
        cx.notify();
    }

    /// A chat-list row (`Dialogs::Ui::PaintRow`).
    /// `floating`: the dragged pinned chat, drawn over the list (pressed, so with the
    /// hover background); its own slot in the list stays empty.
    pub(super) fn render_dialog(
        &self,
        item: &DialogItem,
        floating: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_dialog_row(item, floating, RowUse::List, window, cx)
    }

    pub(super) fn render_dialog_row(
        &self,
        item: &DialogItem,
        floating: bool,
        place: RowUse<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let listed = matches!(place, RowUse::List);
        let boxed = matches!(place, RowUse::Boxed | RowUse::Sublist);
        // A topic's search is a column of its own beside the narrow list.
        let searched = matches!(place, RowUse::Filtered(_) | RowUse::Found(_));
        let beside = !boxed && !(searched && self.searching_topic());
        let narrow = beside && self.narrow(window);
        let ratio = if beside { self.rows_ratio(window) } else { 0. };
        // A found message's row is an ordinary one, whatever its chat is.
        let ordinary = matches!(place, RowUse::Found(_));
        let topics = (item.extra.topics.as_ref()).filter(|_| !ordinary && !narrow);
        let row_height = if ordinary {
            lg(DIALOG_ROW_HEIGHT)
        } else {
            chat_rows::row_height(item, ratio)
        };
        let text_top = if topics.is_some() {
            chat_rows::FORUM_TEXT_TOP
        } else {
            DIALOG_TEXT_TOP
        };
        if listed && !floating && self.pin_drag.as_ref().is_some_and(|d| d.peer == item.peer) {
            return div().h(gpui::px(row_height)).w_full().into_any_element();
        }
        let p = self.palette();
        // Only the chat list itself gets lighter beside a forum's topics.
        let list_bg = match place {
            RowUse::Filtered(_) | RowUse::Found(_) | RowUse::Boxed | RowUse::Sublist => {
                p.dialogs_bg
            }
            RowUse::List | RowUse::Community => self.list_bg(),
        };
        // A found message's row may show its sender: it is told by its chat.
        let opened = |f: &crate::bridge::search::FoundItem| {
            let chat = f.chat.item.peer;
            self.selected == Some(chat) && self.search_opened() == Some((chat, f.message.id))
        };
        // A forum with an open topic: the topic is the active one (`isRowActive`).
        let in_topic = item.rights.forum
            && (self.thread.as_ref())
                .is_some_and(|t| matches!(t.kind, threads::ThreadKind::Topic { .. }));
        let active = matches!(place, RowUse::Found(f) if opened(f))
            || self.selected == Some(item.peer)
                && !(in_topic && !searched)
                && match place {
                    RowUse::List => true,
                    RowUse::Filtered(_) => self.search_opened().is_none(),
                    RowUse::Found(_) | RowUse::Boxed | RowUse::Sublist => false,
                    RowUse::Community => true,
                };
        let (bg, name_fg, text_fg, date_fg, draft_fg, service_fg, icon_fg, sent_fg) = if active {
            (
                p.dialogs_bg_active,
                p.dialogs_name_fg_active,
                p.dialogs_text_fg_active,
                p.dialogs_date_fg_active,
                p.dialogs_draft_fg_active,
                p.dialogs_text_fg_service_active,
                p.dialogs_chat_icon_fg_active,
                p.dialogs_sent_icon_fg_active,
            )
        } else {
            (
                list_bg,
                p.dialogs_name_fg,
                p.dialogs_text_fg,
                p.dialogs_date_fg,
                p.dialogs_draft_fg,
                p.dialogs_text_fg_service,
                p.dialogs_chat_icon_fg,
                p.dialogs_sent_icon_fg,
            )
        };
        let bg = if floating && !active {
            p.dialogs_bg_over
        } else {
            bg
        };
        let peer = item.peer;
        let shift = if listed { self.row_shift(peer) } else { 0. };
        let found = match place {
            RowUse::Found(f) => Some(f.message.id),
            _ => None,
        };
        let draft = (!active && found.is_none())
            .then(|| self.draft_of(peer))
            .flatten();
        let has_draft = draft.is_some();
        // Unread badge: grey for muted chats (`UnreadBadgeStyle::muted`), the number as
        // `FormatUnreadCounter` writes it.
        let text_font = scale::font(FONT_SIZE);
        let unread_font = scale::font(UNREAD_FONT_SIZE);
        let badge_text = if narrow && item.unread > 999_999 {
            "99999+".to_string()
        } else {
            item.unread.to_string()
        };
        // `PaintUnreadBadge`: at least as wide as it is high, the number centered.
        let badge_width = (text_width(window, &badge_text, UNREAD_FONT_SIZE, FontWeight::BOLD)
            .ceil()
            + 2. * lg(UNREAD_PADDING))
        .max(lg(UNREAD_HEIGHT));
        // A community's counter is not for the narrow list.
        let counted = item.unread > 0 && !(narrow && item.extra.community.is_some());
        let badge = counted.then(|| {
            let badge_bg = match (active, item.muted || item.extra.archived) {
                (true, true) => p.dialogs_unread_bg_muted_active,
                (true, false) => p.dialogs_unread_bg_active,
                (false, true) => p.dialogs_unread_bg_muted,
                (false, false) => p.dialogs_unread_bg,
            };
            let badge_fg = if active {
                p.dialogs_unread_fg_active
            } else {
                p.dialogs_unread_fg
            };
            div()
                .w(dpx((badge_width * scale::get()).round()))
                .h(px(UNREAD_HEIGHT))
                .rounded(px(UNREAD_HEIGHT / 2.))
                .bg(c(badge_bg))
                .text_color(c(badge_fg))
                .text_size(unread_font.size)
                .line_height(unread_font.line_height())
                .font_weight(FontWeight::BOLD)
                .flex()
                .items_center()
                .justify_center()
                .child(badge_text)
        });
        let row = div()
            .id(SharedString::from(format!(
                "dialog-{:?}-{}-{listed}-{boxed}-{found:?}",
                peer.kind, peer.id
            )))
            .h(gpui::px(row_height))
            .w_full()
            .relative()
            .top(gpui::px(shift))
            .when(!boxed, |d| d.bg(c(bg)))
            .when(!boxed && !active && self.pin_drag.is_none(), |d| {
                d.hover(|s| s.bg(c(p.dialogs_bg_over)))
            })
            .cursor_pointer()
            .map(|row| self.row_clicks(row, item, place, cx))
            .children(
                (listed && !active)
                    .then(|| self.render_topics_bar(peer))
                    .flatten(),
            )
            .child(
                div()
                    .absolute()
                    .left(px(DIALOG_PADDING_X))
                    .top(px(DIALOG_PADDING_Y))
                    .child(
                        self.with_story_ring(
                            self.stories_ui
                                .of(peer)
                                .filter(|_| listed && !item.is_saved),
                            active,
                            |size| match &item.extra.community {
                                Some(_) => self.community_userpic(size, item),
                                None if item.extra.notes => self.notes_userpic(size, window),
                                None if peer
                                    == PeerKey::user(tdr_data::saved::HIDDEN_AUTHOR_ID) =>
                                {
                                    self.hidden_userpic(size, window)
                                }
                                None => self.chat_userpic(size, item),
                            },
                        ),
                    ),
            );
        // The online dot on the userpic's corner (`PaintCornerBadgeFrame`): a
        // `dialogsOnlineBadgeSize` circle at `dialogsOnlineBadgeSkip` from the corner,
        // its `dialogsOnlineBadgeStroke` outline cut out of the userpic (the row's
        // background shows). Not under a narrow row's counter.
        let counter_on_userpic = narrow && counted && !has_draft;
        let online = item
            .lastseen
            .is_some_and(|l| present::is_online(l, chrono::Local::now()));
        let row = if online && !counter_on_userpic {
            let photo = scale::device(DIALOG_PHOTO);
            let size = scale::device(10.);
            let stroke = scale::device(2.);
            let (x, y) = (photo - size, photo - scale::device(2.) - size);
            let ring_bg = if active {
                p.dialogs_bg_active
            } else if floating {
                p.dialogs_bg_over
            } else {
                list_bg
            };
            let dot_fg = if active {
                p.dialogs_online_badge_fg_active
            } else {
                p.dialogs_online_badge_fg
            };
            let left = scale::device(DIALOG_PADDING_X) + x - stroke / 2.;
            let top = scale::device(DIALOG_PADDING_Y) + y - stroke / 2.;
            row.group("dialog-row").child(
                div()
                    .absolute()
                    .left(dpx(left))
                    .top(dpx(top))
                    .size(dpx(size + stroke))
                    .rounded_full()
                    .bg(c(ring_bg))
                    .when(!active && !floating, |d| {
                        d.group_hover("dialog-row", |s| s.bg(c(p.dialogs_bg_over)))
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(dpx(size - stroke)).rounded_full().bg(c(dot_fg))),
            )
        } else if let Some(community) = item.extra.linked.filter(|key| {
            matches!(place, RowUse::List | RowUse::Filtered(_))
                && self.community_open != Some(*key)
                && !counter_on_userpic
        }) {
            let ring = if active {
                p.dialogs_bg_active
            } else if floating {
                p.dialogs_bg_over
            } else {
                list_bg
            };
            row.child(self.render_community_badge(ring, lg(DIALOG_PADDING_X)))
                // The userpic with the badge opens the community.
                .child(
                    div()
                        .id(SharedString::from(format!("linked-{}", peer.id)))
                        .absolute()
                        .left(px(DIALOG_PADDING_X))
                        .top(px(DIALOG_PADDING_Y))
                        .size(px(DIALOG_PHOTO))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if !std::mem::take(&mut this.suppress_open) {
                                this.show_community(community);
                                cx.notify();
                            }
                        })),
                )
        } else {
            row
        };
        // The unread top of the badge, aligned to the text line's baseline
        // (`PaintWideCounter` / `PaintNarrowCounter`).
        let badge_top = |text_top: f32| {
            let top = scale::device(text_top) + text_font.ascent * scale::get()
                - unread_font.ascent * scale::get()
                - ((scale::device(UNREAD_HEIGHT) - unread_font.height * scale::get()) / 2.).floor();
            dpx(top.round())
        };
        if narrow {
            // Userpics only; the counter sits on the userpic's bottom right corner
            // (`PaintNarrowCounter`), hidden while there is a draft.
            return row
                .children(badge.filter(|_| !has_draft).map(|b| {
                    div()
                        .absolute()
                        .top(px(DIALOG_PADDING_Y + DIALOG_PHOTO - UNREAD_HEIGHT))
                        .left(dpx(scale::device(DIALOG_PADDING_X)
                            + scale::device(DIALOG_PHOTO)
                            - (badge_width * scale::get()).round()))
                        .child(b)
                }))
                .into_any_element();
        }
        // Right of the name: the date at the padding, the send state in
        // `dialogsSendStateSkip` before it (`PaintRowTopRight`, `sendStateIcon`).
        let date_width = text_width(window, &item.time, DATE_FONT_SIZE, FontWeight::NORMAL).ceil();
        let date_right = lg(DIALOG_PADDING_X);
        let mut name_right = date_right + date_width + lg(DIALOG_DATE_SKIP);
        let send_state = item.last_read.filter(|_| !has_draft).map(|read| {
            // dialogsSentIcon / dialogsReceivedIcon: offsets (10, 4) and (5, 4).
            let (kind, offset_x) = if read {
                (Icon::DialogsReceived, 5.)
            } else {
                (Icon::DialogsSent, 10.)
            };
            name_right += lg(DIALOG_SEND_STATE_SKIP);
            let left_from_right = name_right - lg(offset_x);
            let icon = icon(kind, sent_fg, window);
            div()
                .absolute()
                .top(gpui::px(lg(DIALOG_NAME_TOP) + lg(4.)))
                .right(gpui::px(left_from_right - icon_width(kind, window)))
                .child(icon)
        });
        // Group / channel / bot icon at the name's left (`ChatTypeIcon`, offsets
        // (1, 4) and (3, 4)); the name follows after `dialogsChatTypeSkip`.
        // An organization's verification takes its place.
        let verified = self.verification(item.verification, active, CHAT_TYPE_SKIP);
        let type_icon = chat_type_icon(item)
            .filter(|_| verified.is_none() && !item.is_saved && !item.is_replies);
        let name_left = lg(DIALOG_NAME_LEFT)
            + type_icon.map_or(0., |(kind, offset)| {
                lg(offset) + icon_width(kind, window) + lg(CHAT_TYPE_SKIP)
            })
            + verified.as_ref().map_or(0., |(_, w)| *w);
        let verified = verified.map(|(icon, _)| {
            icon.absolute()
                .left(px(DIALOG_NAME_LEFT))
                .top(px(DIALOG_NAME_TOP))
        });
        let type_icon = type_icon.map(|(kind, offset)| {
            div()
                .absolute()
                .left(gpui::px(lg(DIALOG_NAME_LEFT) + lg(offset)))
                .top(gpui::px(lg(DIALOG_NAME_TOP) + lg(4.)))
                .child(icon(kind, icon_fg, window))
        });
        // "Open" of a bot with a mini app, in place of the pin (`MaybeBotWithApp`).
        let app = (item.extra.main_app && item.unread == 0 && found.is_none()).then(|| {
            self.render_open_app(active, format!("open-app-{}-{listed}", peer.id), window, cx)
        });
        // The text line ends before the badge or the pin.
        let pinned = item.unread == 0 && item.pinned && app.is_none();
        let first_w = if let Some((_, w)) = &app {
            w + lg(UNREAD_PADDING)
        } else if badge.is_some() {
            badge_width + lg(UNREAD_PADDING)
        } else if pinned {
            icon_width(Icon::DialogsPinned, window) + lg(UNREAD_PADDING)
        } else {
            0.
        };
        // `PaintBadges`: the reaction's heart left of the counter
        // (`dialogsUnreadReaction`, grey in a muted chat).
        let heart = (item.unread_reactions > 0).then(|| {
            let color = if active {
                p.dialogs_name_fg_active
            } else if item.muted || item.extra.archived {
                // `adjustBadgesStateByFolder`: all of the archive is muted.
                p.dialogs_unread_bg_muted
            } else {
                p.dialogs_reaction_icon_fg
            };
            div()
                .absolute()
                .right(gpui::px(lg(DIALOG_PADDING_X) + first_w))
                .top(badge_top(text_top))
                .child(icon(Icon::DialogsUnreadReaction, color, window))
        });
        let text_right = lg(DIALOG_PADDING_X)
            + first_w
            + if heart.is_some() {
                icon_width(Icon::DialogsUnreadReaction, window) + lg(UNREAD_PADDING)
            } else {
                0.
            };
        // A forum's row has no "typing...".
        let action = (topics.is_none())
            .then(|| self.render_row_action(item, service_fg, window))
            .flatten();
        let plain = draft.is_none();
        let last_line = match draft {
            _ if action.is_some() => div().children(action),
            Some(d) => div()
                .flex()
                .child(div().flex_none().text_color(c(draft_fg)).child("Draft: "))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_color(c(text_fg))
                        .child(one_line(d)),
                ),
            None if item.extra.community.is_some() => {
                let (text, marked) = archive::community_text(item.extra.community.as_ref());
                let mark = if active {
                    p.dialogs_text_fg_active
                } else {
                    p.dialogs_archive_fg
                };
                div()
                    .text_color(c(text_fg))
                    .child(one_line(text).marked(marked, mark))
            }
            // In a forum the sender's name has the names' color
            // (`dialogsTextPaletteInTopic`).
            None if topics.is_some() => self.render_last_line(&item.last, text_fg, name_fg, window),
            None => self.render_last_line(&item.last, text_fg, service_fg, window),
        };
        let line_room = self.row_room(boxed, window) - lg(DIALOG_NAME_LEFT) - text_right;
        let last_line = match topics {
            Some(topics) => self.render_forum_lines(
                item,
                topics,
                (last_line, plain && !boxed),
                active,
                line_room,
                window,
                cx,
            ),
            None => last_line,
        };
        let pin_fg = if active {
            p.dialogs_unread_bg_muted_active
        } else {
            p.dialogs_unread_bg_muted
        };
        row.children(type_icon)
            .children(verified)
            .child(
                div()
                    .absolute()
                    .left(gpui::px(name_left))
                    .right(gpui::px(name_right))
                    .top(px(DIALOG_NAME_TOP))
                    .h(text_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(name_fg))
                    .child(self.name_with_badge(&item.name, item.badge, active, window)),
            )
            .children(send_state)
            .child(
                div()
                    .absolute()
                    .right(gpui::px(date_right))
                    .top(px(DIALOG_NAME_TOP))
                    .text_size(scale::font(DATE_FONT_SIZE).size)
                    .text_color(c(date_fg))
                    .child(item.time.clone()),
            )
            .child(
                div()
                    .absolute()
                    .left(px(DIALOG_NAME_LEFT))
                    .right(gpui::px(text_right))
                    .top(px(text_top))
                    .when(topics.is_none(), |d| d.h(text_font.line_height()))
                    .when(topics.is_some(), |d| d.bottom_0())
                    .child(last_line),
            )
            .children(badge.map(|b| {
                div()
                    .absolute()
                    .right(px(DIALOG_PADDING_X))
                    .top(badge_top(text_top))
                    .child(b)
            }))
            .children(app.map(|(button, _)| {
                button
                    .absolute()
                    .right(px(DIALOG_PADDING_X))
                    .top(px(Self::OPEN_APP_TOP))
            }))
            .children(heart)
            .when(pinned, |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(DIALOG_PADDING_X))
                        .top(px(text_top))
                        .child(icon(Icon::DialogsPinned, pin_fg, window)),
                )
            })
            .into_any_element()
    }

    /// The width of a chat's row.
    pub(super) fn row_room(&self, boxed: bool, window: &Window) -> f32 {
        if boxed {
            let size = window.viewport_size();
            let (_, _, width, _) =
                Self::settings_geometry(f32::from(size.width), f32::from(size.height));
            width - lg(12.) - lg(8.)
        } else {
            self.dialogs_width(window)
        }
    }

    /// What the mouse does to a chat's row.
    pub(super) fn row_clicks(
        &self,
        row: gpui::Stateful<gpui::Div>,
        item: &DialogItem,
        place: RowUse<'_>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let peer = item.peer;
        match place {
            RowUse::Boxed => row,
            RowUse::Sublist => {
                let over = self.palette().window_bg_over;
                row.hover(move |s| s.bg(c(over))).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.open_saved_from(peer, window, cx);
                    },
                ))
            }
            RowUse::Community => {
                let menu = item.clone();
                row.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        this.open_row_menu(&menu, false, e.position);
                        cx.notify();
                    }),
                )
            }
            RowUse::List => row
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, _| {
                        this.row_pressed(peer, e.position.y)
                    }),
                )
                .on_mouse_down(MouseButton::Right, {
                    let menu = item.clone();
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        this.open_row_menu(&menu, true, e.position);
                        cx.notify();
                    })
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !std::mem::take(&mut this.suppress_open) {
                        this.open(peer, window, cx);
                    }
                })),
            RowUse::Filtered(chat) => {
                let (chosen, menu) = (chat.clone(), chat.clone());
                row.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                            window.prevent_default();
                            this.open_list_menu(&menu, false, e.position);
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_filtered_peer(&chosen, window, cx);
                    }))
            }
            RowUse::Found(found) => {
                let (chosen, menu) = (found.clone(), found.chat.clone());
                row.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                            window.prevent_default();
                            this.open_list_menu(&menu, true, e.position);
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_found_message(&chosen, window, cx);
                    }))
            }
        }
    }

    /// A chat list row's last message (`MessageView::paint`): the sender, the
    /// media's mini pictures, then the media kind (or a service text) in the
    /// accent color and the text, cut on one line.
    pub(super) fn render_last_line(
        &self,
        last: &crate::bridge::LastLine,
        text_fg: tdr_theme::Color,
        service_fg: tdr_theme::Color,
        window: &Window,
    ) -> gpui::Div {
        let (full, colored, spoilers, custom, formats) = match &last.accent {
            Some(accent) if last.text.is_empty() => (
                accent.clone(),
                std::iter::once(0..accent.len()).collect(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ),
            Some(accent) => {
                let shift = accent.len() + 1;
                (
                    format!("{accent} {}", last.text),
                    std::iter::once(0..last.accent_colored()).collect(),
                    last.spoilers
                        .iter()
                        .map(|r| r.start + shift..r.end + shift)
                        .collect(),
                    last.custom
                        .iter()
                        .map(|(r, id)| (r.start + shift..r.end + shift, *id))
                        .collect(),
                    last.formats
                        .iter()
                        .map(|(r, f)| (r.start + shift..r.end + shift, *f))
                        .collect(),
                )
            }
            None => (
                last.text.clone(),
                Vec::new(),
                last.spoilers.clone(),
                last.custom.clone(),
                last.formats.clone(),
            ),
        };
        let shift = full.len() - last.text.len();
        // `_hasPlainLinkAtBegin`: the first colored range is the first of the
        // entities (a found word may be further in the line).
        let colored_first = last.accent.is_some() || !last.marks.is_empty();
        let colored: Vec<_> = Iterator::chain(
            colored.into_iter(),
            last.marks.iter().map(|r| r.start + shift..r.end + shift),
        )
        .collect();
        let with_images = !last.images.is_empty();
        let images = with_images.then(|| {
            div()
                .flex_none()
                .flex()
                .gap(px(media::MINI_PREVIEW_SKIP))
                .pt(px(media::MINI_PREVIEW_TOP))
                // After the sender `dialogsMiniPreviewSkip + Right` (unless
                // the forward arrow is there), after the pictures `Skip + Right`.
                .when(last.prefix.is_some() && !last.forwarded, |d| {
                    d.ml(px(media::MINI_PREVIEW_SKIP + media::MINI_PREVIEW_RIGHT))
                })
                .mr(px(media::MINI_PREVIEW_SKIP + media::MINI_PREVIEW_RIGHT))
                .children(
                    last.images
                        .iter()
                        .map(|image| self.preview_mini(image, window)),
                )
        });
        // `dialogsMiniForward`: the arrow, in the link color before a colored
        // start (`_hasPlainLinkAtBegin`), `skipText` / `skipMedia` after it.
        let forward = last.forwarded.then(|| {
            let color = if colored_first && !with_images {
                service_fg
            } else {
                text_fg
            };
            div()
                .flex_none()
                .pt(px(1.))
                .mr(px(if with_images { 2. } else { 1. }))
                .child(icon(Icon::MiniForward, color, window))
        });
        // `dialogsMiniAudioIcon` / `dialogsMiniFileIcon` before the name
        // (`IconEmoji` with `margins(0, 1, 3, 0)`), and the unplayed voice
        // message's dot (`dialogsUnreadMediaDotEmoji`: 6 px, `margins(1, 7, 2, 0)`).
        let type_icon = last.type_icon.map(|kind| {
            let kind = match kind {
                crate::bridge::TypeIcon::Audio => Icon::MiniAudio,
                crate::bridge::TypeIcon::File => Icon::MiniFile,
                crate::bridge::TypeIcon::Invoice => Icon::MiniInvoice,
                crate::bridge::TypeIcon::Poll => Icon::MiniPoll,
                crate::bridge::TypeIcon::Gift => Icon::MiniGift,
            };
            div()
                .flex_none()
                .pt(px(1.))
                .mr(px(3.))
                .child(icon(kind, service_fg, window))
        });
        let dot = last.unread_dot.then(|| {
            div()
                .flex_none()
                .ml(px(1.))
                .mt(px(7.))
                // `padding.right` and the space after the emoji.
                .mr(gpui::px(
                    lg(2.) + text_width(window, " ", FONT_SIZE, FontWeight::NORMAL),
                ))
                .size(px(6.))
                .rounded_full()
                .bg(c(service_fg))
        });
        div()
            .flex()
            .children(last.prefix.as_ref().map(|name| {
                // A short first name: plain text (one_line needs a sized parent),
                // unless it has emoji, which are images.
                let text = if with_images && !last.forwarded {
                    format!("{name}:")
                } else {
                    format!("{name}:\u{a0}")
                };
                let prefix = div().flex_none().text_color(c(service_fg));
                if crate::emoji::find_all(&text).is_empty() {
                    prefix.child(text)
                } else {
                    let w = text_width_emoji(window, &text, FONT_SIZE, FontWeight::NORMAL);
                    prefix.w(gpui::px(w.ceil() + 1.)).child(one_line(text))
                }
            }))
            .children(forward)
            .children(images)
            .children(type_icon)
            .children(dot)
            .child(
                div().flex_1().min_w(px(0.)).text_color(c(text_fg)).child(
                    one_line(full)
                        .colored(colored, service_fg)
                        .spoilers(spoilers, text_fg)
                        .custom_emoji(custom)
                        .formatted(formats),
                ),
            )
    }
}
