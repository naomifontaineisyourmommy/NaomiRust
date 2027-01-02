//! What is forwarded and how: the draft over the field (`ForwardPanel`,
//! `Data::ForwardDraft`), the rules of the senders' names and captions
//! (`HasDropForwardedInfoSetting`, `ItemsForwardCaptionsCount`), what a chat
//! doesn't take (`GetErrorForSending`), and the "Forward Messages" box
//! (`EditDraftOptions`'s forward section).

use crate::ui::MessageLayer;
use std::sync::atomic::{AtomicI32, Ordering};

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use tdr_data::describe::{Banned, PeerKind as ChatKind, SendKind};
use tdr_data::media::{DocKind, MediaView};
use tdr_data::message_actions::OutForward;
use tdr_data::tdr_storage::{PeerKey, PeerKind};

use super::layers::LayerBox;
use super::message_actions::{BOX_WIDTH, BUTTONS_HEIGHT, TITLE_AT, TITLE_HEIGHT_BOX};
use super::{FieldLine, MainView, PaneRef, TITLE_HEIGHT, c};
use crate::bridge::{Author, DialogItem, ForwardLine, MessageItem, in_reply_text};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::scale::{self, lg, px};

/// `settingsButton`: the rows under the preview.
const ROW_HEIGHT: f32 = 40.;
const ROW_TEXT_AT: (f32, f32) = (60., 10.);
const ROW_ICON_LEFT: f32 = 20.;
const ROW_FONT: f32 = 14.;
/// `settingsPrivacySkipTop`: over and under the rows.
const ROWS_SKIP: f32 = 4.;
/// `msgMargin`'s bottom and top around the preview's messages.
const PREVIEW_MARGIN: (f32, f32) = (2., 6.);
/// The preview is never lower than this in a small window.
const PREVIEW_MIN: f32 = 80.;
/// The box keeps away from the window's edges (`boxVerticalMargin`).
const BOX_MARGIN: f32 = 10.;

/// Ids of the preview's messages: no chat has them.
static PREVIEW_IDS: AtomicI32 = AtomicI32::new(i32::MIN / 2);

/// `Data::ForwardOptions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Options {
    #[default]
    Preserve,
    NoNames,
    NoNamesAndCaptions,
}

/// Messages waiting over the field for the next "Send" (`ForwardPanel`).
#[derive(Clone)]
pub(super) struct Forwarding {
    pub(super) from: PeerKey,
    /// `from` is Saved Messages: our own ones there have no name to show.
    from_saved: bool,
    items: Vec<Item>,
    options: Options,
}

#[derive(Clone)]
struct Item {
    message: MessageItem,
    /// Its first author's name (`originalSender`), and the short one.
    name: String,
    short: String,
}

impl Item {
    /// `Media::dropForwardedInfo`, and our own from Saved Messages except dice
    /// (`computeDropForwardedInfo`): forwarded without a name anyway.
    fn dropped(&self, from_saved: bool) -> bool {
        match self.message.media_view.as_deref() {
            Some(MediaView::Game { .. } | MediaView::Story { .. }) => true,
            Some(MediaView::Dice { .. }) => false,
            _ => from_saved && self.message.forwarded.is_none(),
        }
    }

    /// `forceForwardedInfo`: dice are always "Forwarded from".
    fn forced(&self) -> bool {
        matches!(
            self.message.media_view.as_deref(),
            Some(MediaView::Dice { .. })
        )
    }

    /// Its text is a caption that can be left out.
    fn captioned(&self) -> bool {
        !self.message.text.is_empty()
            && match self.message.media_view.as_deref() {
                Some(MediaView::Photo { .. } | MediaView::Poll(_)) => true,
                Some(MediaView::Document { doc, .. }) => {
                    !matches!(doc.kind, DocKind::Round | DocKind::Sticker)
                }
                _ => false,
            }
    }
}

impl Forwarding {
    pub(super) fn new(
        from: PeerKey,
        from_saved: bool,
        messages: impl IntoIterator<Item = (MessageItem, String, String)>,
    ) -> Self {
        Forwarding {
            from,
            from_saved,
            items: messages
                .into_iter()
                .map(|(message, name, short)| Item {
                    message,
                    name,
                    short,
                })
                .collect(),
            options: Options::Preserve,
        }
    }

