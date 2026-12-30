//! Ctrl+Tab: the chats opened lately over the window (`Window::ChatSwitchProcess`,
//! `Shortcuts::HandlePossibleChatSwitch`). The next presses of Tab and the arrows
//! choose one while Ctrl is held, letting it go opens it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, Keystroke, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, Subscription, Window, div,
};
use tdr_data::tdr_storage::PeerKey;

use super::threads::ThreadKind;
use super::{Area, MainView, TITLE_HEIGHT, c, text_width};
use crate::bridge::{DialogItem, TopicItem};
use crate::scale::{self, lg, px};

/// `chatSwitchMargins`, `chatSwitchPadding`, `chatSwitchSize`.
const MARGIN: f32 = 16.;
const PADDING: f32 = 12.;
const CELL: (f32, f32) = (72., 104.);
/// `chatSwitchUserpic`, `chatSwitchUserpicSmall`, `chatSwitchUserpicTop`.
const USERPIC: f32 = 56.;
const USERPIC_SMALL: f32 = 24.;
const USERPIC_TOP: f32 = 8.;
/// A topic's icon in the userpic's place (`infoTopicCover`).
const TOPIC_ICON: f32 = 48.;
/// `chatSwitchNameLabel`, `chatSwitchNameSkip`, `chatSwitchSelectLine`.
const NAME_FONT: f32 = 11.;
const NAME_HEIGHT: f32 = 36.;
const NAME_SKIP: f32 = 6.;
const LINE: f32 = 3.;
/// `boxRadius`, `slideWrapDuration`.
const RADIUS: f32 = 8.;
const DURATION: f32 = 150.;
/// `kMaxRememberedOpenChats`.
const REMEMBERED: usize = 32;

/// A chat that was open, or a forum's topic.
#[derive(Clone)]
struct Opened {
    chat: DialogItem,
    topic: Option<TopicItem>,
}

impl Opened {
    fn key(&self) -> (PeerKey, Option<i32>) {
        (self.chat.peer, self.topic.as_ref().map(|t| t.id))
    }
}

thread_local! {
    /// `RecentPeers::_opens` of each account, the last one first (the view goes
    /// with a switch of accounts, they stay).
    static OPENS: RefCell<HashMap<u32, Vec<Opened>>> = RefCell::default();
}

pub(super) struct ChatSwitch {
    list: Vec<Opened>,
    selected: Option<usize>,
    /// The outline goes over from this one.
    before: Option<(usize, Instant)>,
    since: Option<Instant>,
    /// Columns and rows shown.
    shown: (usize, usize),
    /// The mouse chooses only once it moved.
    mouse: Option<gpui::Point<gpui::Pixels>>,
}

/// `ChatSwitchProcess::layout`: the columns and rows for so many chats when
/// `fit` of them stand in a row.
fn grid(count: usize, fit: usize) -> (usize, usize) {
    if fit == 0 || count == 0 {
        return (0, 0);
    }
    let can = match fit {
        15.. => 1,
        13..=14 => 2,
        _ => 3,
    };
    let mut rows = can.min(count.div_ceil(fit));
    let mut columns = (count / rows).min(fit);
    if rows > 2 {
        if columns * 2 > rows * 4 {
            rows = 2;
        } else if columns > 4 {
            columns = 4;
        }
    }
    if rows > 1 {
        if columns > rows * 7 {
            rows = 1;
        } else if columns > 7 {
            columns = 7;
        }
    }
    (columns, rows)
}

/// Where a key takes the choice.
fn moved(key: &str, shift: bool, at: Option<usize>, (columns, rows): (usize, usize)) -> usize {
    let count = columns * rows;
    let now = at.unwrap_or(0);
    match key {
        "tab" if shift => previous(at, count),
        "left" => previous(at, count),
        "up" => (now + count - columns) % count,
        "down" => (now + columns) % count,
        _ => at.map_or(0, |i| (i + 1) % count),
    }
}

fn previous(at: Option<usize>, count: usize) -> usize {
    match at {
        None | Some(0) => count - 1,
        Some(i) => i - 1,
    }
}

impl MainView {
    /// The keys come here before any field's.
    pub(super) fn chat_switch_keys(cx: &mut Context<Self>) -> Subscription {
        let view = cx.entity().downgrade();
        cx.intercept_keystrokes(move |e, window, cx| {
            let taken = view.update(cx, |this, cx| {
                this.chat_switch_key(&e.keystroke, window, cx)
            });
            if taken.unwrap_or(false) {
                cx.stop_propagation();
            }
        })
    }

