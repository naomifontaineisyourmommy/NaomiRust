//! What a message's menu and the selection do: the delete box
//! (`DeleteMessagesBox`), "Forward to…" and the forward bar
//! (`ForwardPanel`), editing (`HistoryWidget::editMessage`) and replying to a
//! quote.

use std::collections::BTreeMap;
use std::ops::Range;

use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder,
};
use tdr_data::describe::PeerKind as ChatKind;
use tdr_data::tdr_storage::{PeerKey, PeerKind};

use super::forward_options::{Forwarding, short_name};
use super::layers::LayerBox;
use super::message_text::TextKey;
use super::selection::Marks;
use super::{FieldLine, MainView, ReplyDraft, TITLE_HEIGHT, c};
use crate::bridge::{Command, DialogItem, MessageItem};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::rich_text::{Kind, TextEntity};
use crate::scale::{self, lg, px};
use crate::text_input::{Tag, TagSpan, TextInput};

/// `peerListBoxItem`: the row, its photo, name and status.
const ROW_HEIGHT: f32 = 56.;
const ROW_PHOTO: f32 = 42.;
const ROW_PHOTO_AT: (f32, f32) = (16., 7.);
const ROW_NAME_AT: (f32, f32) = (74., 9.);
const ROW_STATUS_TOP: f32 = 30.;
/// `boxWideWidth`, `boxMaxListHeight`, the title and the search field.
pub(super) const BOX_WIDTH: f32 = 364.;
const MAX_LIST_HEIGHT: f32 = 492.;
pub(super) const TITLE_AT: (f32, f32) = (24., 13.);
pub(super) const TITLE_HEIGHT_BOX: f32 = 48.;
pub(super) const BUTTONS_HEIGHT: f32 = 54.;
const SEARCH_HEIGHT: f32 = 44.;
const SEARCH_ICON: (f32, f32) = (18., 15.);
const SEARCH_FIELD: (f32, f32) = (46., 13.);
const EMPTY_HEIGHT: f32 = 100.;

/// The remembered "Also delete for everyone" (`rememberedDeleteMessageOnlyForYou`).
const ONLY_FOR_ME: &str = "delete_only_for_me";

/// Messages the delete box asks about.
pub(super) struct Deleting {
    peer: PeerKey,
    marks: BTreeMap<i32, Marks>,
    /// Its checkbox, and "Remember this choice" once it was changed.
    revoke: bool,
    touched: bool,
    remember: bool,
}

/// The checkbox of the delete box (`DeleteMessagesBox::revokeText`).
#[derive(Debug, PartialEq)]
struct RevokeText {
    checkbox: String,
    /// Only a part can be deleted for everyone: said above it.
    description: Option<String>,
}

/// `revokeText`: nothing when no message can be deleted for the others.
fn revoke_text(kind: ChatKind, name: &str, marks: &BTreeMap<i32, Marks>) -> Option<RevokeText> {
    let first = name.split_whitespace().next().unwrap_or(name);
    if kind == ChatKind::Bot || marks.is_empty() {
        return None;
    }
    if marks.values().all(|m| m.can_revoke) {
        return Some(RevokeText {
            checkbox: if kind == ChatKind::User {
                format!("Also delete for {first}")
            } else {
                "Delete for everyone".into()
            },
            description: None,
        });
    }
    let own = marks.values().filter(|m| m.can_revoke && m.out).count();
    if own == 0 || marks.values().any(|m| m.can_revoke && !m.out) {
        return None;
    }
    let what = if own == 1 {
        "the message you sent".to_string()
    } else {
        format!("the {own} messages you sent")
    };
    let whose = if kind == ChatKind::User {
        format!("from {first}'s inbox")
    } else {
        "from the inboxes of other group members".into()
    };
    Some(RevokeText {
        checkbox: "Unsend my messages".into(),
        description: Some(format!(
            "You can also delete {what} {whose} by checking \"Unsend my messages\"."
        )),
    })
}

/// The hint of a box without the checkbox (`deleteMessagesBox`'s details).
fn delete_hint(kind: ChatKind, supergroup: bool, saved: bool, one: bool) -> Option<String> {
    let it = if one { "it" } else { "them" };
    match kind {
        _ if saved => None,
        ChatKind::Group if supergroup => {
            Some(format!("This will delete {it} for everyone in this chat."))
        }
        ChatKind::Group => Some(format!(
            "This will delete {it} just for you, not for other participants of the chat."
        )),
        ChatKind::User => Some(format!("This will delete {it} just for you.")),
        ChatKind::Bot | ChatKind::Channel => None,
    }
}

/// "Forward to…" (`ShowForwardMessagesBox`).
pub(super) struct ForwardBox {
    /// `None` until the data thread answered.
    list: Option<Vec<DialogItem>>,
    pending: Forwarding,
    search: Entity<TextInput>,
    query: String,
    filtered: Vec<usize>,
    selected: Option<usize>,
    scroll: gpui::UniformListScrollHandle,
    focus_pending: bool,
}

/// A message being changed in the field.
#[derive(Clone)]
pub(super) struct Editing {
    pub(super) peer: PeerKey,
    pub(super) id: i32,
    /// The text as it was: unchanged, nothing is sent.
    was: (String, Vec<TagSpan>),
    /// Its first line in the bar.
    line: FieldLine,
    /// It has media: its caption may be empty.
    media: bool,
    /// What the attach button does meanwhile.
    pub(super) attach: EditAttach,
    /// Its photo or video: whether it can be hidden and its caption can be moved.
    pub(super) visual: bool,
    /// Under a spoiler, the caption above: as they were and now (`MediaEditManager`).
    pub(super) spoiler: (bool, bool),
    pub(super) above: (bool, bool),
    /// The field before.
    pub(super) draft: (String, Vec<TagSpan>),
}

