//! "Share to" (`ShareBox`): what the round button beside a channel's post
//! opens. A grid of chats to choose several from, the folders over it, a
//! comment to send first, the link of the post.

use std::collections::HashMap;
use std::ops::Range;
use std::time::Instant;

use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, div,
    prelude::FluentBuilder,
};
use tdr_data::tdr_storage::{PeerKey, PeerKind};

use super::forward_options::Forwarding;
use super::layers::LayerBox;
use super::message_actions::{BOX_WIDTH, BUTTONS_HEIGHT, TITLE_AT, TITLE_HEIGHT_BOX, name_matches};
use super::{Area, MainView, TITLE_HEIGHT, c, mix, text_width};
use crate::anim::{Simple, linear};
use crate::bridge::{Command, DialogItem, Shared, TopicItem};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::scale::{self, lg, px};
use crate::text_input::{Submit, SubmitEmpty, TextInput};

/// `boxMaxListHeight`: all between the title and the buttons.
const HEIGHT: f32 = 492.;
// share_box.style, shareBoxListItem.
const COLUMNS: usize = 4;
const ROWS_TOP: f32 = 12.;
const ROW_HEIGHT: f32 = 108.;
const PHOTO_TOP: f32 = 6.;
const PHOTO_RADIUS: f32 = 28.;
const PHOTO_SMALL_RADIUS: f32 = 24.;
const NAME_TOP: f32 = 6.;
const NAME_FONT: f32 = 11.;
const COLUMN_SKIP: f32 = 6.;
const ACTIVATE_MS: f32 = 150.;
const TOPIC_ICON: f32 = 42.;
/// How long the topics take to come over the chats.
const TOPICS_MS: f32 = 200.;
// defaultPeerListCheckbox.
const SELECT_WIDTH: f32 = 2.;
const SELECT_MS: f32 = 150.;
const CHECK_SIZE: f32 = 20.;
const CHECK_AT: (f32, f32) = (3., 6.);
const CHECK_SMALL: f32 = 0.3;
// defaultMultiSelect.
const SELECT_PADDING: (f32, f32) = (8., 6.);
const SELECT_MAX_HEIGHT: f32 = 104.;
const SELECT_ICON: (f32, f32) = (10., 9.);
const SELECT_ICON_SKIP: f32 = 36.;
const SELECT_FIELD_MIN: f32 = 42.;
const SELECT_FIELD_AT: (f32, f32) = (2., 7.);
const CHIP_HEIGHT: f32 = 32.;
const CHIP_PADDING: (f32, f32, f32) = (6., 7., 12.);
const CHIP_MAX: f32 = 128.;
const CHIP_SKIP: f32 = 8.;
// shareComment, shareCommentPadding.
const COMMENT_PADDING: f32 = 5.;
const COMMENT_MIN: f32 = 36.;
const COMMENT_MAX: f32 = 72.;
const COMMENT_AT: (f32, f32) = (10., 8.);
/// `slideWrapDuration`.
const COMMENT_MS: f32 = 150.;
const EMPTY_FONT: f32 = 14.;

/// Where the messages go: a chat, or a topic of it.
#[derive(Clone, Debug)]
struct Chosen {
    chat: DialogItem,
    topic: Option<(i32, String)>,
}

/// A forum's topics to choose one from (`ShareTopicGrid`).
struct Topics {
    chat: DialogItem,
    list: Option<Vec<TopicItem>>,
    opened: Instant,
}

/// What is shared: messages, a link or a picture with its caption.
enum What {
    Messages(Forwarding),
    Link(String),
    Picture { png: Vec<u8>, caption: String },
}

impl What {
    /// Why `chat` doesn't take it.
    fn error_for(&self, chat: &DialogItem) -> Option<String> {
        use tdr_data::describe::SendKind;
        let kind = match self {
            What::Messages(pending) => return pending.error_for(chat),
            What::Link(_) => SendKind::Other,
            What::Picture { .. } => SendKind::Photos,
        };
        let ban = chat.rights.send.of(kind)?;
        Some(super::forward_options::ban_text(kind, ban))
    }

    fn toast(&self, names: &[String]) -> String {
        match self {
            What::Messages(pending) => done_phrase(pending.count(), names),
            _ => "Done!".into(),
        }
    }

