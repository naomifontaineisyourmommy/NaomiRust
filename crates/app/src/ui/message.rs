//! One message: its row, the bubble and everything around it.

use super::*;

/// `bubble_tail` in style pixels.
pub(super) const TAIL_SIZE: (f32, f32) = (6., 10.);

/// The bubble tail filled in `bounds` (mirrored for the right side): an image of
/// the tail at its device size (`icons::bubble_tail_image`).
pub(super) fn paint_tail(
    bounds: gpui::Bounds<Pixels>,
    right_side: bool,
    fill: Rgba,
    window: &mut Window,
) {
    if crate::profile::off("tails") {
        return;
    }
    let scale = window.scale_factor();
    let w = (f32::from(bounds.size.width) * scale).round().max(1.) as u32;
    let h = (f32::from(bounds.size.height) * scale).round().max(1.) as u32;
    let to = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    let rgba = (to(fill.r) << 24) | (to(fill.g) << 16) | (to(fill.b) << 8) | to(fill.a);
    let image = crate::icons::bubble_tail_image(right_side, rgba, w, h);
    let pad = crate::icons::TAIL_PAD as f32 / scale;
    // GPUI floors an image's place: a hair under a whole pixel it would leave a
    // gap between the tail and the bubble. The side at the bubble decides.
    let snap = |v: f32| ((v * scale).round() + 0.01) / scale;
    let left = if right_side {
        snap(f32::from(bounds.left()))
    } else {
        snap(f32::from(bounds.right())) - w as f32 / scale
    };
    let top = snap(f32::from(bounds.bottom())) - h as f32 / scale;
    let at = gpui::Bounds::new(
        point(gpui::px(left - pad), gpui::px(top - pad)),
        gpui::size(
            gpui::px((w + 2 * crate::icons::TAIL_PAD) as f32 / scale),
            gpui::px((h + 2 * crate::icons::TAIL_PAD) as f32 / scale),
        ),
    );
    let _ = window.paint_image(at, gpui::Corners::default(), image, 0, false);
}

/// A grey rounded "service" pill (dates, service messages, `msgServiceBg`).
pub(super) fn service_pill(p: &Palette, text: impl IntoElement, width: f32) -> gpui::Div {
    div()
        .relative()
        .flex_none()
        .w(px(width + 2. * SERVICE_PADDING_X))
        .px(px(SERVICE_PADDING_X))
        .pt(px(SERVICE_PADDING_TOP))
        .pb(px(SERVICE_PADDING_BOTTOM))
        .rounded(px(11.))
        .bg(c(p.msg_service_bg))
        .text_color(c(p.msg_service_fg))
        .font_weight(FontWeight::SEMIBOLD)
        .text_center()
        .child(text)
}

/// `ElementHighlighter::AnimationManager` with a part of the text: how much the
/// highlight has gathered there and its opacity (`None`: over).
pub(super) fn found_progress(t: Duration) -> Option<(f32, f32)> {
    let part = |from: Duration, long: Duration| {
        (t.saturating_sub(from).as_secs_f32() / long.as_secs_f32()).min(1.)
    };
    let gather = 2 * HIGHLIGHT_IN;
    let leave = gather + HIGHLIGHT_COLLAPSE + HIGHLIGHT_OUT;
    if t >= leave + HIGHLIGHT_IN {
        return None;
    }
    let shown = part(Duration::ZERO, HIGHLIGHT_IN) - part(leave, HIGHLIGHT_IN);
    Some((part(gather, HIGHLIGHT_COLLAPSE), shown))
}

/// The width dates, service messages and the "Unread messages" text are centered in:
/// the whole chat, or in a wide chat (≥ 880 px) the message column at its left edge,
/// where every message is (`ServiceMessagePainter::PaintPreparedDate`,
/// `Service::countGeometry`).
pub(super) fn service_column(chat_width: f32) -> f32 {
    if chat_width >= CHAT_WIDE_WIDTH {
        chat_width.min(WIDE_CHAT_COLUMN)
    } else {
        chat_width
    }
}

/// What is beside or over media without a bubble
/// (`UnwrappedMedia::surroundingInfo`).
pub(super) struct Surrounding {
    pub(super) on_top: bool,
    /// How much higher than its media the message is.
    pub(super) added: f32,
    pub(super) width: f32,
    pub(super) height: f32,
    /// The lines of "Forwarded from ...".
    pub(super) forwarded: Vec<String>,
    pub(super) reply: Option<reply_box::ReplyLayout>,
}

impl MainView {
    /// The highlight of a jumped-to message (`ElementHighlighter`): fades in, then
    /// slowly out; a found message's gathers into the found words (`found_part`).
    pub(super) fn highlight_opacity(&self) -> Option<(i32, f32)> {
        let (id, start) = self.highlight?;
        let t = start.elapsed();
        if self.found_range(id).is_some() {
            let (collapsion, opacity) = found_progress(t)?;
            return Some((id, opacity * (1. - collapsion)));
        }
        let opacity = if t < HIGHLIGHT_IN {
            t.as_secs_f32() / HIGHLIGHT_IN.as_secs_f32()
        } else if t < HIGHLIGHT_IN + HIGHLIGHT_OUT {
            1. - (t - HIGHLIGHT_IN).as_secs_f32() / HIGHLIGHT_OUT.as_secs_f32()
        } else {
            return None;
        };
        Some((id, opacity))
    }

    /// The words the message was found by (`SearchHighlightId`).
    pub(super) fn found_range(&self, id: i32) -> Option<std::ops::Range<usize>> {
        let (_, query) = self.highlight_query.as_ref().filter(|q| q.0 == id)?;
        let item = self.messages.iter().find(|m| m.id == id)?;
        tdr_data::search::first_highlight(&item.text, query)
    }

    pub(super) fn found_part(&self, id: i32) -> Option<crate::rich_text::FoundPart> {
        let (_, start) = self.highlight.filter(|h| h.0 == id)?;
        let (collapsion, opacity) = found_progress(start.elapsed())?;
        if collapsion <= 0. {
            return None;
        }
        Some(crate::rich_text::FoundPart {
            range: self.found_range(id)?,
            collapsion,
            opacity,
        })
    }

    /// Whether messages `a` and `b` (in this order) belong to one group: same author,
    /// close in time, same day, no service message or unread bar between.
    pub(super) fn attached(pane: PaneRef, a: &MessageItem, b: &MessageItem) -> bool {
        a.service.is_none()
            && b.service.is_none()
            && a.post.is_none()
            && b.post.is_none()
            && a.out == b.out
            && a.author == b.author
            && (b.date - a.date).abs() < ATTACH_SECONDS
            && present::day_of(a.date) == present::day_of(b.date)
            && pane.unread_bar != Some(b.id)
    }