    fn chat_switch_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.window_handle != Some(window.window_handle()) {
            return false;
        }
        let tab = k.key == "tab" && k.modifiers.control && !k.modifiers.alt;
        if self.chat_switch.is_none() {
            if !tab || self.layers.any() || self.intro.is_some() {
                return false;
            }
            self.hide_menu();
            self.autoscroll_stop();
            if !self.start_chat_switch(window, cx) {
                return true;
            }
        }
        match k.key.as_str() {
            "escape" => self.chat_switch = None,
            "enter" => self.chat_switch_done(window, cx),
            "tab" | "left" | "right" | "up" | "down" => {
                self.chat_switch_grid(window);
                if let Some(s) = &mut self.chat_switch
                    && s.shown.0 > 0
                {
                    let to = moved(&k.key, k.modifiers.shift, s.selected, s.shown);
                    s.select(to);
                }
            }
            "q" => self.chat_switch_close_chosen(window, cx),
            _ => {}
        }
        cx.notify();
        true
    }

    fn account_id(&self, cx: &Context<Self>) -> u32 {
        self.accounts.read(cx).registry.active
    }

    /// What is open, for the list (`RecentPeers::chatOpenPush`).
    fn opened_now(&self) -> Option<Opened> {
        let chat = self.chat_item(self.selected?)?.clone();
        let topic = match &self.thread {
            None => None,
            Some(t) => match &t.kind {
                ThreadKind::Topic { title } => {
                    let root = t.root?;
                    let known = (self.forum.as_ref())
                        .filter(|f| f.peer == chat.peer)
                        .and_then(|f| f.topics.as_ref()?.iter().find(|t| t.id == root));
                    Some(known.cloned().unwrap_or_else(|| TopicItem {
                        id: root,
                        title: title.clone(),
                        icon_color: 0x6F_B9_F0,
                        icon_emoji: None,
                        general: root == 1,
                        last: Default::default(),
                        time: Default::default(),
                        unread: 0,
                        dot: false,
                        muted: false,
                        pinned: false,
                        closed: false,
                        can_write: true,
                    }))
                }
                // Comments are no chat of their own.
                _ => return None,
            },
        };
        Some(Opened { chat, topic })
    }

    /// Each frame: remembers the chat that is open; the list goes with the
    /// window's focus or once Ctrl is up.
    pub(super) fn step_chat_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window_handle = Some(window.window_handle());
        let root = self.thread.as_ref().map(|t| t.root);
        let now = self.selected.map(|p| (p, root));
        if now != self.last_opened
            && let Some(opened) = self.opened_now()
        {
            self.last_opened = now;
            let id = self.account_id(cx);
            OPENS.with_borrow_mut(|all| {
                let list = all.entry(id).or_default();
                list.retain(|o| o.key() != opened.key());
                list.insert(0, opened);
                list.truncate(REMEMBERED);
            });
        } else if now.is_none() {
            self.last_opened = None;
        }
        if self.chat_switch.is_some() && !window.is_window_active() {
            self.chat_switch = None;
        }
    }

    /// False when there is nothing to choose from.
    fn start_chat_switch(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let id = self.account_id(cx);
        let mut list = OPENS.with_borrow(|all| all.get(&id).cloned().unwrap_or_default());
        if list.len() < 2 {
            return false;
        }
        for o in &mut list {
            // As they are now.
            if let Some(chat) = self.chat_item(o.chat.peer) {
                o.chat = chat.clone();
            }
        }
        let opened = self.opened_now();
        let selected = opened.map(|opened| {
            list.retain(|o| o.key() != opened.key());
            list.insert(0, opened);
            0
        });
        self.chat_switch = Some(ChatSwitch {
            list,
            selected,
            before: None,
            since: None,
            shown: (0, 0),
            mouse: Some(window.mouse_position()),
        });
        true
    }

    fn chat_switch_grid(&mut self, window: &Window) {
        let width = f32::from(window.viewport_size().width);
        let room = width - 2. * lg(MARGIN) - 2. * lg(PADDING);
        let fit = (room / lg(CELL.0)).max(0.) as usize;
        if let Some(s) = &mut self.chat_switch {
            s.shown = grid(s.list.len(), fit);
            if s.selected.is_some_and(|i| i >= s.shown.0 * s.shown.1) {
                s.selected = None;
            }
        }
    }

    /// A modifier key went down or up (the view's root hears it whatever has
    /// the focus).
    pub(super) fn chat_switch_modifiers(
        &mut self,
        modifiers: gpui::Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_switch.is_some() && !modifiers.control {
            self.chat_switch_done(window, cx);
        }
    }

    /// Ctrl is up, Enter or a click: the chosen chat opens.
    fn chat_switch_done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.chat_switch.take() else {
            return;
        };
        cx.notify();
        let chosen = s.selected.and_then(|i| s.list.into_iter().nth(i));
        let Some(chosen) = chosen else { return };
        if self.opened_now().is_some_and(|o| o.key() == chosen.key()) {
            return;
        }
        let peer = chosen.chat.peer;
        // Not in the loaded part of the chat list: its header from here.
        if self.chat_item(peer).is_none() {
            self.extra_chats.insert(peer, chosen.chat);
        }
        match chosen.topic {
            Some(topic) => self.open_topic_directly(peer, topic, window, cx),
            None => {
                self.open(peer, window, cx);
                self.reveal_in_list(peer);
            }
        }
    }

    /// Ctrl+Q: the chosen chat leaves the list, and is closed when it is open.
    fn chat_switch_close_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.account_id(cx);
        let open = self.opened_now().map(|o| o.key());
        let Some(s) = &mut self.chat_switch else {
            return;
        };
        let Some(at) = s.selected else { return };
        let gone = s.list.remove(at).key();
        OPENS.with_borrow_mut(|all| {
            if let Some(list) = all.get_mut(&id) {
                list.retain(|o| o.key() != gone);
            }
        });
        s.selected = None;
        s.before = None;
        if s.list.len() < 2 {
            self.chat_switch = None;
        } else {
            self.chat_switch_grid(window);
            if let Some(s) = &mut self.chat_switch {
                let count = s.shown.0 * s.shown.1;
                s.selected = (count > 0).then(|| at.saturating_sub(1).min(count - 1));
            }
        }
        if open == Some(gone) {
            self.back_stack.clear();
            self.close_chat(window, cx);
        }
    }

    pub(super) fn render_chat_switch(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.chat_switch.as_ref()?;
        self.chat_switch_grid(window);
        let p = self.palette();
        let s = self.chat_switch.as_ref()?;
        let (columns, rows) = s.shown;
        if columns == 0 {
            return None;
        }
        let cell = (lg(CELL.0), lg(CELL.1));
        let pad = lg(PADDING);
        let t = |since: Option<Instant>| {
            since.map_or(1., |s| {
                (s.elapsed().as_secs_f32() * 1000. / DURATION).min(1.)
            })
        };
        let progress = t(s.since);
        if progress < 1. {
            window.request_animation_frame();
        }
        let mut cells = div()
            .relative()
            .flex_none()
            .w(gpui::px(columns as f32 * cell.0 + 2. * pad))
            .h(gpui::px(rows as f32 * cell.1 + 2. * pad))
            .rounded(px(RADIUS))
            .bg(c(p.box_bg))
            .shadow(super::layers::box_shadow())
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        for (i, o) in s.list.iter().take(columns * rows).enumerate() {
            let outline = if s.selected == Some(i) {
                progress
            } else if s.before.is_some_and(|(b, _)| b == i) {
                1. - progress
            } else {
                0.
            };
            let left = pad + (i % columns) as f32 * cell.0;
            let top = pad + (i / columns) as f32 * cell.1;
            cells = cells.child(
                div()
                    .id(("chat-switch", i))
                    .absolute()
                    .left(gpui::px(left))
                    .top(gpui::px(top))
                    .w(gpui::px(cell.0))
                    .h(gpui::px(cell.1))
                    .cursor_pointer()
                    .children((outline > 0.).then(|| {
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .rounded(px(RADIUS))
                            .border(gpui::px(lg(LINE) * outline))
                            .border_color(c(p.window_bg_active))
                    }))
                    .child(self.chat_switch_cell(o, window))
                    .on_mouse_move(cx.listener(move |this, e: &gpui::MouseMoveEvent, _, cx| {
                        if let Some(s) = &mut this.chat_switch
                            && s.mouse
                                .take_if(|at| *at == e.position)
                                .map(|at| s.mouse = Some(at))
                                .is_none()
                            && s.selected != Some(i)
                        {
                            s.select(i);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(s) = &mut this.chat_switch {
                            s.selected = Some(i);
                        }
                        this.chat_switch_done(window, cx);
                    })),
            );
        }
        Some(
            div()
                .id("chat-switch")
                .absolute()
                .top(px(TITLE_HEIGHT))
                .left_0()
                .right_0()
                .bottom_0()
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .on_any_mouse_down(cx.listener(|this, _, _, cx| {
                    this.chat_switch = None;
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(cells)
                .into_any_element(),
        )
    }

    fn chat_switch_cell(&self, o: &Opened, window: &Window) -> AnyElement {
        let p = self.palette();
        let left = (lg(CELL.0) - lg(USERPIC)) / 2.;
        let mut cell = div().relative().size_full();
        let mut below = lg(USERPIC_TOP) + lg(USERPIC);
        cell = match &o.topic {
            None => cell.child(
                div()
                    .absolute()
                    .left(gpui::px(left))
                    .top(px(USERPIC_TOP))
                    .child(self.chat_userpic(USERPIC, &o.chat)),
            ),
            Some(topic) => {
                let small = lg(USERPIC_SMALL);
                below = lg(USERPIC_TOP) + lg(USERPIC);
                cell.child(
                    div()
                        .absolute()
                        .left(gpui::px((lg(CELL.0) - lg(TOPIC_ICON)) / 2.))
                        .top(px(USERPIC_TOP))
                        .child(self.topic_picture(topic, TOPIC_ICON, p.window_fg, window)),
                )
                .child(
                    div()
                        .absolute()
                        .left(gpui::px(left + lg(USERPIC) - small))
                        .top(gpui::px(below - small))
                        .child(self.chat_userpic(USERPIC_SMALL, &o.chat)),
                )
            }
        };
        let name = match &o.topic {
            Some(t) => t.title.clone(),
            None if o.chat.is_saved => "Saved Messages".into(),
            None => o.chat.name.clone(),
        };
        let font = scale::font(NAME_FONT);
        let width = lg(CELL.0) - 2. * lg(NAME_SKIP);
        let most = (lg(NAME_HEIGHT) / font.height).floor().max(1.) as usize;
        let lines = break_everywhere(&name, most, |s| {
            text_width(window, s, NAME_FONT, FontWeight::NORMAL) <= width
        });
        let height = lines.len() as f32 * font.height;
        let top = ((lg(CELL.1) + below - height) / 2.).floor();
        let mut label = div()
            .absolute()
            .left(px(NAME_SKIP))
            .top(gpui::px(top))
            .w(gpui::px(width))
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.window_fg));
        for line in lines {
            label = label.child(
                div()
                    .w_full()
                    .h(font.line_height())
                    .child(crate::one_line::one_line(line).centered()),
            );
        }
        cell.child(label).into_any_element()
    }

    /// A topic whose forum's list may be closed.
    fn open_topic_directly(
        &mut self,
        peer: PeerKey,
        topic: TopicItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_scroll_anim(Area::History);
        self.open_forum(peer, cx);
        self.open_topic(peer, &topic, window, cx);
    }
}

impl ChatSwitch {
    fn select(&mut self, to: usize) {
        if self.selected != Some(to) {
            self.before = self.selected.map(|i| (i, Instant::now()));
            self.since = Some(Instant::now());
            self.selected = Some(to);
        }
    }
}

/// Lines cut at any letter, better at a space (`setBreakEverywhere`); the last
/// one keeps the rest.
fn break_everywhere(text: &str, most: usize, fits: impl Fn(&str) -> bool) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest = text.trim();
    while lines.len() + 1 < most && !fits(rest) {
        let mut end = 0;
        for (i, ch) in rest.char_indices() {
            let till = i + ch.len_utf8();
            if end > 0 && !fits(&rest[..till]) {
                break;
            }
            end = till;
        }
        // The word goes over whole when there is a space before it.
        let cut = match rest[end..].starts_with(' ') {
            true => end,
            false => rest[..end].rfind(' ').filter(|i| *i > 0).unwrap_or(end),
        };
        lines.push(rest[..cut].trim_end().to_string());
        rest = rest[cut..].trim_start();
    }
    if !rest.is_empty() {
        lines.push(rest.to_string());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_follows_the_window() {
        assert_eq!(grid(2, 20), (2, 1));
        // A wide window: one row.
        assert_eq!(grid(32, 17), (17, 1));
        assert_eq!(grid(32, 13), (7, 2));
        assert_eq!(grid(5, 12), (5, 1));
        assert_eq!(grid(32, 5), (4, 3));
        assert_eq!(grid(9, 3), (3, 3));
        assert_eq!(grid(9, 0), (0, 0));
    }

    #[test]
    fn keys_go_around() {
        let g = (3, 2);
        assert_eq!(moved("tab", false, Some(0), g), 1);
        assert_eq!(moved("tab", false, Some(5), g), 0);
        assert_eq!(moved("tab", true, Some(0), g), 5);
        assert_eq!(moved("tab", false, None, g), 0);
        assert_eq!(moved("up", false, Some(1), g), 4);
        assert_eq!(moved("down", false, Some(4), g), 1);
        assert_eq!(moved("left", false, None, g), 5);
    }

    #[test]
    fn names_break_anywhere() {
        let fits = |s: &str| s.chars().count() <= 6;
        assert_eq!(break_everywhere("Alice", 2, fits), ["Alice"]);
        assert_eq!(break_everywhere("Design Team", 2, fits), ["Design", "Team"]);
        assert_eq!(break_everywhere("Abcdefghij", 3, fits), ["Abcdef", "ghij"]);
        assert_eq!(
            break_everywhere("Старый добрый чат", 2, fits),
            ["Старый", "добрый чат"]
        );
    }
}