impl Editing {
    /// What changes besides the text.
    fn change(&self) -> Option<tdr_data::message_actions::MediaChange> {
        let changed = |(was, now): (bool, bool)| (was != now).then_some(now);
        let (spoiler, invert) = (changed(self.spoiler), changed(self.above));
        (spoiler.is_some() || invert.is_some()).then_some(tdr_data::message_actions::MediaChange {
            media: None,
            spoiler,
            invert,
        })
    }
}

/// The attach button of a message being edited (`updateReplaceMediaButton`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EditAttach {
    /// A text gets a photo or a file.
    Add,
    /// Its photo or file changes to another one.
    Replace,
    /// Neither (stickers, voice messages, polls, ...).
    No,
}

impl EditAttach {
    /// `Media::allowsEditMedia`.
    fn of(media: Option<&tdr_data::media::MediaView>) -> Self {
        use tdr_data::media::{DocKind, MediaView};
        match media {
            None | Some(MediaView::WebPage(_)) => EditAttach::Add,
            Some(MediaView::Photo { .. }) => EditAttach::Replace,
            Some(MediaView::Document { doc, .. })
                if !matches!(doc.kind, DocKind::Round | DocKind::Voice | DocKind::Sticker) =>
            {
                EditAttach::Replace
            }
            _ => EditAttach::No,
        }
    }
}

/// The field's tags for a message's entities (what the field can't hold is
/// kept by `Sync::edit_message`).
fn tags_of_entities(entities: &[TextEntity]) -> Vec<TagSpan> {
    entities
        .iter()
        .filter_map(|e| {
            let tag = match &e.kind {
                Kind::Bold => Tag::Bold,
                Kind::Italic => Tag::Italic,
                Kind::Underline => Tag::Underline,
                Kind::Strike => Tag::Strike,
                Kind::Code => Tag::Code,
                Kind::Pre(_) => Tag::Pre,
                Kind::Blockquote { .. } => Tag::Blockquote,
                Kind::Spoiler => Tag::Spoiler,
                Kind::CustomEmoji(id) => Tag::CustomEmoji(*id),
                _ => return None,
            };
            Some(TagSpan {
                range: e.range.clone(),
                tag,
            })
        })
        .collect()
}

/// The quote of a selected part: trimmed, with its formatting and its place in
/// the message (UTF-16).
fn quote_of(
    text: &str,
    entities: &[TextEntity],
    range: Range<usize>,
) -> Option<tdr_data::OutQuote> {
    let part = text.get(range.clone())?;
    let start = range.start + part.len() - part.trim_start().len();
    let end = range.start + part.trim_end().len();
    if start >= end {
        return None;
    }
    let tags: Vec<TagSpan> = tags_of_entities(entities)
        .into_iter()
        .filter_map(|t| {
            let (s, e) = (t.range.start.max(start), t.range.end.min(end));
            // Quotes and code blocks can't be in a quote.
            (s < e && !t.tag.block()).then(|| TagSpan {
                range: s - start..e - start,
                tag: t.tag,
            })
        })
        .collect();
    let quote = &text[start..end];
    Some(tdr_data::OutQuote {
        text: quote.to_string(),
        entities: crate::text_input::out_entities(quote, &tags),
        offset: text[..start].encode_utf16().count() as i32,
    })
}

/// `applyFilter`: every word starts one of the name's.
pub(super) fn name_matches(name: &str, query: &str) -> bool {
    let name = name.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|q| name.split_whitespace().any(|w| w.starts_with(q)) || name.starts_with(q))
}

/// `ScrollArea`'s single step.
pub(super) const KEY_STEP: f32 = 20.;

impl MainView {
    /// Who a message is from, for copies and the forward bar.
    pub(super) fn message_author_name(
        &self,
        peer: PeerKey,
        item: &MessageItem,
        cx: &gpui::App,
    ) -> String {
        match &item.sender {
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
        }
    }

    /// The ids of the album a message is in, or its own.
    pub(super) fn with_album(&self, id: i32) -> Vec<i32> {
        let group = self
            .messages
            .iter()
            .find(|m| m.id == id)
            .and_then(|m| m.grouped_id);
        match group {
            None => vec![id],
            Some(_) => self
                .messages
                .iter()
                .filter(|m| m.grouped_id == group)
                .map(|m| m.id)
                .collect(),
        }
    }

    // ---- Deleting ----

    /// "Delete" in a message's menu.
    pub(super) fn ask_delete_message(&mut self, id: i32) {
        let ids = self.with_album(id);
        let Some(chat) = self.selected.and_then(|p| self.chat_item(p)) else {
            return;
        };
        let marks = self
            .messages
            .iter()
            .filter(|m| ids.contains(&m.id))
            .map(|m| (m.id, self.marks_of(chat, m)))
            .collect();
        self.show_delete_box(marks);
    }

    /// "Delete" over the messages, the Delete key.
    pub(super) fn ask_delete_selected(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.select.can_delete() {
            self.show_delete_box(self.select.marks().clone());
            cx.notify();
        }
    }

    /// Whether a found message may be deleted.
    pub(super) fn row_can_delete(&self, peer: PeerKey, item: &MessageItem) -> bool {
        self.chat_item(peer)
            .is_some_and(|chat| self.marks_of(chat, item).can_delete)
    }