    fn shared(self) -> Shared {
        match self {
            What::Messages(pending) => Shared::Messages(pending.request()),
            What::Link(link) => Shared::Link(link),
            What::Picture { png, caption } => Shared::Picture { png, caption },
        }
    }
}

pub(super) struct ShareBox {
    /// `None` until the data thread answered.
    list: Option<Vec<DialogItem>>,
    /// Which chats are in which folder.
    folders: HashMap<i32, Vec<PeerKey>>,
    folder: i32,
    what: What,
    /// The post whose link is copied.
    link: Option<(PeerKey, i32)>,
    search: Entity<TextInput>,
    comment: Entity<TextInput>,
    query: String,
    filtered: Vec<usize>,
    chosen: Vec<Chosen>,
    /// The cell the arrow keys are at, and its name's color.
    active: Option<usize>,
    active_anim: HashMap<usize, Simple>,
    checks: HashMap<PeerKey, Simple>,
    comment_shown: Simple,
    topics: Option<Topics>,
    pub(super) scroll: UniformListScrollHandle,
    focus_pending: bool,
}

impl ShareBox {
    fn filter(&mut self) {
        let Some(list) = &self.list else { return };
        let folder = (self.folder != 0 && self.query.is_empty())
            .then(|| self.folders.get(&self.folder))
            .flatten();
        self.filtered = (0..list.len())
            .filter(|&i| {
                name_matches(&list[i].name, &self.query)
                    && folder.is_none_or(|f| f.contains(&list[i].peer))
            })
            .collect();
        self.active = None;
        self.active_anim.clear();
        self.scroll
            .0
            .borrow()
            .base_handle
            .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
    }

    fn topic_rows(&self) -> Vec<TopicItem> {
        let query = self.query.to_lowercase();
        (self.topics.iter())
            .filter_map(|t| t.list.as_ref())
            .flatten()
            .filter(|t| !t.closed && t.title.to_lowercase().contains(&query))
            .cloned()
            .collect()
    }

    fn count(&self) -> usize {
        match self.topics {
            Some(_) => self.topic_rows().len(),
            None => self.filtered.len(),
        }
    }

    fn set_active(&mut self, active: Option<usize>) {
        if active == self.active {
            return;
        }
        if let Some(old) = self.active {
            (self.active_anim).insert(old, Simple::new(1., 0., ACTIVATE_MS, linear));
        }
        if let Some(new) = active {
            (self.active_anim).insert(new, Simple::new(0., 1., ACTIVATE_MS, linear));
            (self.scroll).scroll_to_item(new / COLUMNS, gpui::ScrollStrategy::Center);
        }
        self.active = active;
    }

    /// A chat gets the messages, or doesn't any more.
    fn toggle(&mut self, chat: &DialogItem, topic: Option<(i32, String)>) {
        let at = self.chosen.iter().position(|x| x.chat.peer == chat.peer);
        let (from, to) = if at.is_some() { (1., 0.) } else { (0., 1.) };
        (self.checks).insert(chat.peer, Simple::new(from, to, SELECT_MS, linear));
        match at {
            Some(at) => drop(self.chosen.remove(at)),
            None => self.chosen.push(Chosen {
                chat: chat.clone(),
                topic,
            }),
        }
        let shown = if self.chosen.is_empty() { 0. } else { 1. };
        let now = self.comment_shown.value();
        if (self.chosen.is_empty() && at.is_some()) || (self.chosen.len() == 1 && at.is_none()) {
            self.comment_shown = Simple::new(now, shown, COMMENT_MS, linear);
        }
    }
}

/// What tdesktop says when the messages are sent (`ForwardedMessagePhrase`).
fn done_phrase(messages: usize, names: &[String]) -> String {
    let what = if messages == 1 { "Message" } else { "Messages" };
    match names {
        [one] => format!("{what} forwarded to {one}."),
        [one, two] => format!("{what} forwarded to {one} and {two}."),
        many => format!("{what} forwarded to {} chats.", many.len()),
    }
}

/// The items' places, the field's place and width, the whole height.
type ChipLines = (Vec<(f32, f32)>, (f32, f32, f32), f32);