    pub(super) fn count(&self) -> usize {
        self.items.len()
    }

    /// `CanHideForwardAuthor`.
    fn can_hide(&self) -> bool {
        !self.items.iter().all(Item::forced)
    }

    /// `HasDropForwardedInfoSetting`: some message has a name to hide.
    fn can_drop_names(&self) -> bool {
        self.can_hide() && !self.items.iter().all(|i| i.dropped(self.from_saved))
    }

    /// `ItemsForwardCaptionsCount`.
    fn captions(&self) -> usize {
        if self.can_hide() {
            self.items.iter().filter(|i| i.captioned()).count()
        } else {
            0
        }
    }

    /// The first authors, each once (`ItemsForwardSendersCount`).
    fn senders(&self) -> Vec<&Item> {
        let mut list: Vec<&Item> = Vec::new();
        for item in &self.items {
            if !list.iter().any(|i| i.name == item.name) {
                list.push(item);
            }
        }
        list
    }

    /// `NormalizeForwardOptions`.
    fn options(&self) -> Options {
        if self.can_hide() {
            self.options
        } else {
            Options::Preserve
        }
    }

    fn toggle_names(&mut self) {
        self.options = match self.options() {
            Options::Preserve => Options::NoNames,
            _ => Options::Preserve,
        };
    }

    /// Without captions there are no names either; shown again, the names
    /// stay hidden.
    fn toggle_captions(&mut self) {
        self.options = match self.options() {
            Options::NoNamesAndCaptions => Options::NoNames,
            _ => Options::NoNamesAndCaptions,
        };
    }

    /// `ForwardPanel::editToNextOption`: a right click on the bar.
    fn next_option(&mut self) {
        self.options = match self.options() {
            Options::Preserve if self.can_drop_names() => Options::NoNames,
            Options::Preserve | Options::NoNames if self.captions() > 0 => {
                Options::NoNamesAndCaptions
            }
            _ => Options::Preserve,
        };
    }

    /// `ForwardPanel::updateTexts`: the senders and what is forwarded.
    pub(super) fn lines(&self) -> (String, FieldLine) {
        let dropped = self.options() != Options::Preserve
            || self.items.iter().all(|i| i.dropped(self.from_saved));
        let title = if dropped {
            "Sender names removed".to_string()
        } else {
            match self.senders().as_slice() {
                [] => String::new(),
                [one] => one.name.clone(),
                [a, b] => format!("{} and {}", a.short, b.short),
                [a, rest @ ..] => format!("{} and {} others", a.short, rest.len()),
            }
        };
        let line = match self.items.as_slice() {
            [one] => {
                let hide = self.options() == Options::NoNamesAndCaptions && one.captioned();
                let mut line = FieldLine::of(&one.message, self.from);
                if hide {
                    (line.text, line.service) = in_reply_text(one.message.media.as_deref(), "");
                }
                line
            }
            items => {
                let text = format!("{} forwarded messages", items.len());
                FieldLine {
                    service: text.len(),
                    text,
                    image: None,
                }
            }
        };
        (title, line)
    }

    pub(super) fn request(&self) -> OutForward {
        OutForward {
            from: self.from,
            ids: self.items.iter().map(|i| i.message.id).collect(),
            drop_author: self.options() != Options::Preserve,
            drop_captions: self.options() == Options::NoNamesAndCaptions,
        }
    }