    /// "Delete" over a found message.
    pub(super) fn delete_found_message(
        &mut self,
        peer: PeerKey,
        item: &MessageItem,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = self.chat_item(peer) else {
            return;
        };
        let marks = BTreeMap::from([(item.id, self.marks_of(chat, item))]);
        self.deleting = Some(Deleting {
            peer,
            marks,
            revoke: !crate::device_settings::flag(ONLY_FOR_ME),
            touched: false,
            remember: false,
        });
        self.layers
            .show_layer(LayerBox::Message(MessageLayer::Delete));
        cx.notify();
    }

    fn show_delete_box(&mut self, marks: BTreeMap<i32, Marks>) {
        let Some(peer) = self.selected else { return };
        self.deleting = Some(Deleting {
            peer,
            marks,
            revoke: !crate::device_settings::flag(ONLY_FOR_ME),
            touched: false,
            remember: false,
        });
        self.layers
            .show_layer(LayerBox::Message(MessageLayer::Delete));
    }

    pub(super) fn delete_confirmed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.deleting.take() else {
            return;
        };
        self.layers.hide_layer();
        let chat = self.chat_item(d.peer);
        let kind = chat.map_or(ChatKind::User, |c| c.kind);
        let name = chat.map(|c| c.name.clone()).unwrap_or_default();
        let asked = revoke_text(kind, &name, &d.marks).is_some();
        if d.touched && d.remember {
            crate::device_settings::set_pref(ONLY_FOR_ME, if d.revoke { "0" } else { "1" });
        }
        // Ours that were not sent are only here.
        let (local, ids): (Vec<i32>, Vec<i32>) = d.marks.keys().partition(|id| **id < 0);
        self.drop_files(&local);
        if !ids.is_empty() {
            let _ = self.commands.send(Command::Delete {
                peer: d.peer,
                ids,
                // Bots' chats are always deleted for both.
                revoke: kind == ChatKind::Bot || (asked && d.revoke),
            });
        }
        if self
            .editing
            .as_ref()
            .is_some_and(|e| d.marks.contains_key(&e.id))
        {
            self.end_editing(cx);
        }
        self.clear_messages_selection(window, cx);
        cx.notify();
    }

    pub(super) fn render_delete_box(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let Some(d) = &self.deleting else {
            return div().into_any_element();
        };
        let font = scale::font(14.);
        let chat = self.chat_item(d.peer);
        let kind = chat.map_or(ChatKind::User, |c| c.kind);
        let saved = chat.is_some_and(|c| c.is_saved);
        let name = chat.map(|c| c.name.clone()).unwrap_or_default();
        let count = d.marks.len();
        let question = if count == 1 {
            "Do you want to delete this message?".to_string()
        } else {
            format!("Do you want to delete {count} messages?")
        };
        let revoke = revoke_text(kind, &name, &d.marks);
        let hint = match &revoke {
            Some(r) => r.description.clone(),
            None if d.marks.keys().all(|id| *id < 0) => None,
            None => delete_hint(kind, d.peer.kind == PeerKind::Channel, saved, count == 1),
        };
        let checked = d.revoke;
        let body = div()
            .px(px(24.))
            .pt(px(24.))
            .pb(px(14.))
            .text_size(font.size)
            .line_height(px(22.))
            .text_color(c(p.box_text_fg))
            .child(question)
            .children(hint.map(|t| div().mt(px(8.)).child(t)))
            .children(revoke.map(|r| {
                div().mt(px(10.)).ml(px(-22.)).child(
                    self.settings_checkbox("delete-revoke", r.checkbox, checked, window, cx)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(d) = &mut this.deleting {
                                d.revoke = !d.revoke;
                                d.touched = true;
                            }
                            cx.notify();
                        })),
                )
            }))
            .when(d.touched, |b| {
                let label = "Remember this choice";
                b.child(
                    div().ml(px(-22.)).child(
                        self.settings_checkbox("delete-remember", label, d.remember, window, cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(d) = &mut this.deleting {
                                    d.remember = !d.remember;
                                }
                                cx.notify();
                            })),
                    ),
                )
            });
        let confirm = self.box_button(
            "delete-confirm",
            "Delete",
            true,
            window,
            cx,
            |this, window, cx| this.delete_confirmed(window, cx),
        );
        let cancel = self.box_button(
            "delete-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| {
                this.layers.hide_layer();
            },
        );
        self.box_frame(320., body, vec![confirm, cancel])
            .into_any_element()
    }

    // ---- Forwarding ----

    /// "Forward" in a message's menu, the round button beside a post.
    pub(super) fn forward_message(&mut self, id: i32, window: &mut Window, cx: &mut Context<Self>) {
        self.forward_messages(self.with_album(id), window, cx);
    }

    /// "Forward" over the messages.
    pub(super) fn forward_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.select.can_forward() {
            self.forward_messages(self.select.ids(), window, cx);
        }
    }

    fn forward_messages(&mut self, ids: Vec<i32>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.selected else { return };
        let messages = self
            .messages
            .iter()
            .filter(|m| ids.contains(&m.id))
            .cloned()
            .collect();
        self.forward_items(from, messages, window, cx);
    }

    /// "Forward to…" with a chat's messages (also ones from a search or the
    /// Downloads, whose chat isn't open).
    pub(super) fn forward_items(
        &mut self,
        from: PeerKey,
        messages: Vec<MessageItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pending) = self.forwarding_of(from, messages, cx) {
            self.show_forward_box(pending, window, cx);
        }
    }

    /// These messages of a chat to be forwarded.
    pub(super) fn forwarding_of(
        &self,
        from: PeerKey,
        messages: Vec<MessageItem>,
        cx: &Context<Self>,
    ) -> Option<Forwarding> {
        let saved = self.chat_item(from).is_some_and(|c| c.is_saved);
        let messages: Vec<_> = messages
            .iter()
            .map(|m| {
                // A forward keeps its first author.
                let (key, name) = match &m.forwarded {
                    Some(f) => (f.author.as_ref().and_then(|a| a.key), f.name.clone()),
                    None => (m.author.key, self.message_author_name(from, m, cx)),
                };
                let short = short_name(key, &name);
                (self.own_text(m), name, short)
            })
            .collect();
        (!messages.is_empty()).then(|| Forwarding::new(from, saved, messages))
    }

    /// "Forward to…" with these messages.
    pub(super) fn show_forward_box(
        &mut self,
        pending: Forwarding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let palette = self.palette();
        let search = cx.new(|cx| {
            let mut field = TextInput::new("Search", palette, cx);
            field.set_single_line(true);
            field
        });
        cx.observe(&search, |this: &mut Self, _, cx| {
            this.forward_query_changed(cx);
        })
        .detach();
        cx.subscribe_in(
            &search,
            window,
            |this: &mut Self, _, _: &crate::text_input::Submit, window, cx| {
                if let Some(row) = this.forward_box.as_ref().and_then(|b| b.selected) {
                    this.forward_to(row, window, cx);
                }
            },
        )
        .detach();
        self.forward_box = Some(ForwardBox {
            list: None,
            pending,
            search,
            query: String::new(),
            filtered: Vec::new(),
            selected: None,
            scroll: gpui::UniformListScrollHandle::new(),
            focus_pending: true,
        });
        let _ = self.commands.send(Command::ForwardTargets);
        self.layers
            .show_layer(LayerBox::Message(MessageLayer::Forward));
        cx.notify();
    }

    pub(super) fn forward_targets_came(&mut self, list: Vec<DialogItem>) {
        if let Some(b) = &mut self.forward_box {
            b.filtered = (0..list.len())
                .filter(|&i| name_matches(&list[i].name, &b.query))
                .collect();
            b.list = Some(list);
        }
    }

    fn forward_query_changed(&mut self, cx: &mut Context<Self>) {
        let Some(b) = &mut self.forward_box else {
            return;
        };
        let query = b.search.read(cx).text().trim().to_string();
        if query == b.query {
            return;
        }
        b.query = query;
        if let Some(list) = &b.list {
            b.filtered = (0..list.len())
                .filter(|&i| name_matches(&list[i].name, &b.query))
                .collect();
        }
        b.selected = (!b.query.is_empty() && !b.filtered.is_empty()).then_some(0);
        b.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
        cx.notify();
    }

    fn forward_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(b) = &mut self.forward_box else {
            return;
        };
        let step: i64 = match e.keystroke.key.as_str() {
            "down" => 1,
            "up" => -1,
            "pagedown" => 7,
            "pageup" => -7,
            _ => return,
        };
        let last = b.filtered.len() as i64 - 1;
        if last >= 0 {
            let at = b.selected.map_or(-1, |s| s as i64) + step;
            let at = at.clamp(0, last) as usize;
            b.selected = Some(at);
            b.scroll.scroll_to_item(at, gpui::ScrollStrategy::Top);
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// A chat of the box was chosen: Saved Messages get them at once, another
    /// chat opens with them over its field (`setForwardDraft`).
    fn forward_to(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &self.forward_box else { return };
        let Some(chat) = b
            .filtered
            .get(row)
            .and_then(|&i| b.list.as_ref()?.get(i))
            .cloned()
        else {
            return;
        };
        let pending = b.pending.clone();
        // The box stays for another choice.
        if let Some(error) = pending.error_for(&chat) {
            self.show_long_toast(&error, 3000.);
            cx.notify();
            return;
        }
        self.forward_box = None;
        self.layers.hide_layer();
        self.clear_messages_selection(window, cx);
        // `ForwardToSelf`; from Saved Messages themselves they wait over the
        // field as anywhere.
        if chat.is_saved && pending.from != chat.peer {
            let what = if pending.count() == 1 {
                "Message"
            } else {
                "Messages"
            };
            let _ = self.commands.send(Command::Forward {
                to: chat.peer,
                forward: pending.request(),
                top_id: None,
                toast: Some(format!("{what} forwarded to Saved Messages.")),
            });
            return;
        }
        let peer = chat.peer;
        self.forwarding.insert(peer, pending);
        self.reply_to.remove(&peer);
        if self.selected != Some(peer) {
            if self.chat_item(peer).is_none() {
                self.extra_chats.insert(peer, chat);
            }
            self.open(peer, window, cx);
        }
        self.end_editing(cx);
        window.focus(&self.input.focus_handle(cx));
        cx.notify();
    }

    /// The messages over the field go to this chat, after the text sent with
    /// them.
    pub(super) fn send_forwards(&mut self, peer: PeerKey) -> bool {
        let Some(f) = self.forwarding.remove(&peer) else {
            return false;
        };
        let _ = self.commands.send(Command::Forward {
            to: peer,
            forward: f.request(),
            top_id: self.thread.as_ref().and_then(|t| t.root),
            toast: None,
        });
        self.stick_to_bottom = true;
        true
    }

    pub(super) fn render_forward_box(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(b) = &mut self.forward_box else {
            return div().into_any_element();
        };
        if std::mem::take(&mut b.focus_pending) {
            window.focus(&b.search.focus_handle(cx));
        }
        let count = b.filtered.len();
        let all = b.list.as_ref().map_or(8, Vec::len);
        let empty = if b.list.is_some() {
            "No chats found"
        } else {
            "Loading..."
        };
        let (scroll, search) = (b.scroll.clone(), b.search.clone());
        let rows = cx.processor(|this: &mut Self, range: Range<usize>, window, cx| {
            range
                .filter_map(|row| this.render_forward_row(row, window, cx))
                .collect::<Vec<_>>()
        });
        let list = self.peer_box_list("forward-rows", (count, all), empty, &scroll, rows, window);
        self.peer_box(("Forward to…", "forward-cancel"), search, list, window, cx)
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.forward_key(e, cx)))
            .into_any_element()
    }

    /// A `PeerListBox`'s rows: `count` shown of `all`, as tall as all of them
    /// (the search doesn't resize the box); `empty` is said without any.
    pub(super) fn peer_box_list(
        &self,
        id: &'static str,
        (count, all): (usize, usize),
        empty: &'static str,
        scroll: &gpui::UniformListScrollHandle,
        rows: impl Fn(Range<usize>, &mut Window, &mut gpui::App) -> Vec<gpui::Stateful<gpui::Div>>
        + 'static,
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(13.);
        let window_h = f32::from(window.viewport_size().height) - lg(TITLE_HEIGHT);
        let room =
            window_h - lg(TITLE_HEIGHT_BOX) - lg(SEARCH_HEIGHT) - lg(BUTTONS_HEIGHT) - 2. * lg(20.);
        let list_h = (all as f32 * lg(ROW_HEIGHT))
            .clamp(lg(EMPTY_HEIGHT), lg(MAX_LIST_HEIGHT))
            .min(room.max(lg(ROW_HEIGHT)));
        if count == 0 {
            return div()
                .h(gpui::px(list_h))
                .flex()
                .items_center()
                .justify_center()
                .text_size(font.size)
                .text_color(c(p.window_sub_text_fg))
                .child(empty)
                .into_any_element();
        }
        gpui::uniform_list(id, count, rows)
            .track_scroll(scroll.clone())
            .h(gpui::px(list_h))
            .into_any_element()
    }

    /// The box itself: its title, the search field, the rows and "Cancel"
    /// (`cancel` is the button's id).
    pub(super) fn peer_box(
        &self,
        (title, cancel): (&'static str, &'static str),
        search: Entity<TextInput>,
        rows: AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let title_font = scale::font(16.);
        let select = div()
            .flex_none()
            .relative()
            .h(px(SEARCH_HEIGHT))
            .bg(c(p.box_search_bg))
            .cursor(gpui::CursorStyle::IBeam)
            .child(
                div()
                    .absolute()
                    .left(px(SEARCH_ICON.0))
                    .top(px(SEARCH_ICON.1))
                    .child(icon(Icon::BoxSearch, p.menu_icon_fg, window)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(SEARCH_FIELD.0))
                    .top(px(SEARCH_FIELD.1))
                    .right(px(10.))
                    .child(search.clone()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, window, cx| {
                    window.focus(&search.focus_handle(cx));
                }),
            );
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
                    .child(title),
            )
            .child(select)
            .child(rows);
        let cancel = self.box_button(cancel, "Cancel", false, window, cx, |this, _, _| {
            this.layers.hide_layer();
        });
        self.box_frame(BOX_WIDTH, body, vec![cancel])
    }

    fn render_forward_row(
        &self,
        row: usize,
        _: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let b = self.forward_box.as_ref()?;
        let chat = b.list.as_ref()?.get(*b.filtered.get(row)?)?;
        Some(
            self.peer_box_row("forward-row", row, chat, b.selected == Some(row))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if let Some(b) = &mut this.forward_box {
                        if *hovered {
                            b.selected = Some(row);
                        } else if b.selected == Some(row) {
                            b.selected = None;
                        }
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.forward_to(row, window, cx);
                })),
        )
    }

    /// A row of a peers box (`PeerListRow`), without what it does.
    pub(super) fn peer_box_row(
        &self,
        id: &'static str,
        row: usize,
        chat: &DialogItem,
        selected: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let font = scale::font(13.);
        let name_font = scale::font(14.);
        let status = match chat.lastseen {
            _ if chat.is_saved => String::new(),
            Some(l) => crate::present::lastseen_text(l, chrono::Local::now()),
            None => chat.status.clone(),
        };
        let name_top = if chat.is_saved {
            (ROW_HEIGHT - 20.) / 2.
        } else {
            ROW_NAME_AT.1
        };
        div()
            .id((id, row))
            .relative()
            .w(px(BOX_WIDTH))
            .h(px(ROW_HEIGHT))
            .bg(c(if selected {
                p.window_bg_over
            } else {
                p.window_bg
            }))
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .left(px(ROW_PHOTO_AT.0))
                    .top(px(ROW_PHOTO_AT.1))
                    .child(self.chat_userpic(ROW_PHOTO, chat)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(ROW_NAME_AT.0))
                    .top(px(name_top))
                    .w(px(BOX_WIDTH - ROW_NAME_AT.0 - ROW_PHOTO_AT.0))
                    .text_size(name_font.size)
                    .line_height(name_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_bold_fg))
                    .child(one_line(chat.name.clone())),
            )
            .child(
                div()
                    .absolute()
                    .left(px(ROW_NAME_AT.0))
                    .top(px(ROW_STATUS_TOP))
                    .w(px(BOX_WIDTH - ROW_NAME_AT.0 - ROW_PHOTO_AT.0))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(if status == "online" {
                        p.window_active_text_fg
                    } else {
                        p.window_sub_text_fg
                    }))
                    .child(one_line(status)),
            )
    }

    /// Not forwarded after all: true when there was something.
    pub(super) fn cancel_forward(&mut self) -> bool {
        self.selected
            .is_some_and(|p| self.forwarding.remove(&p).is_some())
    }

    // ---- Editing ----

    /// `HistoryWidget::editMessage`: the field takes the message's text, its
    /// own is back once it is done.
    /// Up in the empty field: the last message of ours that can still be
    /// edited (`History::lastEditableMessage`), else the chat scrolls.
    pub(super) fn empty_field_arrow(&mut self, by: i32, cx: &mut Context<Self>) {
        let idle = self.editing.is_none() && !self.newer_available;
        let peer = (self.selected).filter(|p| by < 0 && idle && !self.reply_to.contains_key(p));
        let last = peer.and_then(|peer| {
            // A message still being sent is the last one: nothing to edit.
            if (self.messages.last()).is_some_and(|m| m.id < 0 && !self.send_files.failed(m.id)) {
                return None;
            }
            (self.messages.iter().rev())
                .find(|m| self.can_edit(peer, m))
                .map(|m| m.id)
        });
        match last {
            Some(id) => self.start_editing(id, cx),
            None => self.scroll_messages(by as f32 * KEY_STEP, cx),
        }
        cx.notify();
    }

    pub(super) fn edit_message(&mut self, id: i32, window: &mut Window, cx: &mut Context<Self>) {
        self.start_editing(id, cx);
        if self.editing.is_some() {
            window.focus(&self.input.focus_handle(cx));
        }
    }

    fn start_editing(&mut self, id: i32, cx: &mut Context<Self>) {
        let Some(peer) = self.selected else { return };
        if self.record.active() {
            self.show_toast(
                "Sorry, you can't edit messages when you have an unsent voice message.",
                None,
            );
            return;
        }
        // An album's caption is on one of its messages.
        let ids = self.with_album(id);
        let of_album = |m: &&MessageItem| ids.contains(&m.id);
        let Some(item) = self
            .messages
            .iter()
            .filter(of_album)
            .find(|m| !m.text.is_empty())
            .or_else(|| self.messages.iter().find(|m| m.id == id))
            .cloned()
        else {
            return;
        };
        self.end_editing(cx);
        let tags = tags_of_entities(&item.entities);
        let draft = {
            let input = self.input.read(cx);
            (input.text(), input.tags())
        };
        // Its timers must not save the message's text as a draft.
        self.save_draft(cx);
        self.set_input_text_with_tags(item.text.clone(), tags, cx);
        let was = {
            let input = self.input.read(cx);
            (input.text(), input.tags())
        };
        use tdr_data::media::MediaView;
        let spoiler = matches!(
            item.media_view.as_deref(),
            Some(
                MediaView::Photo { spoiler: true, .. } | MediaView::Document { spoiler: true, .. }
            )
        );
        self.editing = Some(Editing {
            peer,
            id: item.id,
            was,
            line: FieldLine::of(&self.own_text(&item), peer),
            media: item
                .media_view
                .as_deref()
                .is_some_and(|m| !matches!(m, tdr_data::media::MediaView::WebPage(_))),
            attach: if item.is_article() {
                EditAttach::No
            } else {
                EditAttach::of(item.media_view.as_deref())
            },
            visual: item.media_view.as_deref().is_some_and(|m| m.is_visual()),
            spoiler: (spoiler, spoiler),
            above: (item.invert_media, item.invert_media),
            draft,
        });
        cx.notify();
    }

    /// The field's own text changed from outside (a cloud draft, a message not
    /// sent): while a message is edited it waits.
    pub(super) fn set_draft_text(
        &mut self,
        text: String,
        tags: Vec<TagSpan>,
        cx: &mut Context<Self>,
    ) {
        match &mut self.editing {
            Some(e) => e.draft = (text, tags),
            None => self.set_input_text_with_tags(text, tags, cx),
        }
    }

    /// The field gets its own text back.
    pub(super) fn end_editing(&mut self, cx: &mut Context<Self>) -> Option<Editing> {
        let editing = self.editing.take()?;
        let (text, tags) = editing.draft.clone();
        self.set_input_text_with_tags(text, tags, cx);
        cx.notify();
        Some(editing)
    }

    /// Esc and the bar's cross: a changed text asks first.
    pub(super) fn cancel_editing(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(editing) = &self.editing else {
            return false;
        };
        let input = self.input.read(cx);
        let same_media = editing.change().is_none();
        if same_media && input.text() == editing.was.0 && input.tags() == editing.was.1 {
            self.end_editing(cx);
        } else {
            self.layers
                .show_layer(LayerBox::Message(MessageLayer::CancelEdit));
        }
        cx.notify();
        true
    }

    /// `saveEditMessage`.
    pub(super) fn save_editing(
        &mut self,
        text: &str,
        tags: &[TagSpan],
        languages: &[(Range<usize>, String)],
        cx: &mut Context<Self>,
    ) {
        let Some(editing) = self.editing.clone() else {
            return;
        };
        if text.is_empty() && !editing.media {
            // An emptied message: is it to be deleted?
            self.end_editing(cx);
            self.ask_delete_message(editing.id);
            cx.notify();
            return;
        }
        self.end_editing(cx);
        let change = editing.change();
        if change.is_none() && text == editing.was.0.trim() && tags == editing.was.1 {
            return;
        }
        let _ = self.commands.send(Command::Edit {
            peer: editing.peer,
            id: editing.id,
            text: text.to_string(),
            entities: crate::text_input::out_entities_with(text, tags, languages),
            change: change.unwrap_or_default(),
        });
        self.edits_sent
            .push((editing, text.to_string(), tags.to_vec()));
    }

    /// The server's answer to an edit: one not saved comes back to the field.
    pub(super) fn edited(
        &mut self,
        peer: PeerKey,
        id: i32,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let at = self
            .edits_sent
            .iter()
            .position(|(e, _, _)| e.peer == peer && e.id == id);
        let Some(at) = at else { return };
        let (mut editing, text, tags) = self.edits_sent.remove(at);
        let Some(error) = error.filter(|e| !e.contains("MESSAGE_NOT_MODIFIED")) else {
            return;
        };
        let forbidden = [
            "MESSAGE_ID_INVALID",
            "CHAT_ADMIN_REQUIRED",
            "MESSAGE_EDIT_TIME_EXPIRED",
        ]
        .iter()
        .any(|k| error.contains(k));
        if forbidden {
            self.show_toast("You can't edit this message.", None);
        } else {
            self.show_toast(&format!("Couldn't save the message: {error}"), None);
        }
        if self.selected == Some(peer) && self.editing.is_none() {
            let input = self.input.read(cx);
            editing.draft = (input.text(), input.tags());
            self.set_input_text_with_tags(text, tags, cx);
            self.editing = Some(editing);
        }
    }

    pub(super) fn render_cancel_edit(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let font = scale::font(14.);
        let body = div()
            .px(px(24.))
            .pt(px(24.))
            .pb(px(14.))
            .text_size(font.size)
            .line_height(px(22.))
            .text_color(c(p.box_text_fg))
            .child("Cancel editing?");
        let yes = self.box_button("edit-drop", "Yes", false, window, cx, |this, _, cx| {
            this.layers.hide_layer();
            this.end_editing(cx);
        });
        let no = self.box_button("edit-keep", "No", false, window, cx, |this, _, _| {
            this.layers.hide_layer();
        });
        self.box_frame(320., body, vec![yes, no]).into_any_element()
    }

    /// Something is sent though the field is empty (`SendButton`'s state).
    pub(super) fn sends_empty(&self) -> bool {
        self.editing.is_some()
            || self
                .selected
                .is_some_and(|p| self.forwarding.contains_key(&p))
    }

    // ---- The field's bars ----

    /// "Quote & Reply": the selected part of a message is replied to.
    pub(super) fn quote_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((peer, id)) = self.text_ui_selection_key() else {
            return;
        };
        let key: TextKey = (peer, id);
        let Some(range) = self.text_selection_range(key) else {
            return;
        };
        let quote = self
            .messages
            .iter()
            .find(|m| m.id == id)
            .and_then(|m| quote_of(&m.text, &m.entities, range));
        self.start_reply(peer, id, window, cx);
        if let (Some(quote), Some(r)) = (quote, self.reply_to.get_mut(&peer)) {
            r.text = FieldLine::plain(quote.text.split_whitespace().collect::<Vec<_>>().join(" "));
            r.quote = Some(quote);
        }
        self.clear_text_selection();
        cx.notify();
    }

    /// The bar over the field: the message being edited, the ones to forward,
    /// or the one replied to.
    pub(super) fn render_field_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let peer = self.selected?;
        if let Some(e) = &self.editing {
            let id = e.id;
            return Some(
                self.field_bar(
                    Icon::InputEdit,
                    (None, "Edit message".into()),
                    e.line.clone(),
                    window,
                    cx,
                    |this, cx| {
                        this.cancel_editing(cx);
                    },
                )
                // `HistoryWidget::mousePressEvent`: to the message.
                .id("edit-bar")
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.show_message(peer, id, window, cx);
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        if let Some(f) = self.forwarding.get(&peer) {
            let (title, text) = f.lines();
            let bar = self
                .field_bar(
                    Icon::InputForward,
                    (None, title),
                    text,
                    window,
                    cx,
                    |this, _| {
                        this.cancel_forward();
                    },
                )
                .id("forward-bar")
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| this.open_forward_options(cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        this.next_forward_option();
                        cx.stop_propagation();
                        cx.notify();
                    }),
                );
            return Some(bar.into_any_element());
        }
        let ReplyDraft {
            name, text, quote, ..
        } = self.reply_to.get(&peer)?;
        let (glyph, prefix) = if quote.is_some() {
            (Icon::InputReplyQuote, "Reply to quote from\u{a0}")
        } else {
            (Icon::InputReply, "Reply to\u{a0}")
        };
        Some(
            self.field_bar(
                glyph,
                (Some(prefix), name.clone()),
                text.clone(),
                window,
                cx,
                move |this, _| {
                    this.reply_to.remove(&peer);
                },
            )
            .into_any_element(),
        )
    }
}

