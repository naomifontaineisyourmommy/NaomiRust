//! What the field replies to and its bar.

use super::*;

/// The message the field replies to: shown over the field ("Reply to Name").
#[derive(Clone)]
pub(super) struct ReplyDraft {
    pub(super) msg_id: i32,
    pub(super) name: String,
    pub(super) text: FieldLine,
    /// A part of the message ("Quote & Reply"): `text` shows it.
    pub(super) quote: Option<tdr_data::OutQuote>,
}

/// What a message is in the bar over the field (`HistoryItem::inReplyText`):
/// its line, how many of its first bytes are in the service color (the media's
/// name), its picture (`historyReplyPreview`).
#[derive(Clone, Default)]
pub(super) struct FieldLine {
    pub(super) text: String,
    pub(super) service: usize,
    pub(super) image: Option<crate::bridge::PreviewImage>,
}

impl FieldLine {
    pub(super) fn plain(text: String) -> Self {
        FieldLine {
            text,
            ..Default::default()
        }
    }

    /// As a reply's box in a message shows it (`bridge::reply_line`): a
    /// caption without the media's name.
    pub(super) fn reply_text(self) -> String {
        match self.text.get(self.service + ", ".len()..) {
            Some(caption) if self.service > 0 => caption.to_string(),
            _ => self.text,
        }
    }

    pub(super) fn of(item: &MessageItem, peer: PeerKey) -> Self {
        let (text, service) = crate::bridge::in_reply_text(item.media.as_deref(), &item.text);
        let image = item.media_view.as_deref().and_then(|v| {
            crate::bridge::preview_images(v, (peer, item.id))
                .into_iter()
                .next()
        });
        FieldLine {
            text,
            service,
            image,
        }
    }
}

impl MainView {
    /// "Reply" in a message's menu: the field replies to it, the bar over the field
    /// says to whom (`HistoryWidget::replyToMessage`).
    pub(super) fn start_reply(
        &mut self,
        peer: PeerKey,
        msg_id: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.messages.iter().find(|m| m.id == msg_id) else {
            return;
        };
        let name = match &item.sender {
            Some((name, _)) => name.clone(),
            None if item.out => self
                .accounts
                .read(cx)
                .active()
                .and_then(|s| s.me.as_ref().map(|m| m.name.clone()))
                .unwrap_or_default(),
            None => self
                .chat_item(peer)
                .map(|c| c.name.clone())
                .unwrap_or_default(),
        };
        let mut own = self.own_text(item);
        if own.text.is_empty() {
            own.text = item.service.clone().unwrap_or_default();
        }
        let text = FieldLine::of(&own, peer);
        self.reply_to.insert(
            peer,
            ReplyDraft {
                msg_id,
                name,
                text,
                quote: None,
            },
        );
        self.forwarding.remove(&peer);
        self.end_editing(cx);
        self.clear_messages_selection(window, cx);
        window.focus(&self.input.focus_handle(cx));
        cx.notify();
    }

    /// A bar over the field (`HistoryWidget::drawField`): its icon, a line in the
    /// active color (its start in the regular weight), a line of the message and
    /// the cancel cross.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn field_bar(
        &self,
        glyph: Icon,
        (prefix, title): (Option<&'static str>, String),
        line: FieldLine,
        window: &Window,
        cx: &mut Context<Self>,
        on_cancel: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Div {
        let p = self.palette();
        let font = scale::font(FONT_SIZE);
        let close = self
            .icon_button(
                "reply-cancel",
                Icon::BoxButtonClose,
                (REPLY_BAR_HEIGHT, REPLY_BAR_HEIGHT),
                None,
                ((4., 4.), 40.),
                (p.history_reply_cancel_fg, p.history_reply_cancel_fg_over),
                window,
                cx,
                move |this, _, cx| {
                    on_cancel(this, cx);
                    cx.stop_propagation();
                    cx.notify();
                },
            )
            .absolute()
            .right_0()
            .top_0();
        let service = p.history_compose_area_fg_service;
        let left = REPLY_BAR_SKIP
            + if line.image.is_some() {
                REPLY_BAR_PREVIEW + REPLY_BAR_PREVIEW_SKIP
            } else {
                0.
            };
        let image = line.image.as_ref().map(|image| {
            div()
                .absolute()
                .left(px(REPLY_BAR_SKIP))
                .top(px((REPLY_BAR_HEIGHT - REPLY_BAR_PREVIEW) / 2.))
                .size(px(REPLY_BAR_PREVIEW))
                .child(self.reply_preview(image, window))
        });
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(px(REPLY_BAR_HEIGHT))
            .bg(c(p.history_reply_bg))
            .child(
                div()
                    .absolute()
                    .left(px(REPLY_BAR_ICON.0))
                    .top(px(REPLY_BAR_ICON.1))
                    .child(icon(glyph, p.history_reply_icon_fg, window)),
            )
            .children(image)
            .child(
                div()
                    .absolute()
                    .left(px(left))
                    .right(px(REPLY_BAR_HEIGHT))
                    .top(px(REPLY_BAR_TEXT_TOP))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(font.line_height())
                            .flex()
                            .text_color(c(p.window_active_text_fg))
                            .children(prefix.map(|t| div().flex_none().child(t)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(one_line(title)),
                            ),
                    )
                    .child(
                        div()
                            .h(font.line_height())
                            .text_color(c(p.history_compose_area_fg))
                            .child(one_line(line.text).colored_start(line.service, service)),
                    ),
            )
            .child(close)
    }
}