    /// The messages as they will come (`PreviewWrap::showForwardSelector`):
    /// ours, sent now, with or without the names and the captions.
    fn preview(&self, me: &Author, now: i32) -> Vec<MessageItem> {
        let base = PREVIEW_IDS.fetch_add(self.items.len() as i32, Ordering::Relaxed);
        let options = self.options();
        self.items
            .iter()
            .zip(base..)
            .map(|(item, id)| {
                let m = &item.message;
                let named =
                    item.forced() || options == Options::Preserve && !item.dropped(self.from_saved);
                let bare = options == Options::NoNamesAndCaptions && item.captioned();
                MessageItem {
                    id,
                    out: true,
                    read: Some(false),
                    sending: false,
                    edited: false,
                    date: now,
                    time: crate::present::message_time(now),
                    sender: None,
                    author: me.clone(),
                    forwarded: named.then(|| {
                        m.forwarded.clone().unwrap_or(ForwardLine {
                            link: None,
                            name: item.name.clone(),
                            author: Some(m.author.clone()),
                            story: false,
                        })
                    }),
                    original: None,
                    views_text: None,
                    badge: None,
                    pinned: false,
                    markup: None,
                    perms: Default::default(),
                    post: None,
                    reply: None,
                    thread_root: None,
                    reactions: None,
                    text: if bare { String::new() } else { m.text.clone() },
                    entities: if bare { Vec::new() } else { m.entities.clone() },
                    ..m.clone()
                }
            })
            .collect()
    }

    /// Why this chat doesn't take them (`GetErrorForSending`).
    pub(super) fn error_for(&self, chat: &DialogItem) -> Option<String> {
        let bans = &chat.rights.send;
        let channel = chat.kind == ChatKind::Channel;
        for item in &self.items {
            let m = &item.message;
            let kind = send_kind(m);
            if let Some(ban) = bans.of(kind) {
                return Some(ban_text(kind, ban));
            }
            if m.via.is_some()
                && let Some(ban) = bans.of(SendKind::Inline)
            {
                return Some(ban_text(SendKind::Inline, ban));
            }
            match m.media_view.as_deref() {
                Some(MediaView::Poll(poll)) if poll.public && channel => {
                    return Some(
                        "Sorry, polls with visible votes can't be forwarded to channels.".into(),
                    );
                }
                Some(MediaView::Todo(_)) if channel => {
                    return Some("Sorry, Checklists can't be forwarded to channels.".into());
                }
                _ => {}
            }
        }
        (bans.slowmode && self.count() > 1 && !self.one_album()).then(|| {
            "Slow mode is enabled. You can't send more than one message at a time.".to_string()
        })
    }

    fn one_album(&self) -> bool {
        let group = |i: &Item| i.message.grouped_id;
        self.items
            .first()
            .and_then(group)
            .is_some_and(|g| self.items.iter().all(|i| group(i) == Some(g)))
    }
}

/// `HistoryItem::requiredSendRight`.
fn send_kind(m: &MessageItem) -> SendKind {
    match m.media_view.as_deref() {
        Some(MediaView::Photo { .. }) => SendKind::Photos,
        Some(MediaView::Document { doc, .. }) => match doc.kind {
            DocKind::File => SendKind::Files,
            DocKind::Video => SendKind::Videos,
            DocKind::Gif => SendKind::Gifs,
            DocKind::Round => SendKind::Rounds,
            DocKind::Voice => SendKind::Voices,
            DocKind::Audio => SendKind::Music,
            DocKind::Sticker => SendKind::Stickers,
        },
        Some(MediaView::Game { .. }) => SendKind::Games,
        Some(MediaView::Poll(_)) => SendKind::Polls,
        _ => SendKind::Other,
    }
}