/// The boxes about chosen messages.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MessageLayer {
    /// "Do you want to delete this message?" (`MainView::deleting`).
    Delete,
    /// "Forward to…" (`MainView::forward_box`).
    Forward,
    /// "Forward Messages" (`MainView::forward_options`).
    ForwardOptions,
    /// "Cancel editing?".
    CancelEdit,
    /// Pin or unpin a message (`PinMessageBox`).
    Pin {
        peer: tdr_data::tdr_storage::PeerKey,
        id: i32,
        unpin: bool,
    },
}

impl MainView {
    pub(in crate::ui) fn render_message_layer(
        &mut self,
        layer: MessageLayer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layer {
            MessageLayer::Delete => self.render_delete_box(window, cx),
            MessageLayer::Forward => self.render_forward_box(window, cx),
            MessageLayer::ForwardOptions => self.render_forward_options(window, cx),
            MessageLayer::CancelEdit => self.render_cancel_edit(window, cx),
            MessageLayer::Pin { peer, id, unpin } => {
                self.render_pin_box(peer, id, unpin, window, cx)
            }
        }
    }
}

/// The menu of a message and of the selected ones.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MessageAct {
    /// Reply to this message of this chat.
    Reply(PeerKey, i32),
    QuoteReply,
    Edit(i32),
    /// Pin (or with `true` unpin) a message (`PinMessageBox`).
    Pin(PeerKey, i32, bool),
    Forward(i32),
    Delete(i32),
    Select(i32),
    /// "Select up to this message".
    SelectUpTo(i32),
    /// All the selected messages.
    CopySelected,
    ForwardSelected,
    /// "Save Image" over an article's photo.
    SaveArticlePhoto(i32, Box<tdr_data::media::PhotoRef>),
    DeleteSelected,
    ClearSelection,
    /// The message's whole text.
    CopyText(PeerKey, i32),
}