/// `Ui::MultiSelect`'s items in lines of `width`: where each stands, then the
/// field after them, and the height of it all.
fn chip_lines(widths: &[f32], width: f32) -> ChipLines {
    let (skip, line) = (lg(CHIP_SKIP), lg(CHIP_HEIGHT));
    let (mut x, mut y) = (0., 0.);
    let mut places = Vec::with_capacity(widths.len());
    for w in widths {
        if x > 0. && x + w > width {
            (x, y) = (0., y + line + skip);
        }
        places.push((x, y));
        x += w + skip;
    }
    if x + lg(SELECT_FIELD_MIN) > width {
        (x, y) = (0., y + line + skip);
    }
    (places, (x, y, width - x), y + line)
}

impl MainView {
    /// The round button beside a post (`FastShareMessage`): with Ctrl the post
    /// goes to Saved Messages at once.
    pub(super) fn fast_share(&mut self, id: i32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.selected else { return };
        let ids = self.with_album(id);
        let messages = (self.messages.iter())
            .filter(|m| ids.contains(&m.id))
            .cloned()
            .collect();
        let Some(pending) = self.forwarding_of(from, messages, cx) else {
            return;
        };
        let me = self.dialogs.iter().find(|d| d.is_saved).map(|d| d.peer);
        if let (true, Some(me)) = (window.modifiers().control, me) {
            let toast = done_phrase(pending.count(), &["Saved Messages".into()]);
            let _ = self.commands.send(Command::Share {
                to: vec![(me, None)],
                what: Shared::Messages(pending.request()),
                comment: None,
                toast,
            });
            return;
        }
        // `HistoryItem::hasDirectLink` (the demo's channel has a user's key).
        let has_link = from.kind == PeerKind::Channel
            || (self.chat_item(from))
                .is_some_and(|c| c.kind == tdr_data::describe::PeerKind::Channel);
        let link = has_link.then_some((from, id));
        self.open_share_box(What::Messages(pending), link, window, cx);
    }

    /// A link to chats (`FastShareLink`).
    pub(super) fn share_link(&mut self, link: String, window: &Window, cx: &mut Context<Self>) {
        self.open_share_box(What::Link(link), None, window, cx);
    }

    /// A picture to chats (`FastShareImage`).
    pub(super) fn share_picture(
        &mut self,
        png: Vec<u8>,
        caption: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.open_share_box(What::Picture { png, caption }, None, window, cx);
    }