/// `Data::RestrictionError` of a group.
pub(super) fn ban_text(kind: SendKind, ban: Banned) -> String {
    let what = match kind {
        SendKind::Other => "messages",
        SendKind::Photos => "photos",
        SendKind::Videos => "videos",
        SendKind::Rounds => "video messages",
        SendKind::Music => "music",
        SendKind::Voices => "voice messages",
        SendKind::Files => "files",
        SendKind::Stickers => "stickers",
        SendKind::Gifs => "GIFs",
        SendKind::Games | SendKind::Inline => "inline content",
        SendKind::Polls => "polls",
    };
    // Two wordings: these came with the first rights, the others later.
    let old = matches!(
        kind,
        SendKind::Other
            | SendKind::Stickers
            | SendKind::Gifs
            | SendKind::Games
            | SendKind::Inline
            | SendKind::Polls
    );
    let ours = |tail: &str| match (kind, old) {
        (SendKind::Other, _) if !tail.is_empty() => {
            format!("The admins of this group have restricted you from sending messages{tail}.")
        }
        (_, true) => {
            format!("The admins of this group have restricted your ability to send {what}{tail}.")
        }
        (_, false) => {
            format!("The admins of this group restricted you from sending {what} here{tail}.")
        }
    };
    match ban {
        Banned::Everyone => match kind {
            SendKind::Other => "Sending messages is not allowed in this group.".into(),
            SendKind::Stickers => "Stickers aren’t allowed in this group.".into(),
            SendKind::Polls => "Sorry, sending polls is not allowed in this group.".into(),
            _ => format!("Sending {what} isn't allowed in this group."),
        },
        Banned::Us(None) => ours(""),
        Banned::Us(Some(until)) => {
            let (date, time) = crate::present::short_date_and_time(until);
            ours(&format!(" until {date}, {time}"))
        }
    }
}

/// A name's short form in the bar (`shortName`): people's first names.
pub(super) fn short_name(key: Option<PeerKey>, name: &str) -> String {
    match key {
        Some(k) if k.kind == PeerKind::User => {
            name.split_whitespace().next().unwrap_or(name).to_string()
        }
        _ => name.to_string(),
    }
}

/// The "Forward Messages" box: the options being chosen, "Save" applies them.
pub(super) struct ForwardOptionsBox {
    peer: PeerKey,
    draft: Forwarding,
    preview: Vec<MessageItem>,
    scroll: gpui::ScrollHandle,
}

impl MainView {
    /// A left click on the forward bar (`HistoryWidget::editDraftOptions`).
    pub(super) fn open_forward_options(&mut self, cx: &mut Context<Self>) {
        let Some(peer) = self.selected else { return };
        let Some(draft) = self.forwarding.get(&peer).cloned() else {
            return;
        };
        self.forward_options = Some(ForwardOptionsBox {
            peer,
            draft,
            preview: Vec::new(),
            scroll: gpui::ScrollHandle::new(),
        });
        self.refresh_forward_preview(cx);
        self.layers
            .show_layer(LayerBox::Message(MessageLayer::ForwardOptions));
        cx.notify();
    }

    /// Any other click on it.
    pub(super) fn next_forward_option(&mut self) {
        if let Some(f) = self.selected.and_then(|p| self.forwarding.get_mut(&p)) {
            f.next_option();
        }
    }

    fn refresh_forward_preview(&mut self, cx: &gpui::App) {
        let me = self
            .accounts
            .read(cx)
            .active()
            .and_then(|s| s.me.as_ref())
            .map(|m| Author {
                key: Some(m.peer),
                initials: m.initials.clone(),
                color: m.color,
                photo: m.photo,
                verification: None,
                badge: crate::bridge::PeerBadge::None,
            });
        let me = me.unwrap_or(Author {
            key: None,
            initials: String::new(),
            color: 0,
            photo: None,
            verification: None,
            badge: crate::bridge::PeerBadge::None,
        });
        if let Some(b) = &mut self.forward_options {
            b.preview = b.draft.preview(&me, chrono::Utc::now().timestamp() as i32);
        }
    }

    /// "Save" and Enter.
    pub(super) fn save_forward_options(&mut self, cx: &mut Context<Self>) {
        if let Some(b) = &self.forward_options
            && let Some(f) = self.forwarding.get_mut(&b.peer)
        {
            f.options = b.draft.options();
        }
        self.layers.hide_layer();
        cx.notify();
    }

    fn forward_row_clicked(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &mut self.forward_options else {
            return;
        };
        match id {
            "forward-names" => b.draft.toggle_names(),
            "forward-captions" => b.draft.toggle_captions(),
            "forward-recipient" => {
                let (peer, draft) = (b.peer, b.draft.clone());
                self.forwarding.remove(&peer);
                self.show_forward_box(draft, window, cx);
                return;
            }
            _ => {
                let peer = b.peer;
                self.forwarding.remove(&peer);
                self.layers.hide_layer();
                return;
            }
        }
        self.refresh_forward_preview(cx);
    }