    /// The open chat's message `i`.
    pub(super) fn render_message(
        &self,
        i: usize,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let pane = PaneRef {
            peer: self.selected,
            messages: &self.messages,
            unread_bar: self.unread_bar,
            highlight: self.highlight_opacity(),
            live: true,
            page: None,
            thread_root: self.thread.as_ref().and_then(|t| t.root),
        };
        let element = self.render_message_in(pane, i, window, view);
        let element = self.with_gaps(i, element);
        let Some(id) = self.messages.get(i).map(|m| m.id) else {
            return element;
        };
        // The flying copy stands for it (`hasAnimatedMessage`).
        let element = if self.flying_id() == Some(id) {
            div().opacity(0.).child(element).into_any_element()
        } else if let Some(f) = self.media_flight.as_ref().filter(|f| f.msg_id == id) {
            let round = f.surrounding();
            div().opacity(round).child(element).into_any_element()
        } else {
            element
        };
        match self.reveal_clip(id) {
            Some(clip) => {
                let heights = self.reveal_heights.clone();
                div()
                    .h(gpui::px(clip))
                    .overflow_hidden()
                    .child(
                        div()
                            .relative()
                            .child(
                                canvas(
                                    move |bounds, _, _| {
                                        heights
                                            .borrow_mut()
                                            .insert(id, f32::from(bounds.size.height));
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .size_full(),
                            )
                            .child(element),
                    )
                    .into_any_element()
            }
            None => element,
        }
    }

    /// Message `i` of the chat drawn beside the open one during a slide.
    pub(super) fn render_slide_message(
        &self,
        i: usize,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let Some(slide) = &self.slide else {
            return div().into_any_element();
        };
        let pane = PaneRef {
            peer: Some(slide.pane.peer),
            messages: &slide.pane.messages,
            unread_bar: slide.pane.unread_bar,
            highlight: None,
            live: false,
            page: None,
            thread_root: slide.pane.thread.as_ref().and_then(|t| t.root),
        };
        self.render_message_in(pane, i, window, view)
    }

    /// A message row: a date divider when the day changes, the "Unread messages" bar,
    /// then the message — a bubble or a service line.
    pub(super) fn render_message_in(
        &self,
        pane: PaneRef,
        i: usize,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        self.render_message_wide(pane, i, self.chat_width(window), window, view)
    }

    /// Under the messages: what an empty chat shows stands in the middle of it.
    pub(super) fn about_padding(&self) -> f32 {
        let about = (self.messages.iter()).all(|m| crate::bridge::about::is_about(m.id));
        if self.messages.is_empty() || !about {
            return lg(LIST_PADDING);
        }
        let heights: Option<f32> = (0..self.messages.len())
            .map(|i| {
                Some(f32::from(
                    self.messages_state.bounds_for_item(i)?.size.height,
                ))
            })
            .sum();
        let room = f32::from(self.messages_state.viewport_bounds().size.height);
        match heights {
            Some(h) => ((room - h) / 2.).round().max(lg(LIST_PADDING)),
            None => {
                crate::repaint::after_ms(1);
                lg(LIST_PADDING)
            }
        }
    }

    /// The same in a list `chat_width` wide.
    pub(super) fn render_message_wide(
        &self,
        pane: PaneRef,
        i: usize,
        chat_width: f32,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let Some(item) = pane.messages.get(i) else {
            return div().into_any_element();
        };
        let p = self.palette();
        let column = service_column(chat_width);
        let about = crate::bridge::about::is_about(item.id);
        let day = present::day_of(item.date).filter(|_| !about);
        let new_day = i == 0 || present::day_of(pane.messages[i - 1].date) != day;
        let today = chrono::Local::now().date_naive();
        let divider = new_day.then_some(day).flatten().map(|day| {
            let text = present::day_divider(day, today);
            let w = text_width(window, &text, FONT_SIZE, FontWeight::SEMIBOLD).ceil() + 1.;
            div()
                .w(px(column))
                .flex()
                .justify_center()
                .pt(px(SERVICE_MARGIN_TOP))
                .pb(px(SERVICE_MARGIN_BOTTOM))
                // The open chat's float over the list (`render_dates`).
                .child(service_pill(p, text, w).when(pane.live, |d| d.invisible()))
        });
        // The bar spans the chat; its text is centered in the service column.
        let unread_bar = (pane.unread_bar == Some(item.id)).then(|| {
            div()
                .w_full()
                .mt(px(UNREAD_BAR_MARGIN))
                .h(px(UNREAD_BAR_HEIGHT))
                .flex()
                .items_center()
                .bg(c(p.history_unread_bar_bg))
                .border_t_1()
                .border_b_1()
                .border_color(c(p.history_unread_bar_border))
                .text_color(c(p.history_unread_bar_fg))
                .font_weight(FontWeight::SEMIBOLD)
                .child(
                    div()
                        .w(px(column))
                        .flex()
                        .justify_center()
                        .child("Unread messages"),
                )
        });
        let body = match &item.service {
            Some(text) => {
                let w = column - 2. * SERVICE_MARGIN_X - 2. * SERVICE_PADDING_X;
                div()
                    .relative()
                    .w(px(column))
                    .flex()
                    .flex_col()
                    .items_center()
                    .pt(px(SERVICE_MARGIN_TOP))
                    .pb(px(SERVICE_MARGIN_BOTTOM))
                    .child(match &item.community {
                        _ if item.gift.is_some() => {
                            let card = item.gift.as_ref().map(Arc::as_ref);
                            div().children(card.map(|card| {
                                self.render_gift_message(
                                    item, card, text, w, pane.live, window, view,
                                )
                            }))
                        }
                        // `hideServiceText`: a card has the text in it.
                        None if let Some(crate::bridge::card::MessageCard::Parts(card)) =
                            item.card.as_deref() =>
                        {
                            let key = (pane.peer.unwrap_or(PeerKey::user(0)), item.id);
                            self.render_service_card(card, key, window, view)
                        }
                        Some(card) => self.render_community_card(item.id, card, window, view),
                        None => self.service_text(item, text, w, pane.live, window, view),
                    })
                    .children(self.render_service_reactions(
                        (pane.peer, pane.live),
                        item,
                        lg(column - 2. * MSG_SIDE),
                        window,
                        view,
                    ))
                    .when(pane.live, |d| {
                        d.child(self.select.track(item.id, selection::Part::Row))
                    })
                    .into_any_element()
            }
            None => {
                let selected = pane.live && self.select.shows(item.id);
                self.with_selected_colors(selected, || {
                    self.render_bubble(pane, i, item, chat_width, window, view)
                })
            }
        };
        let body = if pane.live && item.service.is_none() {
            self.note_painted(item.id, body)
        } else {
            body
        };
        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .children(
                day.filter(|_| pane.live)
                    .map(|day| self.track_date(day, new_day)),
            )
            .children(divider)
            .children(unread_bar)
            .child(body)
            .into_any_element()
    }

    /// A message bubble. tdesktop's layouts: in a wide chat (≥ 880 px) every message is
    /// on the left with userpics; in a narrow one outgoing messages go right and userpics
    /// are shown for group members only. Consecutive messages of one author form a
    /// group: no gap, small corners on the group side, userpic and name once.
    ///
    /// Bubbles get an explicit width from the measured text: GPUI 0.2.2 otherwise
    /// measures wrapped text at one width and paints it at another.
    pub(super) fn render_bubble(
        &self,
        pane: PaneRef,
        i: usize,
        item: &MessageItem,
        chat_width: f32,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let p = self.palette();
        // Albums (`GroupedMedia`): the album's last message draws it, the
        // others nothing, with the first message's info: tdesktop's album is
        // its first item's view (`Element::refreshMedia`), and the date, the
        // views, the comments and the reactions are that message's.
        let Some(group) = media::album_of(pane.messages, i) else {
            return div().into_any_element();
        };
        let start = i + 1 - group.len();
        // The row's key for the mouse: its last message.
        let row_id = item.id;
        let selected = self.select.painting();
        let item: &MessageItem = group.first().copied().unwrap_or(item);
        let chat = pane.peer.and_then(|peer| self.chat_item(peer));
        let is_group = chat.is_some_and(|d| d.is_group());
        let is_saved = chat.is_some_and(|d| d.is_saved);
        let is_replies = chat.is_some_and(|d| d.is_replies);
        let wide = chat_width >= CHAT_WIDE_WIDTH;
        // `isCommentsRootView`: a post's copy over its comments is centered, as
        // wide as a message can be, without a userpic or a name.
        // So is a bot's description (`FakeAboutView`), without a time too.
        let about = crate::bridge::about::is_about(item.id);
        let comments_root = about || (pane.thread_root == Some(item.id) && item.original.is_some());
        let right_side = item.out && !wide && !comments_root;
        // `hasFromPhoto`: groups, and forwards from others in Saved Messages; posts
        // hide their author (`isPostHidingAuthor`).
        let post = item.post.as_ref();
        let with_userpic = post.is_none()
            && !comments_root
            && (wide || ((is_group || is_saved || is_replies) && !item.out));

        let prev_attached = start > 0 && Self::attached(pane, &pane.messages[start - 1], item);
        let next_attached = pane
            .messages
            .get(i + 1)
            .is_some_and(|n| Self::attached(pane, item, n));
        let plan = self.media_plan(item, &group);
        // The caption: an album's text is on one of its messages.
        let text_item = group
            .iter()
            .rev()
            .find(|m| !m.text.is_empty())
            .copied()
            .unwrap_or(item);

        let (bg, fg, date_fg) = if item.out {
            (p.msg_out_bg, p.history_text_out_fg, p.msg_out_date_fg)
        } else {
            (p.msg_in_bg, p.history_text_in_fg, p.msg_in_date_fg)
        };
        // The round button beside the bubble takes `msgPhotoSkip` more
        // (`countGeometry`: `contentWidth -= size + (msgPhotoSkip - size)`).
        // `displayGoToOriginal`: not inside a thread (`Context::Replies`).
        // In Replies "View in chat" under the bubble does it instead.
        // (media without a bubble keeps the round button).
        let unwrapped_plan = plan.as_ref().is_some_and(|p| p.unwrapped());
        let original = item.original.filter(|_| {
            pane.thread_root.is_none_or(crate::bridge::is_saved_root)
                && (!is_replies || unwrapped_plan)
        });
        let view_in_chat =
            (item.original).filter(|_| is_replies && post.is_none() && !unwrapped_plan);
        // The userpic only shifts the bubble (`contentLeft`): it takes nothing
        // from the width.
        let reserved = MSG_SIDE
            + MSG_MARGIN_FAR
            + if original.is_some() && with_userpic {
                MSG_PHOTO_SKIP
            } else {
                0.
            };
        let (pad_x, pad_y) = (lg(MSG_PADDING_X), lg(MSG_PADDING_Y));
        let max_text =
            (lg(MSG_MAX_WIDTH).min(chat_width - lg(reserved)) - 2. * pad_x).max(lg(120.));
        let text_font = scale::font(FONT_SIZE);
        let date_font = scale::font(DATE_FONT_SIZE);
        let sender = item.sender.as_ref().filter(|_| !prev_attached);
        // Media is not drawn yet: its caption stands in ("Photo", "Voice message").
        // Media not drawn yet: its caption stands in ("Photo", "Voice message").
        let media = item.media.as_ref().filter(|_| plan.is_none());
        // A text of only emoji is drawn large instead (`LargeEmoji`).
        let hides_text = matches!(
            plan,
            Some(media::Plan::Large(_))
                | Some(media::Plan::CustomEmoji { .. })
                | Some(media::Plan::Sticker { emoji: true, .. })
        );
        let unsupported = matches!(
            item.media_view.as_deref(),
            Some(tdr_data::media::MediaView::Unsupported)
        );
        let text = if hides_text {
            String::new()
        } else if unsupported {
            media::UNSUPPORTED.to_string()
        } else if text_item.text.is_empty() {
            media.cloned().unwrap_or_default()
        } else {
            text_item.text.clone()
        };
        let media_line = media.filter(|_| !item.text.is_empty());
        // `drawBubble`: stickers and the like never have one; a photo or a
        // video only with something else to show (`needsBubble`).
        let shown_reply = item
            .reply
            .as_ref()
            .filter(|r| pane.thread_root != Some(r.msg_id));
        let bubbleless = plan.as_ref().is_some_and(|p| {
            p.unwrapped()
                || (p.bubble_optional()
                    && text.is_empty()
                    && sender.is_none()
                    && item.forwarded.is_none()
                    && shown_reply.is_none()
                    && post.is_none_or(|p| p.comments.is_none())
                    && !comments_root)
        });
        // `UnwrappedMedia`: stickers and round videos have no bubble, so no
        // name; the forward, `via` and the reply go in a panel beside them
        // (`drawSurrounding`).
        let unwrapped_side = bubbleless && plan.as_ref().is_some_and(|p| p.unwrapped());
        let sender = sender.filter(|_| !unwrapped_side);
        let time_text = if item.edited {
            format!("edited {}", item.time)
        } else {
            item.time.clone()
        };
        // `BottomInfo::layoutDateText`: "Author, edited 12:30".
        let time_text = match post.and_then(|p| p.signature.as_ref()) {
            // `maxSignatureSize`: the author is cut to fit with the rest.
            Some(author) => {
                let after = format!(", {time_text}");
                let after_w = text_width(window, &after, DATE_FONT_SIZE, FontWeight::NORMAL);
                let room = lg(MAX_SIGNATURE_SIZE) - after_w;
                let fits =
                    |t: &str| text_width(window, t, DATE_FONT_SIZE, FontWeight::NORMAL) <= room;
                let name = if fits(author) {
                    author.clone()
                } else {
                    let mut chars: Vec<char> = author.chars().collect();
                    loop {
                        chars.pop();
                        let cut: String =
                            chars.iter().collect::<String>().trim_end().to_string() + "…";
                        if chars.is_empty() || fits(&cut) {
                            break cut;
                        }
                    }
                };
                format!("{name}{after}")
            }
            None => time_text,
        };
        // The views before it: the eye (`historyViewsWidth`) and the count, then
        // `historyViewsSpace`.
        let views = post
            .and_then(|p| p.views.clone())
            .or_else(|| item.views_text.clone());
        let views_w = views.as_ref().map_or(0., |v| {
            lg(VIEWS_WIDTH)
                + text_width(window, v, DATE_FONT_SIZE, FontWeight::NORMAL).ceil()
                + lg(VIEWS_SPACE)
        });
        // `displayRightActionComments`: media without a bubble (stickers,
        // round videos) get the round comments button beside them instead of
        // the bar under them.
        let right_comments = post
            .filter(|p| unwrapped_plan && p.comments.is_some())
            .map(|p| p.comments_small.clone());
        // `lng_replies_view_original`: Replies show the bar to their chat.
        let comments = post
            .and_then(|p| p.comments.clone())
            .filter(|_| !unwrapped_plan)
            .or_else(|| view_in_chat.map(|_| "View in chat".to_string()));
        // The button is as wide as its parts at least (less the bubble's padding).
        let repliers = post.map_or(&[][..], |p| p.repliers.as_slice());
        let comments_w = comments.as_ref().map_or(0., |t| {
            text_width(window, t, FONT_SIZE, FontWeight::SEMIBOLD)
                + lg(COMMENTS_SKIP_LEFT + COMMENTS_SKIP_TEXT + COMMENTS_SKIP_RIGHT)
                + if repliers.is_empty() {
                    icon_width(Icon::HistoryComments, window)
                } else {
                    threads::commenters_width(repliers.len())
                }
                + icon_width(Icon::HistoryCommentsOpen, window)
                - 2. * lg(MSG_PADDING_X)
        });
        let comments_h = if comments.is_some() {
            lg(COMMENTS_HEIGHT)
        } else {
            0.
        };
        // `BottomInfo`: the date, then `historySendStateSpace` for the checks. The text
        // ends with a skip block that size (`skipBlockWidth/Height`): on its last line
        // when it fits there, otherwise on a line of its own.
        let date_w = text_width(window, &time_text, DATE_FONT_SIZE, FontWeight::NORMAL).ceil();
        // `Flag::Pinned`: the pin between the views and the date
        // (`historyPinWidth`).
        let pin_w = if item.pinned { lg(PIN_WIDTH) } else { 0. };
        let info_w = views_w
            + pin_w
            + date_w
            + if item.read.is_some() {
                lg(SEND_STATE_SPACE)
            } else {
                0.
            };
        let skip_w = lg(MSG_DATE_SPACE) + info_w - lg(MSG_DATE_DELTA_X);
        let skip_h = date_font.height - lg(MSG_DATE_DELTA_Y);
        let (skip_w, skip_h) = if about { (0., 0.) } else { (skip_w, skip_h) };
        // `Poll::Footer::centeredOverlapsInfo`: a poll at the bubble's bottom.
        let plan = plan.map(|plan| match plan {
            media::Plan::Poll(mut poll) => {
                let pills = item.reactions.as_ref();
                let last = pills.is_none_or(|r| r.buttons.is_empty())
                    && (text.is_empty() || !text_item.invert_media);
                poll.info = if last { skip_w } else { 0. };
                media::Plan::Poll(poll)
            }
            plan => plan,
        });
        // The text (`rich_text`): its natural width has the skip block at its end.
        let text_key = (pane.peer.unwrap_or(PeerKey::user(0)), text_item.id);
        let caption_only = text_item.text.is_empty() || hides_text;
        let entities: &[crate::rich_text::TextEntity] = if caption_only {
            &[]
        } else {
            &text_item.entities
        };
        // Texts inside media (`Plan::Card`) keep their layout under the message's key.
        let measure_key = if text.is_empty() {
            (text_key.0, 0)
        } else {
            text_key
        };
        let measured = self.rich_measured(measure_key, &text, entities, window);
        // `refreshInfoSkipBlock`: with reactions the text has no skip block,
        // the reactions take it.
        // Pills going away stay until they are gone.
        let shown_reactions = self.shown_reactions(
            pane.peer,
            item.id,
            item.reactions.as_ref().filter(|r| !r.buttons.is_empty()),
        );
        let reactions = shown_reactions.as_ref().map(|(r, _)| r);
        let reactions_fx: &[reactions::PillFx] = shown_reactions
            .as_ref()
            .map_or(&[], |(_, fx)| fx.as_slice());
        // What acts in a profile's page too.
        let (page, touch) = (pane.page, pane.live || pane.page.is_some());
        // A link preview under the text takes the time after itself.
        // `Message::_invertMedia`: `invert_media` puts a caption above the
        // media (and a link preview above its text).
        let media_on_top = plan
            .as_ref()
            .map(|p| p.above_text() != (text_item.invert_media && !text.is_empty()));
        let media_below_text = !bubbleless && media_on_top == Some(false);
        // `embedReactionsInBubble`: media with the time over it at the
        // bubble's bottom has its reactions under the bubble.
        let reactions_outside = !bubbleless
            && plan.as_ref().is_some_and(|p| p.info_over())
            && !(media_on_top == Some(true) && !text.is_empty());
        let text_skip =
            if (reactions.is_some() && !reactions_outside) || text.is_empty() || media_below_text {
                (0., 0.)
            } else {
                (skip_w, skip_h)
            };
        let text_w = measured.natural_width(text_skip.0);
        let reactions_w = reactions.map_or(0., |r| {
            Self::reactions_max_width(r, skip_w, window).min(max_text)
        });
        // `HistoryMessageVia`: "via @bot" after the name, or alone when there
        // is no name; in the forward line when it is a forward.
        let via = item.via.as_ref().filter(|_| !unwrapped_side);
        // `RightBadge`: "channel" is not shown in the post's own thread.
        let badge = item
            .badge
            .as_ref()
            .filter(|b| !(b.channel && pane.thread_root.is_some()))
            .filter(|_| sender.is_some());
        let via_in_name = via.filter(|_| item.forwarded.is_none());
        let name_line = sender.is_some() || via_in_name.is_some();
        let via_w = via_in_name.map_or(0., |v| {
            text_width(
                window,
                &format!(" via {v}"),
                FONT_SIZE,
                FontWeight::SEMIBOLD,
            )
        });
        let badge_w = badge.map_or(0., |b| {
            let text_w = text_width(window, &b.text, FONT_SIZE, FontWeight::NORMAL);
            lg(MSG_PADDING_X)
                + match b.role {
                    crate::bridge::BadgeRole::User => text_w,
                    _ => (lg(TAG_BADGE_PADDING_X) * 2. + text_w).max(text_font.height - lg(1.)),
                }
        });
        // `_fromNameStatus`: not a channel's own on its posts.
        let name_status = sender
            .map(|_| item.author.badge)
            .filter(|b| *b != crate::bridge::PeerBadge::None)
            .filter(|_| item.author.key != pane.peer);
        let name_w = sender.map_or(0., |(name, _)| {
            text_width_emoji(window, name, FONT_SIZE, FontWeight::SEMIBOLD)
        }) + sender
            .and_then(|(_, color)| self.author_verification(item, *color))
            .map_or(0., |(_, w)| w)
            + name_status.map_or(0., |_| icon_width(Icon::PremiumStar, window))
            + via_w
            + badge_w;
        // "Forwarded from [userpic] Name" (`HistoryMessageForwarded::text`).
        // `lng_forwarded_story`: of a story, "Story from".
        let forwarded_from = match &item.forwarded {
            Some(f) if f.story => "Story from ",
            _ => "Forwarded from ",
        };
        let side_forwarded = item.forwarded.as_ref().filter(|_| unwrapped_side);
        let forwarded = item.forwarded.as_ref().filter(|_| !unwrapped_side);
        let forwarded_w = forwarded.map_or(0., |f| {
            text_width(window, forwarded_from, FONT_SIZE, FontWeight::SEMIBOLD)
                + f.author
                    .as_ref()
                    .map_or(0., |_| lg(FWD_USERPIC) + lg(FWD_USERPIC_SKIP))
                + text_width(window, &f.name, FONT_SIZE, FontWeight::SEMIBOLD)
        });
        let fwd_name = forwarded.map(|f| match via {
            Some(v) => format!("{} via {v}", f.name),
            None => f.name.clone(),
        });
        let media_w =
            media_line.map_or(0., |m| text_width(window, m, FONT_SIZE, FontWeight::NORMAL));
        // `Reply`: inside a thread its reply to the root is not shown.
        let reply = item
            .reply
            .as_ref()
            .filter(|r| pane.thread_root != Some(r.msg_id));
        let side_reply = reply.filter(|_| unwrapped_side);
        let reply = reply.filter(|_| !unwrapped_side);
        let reply_w = side_reply
            .or(reply)
            .map_or(0., |r| reply_box::max_width(r, window));
        // The media's width counts as the text's (it spans the whole bubble).
        let media_inner = plan.as_ref().filter(|_| !bubbleless).map_or(0., |p| {
            self.media_max_width(p, text_item, skip_w, window) - 2. * pad_x
        });
        // `performCountOptimalSize`: with media in the bubble the name, the
        // forward and the reply don't widen it (they are cut); photos,
        // videos and albums set its width (`enforceBubbleWidth`).
        let media_in_bubble = plan.as_ref().filter(|_| !bubbleless);
        let parts_w = if media_in_bubble.is_some() {
            0.
        } else {
            name_w.max(forwarded_w).max(reply_w)
        };
        let min_for_media = (info_w
            + 2. * (lg(media::DATE_IMG_DELTA) + lg(media::DATE_IMG_PADDING.0)))
        .max(if comments.is_some() {
            comments_w + 2. * pad_x
        } else {
            0.
        });
        let caption_w = if text.is_empty() {
            0.
        } else {
            text_w + 2. * pad_x
        };
        self.media_ui.avail.set(max_text + 2. * pad_x);
        let enforced = media_in_bubble.and_then(|p| {
            self.media_bubble_width(p, max_text + 2. * pad_x, caption_w, min_for_media)
        });
        let narrows = !text.is_empty() && media_in_bubble.is_some_and(Self::narrows_text);
        let least_text = if narrows {
            let least = media_inner.max(lg(MSG_MIN_WIDTH) - 2. * pad_x);
            self.narrow_width(measure_key, &measured, (least, text_w.min(max_text)))
        } else {
            text_w
        };
        // Whole device pixels; the text is laid out at this width.
        let inner = match enforced {
            Some(w) => w - 2. * pad_x,
            None => least_text
                .max(if reactions_outside { 0. } else { reactions_w })
                .max(parts_w)
                .max(media_w)
                .max(comments_w)
                .max(media_inner)
                .max(if comments_root { max_text } else { 0. })
                .min(max_text),
        };
        let inner = (inner * scale::get()).ceil() / scale::get();
        // `paintForwardedInfo`: on two lines when it does not fit on one.
        let fwd_lines: Vec<String> = fwd_name.as_ref().map_or(Vec::new(), |name| {
            let semibold = |t: &str| text_width(window, t, FONT_SIZE, FontWeight::SEMIBOLD);
            let userpic = lg(FWD_USERPIC) + lg(FWD_USERPIC_SKIP);
            let pic = forwarded
                .and_then(|f| f.author.as_ref())
                .map_or(0., |_| userpic);
            let first = inner - semibold(forwarded_from) - pic + 0.5;
            if semibold(name) <= first {
                return vec![name.clone()];
            }
            let mut lines = reply_box::wrap(name, (first, inner), 2, semibold);
            if lines
                .last()
                .is_some_and(|r| semibold(&name[r.clone()]) > inner)
            {
                // `breakEverywhere`.
                let fits = (name.char_indices().map(|(i, ch)| i + ch.len_utf8()))
                    .take_while(|end| semibold(&name[..*end]) <= first)
                    .last()
                    .unwrap_or(0);
                lines = vec![0..fits, fits..name.len()];
            }
            lines
                .into_iter()
                .map(|r| name[r].trim_start().to_string())
                .collect()
        });
        // Without a bubble the media has its own size (`UnwrappedMedia`).
        let bubbleless_size = plan.as_ref().filter(|_| bubbleless).map(|p| {
            let (w, h) = match (p, pane.peer) {
                (media::Plan::Round(_), Some(peer)) if pane.live => {
                    let side = self.round_side((peer, item.id), chat_width - lg(reserved));
                    (side, side)
                }
                _ => self.bubbleless_size(p, chat_width - lg(reserved)),
            };
            // `UnwrappedMedia::countCurrentSize`: on the right side the
            // time goes under small content.
            if right_side && p.unwrapped() {
                let info_h = 2. * lg(media::DATE_IMG_PADDING.1)
                    + f32::from(scale::font(media::DATE_FONT).line_height());
                let minimal = (lg(media::LARGE_EMOJI) + 2. * lg(media::LARGE_EMOJI_OUTLINE)).min(h);
                (w, h.max(minimal + lg(media::DATE_IMG_DELTA) + info_h))
            } else {
                (w, h)
            }
        });
        // `UnwrappedMedia::countCurrentSize`: the forward and the reply beside
        // the media, or over it when there is little place.
        let has_action = original.is_some() || post.is_some();
        let info_full = lg(MSG_REPLY_PADDING_LEFT) + info_w + 2. * lg(media::DATE_IMG_PADDING.0);
        let surrounding = bubbleless_size
            .filter(|_| side_forwarded.is_some() || side_reply.is_some())
            .map(|(media_w, media_h)| {
                let round = matches!(plan, Some(media::Plan::Round(_)));
                let pad = lg(MSG_REPLY_PADDING_LEFT);
                let fwd_pad = pad + lg(MSG_REPLY_PADDING_RIGHT);
                let fwd_text = side_forwarded.map(|f| format!("{forwarded_from}{}", f.name));
                let semibold =
                    |t: &str| text_width_emoji(window, t, FONT_SIZE, FontWeight::SEMIBOLD);
                let additional = info_full
                    .max(
                        fwd_text
                            .as_ref()
                            .map_or(0., |t| pad + fwd_pad + semibold(t)),
                    )
                    .max(side_reply.map_or(0., |_| pad + reply_w));
                let avail = chat_width - lg(reserved);
                let full = avail.min(lg(MSG_MAX_WIDTH)).min(media_w + additional);
                let least = additional.min(pad + lg(MSG_MIN_WIDTH) / 2.);
                let on_top = !round && media_w + least > full;
                let width = if on_top {
                    (full - pad).min(additional)
                } else {
                    let room = if round { avail } else { full };
                    (room - media_w - pad).min(additional).max(lg(60.))
                };
                let forwarded = fwd_text.map_or(Vec::new(), |t| {
                    let room = width - fwd_pad + 0.5;
                    reply_box::wrap(&t, (room, room), MAX_FORWARDED_LINES, semibold)
                        .into_iter()
                        .map(|r| t[r].to_string())
                        .collect()
                });
                let reply = side_reply.map(|r| reply_box::layout(r, width, window));
                let mut height = 0.;
                if !forwarded.is_empty() {
                    height += forwarded.len() as f32 * text_font.height + lg(MSG_REPLY_PADDING_TOP);
                    height += if reply.is_some() {
                        lg(reply_box::TOP) + lg(MSG_REPLY_PADDING_TOP)
                    } else {
                        lg(MSG_REPLY_PADDING_TOP)
                    };
                }
                height += reply.as_ref().map_or(0., |l| l.height);
                // Its height and the time under it; the media is at the bottom.
                let info_h = 2. * lg(media::DATE_IMG_PADDING.1) + date_font.height;
                let least_h = height + lg(media::DATE_IMG_DELTA) + info_h;
                let added = if on_top {
                    height + lg(MSG_MARGIN_BOTTOM)
                } else if round {
                    0.
                } else {
                    (least_h - media_h).max(0.)
                };
                Surrounding {
                    on_top,
                    added,
                    width,
                    height,
                    forwarded,
                    reply,
                }
            });
        // On the right the media stays at the top, the time under the panel.
        let bubbleless_size = match &surrounding {
            Some(s) if right_side && !s.on_top => bubbleless_size.map(|(w, h)| (w, h + s.added)),
            _ => bubbleless_size,
        };
        let top_added = surrounding
            .as_ref()
            .filter(|s| s.on_top || !right_side)
            .map_or(0., |s| s.added);
        let inner = bubbleless_size.map_or(inner, |(w, _)| w);
        let flush_top = !name_line && forwarded.is_none() && reply.is_none();
        let text_layout =
            self.rich_layout_flush(measure_key, &measured, inner, text_skip, flush_top);
        // `Message::resizeContentGetHeight`: a wrapped text without media
        // shrinks its bubble to its widest line, not under what else is in
        // the bubble (`_nonTextMaxWidth`).
        let (inner, text_layout) = {
            let non_text = reactions_w
                .max(parts_w)
                .max(media_w)
                .max(comments_w)
                .max(if comments_root { max_text } else { 0. });
            let shrunk = ((text_layout.real_width.max(non_text) * scale::get()).ceil()
                / scale::get())
            .min(inner);
            match (plan.is_none() && !text.is_empty() && shrunk < inner)
                .then(|| text_layout.narrowed(shrunk))
                .flatten()
            {
                Some(narrowed) => (shrunk, std::rc::Rc::new(narrowed)),
                None => (inner, text_layout),
            }
        };
        let text_h = if text.is_empty() {
            0.
        } else {
            text_layout.height
        };
        let reply = reply.map(|r| (r, reply_box::layout(r, inner, window)));
        let reply_h = reply.as_ref().map_or(0., |(_, l)| {
            lg(reply_box::TOP) + l.height + lg(reply_box::BOTTOM)
        });
        let reactions_layout = reactions.map(|r| {
            let layout = if reactions_outside {
                Self::layout_reactions(r, inner + 2. * pad_x, (0., 0.), false, window)
            } else {
                // Under unwrapped media they take the width of all there is
                // beside it too (`UnwrappedMedia::countCurrentSize`).
                let room = if unwrapped_side && !right_side {
                    let all = inner + info_full.max(surrounding.as_ref().map_or(0., |s| s.width));
                    all.max(reactions_w)
                        .min(chat_width - lg(reserved))
                        .min(lg(MSG_MAX_WIDTH))
                } else {
                    inner
                };
                let skip = if bubbleless {
                    (0., 0.)
                } else {
                    (skip_w, skip_h)
                };
                Self::layout_reactions(r, room, skip, !bubbleless, window)
            };
            (r, layout)
        });
        let reactions_h = reactions_layout
            .as_ref()
            .map_or(0., |(_, l)| lg(reactions::MEDIA_IN_BUBBLE_SKIP) + l.height);
        // Under the bubble: not in it.
        let (reactions_layout, outside_reactions, reactions_h) = if reactions_outside {
            (None, reactions_layout, 0.)
        } else {
            (reactions_layout, None, reactions_h)
        };

        let small = px(MSG_RADIUS_SMALL);
        let large = px(MSG_RADIUS_LARGE);
        // The group side is the one with the userpic (left) or, for outgoing messages in
        // a narrow chat, the right side. The last message of a group has a tail there,
        // where its bottom corner is square (`countMessageRounding`, `Corner::Tail`).
        // `skipTail`: the comments root has none.
        // Nor have messages with buttons under them: their bottom corners are
        // small (`countBubbleRounding`).
        let inline_keyboard = matches!(
            item.markup.as_deref(),
            Some(tdr_data::describe::Markup::Inline(rows)) if !rows.is_empty()
        );
        let no_tail = comments_root || inline_keyboard;
        let tail_corner = if next_attached {
            small
        } else if no_tail {
            large
        } else {
            px(0.)
        };
        let (tl, tr, bl, br) = if right_side {
            (
                large,
                if prev_attached { small } else { large },
                large,
                tail_corner,
            )
        } else {
            (
                if prev_attached { small } else { large },
                large,
                tail_corner,
                large,
            )
        };
        let (bl, br) = if inline_keyboard {
            (small, small)
        } else {
            (bl, br)
        };
        let shadow = if item.out {
            p.msg_out_shadow
        } else {
            p.msg_in_shadow
        };

        // The media (`Message::draw`'s `paintMedia`): the bubble's whole width,
        // its corners where it touches the bubble's edges, `mediaInBubbleSkip`
        // from what is around it.
        let info_line = media::InfoLine {
            views: views.clone(),
            pinned: item.pinned,
            time: time_text.clone(),
            read: item.read,
            sending: item.sending,
        };
        let media_key = (pane.peer.unwrap_or(PeerKey::user(0)), item.id);
        self.media_ui.unread.set(item.media_unread);
        self.media_ui
            .transcript
            .set(self.transcript_of(item.id).map(|t| {
                (
                    matches!(t.state, crate::bridge::TranscriptState::Done(_)) && t.shown,
                    t.running().then_some(t.started),
                )
            }));
        self.media_ui.item.set(Some(media_key));
        let last_self =
            item.out && !is_saved && !self.newer_available && i + 1 == pane.messages.len();
        self.media_ui.last_self.set(last_self && bubbleless);
        self.media_ui
            .locked
            .set(self.transcribe_locked(media_key.0));
        self.media_ui.skip_w.set(skip_w);
        let mut info_over: Option<media::InfoOver> = None;
        let mut media_h = 0.;
        let mut media_sticker_w = 0.;
        let mut media_above: Option<AnyElement> = None;
        let mut media_below: Option<AnyElement> = None;
        if let Some(plan) = &plan {
            if let Some((w, h)) = bubbleless_size {
                let unwrapped = plan.unwrapped();
                // `skipBubbleTail`: without a bubble no tail, the free
                // bottom corners are large (`countBubbleRounding`).
                let corners = gpui::Corners {
                    top_left: tl,
                    top_right: tr,
                    bottom_left: if next_attached { bl } else { large },
                    bottom_right: if next_attached { br } else { large },
                };
                let corners = if unwrapped {
                    gpui::Corners::default()
                } else {
                    corners
                };
                media_h = h;
                media_sticker_w = w;
                info_over = Some(if unwrapped {
                    media::InfoOver::Background
                } else {
                    media::InfoOver::Image
                });
                let element = self.render_media(
                    plan,
                    media_key,
                    (w, h),
                    corners,
                    (item.out, true, true),
                    window,
                );
                let round = matches!(plan, media::Plan::Round(_));
                media_above = Some(match (selected, unwrapped && !round) {
                    (false, _) => element,
                    // Stickers and large emoji are tinted (`msgStickerOverlay`):
                    // paler here.
                    (true, true) => div().opacity(0.6).child(element).into_any_element(),
                    (true, false) => div()
                        .relative()
                        .child(element)
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .w(gpui::px(w))
                                .h(gpui::px(if round { w } else { h }))
                                .bg(c(p.msg_select_overlay))
                                .map(|d| {
                                    if round {
                                        d.rounded_full()
                                    } else {
                                        d.rounded_tl(corners.top_left)
                                            .rounded_tr(corners.top_right)
                                            .rounded_bl(corners.bottom_left)
                                            .rounded_br(corners.bottom_right)
                                    }
                                }),
                        )
                        .into_any_element(),
                });
            } else {
                let above = media_on_top.unwrap_or(true);
                let has_text = !text.is_empty();
                let something_above =
                    name_line || forwarded.is_some() || reply.is_some() || (!above && has_text);
                // `updateMediaInBubbleState`: the comments bar does not count
                // (the media stays at the bottom, its corners square above it).
                let something_below =
                    (reactions.is_some() && !reactions_outside) || (above && has_text);
                let (top, bottom) = (!something_above, !something_below);
                let round_bottom = bottom && comments.is_none();
                let w = inner + 2. * pad_x;
                let mut h = self.media_height(plan, w, (top, bottom), inner, window);
                let long_info =
                    views.is_some() || item.edited || post.is_some_and(|p| p.signature.is_some());
                if bottom && self.file_info_line(plan, w, (info_w, long_info), window) {
                    h += skip_h;
                }
                media_h = h;
                let zero = gpui::px(0.);
                let corners = gpui::Corners {
                    top_left: if top { tl } else { zero },
                    top_right: if top { tr } else { zero },
                    bottom_left: if round_bottom { bl } else { zero },
                    bottom_right: if round_bottom { br } else { zero },
                };
                if bottom && plan.info_over() {
                    info_over = Some(media::InfoOver::Image);
                }
                let skip = lg(media::MEDIA_IN_BUBBLE_SKIP);
                // Over the bubble's padding where it touches its edges: laid
                // out shorter, drawn shifted (GPUI's layout mismeasures
                // negative margins in the list's rows).
                let cut_top = if top { pad_y } else { 0. };
                let cut_bottom = if bottom { pad_y } else { 0. };
                let element = div()
                    .relative()
                    .flex_none()
                    .left(gpui::px(-pad_x))
                    .w(gpui::px(w))
                    .h(gpui::px((h - cut_top - cut_bottom).max(0.)))
                    .mt(gpui::px(if top { 0. } else { skip }))
                    .mb(gpui::px(if !bottom && above && has_text {
                        skip
                    } else {
                        0.
                    }))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top(gpui::px(-cut_top))
                            .w(gpui::px(w))
                            .h(gpui::px(h))
                            .child(self.render_media(
                                plan,
                                media_key,
                                (w, h),
                                corners,
                                (item.out, top, bottom),
                                window,
                            ))
                            // `FillRoundRect` of `msgSelectOverlay` on pictures.
                            .when(selected && plan.bubble_optional(), |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .size_full()
                                        .rounded_tl(corners.top_left)
                                        .rounded_tr(corners.top_right)
                                        .rounded_bl(corners.bottom_left)
                                        .rounded_br(corners.bottom_right)
                                        .bg(c(p.msg_select_overlay)),
                                )
                            }),
                    )
                    .into_any_element();
                if above {
                    media_above = Some(element);
                } else {
                    media_below = Some(element);
                }
            }
        }
        // `calculateFullRight`: the right edge of the time beside unwrapped
        // media; it goes over the media when there is no place.
        let info_right = (media_sticker_w + info_full).min(
            chat_width
                - if has_action {
                    2. * lg(FAST_SHARE_LEFT) + lg(FAST_SHARE_SIZE)
                } else {
                    0.
                }
                - pad_x
                - if with_userpic {
                    lg(MSG_MARGIN_FAR)
                } else {
                    pad_x
                },
        );
        // `needInfoDisplay` (`Photo`, `Gif`, `UnwrappedMedia`): the time over
        // media at the bubble's bottom and beside stickers shows under the
        // mouse or on the last own message; beside unwrapped media also with
        // a button beside it or, on the right, for some contents; a round
        // video always shows it.
        let show_pill = self.media_ui.hovered == Some(media_key)
            || last_self
            || match &plan {
                Some(media::Plan::Round(_)) => true,
                Some(plan) if info_over == Some(media::InfoOver::Background) => {
                    original.is_some()
                        || post.is_some()
                        || (right_side && plan.always_out_timestamp())
                }
                _ => false,
            };
        // `Gif::draw` for a round video (`isUnwrapped`), in the round's
        // coordinates: on the left the info's right edge is put "at some
        // arbitrary point" (`infoWidth - normalFont->height` past the round),
        // so the info starts under its right edge; up to `maxRight`.
        let is_round = matches!(plan, Some(media::Plan::Round(_)));
        let media_left = lg(MSG_SIDE) + if with_userpic { lg(MSG_PHOTO_SKIP) } else { 0. };
        let round_max_right = if with_userpic {
            chat_width - lg(MSG_SIDE) - lg(MSG_MARGIN_FAR)
        } else {
            chat_width - 2. * lg(MSG_SIDE)
        } - media_left;
        let round_fit_right = if with_userpic {
            round_max_right
        } else {
            chat_width - media_left
        };
        let round_info_right = (is_round && !right_side)
            .then(|| (media_sticker_w + info_w - text_font.height).min(round_max_right));
        // A GIF's "GIF" too (`needCornerStatusDisplay`).
        let is_gif =
            matches!(&plan, Some(media::Plan::Video(d)) if d.kind == tdr_data::media::DocKind::Gif);
        let hover_row = pane.live && (info_over.is_some() || is_gif);
        let info_pill = info_over.filter(|_| show_pill).map(|kind| {
            let pill = media::render_info_pill(&info_line, kind, p, window)
                .absolute()
                .when(pane.live, |d| {
                    d.child(self.select.track(row_id, selection::Part::Date))
                });
            match kind {
                // Over the picture: above the reactions under it when there is
                // no bubble.
                media::InfoOver::Image => {
                    pill.right(gpui::px(lg(media::DATE_IMG_DELTA)))
                        .bottom(gpui::px(
                            // Over the media, above the comments bar under it.
                            lg(media::DATE_IMG_DELTA)
                                + if bubbleless { reactions_h } else { comments_h },
                        ))
                }
                // `UnwrappedMedia::calculateFullRight`: beside the sticker.
                // A round's: `msgDateImgDelta` over its bottom, right-aligned
                // at `round_info_right` (at the round's edge on the right).
                media::InfoOver::Background if is_round => {
                    let pill = pill.bottom(gpui::px(reactions_h + lg(media::DATE_IMG_DELTA)));
                    match round_info_right {
                        Some(right) => pill.left(gpui::px(
                            right - info_w - 2. * lg(media::DATE_IMG_PADDING.0),
                        )),
                        None => pill.right(gpui::px(0.)),
                    }
                }
                media::InfoOver::Background => {
                    let pill = pill.bottom(gpui::px(reactions_h));
                    if right_side {
                        pill.right(gpui::px(0.))
                    } else {
                        // `msgReplyPadding.left` after the content, or over it.
                        pill.left(gpui::px(
                            info_right - info_w - 2. * lg(media::DATE_IMG_PADDING.0),
                        ))
                    }
                }
            }
        });
        // The info sits in the bubble's corner: `msgPadding - msgDateDelta` from its
        // right and bottom edges; the checks at `historySendStatePosition` from the
        // info's right end and the date line's bottom.
        let info = div()
            .absolute()
            .right(gpui::px(pad_x - lg(MSG_DATE_DELTA_X)))
            .bottom(gpui::px(pad_y - lg(MSG_DATE_DELTA_Y) + comments_h))
            .w(gpui::px(info_w))
            .h(date_font.line_height())
            .flex()
            .text_size(date_font.size)
            .line_height(date_font.line_height())
            .text_color(c(date_fg))
            .children(views.map(|v| {
                div()
                    .flex_none()
                    .flex()
                    .pr(px(VIEWS_SPACE))
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .w(px(VIEWS_WIDTH))
                            .h(date_font.line_height())
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(gpui::px(date_font.height + lg(VIEWS_TOP)))
                                    .child(icon(Icon::HistoryViews, date_fg, window)),
                            ),
                    )
                    .child(v)
            }))
            .when(item.pinned, |d| {
                // `historyPinInIcon` in the date's color, `historyPinOutIcon`
                // in the checks' one, `historyPinTop` over the line's bottom.
                let color = if item.out {
                    p.history_out_icon_fg
                } else {
                    date_fg
                };
                d.child(
                    div()
                        .relative()
                        .flex_none()
                        .w(px(PIN_WIDTH))
                        .h(date_font.line_height())
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top(gpui::px(date_font.height + lg(PIN_TOP)))
                                .child(icon(Icon::HistoryPin, color, window)),
                        ),
                )
            })
            .child(time_text)
            .when(pane.live, |d| {
                d.child(self.select.track(row_id, selection::Part::Date))
            })
            .children(item.read.map(|read| {
                // historyReceivedIcon / historySentIcon are offset by (2, 4),
                // the clock of one being sent (`historySendingIcon`) by (5, 5).
                let (kind, (dx, dy), color) = if item.sending {
                    (
                        Icon::HistorySending,
                        (5., 5.),
                        p.history_sending_out_icon_fg,
                    )
                } else if read {
                    (Icon::HistoryReceived, (2., 4.), p.history_out_icon_fg)
                } else {
                    (Icon::HistorySent, (2., 4.), p.history_out_icon_fg)
                };
                div()
                    .absolute()
                    .left(gpui::px(info_w + lg(SEND_STATE_X) + lg(dx)))
                    .top(gpui::px(date_font.height + lg(SEND_STATE_Y) + lg(dy)))
                    .child(icon(kind, color, window))
            }));
        // Captions stand in for media: in the date color when they are the whole text.
        let text_colors = self.text_colors(item, item.text.is_empty() && media.is_some());
        let (mut text_state, text_dragging) = self.text_state(text_key);
        text_state.found = self.found_part(item.id);
        // An article's pictures and buttons over their places in the text.
        let article = self.render_article_objects(
            &text_layout,
            media_key,
            item.out,
            pane.live,
            flush_top.then_some((tl, tr)),
            window,
            view,
        );
        let text_view = {
            let view = view.clone();
            let layout = text_layout.clone();
            let live = pane.live;
            crate::rich_text::view(
                SharedString::from(format!(
                    "msg-text-{}-{}-{}",
                    text_key.0.id, item.id, live as u8
                )),
                text_layout,
                text_colors,
                if live { text_state } else { Default::default() },
                live && text_dragging,
                move |event, window, cx| {
                    if live {
                        let _ = view.update(cx, |this, cx| {
                            this.on_text_event(text_key, &layout, event, window, cx);
                        });
                    }
                },
            )
        };
        let text_view = div().relative().child(text_view).when(pane.live, |d| {
            let part = selection::Part::Text(text_key);
            d.child(self.select.track(row_id, part))
        });
        let text_view = text_view.children(article);
        let unwrapped = plan.as_ref().is_some_and(|p| p.unwrapped());
        let bubble_w = bubbleless_size.map_or(inner + 2. * pad_x, |(w, _)| w);
        if !pane.live {
            self.effects.bubble_w.set(bubble_w);
        }
        // The local recognizer at work: the dictation glow around the bubble.
        let glow = if pane.live {
            self.transcript_glow(item.id)
        } else {
            None
        };
        // A round video draws its own circular glow (`render_round`).
        let glow_rim = glow.as_ref().map(|(_, rim)| *rim).filter(|_| !unwrapped);
        let bubble = div()
            .relative()
            .flex_none()
            // `msgShadow` under the bubble and its rounded corners.
            .when(!crate::profile::off("shadows") && !unwrapped, |d| {
                let mut shadows = vec![gpui::BoxShadow {
                    color: c(shadow).into(),
                    offset: point(gpui::px(0.), px(MSG_SHADOW)),
                    blur_radius: gpui::px(0.),
                    spread_radius: gpui::px(0.),
                }];
                if let Some((lights, _)) = &glow {
                    shadows.extend(lights.iter().cloned());
                }
                d.shadow(shadows)
            })
            .children(glow_rim.map(|rim| {
                let corners = gpui::Corners {
                    top_left: tl,
                    top_right: tr,
                    bottom_left: bl,
                    bottom_right: br,
                };
                let tail = (!next_attached && !bubbleless && !no_tail).then_some(right_side);
                transcripts::glow_rim(rim, corners, tail)
            }))
            .w(gpui::px(bubble_w))
            .when(!bubbleless, |d| {
                d.px(gpui::px(pad_x)).py(gpui::px(pad_y)).bg(c(bg))
            })
            .rounded_tl(tl)
            .rounded_tr(tr)
            .rounded_bl(if bubbleless && !next_attached {
                large
            } else {
                bl
            })
            .rounded_br(if bubbleless && !next_attached {
                large
            } else {
                br
            })
            .text_color(c(fg))
            .flex()
            .flex_col()
            .when(name_line, |d| {
                let service_fg = if item.out {
                    p.msg_out_service_fg
                } else {
                    p.msg_in_service_fg
                };
                let badge_el = badge.map(|b| {
                    let color = match b.role {
                        crate::bridge::BadgeRole::Creator => p.rank_owner_fg,
                        crate::bridge::BadgeRole::Admin => p.rank_admin_fg,
                        crate::bridge::BadgeRole::User => p.rank_user_fg,
                    };
                    let pill = b.role != crate::bridge::BadgeRole::User;
                    let mut tint = c(color);
                    tint.a = 0.15;
                    div()
                        .flex_none()
                        .ml(px(MSG_PADDING_X))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(c(color))
                        .when(pill, |d| {
                            d.px(px(TAG_BADGE_PADDING_X))
                                .h(gpui::px(text_font.height - lg(1.)))
                                .flex()
                                .items_center()
                                .rounded_full()
                                .bg(tint)
                        })
                        .child(b.text.clone())
                });
                d.child(
                    div()
                        .w(gpui::px(inner))
                        .h(text_font.line_height())
                        .flex()
                        .items_center()
                        .font_weight(FontWeight::SEMIBOLD)
                        .children(
                            sender
                                .and_then(|(_, color)| self.author_verification(item, *color))
                                .map(|(icon, _)| icon),
                        )
                        .children(sender.map(|(name, color)| {
                            // `one_line` takes its parent's width: the name's own.
                            let w = text_width_emoji(window, name, FONT_SIZE, FontWeight::SEMIBOLD)
                                .ceil()
                                + 1.;
                            div()
                                .w(gpui::px(w))
                                .flex_shrink()
                                .min_w(px(0.))
                                .text_color(c(name_color(p, *color)))
                                .child(one_line(name.clone()))
                                .id(SharedString::from(format!(
                                    "from-{}-{}",
                                    text_key.0.id, item.id
                                )))
                                .when_some(item.author.key.filter(|_| touch), |d, peer| {
                                    let view = view.clone();
                                    d.cursor_pointer().on_click(move |_, window, cx| {
                                        let _ = view.update(cx, |this, cx| match page {
                                            Some(place) => {
                                                this.show_page_peer(place, peer, window, cx);
                                            }
                                            None => this.show_peer(peer, window, cx),
                                        });
                                    })
                                })
                        }))
                        .children(sender.zip(name_status).map(|((_, color), status)| {
                            self.render_name_status(status, name_color(p, *color), window)
                        }))
                        .children(via_in_name.map(|v| {
                            div()
                                .flex_none()
                                .text_color(c(service_fg))
                                .child(if sender.is_some() {
                                    format!("\u{a0}via {v}")
                                } else {
                                    format!("via {v}")
                                })
                        }))
                        .child(div().flex_1())
                        .children(badge_el),
                )
            })
            .children(forwarded.map(|f| {
                let fwd_fg = if item.out {
                    p.msg_out_service_fg
                } else {
                    p.msg_in_service_fg
                };
                let line = || {
                    div()
                        .w(gpui::px(inner))
                        .h(text_font.line_height())
                        .flex()
                        .items_center()
                };
                let mut lines = fwd_lines.iter();
                let first = line()
                    .child(div().flex_none().child(forwarded_from))
                    .children(f.author.as_ref().map(|a| {
                        div()
                            .flex_none()
                            .mr(px(FWD_USERPIC_SKIP))
                            .child(self.userpic(
                                FWD_USERPIC,
                                a.key,
                                a.photo,
                                &a.initials,
                                a.color,
                                false,
                            ))
                    }))
                    .children(
                        lines
                            .next()
                            .map(|t| div().flex_1().min_w(px(0.)).child(one_line(t.clone()))),
                    );
                div()
                    .w(gpui::px(inner))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(fwd_fg))
                    .child(first)
                    .children(lines.map(|t| line().child(one_line(t.clone()))))
                    // The channel's post opens there (`JumpToMessageClickHandler`).
                    .id(SharedString::from(format!(
                        "fwd-{}-{}",
                        text_key.0.id, item.id
                    )))
                    .when_some(f.opens().filter(|_| touch), |d, (peer, post)| {
                        let view = view.clone();
                        d.cursor_pointer().on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                // `JumpToMessageClickHandler`, or a name's click.
                                if let Some(place) = page {
                                    if post.is_some() {
                                        this.open_from_info(peer, post, window, cx);
                                    } else {
                                        this.show_page_peer(place, peer, window, cx);
                                    }
                                } else if post.is_some() {
                                    this.go_to_original(peer, post, window, cx);
                                } else {
                                    this.show_peer(peer, window, cx);
                                }
                            });
                        })
                    })
            }))
            .children(reply.as_ref().map(|(r, layout)| {
                let look = if item.out {
                    reply_box::ReplyLook::Out
                } else {
                    reply_box::ReplyLook::In
                };
                div()
                    .pt(px(reply_box::TOP))
                    .pb(px(reply_box::BOTTOM))
                    .child(self.render_reply_box(r, layout, look, pane.live, window, view))
            }))
            .children(media_line.map(|m| {
                div()
                    .w(gpui::px(inner))
                    .h(text_font.line_height())
                    .text_color(c(date_fg))
                    .child(one_line(m.clone()))
            }))
            .children(media_above)
            .when(!text.is_empty(), |d| {
                let marked = self.flight_text_at.borrow().clone();
                d.child(match marked {
                    Some(at) => send_flight::mark_text(text_view.into_any_element(), at),
                    None => text_view.into_any_element(),
                })
            })
            .children(media_below)
            .children(reactions_layout.as_ref().map(|(r, layout)| {
                div()
                    .w(gpui::px(inner))
                    .pt(gpui::px(lg(reactions::MEDIA_IN_BUBBLE_SKIP)))
                    .child(self.render_reactions(
                        pane.peer,
                        item.id,
                        r,
                        reactions_fx,
                        layout,
                        item.out,
                        !bubbleless,
                        touch,
                        view,
                    ))
            }))
            // `Call::customInfoLayout`: a call shows its time in its status.
            .when(info_over.is_none() && item.call.is_none(), |d| {
                d.child(info)
            })
            .children(info_pill)
            .when(comments_h > 0., |d| d.pb(gpui::px(pad_y + comments_h)))
            .children(comments.map(|text| {
                let discussion = post.and_then(|p| p.discussion);
                let channel = pane.peer;
                let post_id = item.id;
                let live = pane.live;
                let view = view.clone();
                self.render_comments_button(item.id, text, repliers, bg, inner + 2. * pad_x, window)
                    .on_click(move |_, window, cx| {
                        if !live {
                            return;
                        }
                        if let Some((peer, msg_id)) = view_in_chat {
                            let _ = view.update(cx, |this, cx| {
                                this.go_to_original(peer, Some(msg_id), window, cx);
                            });
                        } else if let Some(channel) = channel {
                            let _ = view.update(cx, |this, cx| {
                                this.open_comments(channel, post_id, discussion, cx);
                            });
                        }
                    })
            }));
        // The tail (`bubble_tail`) hangs outside the square corner; the shadow line
        // continues under it (`PaintBubbleGeneric`).
        let tail = (!next_attached && !bubbleless && !no_tail).then(|| {
            let (tail_w, tail_h) = (lg(TAIL_SIZE.0), lg(TAIL_SIZE.1));
            let fill = c(bg);
            div()
                .absolute()
                .bottom(-px(MSG_SHADOW))
                .when(right_side, |d| d.right(gpui::px(-tail_w)))
                .when(!right_side, |d| d.left(gpui::px(-tail_w)))
                .w(gpui::px(tail_w))
                .flex()
                .flex_col()
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            paint_tail(bounds, right_side, fill, window);
                        },
                    )
                    .w(gpui::px(tail_w))
                    .h(gpui::px(tail_h)),
                )
                .child(div().w_full().h(px(MSG_SHADOW)).bg(c(shadow)))
        });
        // The bubble's height, for the button beside it.
        let bubble_h = if bubbleless { 0. } else { 2. * pad_y }
            + media_h
            + comments_h
            + reply_h
            + text_h
            + reactions_h
            + text_font.height
                * (name_line as u8 + fwd_lines.len() as u8 + media_line.is_some() as u8) as f32;
        // "Go to original" (`drawRightAction`): a round button beside the bubble, at
        // its bottom (`historyFastShareBottom` up, centered on short bubbles).
        // `displayFastShare`: channel posts get the round "share" button there.
        // They go away while messages are selected.
        let action_opacity = if pane.live {
            1. - self.selection_bar_shown()
        } else {
            1.
        };
        let acts = action_opacity > 0.;
        let side_panel = surrounding.as_ref().map(|s| {
            let left = if s.on_top {
                0.
            } else {
                media_sticker_w + lg(MSG_REPLY_PADDING_LEFT)
            };
            div()
                .absolute()
                .top_0()
                .w(gpui::px(s.width))
                .h(gpui::px(s.height))
                .when(right_side, |d| d.right(gpui::px(left)))
                .when(!right_side, |d| d.left(gpui::px(left)))
                .rounded(px(MSG_RADIUS_SMALL))
                .bg(c(p.msg_service_bg))
                .text_color(c(p.msg_service_fg))
                .children((!s.forwarded.is_empty()).then(|| {
                    div()
                        .pt(px(MSG_REPLY_PADDING_TOP))
                        .pl(px(MSG_REPLY_PADDING_LEFT))
                        .pr(px(MSG_REPLY_PADDING_RIGHT))
                        .font_weight(FontWeight::SEMIBOLD)
                        .children(s.forwarded.iter().map(|line| {
                            div()
                                .h(text_font.line_height())
                                .child(one_line(line.clone()))
                        }))
                }))
                .children(side_reply.zip(s.reply.as_ref()).map(|(r, layout)| {
                    div()
                        .when(!s.forwarded.is_empty(), |d| {
                            d.pt(gpui::px(lg(MSG_REPLY_PADDING_TOP) + lg(reply_box::TOP)))
                        })
                        .child(self.render_reply_box(
                            r,
                            layout,
                            reply_box::ReplyLook::Service,
                            pane.live,
                            window,
                            view,
                        ))
                }))
        });
        // `Gif::draw` for a round video: the action beside the info's right edge;
        // when it does not fit there it goes over the round, above the info.
        let mut round_lift = 0.;
        let round_action_left = round_info_right.map(|full_right| {
            let size = lg(FAST_SHARE_SIZE);
            let left = full_right + lg(FAST_SHARE_LEFT);
            if left + size > round_fit_right {
                let delta = lg(media::DATE_IMG_DELTA);
                round_lift = delta + 2. * lg(media::DATE_IMG_PADDING.1) + date_font.height;
                full_right - size - delta
            } else {
                left
            }
        });
        if is_round {
            // From the round's bottom, over the reactions under it.
            round_lift += reactions_h;
        }
        let action_left = (unwrapped_side && !right_side).then(|| {
            if let Some(left) = round_action_left {
                return left;
            }
            // `calculateFastActionPosition`: after the reply where it is as
            // high as the button.
            let panel_right = surrounding.as_ref().and_then(|s| {
                let left = if s.on_top {
                    0.
                } else {
                    media_sticker_w + lg(MSG_REPLY_PADDING_LEFT)
                };
                let reply_h = lg(reply_box::TOP) + s.reply.as_ref()?.height + lg(reply_box::BOTTOM);
                let top = media_h + top_added - lg(FAST_SHARE_BOTTOM) - lg(FAST_SHARE_SIZE);
                (top < reply_h).then_some(left + s.width)
            });
            panel_right.unwrap_or(info_right) + lg(FAST_SHARE_LEFT)
        });
        // `Gif::paintTranscribe` for a round video: on the right side just
        // left of the circle at its bottom; else after the time, above the
        // share (or comments) button when there is one.
        let round_transcribe = matches!(plan, Some(media::Plan::Round(_))).then(|| {
            let size = lg(FAST_SHARE_SIZE);
            let delta = lg(media::DATE_IMG_DELTA);
            let action_h = if let Some(small) = &right_comments {
                Some(if small.is_some() {
                    size + lg(FAST_SHARE_BOTTOM) + scale::font(FONT_SIZE).height
                } else {
                    size
                })
            } else if original.is_some() || post.is_some() {
                Some(size)
            } else {
                None
            };
            let button = div().absolute();
            let button = if right_side {
                button
                    .left(gpui::px(-size))
                    .bottom(gpui::px(round_lift + delta))
            } else {
                let skip = ((bubble_h - size) / 2.).clamp(0., lg(FAST_SHARE_BOTTOM));
                button
                    .left(gpui::px(
                        action_left.unwrap_or(media_sticker_w + lg(FAST_SHARE_LEFT)),
                    ))
                    .bottom(gpui::px(
                        round_lift + skip + action_h.map_or(0., |h| h + delta).max(delta),
                    ))
            };
            button.child(self.render_round_transcribe(window))
        });
        let right_comments_button = right_comments.filter(|_| acts).map(|small| {
            let size = lg(FAST_SHARE_SIZE);
            let font = scale::font(FONT_SIZE);
            let small_w = small.as_ref().map_or(0., |t| {
                text_width(window, t, FONT_SIZE, FontWeight::SEMIBOLD)
            });
            // `rightActionSize`: taller with the count under the icon.
            let (bw, bh) = if small.is_some() {
                (
                    size.max(2. * lg(FAST_SHARE_BOTTOM) + small_w),
                    size + lg(FAST_SHARE_BOTTOM) + font.height,
                )
            } else {
                (size, size)
            };
            let skip = ((bubble_h - bh) / 2.).clamp(0., lg(FAST_SHARE_BOTTOM));
            let side = gpui::px(-(bw + lg(FAST_SHARE_LEFT)));
            let discussion = post.and_then(|p| p.discussion);
            let (channel, post_id, live) = (pane.peer, item.id, pane.live);
            let view = view.clone();
            div()
                .id(SharedString::from(format!("fast-comments-{}", item.id)))
                .opacity(action_opacity)
                .absolute()
                .bottom(gpui::px(round_lift + skip))
                .when(right_side, |d| d.left(side))
                .when(!right_side, |d| match action_left {
                    Some(x) => d.left(gpui::px(x)),
                    None => d.right(side),
                })
                .w(gpui::px(bw))
                .h(gpui::px(bh))
                .rounded(gpui::px(size / 2.))
                .bg(c(p.msg_service_bg))
                .flex()
                .flex_col()
                .items_center()
                .cursor_pointer()
                .child(
                    div()
                        .h(gpui::px(size))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(Icon::FastComments, p.msg_service_fg, window)),
                )
                .children(small.map(|t| {
                    div()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.msg_service_fg))
                        .child(t)
                }))
                .on_click(move |_, _, cx| {
                    if let (true, Some(channel)) = (live, channel) {
                        let _ = view.update(cx, |this, cx| {
                            this.open_comments(channel, post_id, discussion, cx);
                        });
                    }
                })
        });
        // `Message::displayFastShare`.
        use tdr_data::describe::PeerKind;
        let fast_share = !item.perms.noforwards
            && item.id > 0
            && match chat.map(|d| (d.kind, d.is_saved || d.is_replies)) {
                _ if post.is_some() => true,
                Some((PeerKind::User | PeerKind::Bot, false)) if item.out => false,
                Some((kind @ (PeerKind::User | PeerKind::Bot), false)) => match &item.forwarded {
                    // Forwarded from a channel.
                    Some(f) => f.link.is_some(),
                    None => {
                        kind == PeerKind::Bot
                            && plan.as_ref().is_some_and(media::Plan::allows_fast_share)
                    }
                },
                _ => false,
            };
        let share = (acts && original.is_none() && fast_share && right_comments_button.is_none())
            .then(|| {
                let size = lg(FAST_SHARE_SIZE);
                let skip = ((bubble_h - size) / 2.).clamp(0., lg(FAST_SHARE_BOTTOM));
                let side = gpui::px(-(size + lg(FAST_SHARE_LEFT)));
                div()
                    .id(SharedString::from(format!("fast-share-{}", item.id)))
                    .opacity(action_opacity)
                    .absolute()
                    .bottom(gpui::px(round_lift + skip))
                    .when(right_side, |d| d.left(side))
                    .when(!right_side, |d| match action_left {
                        Some(x) => d.left(gpui::px(x)),
                        None => d.right(side),
                    })
                    .size(gpui::px(size))
                    .rounded_full()
                    .bg(c(p.msg_service_bg))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(icon(Icon::FastShare, p.msg_service_fg, window))
                    .on_click({
                        let view = view.clone();
                        let (id, live) = (item.id, pane.live);
                        move |_, window, cx| {
                            if live {
                                let _ = view.update(cx, |this, cx| this.fast_share(id, window, cx));
                            }
                        }
                    })
            });
        let go_to = original.filter(|_| acts).map(|(peer, msg_id)| {
            let size = lg(FAST_SHARE_SIZE);
            let skip = ((bubble_h - size) / 2.).clamp(0., lg(FAST_SHARE_BOTTOM));
            let side = gpui::px(-(size + lg(FAST_SHARE_LEFT)));
            let view = view.clone();
            let live = pane.live;
            div()
                .id(SharedString::from(format!("go-to-original-{}", item.id)))
                .opacity(action_opacity)
                .absolute()
                .bottom(gpui::px(round_lift + skip))
                .when(right_side, |d| d.left(side))
                .when(!right_side, |d| match action_left {
                    Some(x) => d.left(gpui::px(x)),
                    None => d.right(side),
                })
                .size(gpui::px(size))
                .rounded_full()
                .bg(c(p.msg_service_bg))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(icon(Icon::GoToOriginal, p.msg_service_fg, window))
                .on_click(move |_, window, cx| {
                    if live {
                        let _ = view.update(cx, |this, cx| {
                            this.go_to_original(peer, Some(msg_id), window, cx);
                        });
                    }
                })
        });
        // "Click to copy" beside the bubble, at the hovered line of one-line code.
        let code_pill = pane
            .live
            .then(|| {
                let text_top = pad_y
                    + reply_h
                    + text_font.height
                        * (name_line as u8 + fwd_lines.len() as u8 + media_line.is_some() as u8)
                            as f32;
                let gap = lg(FAST_SHARE_LEFT)
                    + if original.is_some() || post.is_some() {
                        lg(FAST_SHARE_SIZE) + lg(FAST_SHARE_LEFT)
                    } else {
                        0.
                    };
                // Where the bubble stands in the chat (the row's padding, the
                // userpic column, the right side for outgoing).
                let bubble_w = inner + 2. * pad_x;
                let bubble_left = if right_side {
                    chat_width - lg(MSG_SIDE) - bubble_w
                } else {
                    lg(MSG_SIDE) + if with_userpic { lg(MSG_PHOTO_SKIP) } else { 0. }
                };
                self.code_hint_pill(
                    text_key,
                    text_top,
                    (bubble_left, bubble_w, chat_width),
                    gap,
                    right_side,
                    window,
                )
            })
            .flatten();
        let menu_view = view.clone();
        let live = pane.live;
        // The reaction button at the bubble's corner (`reactionButtonParameters`).
        // `Gif::reactionButtonCenterOverride`: a round's button stands left of
        // its info (`3 * msgDateImgPadding.x` before the info's text), at the
        // round's bottom.
        let round_corner = is_round.then(|| {
            let right = round_info_right.unwrap_or(media_sticker_w);
            (right - info_w - 4. * lg(media::DATE_IMG_PADDING.0), media_h)
        });
        let corner = self.render_corner(
            pane.peer.filter(|_| touch),
            item.id,
            (inner + 2. * pad_x, bubble_h),
            right_side,
            original.is_some() || post.is_some(),
            round_corner,
            view,
        );
        let (move_view, leave_view) = (view.clone(), view.clone());
        let corner_peer = pane.peer;
        let msg_id = item.id;
        let bubble = div()
            .id(SharedString::from(format!(
                "bubble-{}-{}-{}",
                text_key.0.id, item.id, live as u8
            )))
            .relative()
            .flex_none()
            .pt(gpui::px(top_added))
            .child(bubble)
            .children(tail)
            .children(side_panel)
            .children(go_to)
            .children(share)
            .children(right_comments_button)
            .children(round_transcribe)
            .children(code_pill)
            .children(corner)
            .when(live, |d| {
                d.child(self.select.track(row_id, selection::Part::Bubble))
            })
            .when(touch, |d| {
                d.on_mouse_move(move |_, _, cx| {
                    if let Some(peer) = corner_peer {
                        let _ = move_view.update(cx, |this, _| this.corner_moved(peer, msg_id));
                    }
                })
                .on_hover(move |over, _, cx| {
                    if !*over && let Some(peer) = corner_peer {
                        let _ = leave_view.update(cx, |this, cx| {
                            this.corner_left(peer, msg_id);
                            cx.notify();
                        });
                    }
                })
            })
            // The message's menu (over the text the text answers it, with links).
            .on_mouse_down(MouseButton::Right, move |e, _, cx| {
                if live {
                    let _ = menu_view.update(cx, |this, cx| {
                        this.open_message_menu(text_key, None, None, e.position);
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
            });
        // The jumped-to message's highlight (`paintHighlight`): the row, from
        // `min(marginTop, marginBottom)` above the bubble to as much below it.
        let top_margin = if prev_attached {
            MSG_MARGIN_TOP_ATTACHED
        } else {
            MSG_MARGIN_TOP
        };
        let highlight = pane
            .highlight
            .filter(|(id, _)| *id == item.id)
            .map(|(_, opacity)| {
                let fill = lg(top_margin).min(lg(MSG_MARGIN_BOTTOM));
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(gpui::px(lg(top_margin) - fill))
                    .bottom_0()
                    .bg(c(p.msg_select_overlay))
                    .opacity(opacity)
            });

        // The selection's round check at the bubble's bottom, and the place our
        // messages make for it.
        let under = lg(MSG_MARGIN_BOTTOM)
            + outside_reactions
                .as_ref()
                .map_or(0., |(_, l)| lg(reactions::MEDIA_IN_BUBBLE_SKIP) + l.height);
        let check = pane
            .live
            .then(|| self.render_selection_check(item, chat_width, under, window))
            .flatten();
        let check_shift = if pane.live && right_side {
            self.selection_shift(item)
        } else {
            0.
        };
        // `!embedReactionsInBubble`: the reactions under the bubble, at its
        // left, `mediaInBubbleSkip` below it.
        let bubble = match outside_reactions {
            Some((r, layout)) => div()
                .flex_none()
                .flex()
                .flex_col()
                .when(right_side, |d| d.items_end())
                .child(bubble)
                .child(
                    div()
                        .w(gpui::px(inner + 2. * pad_x))
                        .pt(gpui::px(lg(reactions::MEDIA_IN_BUBBLE_SKIP)))
                        .child(self.render_reactions(
                            pane.peer,
                            item.id,
                            r,
                            reactions_fx,
                            &layout,
                            item.out,
                            false,
                            touch,
                            view,
                        )),
                ),
            None => div().flex_none().child(bubble),
        };
        // `ReplyKeyboard`: a bot's inline buttons under the bubble.
        let bubble = match item.markup.as_deref() {
            Some(tdr_data::describe::Markup::Inline(rows)) if !rows.is_empty() => div()
                .flex_none()
                .flex()
                .flex_col()
                .when(right_side, |d| d.items_end())
                .child(bubble)
                .child(self.render_inline_keyboard(
                    (pane.peer, item.id),
                    rows,
                    bubble_w,
                    // The group's side is small when attached to the next.
                    (next_attached && !right_side, next_attached && right_side),
                    pane.live,
                    window,
                    view,
                )),
            _ => bubble,
        };
        let live_userpics = pane.live || self.flight_text_at.borrow().is_some();
        let userpic_place = (with_userpic && pane.live).then(|| {
            let slots = self.userpic_slots.clone();
            let author = item.author.clone();
            let top = lg(top_margin);
            canvas(
                move |bounds, _, _| {
                    slots.borrow_mut().push(userpics::UserpicSlot {
                        author,
                        left: f32::from(bounds.left()) + lg(MSG_SIDE),
                        top: f32::from(bounds.top()) + top,
                        bottom: f32::from(bounds.bottom()) - lg(MSG_MARGIN_BOTTOM),
                        attached: (prev_attached, next_attached),
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        let avatar_slot = with_userpic.then(|| {
            let author = &item.author;
            div()
                .flex_none()
                .w(px(MSG_PHOTO_SKIP))
                .flex()
                .items_end()
                // The open chat's float over the list (`render_userpics`).
                .when(!next_attached && !live_userpics, |d| {
                    let picture = self.userpic(
                        MSG_PHOTO_SIZE,
                        author.key,
                        author.photo,
                        &author.initials,
                        author.color,
                        false,
                    );
                    let opens = author.key.zip(page);
                    let view = view.clone();
                    d.child(
                        div()
                            .id(SharedString::from(format!("page-photo-{}", item.id)))
                            .child(picture)
                            .when_some(opens, |d, (peer, place)| {
                                d.cursor_pointer().on_click(move |_, window, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.show_page_peer(place, peer, window, cx);
                                    });
                                })
                            }),
                    )
                })
        });
        let row_view = view.clone();
        let row = div()
            .relative()
            .w_full()
            .flex()
            .items_end()
            .pt(px(top_margin))
            .pb(px(MSG_MARGIN_BOTTOM))
            .children(highlight)
            .px(px(MSG_SIDE))
            .when(right_side, |d| d.justify_end())
            // Centered in the messages' column, as the service lines are.
            .when(comments_root, |d| {
                d.justify_center()
                    .max_w(gpui::px(service_column(chat_width)))
            })
            .children(userpic_place)
            .children(avatar_slot)
            .child(
                div()
                    .flex_none()
                    .relative()
                    .left(gpui::px(-check_shift))
                    .child(bubble),
            )
            .children(check)
            .when(live, |d| {
                d.child(self.select.track(row_id, selection::Part::Row))
            });
        if !hover_row {
            return row.into_any_element();
        }
        div()
            .id(SharedString::from(format!(
                "row-{}-{}",
                media_key.0.id, media_key.1
            )))
            .w_full()
            .on_hover(move |over, _, cx| {
                let _ = row_view.update(cx, |this, cx| {
                    let hovered = &mut this.media_ui.hovered;
                    if *over {
                        *hovered = Some(media_key);
                    } else if *hovered == Some(media_key) {
                        *hovered = None;
                    }
                    cx.notify();
                });
            })
            .child(row)
            .into_any_element()
    }

    /// A post's comments button (`Message::paintCommentsButton`): a faint line over
    /// it, the bubble icon, "N comments" / "Leave a comment" in semibold and the
    /// arrow at the right. Opening the comments is not done yet (a stub).
    pub(super) fn render_comments_button(
        &self,
        id: i32,
        text: String,
        repliers: &[crate::bridge::Author],
        bubble_bg: tdr_theme::Color,
        width: f32,
        window: &Window,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let fg = p.msg_file_thumb_link_in_fg;
        let font = scale::font(FONT_SIZE);
        let height = lg(COMMENTS_HEIGHT);
        div()
            .id(SharedString::from(format!("comments-{id}")))
            .absolute()
            .left_0()
            .bottom_0()
            .w(gpui::px(width))
            .h(gpui::px(height))
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top_0()
                    .h(gpui::px(lg(1.)))
                    .bg(c(p.msg_in_date_fg))
                    .opacity(0.3),
            )
            .child(
                div()
                    .absolute()
                    .left(px(COMMENTS_SKIP_LEFT))
                    .right(px(COMMENTS_SKIP_RIGHT))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .child(if repliers.is_empty() {
                        icon(Icon::HistoryComments, fg, window).into_any_element()
                    } else {
                        self.render_commenters(repliers, bubble_bg)
                            .into_any_element()
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .pl(px(COMMENTS_SKIP_TEXT))
                            .text_size(font.size)
                            .line_height(font.line_height())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(fg))
                            .child(one_line(text)),
                    )
                    .child(icon(Icon::HistoryCommentsOpen, fg, window)),
            )
    }

    /// A service message's pill, no wider than `most`: each name in it opens its
    /// owner (`PeerClickHandler`).
    pub(super) fn service_text(
        &self,
        item: &MessageItem,
        text: &str,
        most: f32,
        live: bool,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> gpui::Div {
        use info::words::{self, Lines, Run};
        let p = self.palette();
        let mut runs = Vec::new();
        let mut from = 0;
        for (range, peer) in item.service_names.iter().filter(|_| live) {
            let (Some(before), Some(name)) = (text.get(from..range.start), text.get(range.clone()))
            else {
                continue;
            };
            let (view, peer) = (view.clone(), *peer);
            runs.push(Run::new(before).bold());
            runs.push(
                Run::new(name)
                    .bold()
                    .link(c(p.msg_service_fg), move |window, cx| {
                        let _ = view.update(cx, |this, cx| this.show_peer(peer, window, cx));
                    }),
            );
            from = range.end;
        }
        let rest = &text[from..];
        // Of a greeting somebody made: what it is a part of.
        let how = "How?";
        match rest
            .strip_suffix(how)
            .filter(|_| crate::bridge::about::is_about(item.id))
        {
            Some(rest) => {
                let view = view.clone();
                runs.push(Run::new(rest).bold());
                runs.push(
                    Run::new(how)
                        .bold()
                        .link(c(p.msg_service_fg), move |_, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.show_premium();
                                cx.notify();
                            });
                        }),
                );
            }
            None => runs.push(Run::new(rest).bold()),
        }
        let natural = words::natural_width(&runs, FONT_SIZE, window);
        let room = (natural + 1.).min(most).ceil();
        let lines = Lines {
            size: FONT_SIZE,
            height: scale::font(FONT_SIZE).height,
            room,
            centered: true,
            similar: false,
        };
        let id = format!("service-{}", item.id);
        service_pill(p, words::text(id, &runs, lines, window), room)
    }
}