    fn open_share_box(
        &mut self,
        what: What,
        link: Option<(PeerKey, i32)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let palette = self.palette();
        let search = cx.new(|cx| {
            let mut field = TextInput::new("Search", palette, cx);
            field.set_single_line(true);
            field
        });
        let comment = cx.new(|cx| {
            let mut field = TextInput::new("Comment", palette, cx);
            field.set_max_height(COMMENT_MAX - 2. * COMMENT_AT.1);
            field
        });
        cx.observe(&search, |this: &mut Self, _, cx| {
            this.share_query_changed(cx)
        })
        .detach();
        cx.observe(&comment, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(
            &search,
            window,
            |this: &mut Self, _, _: &Submit, window, cx| {
                // Ctrl+Enter sends, Enter chooses.
                if window.modifiers().control {
                    this.share_send(cx);
                } else if let Some(b) = &this.share_box {
                    this.share_choose(b.active.unwrap_or(0), cx);
                }
            },
        )
        .detach();
        cx.subscribe(&comment, |this: &mut Self, _, e: &Submit, cx| {
            this.share_submit(Some(e.clone()), cx);
        })
        .detach();
        cx.subscribe(&comment, |this: &mut Self, _, _: &SubmitEmpty, cx| {
            this.share_submit(None, cx);
        })
        .detach();
        self.share_box = Some(ShareBox {
            list: None,
            folders: HashMap::new(),
            folder: 0,
            what,
            link,
            search,
            comment,
            query: String::new(),
            filtered: Vec::new(),
            chosen: Vec::new(),
            active: None,
            active_anim: HashMap::new(),
            checks: HashMap::new(),
            comment_shown: Simple::new(0., 0., 1., linear),
            topics: None,
            scroll: UniformListScrollHandle::new(),
            focus_pending: true,
        });
        let _ = self.commands.send(Command::ForwardTargets);
        self.layers.show_layer(LayerBox::Share);
        cx.notify();
    }

    pub(super) fn share_targets_came(
        &mut self,
        list: &[DialogItem],
        folders: HashMap<i32, Vec<PeerKey>>,
    ) {
        if let Some(b) = &mut self.share_box {
            b.list = Some(list.to_vec());
            b.folders = folders;
            b.filter();
        }
    }

    pub(super) fn share_topics_came(&mut self, peer: PeerKey, topics: Vec<TopicItem>) {
        if let Some(t) = self.share_box.as_mut().and_then(|b| b.topics.as_mut())
            && t.chat.peer == peer
        {
            t.list = Some(topics);
        }
    }

    fn share_query_changed(&mut self, cx: &mut Context<Self>) {
        let Some(b) = &mut self.share_box else { return };
        let query = b.search.read(cx).text().trim().to_string();
        if query != b.query {
            b.query = query;
            b.filter();
            cx.notify();
        }
    }

    fn share_key(&mut self, e: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(b) = &mut self.share_box else { return };
        let key = e.keystroke.key.as_str();
        if key == "escape" && b.topics.is_some() {
            self.share_close_topics(cx);
            cx.stop_propagation();
            return;
        }
        if !b.search.focus_handle(cx).is_focused(window) {
            return;
        }
        // The last chosen one goes with Backspace in an empty field.
        if key == "backspace" && b.query.is_empty() && b.search.read(cx).text().is_empty() {
            if let Some(last) = b.chosen.last().map(|x| x.chat.clone()) {
                b.toggle(&last, None);
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        let page = (f32::from(b.scroll.0.borrow().base_handle.bounds().size.height)
            / lg(ROW_HEIGHT)) as i64;
        let step = match key {
            "down" => 1,
            "up" => -1,
            "pagedown" => page.max(1) * COLUMNS as i64,
            "pageup" => -page.max(1) * COLUMNS as i64,
            _ => return,
        };
        let last = b.count() as i64 - 1;
        let to = match b.active {
            None if step > 0 && last >= 0 => Some(0),
            None => None,
            Some(0) if step < 0 => None,
            Some(at) => Some((at as i64 + step).clamp(0, last.max(0)) as usize),
        };
        b.set_active(to);
        cx.stop_propagation();
        cx.notify();
    }

    fn share_close_topics(&mut self, cx: &mut Context<Self>) {
        if let Some(b) = &mut self.share_box {
            b.topics = None;
            b.search.update(cx, |f, cx| f.set_text(String::new(), cx));
            b.query.clear();
            b.filter();
            b.focus_pending = true;
        }
        cx.notify();
    }

    /// A cell was clicked (`changeCheckState`): a chat, or a topic when a
    /// forum's are shown.
    fn share_choose(&mut self, cell: usize, cx: &mut Context<Self>) {
        let Some(b) = &mut self.share_box else { return };
        let picked = match &b.topics {
            Some(t) => {
                let chat = t.chat.clone();
                (b.topic_rows().into_iter().nth(cell)).map(|t| (chat, Some((t.id, t.title))))
            }
            None => (b.filtered.get(cell))
                .and_then(|&i| b.list.as_ref()?.get(i))
                .map(|chat| (chat.clone(), None)),
        };
        let Some((chat, topic)) = picked else { return };
        let had = b.chosen.iter().any(|x| x.chat.peer == chat.peer);
        if !had && let Some(error) = b.what.error_for(&chat) {
            self.show_long_toast(&error, 3000.);
            cx.notify();
            return;
        }
        if !had && topic.is_none() && chat.rights.forum {
            let _ = self.commands.send(Command::ShareTopics(chat.peer));
            b.topics = Some(Topics {
                chat,
                list: None,
                opened: Instant::now(),
            });
        } else {
            b.toggle(&chat, topic);
            // Found by its name: it stands after Saved Messages from now on.
            if let (false, Some(list)) = (b.query.is_empty() || had, b.list.as_mut())
                && let Some(at) = list.iter().position(|d| d.peer == chat.peer)
            {
                let first = usize::from(list[0].is_saved && at > 0);
                list[first.min(at)..=at].rotate_right(1);
            }
            b.topics = None;
        }
        b.search.update(cx, |f, cx| f.set_text(String::new(), cx));
        b.query.clear();
        b.filter();
        b.focus_pending = true;
        cx.notify();
    }

    /// "Send": the comment's field gives its text (`share_submit`).
    fn share_send(&mut self, cx: &mut Context<Self>) {
        if let Some(b) = &self.share_box {
            b.comment.clone().update(cx, |f, cx| f.submit(cx));
        }
    }

    fn share_submit(&mut self, comment: Option<Submit>, cx: &mut Context<Self>) {
        if self.share_box.as_ref().is_none_or(|b| b.chosen.is_empty()) {
            return;
        }
        let Some(b) = self.share_box.take() else {
            return;
        };
        self.layers.hide_layer();
        let names: Vec<String> = b.chosen.iter().map(|x| x.chat.name.clone()).collect();
        let comment = comment.map(|e| {
            let entities = crate::text_input::out_entities_with(&e.text, &e.tags, &e.languages);
            (e.text, entities)
        });
        let _ = self.commands.send(Command::Share {
            to: (b.chosen.iter())
                .map(|x| (x.chat.peer, x.topic.as_ref().map(|t| t.0)))
                .collect(),
            toast: b.what.toast(&names),
            what: b.what.shared(),
            comment,
        });
        cx.notify();
    }

    /// The chosen chats as round pieces, then the search field.
    fn render_share_select(&self, window: &Window, cx: &mut Context<Self>) -> (AnyElement, f32) {
        let p = self.palette();
        let Some(b) = &self.share_box else {
            return (div().into_any_element(), 0.);
        };
        let font = scale::font(13.);
        let line = lg(CHIP_HEIGHT);
        let labels: Vec<String> = (b.chosen.iter())
            .map(|x| match (&x.topic, x.chat.is_saved) {
                (Some((_, title)), _) => title.clone(),
                (None, true) => "Saved".into(),
                (None, false) if x.chat.kind == tdr_data::describe::PeerKind::User => {
                    let first = x.chat.name.split_whitespace().next();
                    first.unwrap_or(&x.chat.name).to_string()
                }
                (None, false) => x.chat.name.clone(),
            })
            .collect();
        let around = line + lg(CHIP_PADDING.0) + lg(CHIP_PADDING.2);
        let widths: Vec<f32> = (labels.iter())
            .map(|t| {
                let w = text_width(window, t, 13., FontWeight::NORMAL).ceil() + 1.;
                (around + w).min(lg(CHIP_MAX))
            })
            .collect();
        let room = lg(BOX_WIDTH) - 2. * lg(SELECT_PADDING.0);
        let (places, field, all) = chip_lines(&widths, room);
        let height = (all + 2. * lg(SELECT_PADDING.1)).min(lg(SELECT_MAX_HEIGHT));
        // Only the last lines when there are more than fit.
        let cut = all + 2. * lg(SELECT_PADDING.1) - height;
        let search = b.search.clone();
        let mut inner = div()
            .absolute()
            .left(px(SELECT_PADDING.0))
            .top(gpui::px(lg(SELECT_PADDING.1) - cut))
            .w(gpui::px(room))
            .h(gpui::px(all));
        for (((x, label), w), at) in b.chosen.iter().zip(&labels).zip(&widths).zip(&places) {
            let chat = x.chat.clone();
            inner = inner.child(
                div()
                    .id(SharedString::from(format!("share-chip-{:?}", chat.peer)))
                    .absolute()
                    .left(gpui::px(at.0))
                    .top(gpui::px(at.1))
                    .w(gpui::px(*w))
                    .h(gpui::px(line))
                    .rounded(gpui::px(line / 2.))
                    .bg(c(p.contacts_bg_over))
                    .cursor_pointer()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .child(self.chat_userpic(CHIP_HEIGHT, &chat)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(gpui::px(line + lg(CHIP_PADDING.0)))
                            .top(px(CHIP_PADDING.1))
                            .w(gpui::px(w - around + 1.))
                            .text_size(font.size)
                            .line_height(font.line_height())
                            .text_color(c(p.window_fg))
                            .child(one_line(label.clone())),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(b) = &mut this.share_box {
                            b.toggle(&chat, None);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    })),
            );
        }
        let icon_skip = if b.chosen.is_empty() {
            inner = inner.child(
                div()
                    .absolute()
                    .left(px(SELECT_ICON.0))
                    .top(px(SELECT_ICON.1))
                    .child(icon(Icon::BoxSearch, p.menu_icon_fg, window)),
            );
            lg(SELECT_ICON_SKIP)
        } else {
            0.
        };
        inner = inner.child(
            div()
                .absolute()
                .left(gpui::px(field.0 + icon_skip + lg(SELECT_FIELD_AT.0)))
                .top(gpui::px(field.1 + lg(SELECT_FIELD_AT.1)))
                .w(gpui::px((field.2 - icon_skip).max(1.)))
                .child(b.search.clone()),
        );
        let element = div()
            .flex_none()
            .relative()
            .h(gpui::px(height))
            .overflow_hidden()
            .bg(c(p.box_search_bg))
            .cursor(gpui::CursorStyle::IBeam)
            .child(inner)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, window, cx| {
                    window.focus(&search.focus_handle(cx));
                }),
            );
        (element.into_any_element(), height)
    }