    fn forward_row(
        &self,
        id: &'static str,
        glyph: Icon,
        text: &'static str,
        attention: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let over = self.button_hovered.as_ref().is_some_and(|h| h == id);
        let font = scale::font(ROW_FONT);
        let fg = match (attention, over) {
            (true, _) => p.attention_button_fg,
            (_, true) => p.window_bold_fg_over,
            _ => p.window_bold_fg,
        };
        let width = lg(BOX_WIDTH);
        let left = (f32::from(window.viewport_size().width) - width) / 2.;
        div()
            .id(id)
            .relative()
            .flex_none()
            .h(px(ROW_HEIGHT))
            .overflow_hidden()
            .when(over, |d| d.bg(c(p.window_bg_over)))
            .cursor_pointer()
            .children(self.ripple_layer(id, width, lg(ROW_HEIGHT), p.window_bg_ripple, false))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(ROW_ICON_LEFT))
                    .h_full()
                    .flex()
                    .items_center()
                    .child(icon(
                        glyph,
                        if attention {
                            p.attention_button_fg
                        } else {
                            p.window_bold_fg
                        },
                        window,
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(ROW_TEXT_AT.0))
                    .top(px(ROW_TEXT_AT.1))
                    .right(px(22.))
                    .h(px(20.))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(fg))
                    .child(one_line(text)),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.button_hovered = Some(id.into());
                } else if this.button_hovered.as_ref().is_some_and(|h| h == id) {
                    this.button_hovered = None;
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                    let x = f32::from(e.position.x) - left;
                    this.press_button(id.into(), (x, lg(ROW_HEIGHT) / 2.));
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
            .on_click(cx.listener(move |this, _, window, cx| {
                this.release_buttons();
                this.forward_row_clicked(id, window, cx);
                cx.notify();
            }))
    }

    pub(super) fn render_forward_options(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(b) = &self.forward_options else {
            return div().into_any_element();
        };
        let (names, captions) = (b.draft.can_drop_names(), b.draft.captions());
        let one_sender = b.draft.senders().len() == 1;
        let (count, options) = (b.draft.count(), b.draft.options());
        let mut rows = Vec::new();
        if names {
            let (glyph, text) = match (options == Options::Preserve, one_sender) {
                (true, true) => (Icon::MenuUserHide, "Hide Sender Name"),
                (true, false) => (Icon::MenuUserHide, "Hide Sender Names"),
                (false, true) => (Icon::MenuContacts, "Show Sender Name"),
                (false, false) => (Icon::MenuContacts, "Show Sender Names"),
            };
            rows.push(("forward-names", glyph, text, false));
        }
        if captions > 0 {
            let hidden = options == Options::NoNamesAndCaptions;
            let (glyph, text) = match (hidden, captions == 1) {
                (false, true) => (Icon::MenuCaptionHide, "Hide Caption"),
                (false, false) => (Icon::MenuCaptionHide, "Hide Captions"),
                (true, true) => (Icon::MenuCaptionShow, "Show Caption"),
                (true, false) => (Icon::MenuCaptionShow, "Show Captions"),
            };
            rows.push(("forward-captions", glyph, text, false));
        }
        rows.push((
            "forward-recipient",
            Icon::MenuReplace,
            "Change Recipient",
            false,
        ));
        rows.push(("forward-remove", Icon::MenuDelete, "Do Not Forward", true));
        let rows_h = rows.len() as f32 * lg(ROW_HEIGHT) + 2. * lg(ROWS_SKIP);
        let rows: Vec<_> = rows
            .into_iter()
            .map(|(id, glyph, text, attention)| {
                self.forward_row(id, glyph, text, attention, window, cx)
            })
            .collect();

        let p = self.palette();
        let width = lg(BOX_WIDTH);
        let divider = if names {
            self.divider_text(
                if count == 1 {
                    "You can remove the sender's name so that this message will look like it was sent by you."
                } else {
                    "You can remove the senders’ names so that these messages will look like they were sent by you."
                },
                width,
            )
        } else {
            self.settings_divider()
        };
        // The preview takes what the rows leave of the window.
        let about_h = lg(if names { 60. } else { 10. });
        let room = f32::from(window.viewport_size().height)
            - lg(TITLE_HEIGHT)
            - lg(TITLE_HEIGHT_BOX)
            - lg(BUTTONS_HEIGHT)
            - rows_h
            - about_h
            - 2. * lg(BOX_MARGIN);
        let Some(b) = &self.forward_options else {
            return div().into_any_element();
        };
        // Each on its own, not attached to the one before; an album is one.
        let bubbles: Vec<AnyElement> = b
            .preview
            .chunk_by(|a, b| a.grouped_id.is_some() && a.grouped_id == b.grouped_id)
            .filter_map(|messages| {
                let pane = PaneRef {
                    peer: None,
                    messages,
                    unread_bar: None,
                    highlight: None,
                    live: false,
                    page: None,
                    thread_root: None,
                };
                let last = messages.len() - 1;
                Some(self.render_bubble(pane, last, messages.last()?, width, window, &self.me))
            })
            .collect();
        let preview = div()
            .relative()
            .flex_none()
            .w_full()
            .overflow_hidden()
            .bg(c(tdr_theme::NIGHT_CHAT_BACKGROUND))
            // The chats' own background is not the preview's: always the
            // default theme's.
            .when(!self.dark, |d| {
                d.child(crate::wallpaper::default_gradient())
                    .children(self.day_background_image(window))
            })
            .child(
                div()
                    .id("forward-preview")
                    .relative()
                    .w_full()
                    .max_h(gpui::px(room.max(lg(PREVIEW_MIN))))
                    .overflow_y_scroll()
                    .track_scroll(&b.scroll)
                    .pt(px(PREVIEW_MARGIN.0))
                    .pb(px(PREVIEW_MARGIN.1))
                    .children(bubbles),
            )
            // It only shows: nothing in it answers clicks.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .block_mouse_except_scroll(),
            );
        let title_font = scale::font(16.);
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(TITLE_HEIGHT_BOX))
                    .pl(px(TITLE_AT.0))
                    .pt(px(TITLE_AT.1))
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.box_title_fg))
                    .child(if count == 1 {
                        "Forward Message".to_string()
                    } else {
                        format!("Forward {count} Messages")
                    }),
            )
            .child(preview)
            .child(
                div()
                    .flex_none()
                    .py(px(ROWS_SKIP))
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .child(divider);
        let save = self.box_button("forward-save", "Save", false, window, cx, |this, _, cx| {
            this.save_forward_options(cx)
        });
        let cancel = self.box_button(
            "forward-options-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| this.layers.hide_layer(),
        );
        self.box_frame(BOX_WIDTH, body, vec![save, cancel])
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tdr_data::describe::SendBans;

    fn message(id: i32, text: &str) -> MessageItem {
        MessageItem {
            gift: None,
            card: None,
            id,
            out: false,
            text: text.into(),
            media: None,
            service_names: Vec::new(),
            service: None,
            edited: false,
            read: None,
            sending: false,
            time: String::new(),
            date: 0,
            sender: None,
            author: Author {
                key: None,
                initials: String::new(),
                color: 0,
                photo: None,
                verification: None,
                badge: crate::bridge::PeerBadge::None,
            },
            forwarded: None,
            original: None,
            invert_media: false,
            views_text: None,
            via: None,
            badge: None,
            media_unread: false,
            community: None,
            call: None,
            pinned: false,
            markup: None,
            entities: Vec::new(),
            forward_date: None,
            edit_date: None,
            perms: Default::default(),
            post: None,
            reply: None,
            thread_root: None,
            reactions: None,
            media_view: None,
            grouped_id: None,
        }
    }

    fn forwarding(from_saved: bool, items: &[(MessageItem, &str)]) -> Forwarding {
        Forwarding::new(
            PeerKey::user(1),
            from_saved,
            items.iter().map(|(m, name)| {
                let short = short_name(Some(PeerKey::user(5)), name);
                (m.clone(), name.to_string(), short)
            }),
        )
    }

    fn dice() -> MessageItem {
        MessageItem {
            media: Some("🎲".into()),
            media_view: Some(Arc::new(MediaView::Dice {
                emoji: "🎲".into(),
                value: 3,
            })),
            ..message(9, "")
        }
    }

    fn poll(public: bool) -> MessageItem {
        MessageItem {
            media: Some("Poll".into()),
            media_view: Some(Arc::new(MediaView::Poll(tdr_data::media::PollView {
                question: "?".into(),
                public,
                ..Default::default()
            }))),
            ..message(8, "about")
        }
    }

    #[test]
    fn forwards_name_their_senders() {
        let (a, b, d) = (message(1, "Hi"), message(2, "there"), message(3, "all"));
        let one = forwarding(false, &[(a.clone(), "Alice Johnson")]);
        let (title, line) = one.lines();
        assert_eq!(
            (title.as_str(), line.text.as_str()),
            ("Alice Johnson", "Hi")
        );
        assert_eq!(line.service, 0);
        let mut f = forwarding(
            false,
            &[(a, "Alice Johnson"), (b, "Bob Smith"), (d, "Alice Johnson")],
        );
        let (title, line) = f.lines();
        assert_eq!(title, "Alice and Bob");
        assert_eq!(line.text, "3 forwarded messages");
        assert_eq!(line.service, line.text.len());
        f.toggle_names();
        assert_eq!(f.lines().0, "Sender names removed");
        assert!(f.request().drop_author && !f.request().drop_captions);
    }

    #[test]
    fn own_saved_messages_have_no_names_to_hide() {
        let own = forwarding(true, &[(message(1, "note"), "Me")]);
        assert_eq!(own.lines().0, "Sender names removed");
        assert!(!own.can_drop_names());
        // The server leaves the name out itself.
        assert!(!own.request().drop_author);
        // Something saved from another chat keeps its author.
        let saved = MessageItem {
            forwarded: Some(ForwardLine {
                link: None,
                name: "Bob".into(),
                author: None,
                story: false,
            }),
            ..message(2, "saved")
        };
        let both = forwarding(true, &[(message(1, "note"), "Me"), (saved, "Bob")]);
        assert!(both.can_drop_names());
        let me = message(0, "").author;
        let shown = both.preview(&me, 100);
        assert!(shown[0].forwarded.is_none());
        assert_eq!(shown[1].forwarded.as_ref().unwrap().name, "Bob");
        assert!(shown.iter().all(|m| m.out && m.date == 100));
    }

    #[test]
    fn dice_always_keep_their_sender() {
        let mut f = forwarding(true, &[(dice(), "Me")]);
        assert!(!f.can_drop_names());
        assert_eq!(f.lines().0, "Me");
        f.options = Options::NoNames;
        assert!(!f.request().drop_author);
    }

    #[test]
    fn captions_go_with_the_names() {
        let mut f = forwarding(false, &[(poll(false), "Alice")]);
        assert_eq!(f.captions(), 1);
        f.toggle_captions();
        assert!(f.request().drop_author && f.request().drop_captions);
        assert_eq!(f.lines().1.text, "Poll");
        f.toggle_captions();
        assert_eq!(f.options(), Options::NoNames);
        f.next_option();
        assert_eq!(f.options(), Options::NoNamesAndCaptions);
        f.next_option();
        assert_eq!(f.options(), Options::Preserve);
    }

    #[test]
    fn bans_are_told_in_words() {
        assert_eq!(
            ban_text(SendKind::Voices, Banned::Everyone),
            "Sending voice messages isn't allowed in this group."
        );
        assert_eq!(
            ban_text(SendKind::Photos, Banned::Us(None)),
            "The admins of this group restricted you from sending photos here."
        );
        assert_eq!(
            ban_text(SendKind::Polls, Banned::Us(None)),
            "The admins of this group have restricted your ability to send polls."
        );
        let bans = SendBans::everyone(&[SendKind::Polls]);
        assert_eq!(bans.of(send_kind(&poll(true))), Some(Banned::Everyone));
        assert_eq!(bans.of(send_kind(&message(1, "text"))), None);
    }
}