impl MainView {
    pub(in crate::ui) fn message_act(
        &mut self,
        act: MessageAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            MessageAct::CopyText(peer, id) => {
                if let Some(tagged) = self.message_text((peer, id)) {
                    crate::clipboard::copy(tagged, cx);
                }
            }
            // Contacts, calendar export, profiles and notifications come later.
            MessageAct::Reply(peer, msg_id) => self.start_reply(peer, msg_id, window, cx),
            MessageAct::Pin(peer, id, unpin) => self.show_pin_box(peer, id, unpin),
            MessageAct::QuoteReply => self.quote_reply(window, cx),
            MessageAct::Edit(id) => self.edit_message(id, window, cx),
            MessageAct::Forward(id) => self.forward_message(id, window, cx),
            MessageAct::Delete(id) => self.ask_delete_message(id),
            MessageAct::Select(id) => self.select_message(id, window, cx),
            MessageAct::SelectUpTo(id) => self.select_up_to(id, window, cx),
            MessageAct::CopySelected => {
                self.copy_selected_messages(cx);
                self.clear_messages_selection(window, cx);
            }
            MessageAct::ForwardSelected => self.forward_selected(window, cx),
            MessageAct::SaveArticlePhoto(id, photo) => {
                self.save_article_photo(id, &photo, window, cx);
            }
            MessageAct::DeleteSelected => self.ask_delete_selected(window, cx),
            MessageAct::ClearSelection => {
                self.clear_messages_selection(window, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(list: &[(bool, bool)]) -> BTreeMap<i32, Marks> {
        list.iter()
            .enumerate()
            .map(|(i, &(out, can_revoke))| {
                let m = Marks {
                    out,
                    can_revoke,
                    can_delete: true,
                    can_forward: true,
                };
                (i as i32 + 1, m)
            })
            .collect()
    }

    #[test]
    fn who_messages_are_deleted_for() {
        let all = marks(&[(true, true), (false, true)]);
        assert_eq!(
            revoke_text(ChatKind::User, "Alice Johnson", &all),
            Some(RevokeText {
                checkbox: "Also delete for Alice".into(),
                description: None
            })
        );
        assert_eq!(
            revoke_text(ChatKind::Group, "Team", &all).map(|r| r.checkbox),
            Some("Delete for everyone".into())
        );
        // A group where only ours can go for everyone.
        let part = marks(&[(true, true), (false, false), (true, true)]);
        let text = revoke_text(ChatKind::Group, "Team", &part).unwrap();
        assert_eq!(text.checkbox, "Unsend my messages");
        assert!(
            text.description
                .unwrap()
                .contains("the 2 messages you sent")
        );
        // Nothing of ours, Saved Messages, a bot: no checkbox.
        assert_eq!(
            revoke_text(ChatKind::Group, "Team", &marks(&[(false, false)])),
            None
        );
        assert_eq!(revoke_text(ChatKind::Bot, "Bot", &all), None);
    }

    #[test]
    fn quotes_are_trimmed_and_counted_in_utf16() {
        let text = "😀 one two three";
        let start = text.find(" two").unwrap();
        let bold = TextEntity {
            range: text.find("one").unwrap()..text.find(" three").unwrap(),
            kind: Kind::Bold,
        };
        let quote = quote_of(text, &[bold], start..start + 5).unwrap();
        assert_eq!((quote.text.as_str(), quote.offset), ("two", 7));
        assert_eq!(quote.entities.len(), 1);
        assert_eq!((quote.entities[0].offset, quote.entities[0].length), (0, 3));
        assert_eq!(quote_of(text, &[], start..start + 1), None);
    }

    #[test]
    fn chats_are_found_by_word_starts() {
        assert!(name_matches("Alice Johnson", "jo al"));
        assert!(name_matches("Saved Messages", ""));
        assert!(!name_matches("Alice Johnson", "ohn"));
    }
}