    /// A chat of the grid (`Inner::paintChat`).
    fn render_share_chat(&self, cell: usize, window: &Window) -> Option<gpui::Div> {
        let p = self.palette();
        let b = self.share_box.as_ref()?;
        let topics = b.topics.as_ref();
        let topic = topics.and_then(|_| b.topic_rows().into_iter().nth(cell));
        let chat = match topics {
            Some(_) => None,
            None => Some(b.list.as_ref()?.get(*b.filtered.get(cell)?)?),
        };
        let checked = chat.and_then(|d| b.chosen.iter().find(|x| x.chat.peer == d.peer));
        let name = match (&topic, chat) {
            (Some(t), _) => t.title.clone(),
            (None, Some(d)) => match checked.and_then(|x| x.topic.as_ref()) {
                Some((_, title)) => title.clone(),
                None => d.name.clone(),
            },
            _ => return None,
        };
        let side = 2. * lg(PHOTO_RADIUS);
        let cell_w = lg(BOX_WIDTH - 2. * COLUMN_LEFT) / COLUMNS as f32;
        let left = ((cell_w - side) / 2.).round();
        let mut root = div().relative().w(gpui::px(cell_w)).h(px(ROW_HEIGHT));
        if let Some(chat) = chat {
            let rest = if checked.is_some() { 1. } else { 0. };
            let t = b.checks.get(&chat.peer).map_or(rest, |a| {
                if a.animating() {
                    window.request_animation_frame();
                }
                a.value()
            });
            let radius = crate::anim::mix(PHOTO_RADIUS, PHOTO_SMALL_RADIUS, t);
            let round = if chat.rights.forum { 0.6 } else { 1. };
            let shift = lg(PHOTO_RADIUS) - lg(2. * radius) / 2.;
            let mut photo = div()
                .absolute()
                .left(gpui::px(left))
                .top(px(PHOTO_TOP))
                .size(gpui::px(side))
                .child(
                    div()
                        .absolute()
                        .left(gpui::px(shift))
                        .top(gpui::px(shift))
                        .child(self.chat_userpic(2. * radius, chat)),
                );
            if t > 0. {
                let mut ring = c(p.window_bg_active);
                ring.a *= t;
                let size = CHECK_SIZE * crate::anim::mix(CHECK_SMALL, 1., t);
                let at = lg(2. * PHOTO_RADIUS + SELECT_WIDTH - CHECK_SIZE / 2. - size / 2.);
                photo = photo
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .rounded(gpui::px(side / 2. * round))
                            .border(px(SELECT_WIDTH))
                            .border_color(ring),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(gpui::px(at))
                            .top(gpui::px(at))
                            .size(px(size))
                            .rounded_full()
                            .opacity(t)
                            .border(px(SELECT_WIDTH))
                            .border_color(c(p.window_bg))
                            .bg(c(p.overview_check_bg_active))
                            .when(t > 0.6, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .left(px(CHECK_AT.0 - SELECT_WIDTH))
                                        .top(px(CHECK_AT.1 - SELECT_WIDTH))
                                        .child(icon(
                                            Icon::CheckboxCheck,
                                            p.overview_check_fg_active,
                                            window,
                                        )),
                                )
                            }),
                    );
            }
            root = root.child(photo);
        } else if let Some(t) = &topic {
            let inset = lg(PHOTO_RADIUS) - lg(TOPIC_ICON) / 2.;
            root = root.child(
                div()
                    .absolute()
                    .left(gpui::px(left + inset))
                    .top(gpui::px(lg(PHOTO_TOP) + inset))
                    .child(self.topic_picture(t, TOPIC_ICON, p.dialogs_text_fg, window)),
            );
        }
        let rest = if b.active == Some(cell) { 1. } else { 0. };
        let active = b.active_anim.get(&cell).map_or(rest, |a| {
            if a.animating() {
                window.request_animation_frame();
            }
            a.value()
        });
        let font = scale::font(NAME_FONT);
        let name_w = cell_w - lg(COLUMN_SKIP);
        let lines = super::media::wrap(window, &name, NAME_FONT, FontWeight::NORMAL, name_w, 2);
        let mut names = div()
            .absolute()
            .left(px(COLUMN_SKIP / 2.))
            .top(gpui::px(lg(PHOTO_TOP) + side + lg(NAME_TOP)))
            .w(gpui::px(name_w))
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(mix(c(p.window_fg), c(p.window_active_text_fg), active, 1.));
        for text in lines {
            let w = text_width(window, &text, NAME_FONT, FontWeight::NORMAL).ceil() + 1.;
            names = names.child(
                div()
                    .h(font.line_height())
                    .flex()
                    .justify_center()
                    .child(div().w(gpui::px(w.min(name_w))).child(one_line(text))),
            );
        }
        Some(root.child(names))
    }

    /// The folders over the grid (`AddChatFiltersTabsStrip`).
    fn render_share_tabs(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let b = self.share_box.as_ref()?;
        if self.folders.len() < 2 || !b.query.is_empty() || b.topics.is_some() {
            return None;
        }
        let tabs: Vec<(i32, String)> = (self.folders.iter())
            .map(|f| {
                (
                    f.id,
                    if f.id == 0 {
                        "All".into()
                    } else {
                        f.title.clone()
                    },
                )
            })
            .collect();
        Some(self.render_box_tabs(
            "share-tab",
            &tabs,
            b.folder,
            window,
            cx,
            |this, id, _, cx| {
                if let Some(b) = &mut this.share_box {
                    b.folder = id;
                    b.filter();
                }
                cx.notify();
            },
        ))
    }

    pub(super) fn render_share_box(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(b) = &mut self.share_box else {
            return div().into_any_element();
        };
        if std::mem::take(&mut b.focus_pending) {
            window.focus(&b.search.focus_handle(cx));
        }
        if b.comment_shown.animating() {
            window.request_animation_frame();
        }
        let p = self.palette();
        let Some(b) = &self.share_box else {
            return div().into_any_element();
        };
        let title: SharedString = match &b.topics {
            Some(t) => t.chat.name.clone().into(),
            None => "Share to".into(),
        };
        let window_h = f32::from(window.viewport_size().height) - lg(TITLE_HEIGHT);
        let around = lg(TITLE_HEIGHT_BOX) + lg(BUTTONS_HEIGHT) + 2. * lg(20.);
        let height = lg(HEIGHT).min((window_h - around).max(lg(ROW_HEIGHT) * 2.));
        let (select, select_h) = self.render_share_select(window, cx);
        let tabs = self.render_share_tabs(window, cx);
        let tabs_h = if tabs.is_some() {
            lg(super::chrome::TABS_HEIGHT)
        } else {
            0.
        };
        // The comment comes from below once something is chosen.
        let shown = if b.topics.is_some() {
            0.
        } else {
            b.comment_shown.value()
        };
        let comment_h = ((lg(COMMENT_MIN) + 2. * lg(COMMENT_PADDING)) * shown).round();
        let rest_h = (height - select_h - tabs_h).max(1.);
        let count = b.count();
        let list = if count == 0 {
            let text = match (&b.topics, &b.list) {
                (Some(t), _) if t.list.is_none() => "Loading...",
                (Some(_), _) => "No topics found.",
                (None, None) => "Loading...",
                (None, Some(_)) if b.query.is_empty() => "You have no chats",
                _ => "No chats found",
            };
            let font = scale::font(EMPTY_FONT);
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(font.size)
                .text_color(c(p.window_sub_text_fg))
                .child(text)
                .into_any_element()
        } else {
            let rows = cx.processor(move |this: &mut Self, range: Range<usize>, window, cx| {
                range
                    .map(|row| {
                        let mut line = div()
                            .w(px(BOX_WIDTH))
                            .h(px(ROW_HEIGHT))
                            .pl(px(COLUMN_LEFT))
                            .flex();
                        for cell in row * COLUMNS..((row + 1) * COLUMNS).min(count) {
                            let Some(element) = this.render_share_chat(cell, window) else {
                                continue;
                            };
                            line = line.child(
                                element
                                    .id(("share-cell", cell))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            // The field keeps the focus.
                                            window.prevent_default();
                                            this.share_choose(cell, cx);
                                        }),
                                    ),
                            );
                        }
                        line
                    })
                    .collect::<Vec<_>>()
            });
            gpui::uniform_list("share-cells", count.div_ceil(COLUMNS), rows)
                .track_scroll(b.scroll.clone())
                .pt(px(ROWS_TOP))
                .size_full()
                .into_any_element()
        };
        let fade = b.topics.as_ref().map_or(1., |t| {
            let t = (t.opened.elapsed().as_secs_f32() * 1000. / TOPICS_MS).min(1.);
            if t < 1. {
                window.request_animation_frame();
            }
            t
        });
        let list = div()
            .id("share-list")
            .relative()
            .flex_1()
            .min_h(gpui::px(0.))
            .overflow_hidden()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.area_hovered(Area::Share, *hovered, cx);
            }))
            .on_scroll_wheel(cx.listener(|this, _, _, cx| this.scrolled(Area::Share, cx)))
            .child(div().size_full().opacity(fade).child(list))
            .children(self.render_scrollbar(Area::Share, cx));
        let comment = (comment_h > 0.).then(|| {
            div()
                .flex_none()
                .overflow_hidden()
                .px(px(COMMENT_PADDING + COMMENT_AT.0))
                .pt(px(COMMENT_PADDING + COMMENT_AT.1))
                .map(|d| match shown < 1. {
                    true => d.h(gpui::px(comment_h)),
                    // As tall as its text.
                    false => d
                        .min_h(gpui::px(comment_h))
                        .pb(px(COMMENT_PADDING + COMMENT_AT.1)),
                })
                .child(b.comment.clone())
        });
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
                    .child(
                        div()
                            .w(px(BOX_WIDTH - 2. * TITLE_AT.0))
                            .child(one_line(title)),
                    ),
            )
            .child(select)
            .children(tabs)
            .child(
                div()
                    .h(gpui::px(rest_h))
                    .flex()
                    .flex_col()
                    .child(list)
                    .children(comment),
            );
        let mut buttons = Vec::new();
        if b.topics.is_some() {
            let back = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.share_close_topics(cx);
            };
            buttons.push(self.box_button("share-back", "Back", false, window, cx, back));
        } else {
            if !b.chosen.is_empty() {
                let send = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    this.share_send(cx);
                };
                buttons.push(self.box_button("share-send", "Send", false, window, cx, send));
            } else if let Some((peer, id)) = b.link {
                let copy = move |this: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                    let _ = this.commands.send(Command::PostLink { peer, id });
                };
                let text = "Copy share link";
                buttons.push(self.box_button("share-copy", text, false, window, cx, copy));
            } else if let What::Link(link) = &b.what {
                let link = link.clone();
                let copy = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    this.copy_link(&link, cx);
                };
                let text = "Copy share link";
                buttons.push(self.box_button("share-copy", text, false, window, cx, copy));
            }
            let cancel = |this: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                this.layers.hide_layer();
            };
            buttons.push(self.box_button("share-cancel", "Cancel", false, window, cx, cancel));
        }
        self.box_frame(BOX_WIDTH, body, buttons)
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                this.share_key(e, window, cx);
            }))
            .into_any_element()
    }
}

/// `_rowsLeft`: half of the room between the columns.
const COLUMN_LEFT: f32 = 14.;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn done_phrases_like_tdesktop() {
        let names = |n: usize| (0..n).map(|i| format!("Chat {i}")).collect::<Vec<_>>();
        assert_eq!(done_phrase(1, &names(1)), "Message forwarded to Chat 0.");
        assert_eq!(
            done_phrase(3, &names(2)),
            "Messages forwarded to Chat 0 and Chat 1."
        );
        assert_eq!(done_phrase(1, &names(4)), "Message forwarded to 4 chats.");
    }

    #[test]
    fn chips_wrap_and_leave_room_for_the_field() {
        let (places, field, height) = chip_lines(&[100., 100., 100.], 300.);
        assert_eq!(places[1], (100. + lg(CHIP_SKIP), 0.));
        assert_eq!(places[2].0, 0.);
        assert!(places[2].1 > 0.);
        assert!(field.0 > 0. && height > lg(CHIP_HEIGHT));
    }
}
