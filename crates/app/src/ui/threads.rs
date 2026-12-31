//! Threads and forums: a post's comments and a forum topic shown as a thread of
//! the chat (tdesktop's `HistoryView::ChatWidget` with `Section::Replies`), and a
//! forum's topics list beside the chat list narrowed to userpics (the dialogs
//! widget's child list, `Dialogs::InnerWidget` of a forum).

use std::time::Instant;

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use tdr_data::tdr_storage::PeerKey;

use super::archive::SubList;
use super::{
    DIALOG_DATE_SKIP, FONT_SIZE, MainView, Slide, UNREAD_FONT_SIZE, UNREAD_HEIGHT, UNREAD_PADDING,
    c, text_width,
};
use crate::anim::ease_out_circ;
use crate::bridge::{Command, Compose, DialogItem, TopicItem};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::scale::{self, lg, px};

/// `forumTopicRow`: height, padding, the icon's size and place, the name and the
/// text.
/// The rows are as high as the chats' (`Row::recountHeight`: a topic has no
/// history).
pub(super) const TOPIC_ROW_HEIGHT: f32 = 62.;
/// `forumTopicRow.unreadMarkDiameter`.
const TOPIC_DOT: f32 = 8.;
/// `dialogsFilterSkip` and `dialogsFilterPadding`: the search field's right.
pub(super) const SEARCH_RIGHT: f32 = 11.;
const TOPIC_PADDING_RIGHT: f32 = 10.;
const TOPIC_ICON: f32 = 21.;
const TOPIC_ICON_POSITION: (f32, f32) = (10., 7.);
const TOPIC_NAME_LEFT: f32 = 39.;
const TOPIC_NAME_TOP: f32 = 7.;
const TOPIC_TEXT_TOP: f32 = 29.;
/// The chat list beside an open forum: userpics only (`defaultDialogRow`'s photo
/// and paddings).
pub(super) const FORUM_STRIP_WIDTH: f32 = 66.;
/// `historyCommentsUserpics`: size, how much the next one overlaps, the ring.
pub(super) const COMMENTS_USERPIC: f32 = 25.;
pub(super) const COMMENTS_USERPIC_SHIFT: f32 = 6.;
pub(super) const COMMENTS_USERPIC_STROKE: f32 = 2.;

/// `lng_saved_about_hidden`.
pub(super) const ABOUT_HIDDEN: &str =
    "Senders of these messages restricted to link their name when forwarding.";

/// What a thread of the open chat is.
#[derive(Clone)]
pub(super) enum ThreadKind {
    /// A post's comments: "Discussion", "12 comments".
    Comments,
    /// A forum topic: its title, "5 messages".
    Topic { title: String },
    /// What was saved from a chat: its name, "4 saved messages".
    Saved { from: PeerKey },
}

/// A thread shown instead of the chat's own history.
#[derive(Clone)]
pub(super) struct ThreadView {
    /// The root in the chat (`None` until the comments' root is known).
    pub root: Option<i32>,
    pub kind: ThreadKind,
    /// Messages in it (the server's count).
    pub count: Option<i32>,
}

/// An open forum: its topics beside the narrowed chat list, sliding in.
#[derive(Clone)]
pub(super) struct ForumView {
    pub peer: PeerKey,
    pub topics: Option<Vec<TopicItem>>,
    /// When the topics came (they fade in).
    pub appear: Option<Instant>,
    pub start: Instant,
    /// The open topic (highlighted).
    pub active: Option<i32>,
}

impl MainView {
    /// The open thread's header: its title and status line (`TopBarWidget::paint`
    /// for `Section::Replies`).
    pub(super) fn thread_header(&self) -> Option<(String, String)> {
        let thread = self.thread.as_ref()?;
        Some(match &thread.kind {
            ThreadKind::Comments => (
                "Discussion".into(),
                match thread.count {
                    Some(n) if n > 0 => crate::present::count_text(n, "comment", "comments"),
                    _ => "Comments".into(),
                },
            ),
            ThreadKind::Saved { from } => (
                match self.saved_title() {
                    Some(title) => title.into(),
                    None => self
                        .chat_item(*from)
                        .map(|c| c.name.clone())
                        .unwrap_or_default(),
                },
                match thread.count {
                    Some(n) => crate::present::count_text(n, "saved message", "saved messages"),
                    None => "Loading...".into(),
                },
            ),
            ThreadKind::Topic { title } => (
                title.clone(),
                match thread.count {
                    // `lng_forum_messages`: the topic's first message is not counted.
                    Some(n) if n > 1 => crate::present::count_text(n - 1, "message", "messages"),
                    Some(_) => "No messages".into(),
                    None => "Loading...".into(),
                },
            ),
        })
    }

    /// The comments button: the discussion slides in over the channel
    /// (`showRepliesForMessage`), Back returns.
    pub(super) fn open_comments(
        &mut self,
        channel: PeerKey,
        post: i32,
        discussion: Option<PeerKey>,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = discussion else {
            return;
        };
        self.save_draft(cx);
        if let Some(pane) = self.take_current_pane(cx) {
            self.back_stack.push(pane.clone());
            self.slide = Some(Slide {
                pane,
                forward: true,
                start: Instant::now(),
            });
        }
        // The group's own entry comes with the first page (`Update::ChatInfo`);
        // until then the channel's stands in, so the chat area never falls back
        // to "Select a chat" in between.
        if self.chat_item(group).is_none()
            && let Some(channel) = self.chat_item(channel).cloned()
        {
            let placeholder = DialogItem {
                peer: group,
                kind: tdr_data::describe::PeerKind::Group,
                unread: 0,
                unread_reactions: 0,
                draft: None,
                compose: Compose::Field,
                rights: Default::default(),
                reactions: None,
                extra: Default::default(),
                ..channel
            };
            self.extra_chats.insert(group, placeholder);
        }
        self.reset_for_thread(group);
        self.thread = Some(ThreadView {
            root: None,
            kind: ThreadKind::Comments,
            count: None,
        });
        let _ = self.commands.send(Command::OpenComments { channel, post });
        cx.notify();
    }

    /// Saved messages of nobody else's chat are called so.
    pub(super) fn saved_title(&self) -> Option<&'static str> {
        let from = self.saved_from()?;
        if Some(from) == self.me_peer() {
            Some("My Notes")
        } else {
            (from == PeerKey::user(tdr_data::saved::HIDDEN_AUTHOR_ID)).then_some("Author Hidden")
        }
    }

    /// The chat whose saved messages are open.
    pub(super) fn saved_from(&self) -> Option<PeerKey> {
        match self.thread.as_ref()?.kind {
            ThreadKind::Saved { from } => Some(from),
            _ => None,
        }
    }

    /// What was saved from a chat, in the chat area (`ChatMemento` of a
    /// `SavedSublist`), Back returns.
    pub(super) fn open_saved_from(
        &mut self,
        from: PeerKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(me) = self.me_peer() else { return };
        self.layers.hide_all();
        if self.saved_from() == Some(from) {
            cx.notify();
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
        self.reset_for_thread(me);
        self.thread = Some(ThreadView {
            root: Some(crate::bridge::saved_root(from)),
            kind: ThreadKind::Saved { from },
            count: None,
        });
        let _ = self.commands.send(Command::OpenSaved { from });
        self.focus_chat(window, cx);
        cx.notify();
    }

    /// A topic of the open forum: its messages in the chat area (`showTopic`).
    pub(super) fn open_topic(
        &mut self,
        peer: PeerKey,
        topic: &TopicItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A closing forum's list slides out under the mouse: not clickable.
        if self.forum.as_ref().is_none_or(|f| f.peer != peer) {
            return;
        }
        for pane in std::mem::take(&mut self.back_stack) {
            self.remember(pane);
        }
        self.slide = None;
        self.save_draft(cx);
        self.leave_current(cx);
        self.reset_for_thread(peer);
        self.thread = Some(ThreadView {
            root: Some(topic.id),
            kind: ThreadKind::Topic {
                title: topic.title.clone(),
            },
            count: None,
        });
        if let Some(forum) = &mut self.forum {
            forum.active = Some(topic.id);
        }
        let _ = self.commands.send(Command::OpenThread {
            peer,
            root: topic.id,
            msg_id: None,
        });
        self.focus_chat(window, cx);
        cx.notify();
    }

    /// A message of a chat, or of its topic `root` (`None`: the latest ones),
    /// chosen in the chat's search or calendar.
    pub(super) fn open_place(
        &mut self,
        peer: PeerKey,
        root: Option<i32>,
        id: Option<i32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown =
            self.selected == Some(peer) && self.thread.as_ref().and_then(|t| t.root) == root;
        // Already loaded there.
        if shown && let Some(id) = id.filter(|id| self.messages.iter().any(|m| m.id == *id)) {
            self.show_message(peer, id, window, cx);
            return;
        }
        let Some(root) = root else {
            if !shown && self.selected == Some(peer) {
                // A thread of the same chat makes place for the chat itself.
                self.save_draft(cx);
                self.leave_current(cx);
            }
            self.go_to_original(peer, id, window, cx);
            return;
        };
        if !shown {
            let topic = (self.search_ui.in_chat.as_ref()).and_then(|i| i.topic.as_ref());
            let kind = match topic {
                Some(t) if t.comments => ThreadKind::Comments,
                t => ThreadKind::Topic {
                    title: t.map(|t| t.title.clone()).unwrap_or_default(),
                },
            };
            for pane in std::mem::take(&mut self.back_stack) {
                self.remember(pane);
            }
            self.slide = None;
            self.save_draft(cx);
            self.leave_current(cx);
            self.reset_for_thread(peer);
            self.thread = Some(ThreadView {
                root: Some(root),
                kind,
                count: None,
            });
        }
        self.pending_focus = id;
        self.stick_to_bottom = id.is_none();
        let _ = self.commands.send(Command::OpenThread {
            peer,
            root,
            msg_id: id,
        });
        cx.notify();
    }

    /// The chat area for a thread of `peer`: empty until its messages come.
    fn reset_for_thread(&mut self, peer: PeerKey) {
        self.selected = Some(peer);
        self.messages.clear();
        self.messages_state.reset(0);
        self.history_complete = false;
        self.loading_older = false;
        self.loading_newer = false;
        self.newer_available = false;
        self.stick_to_bottom = true;
        self.unread_target = None;
        self.unread_bar = None;
        self.pending_focus = None;
        self.highlight = None;
    }

    /// A forum in the chat list: its topics open beside it (the chat list
    /// narrows to userpics), the chat area stays.
    pub(super) fn open_forum(&mut self, peer: PeerKey, cx: &mut Context<Self>) {
        if self.forum.as_ref().is_some_and(|f| f.peer == peer) {
            return;
        }
        self.forum = Some(ForumView {
            peer,
            topics: None,
            appear: None,
            start: Instant::now(),
            active: None,
        });
        let _ = self.commands.send(Command::OpenForum(peer));
        cx.notify();
    }

    /// `closeChildList`: the topics slide out to the right from where they are
    /// (`_childListShown = (1 - progress) * shown`).
    pub(super) fn close_forum(&mut self, cx: &mut Context<Self>) {
        if let Some(forum) = self.forum.take() {
            let shown = forum_open_progress(&forum);
            self.forum_hiding = Some((forum, Instant::now(), shown));
        }
        cx.notify();
    }

    /// `_childListShown`: 1 for an open forum once its slide ended, going down to 0
    /// while a closed one slides out (then forgotten).
    pub(super) fn forum_shown(&mut self) -> f32 {
        if let Some(forum) = &self.forum {
            return forum_open_progress(forum);
        }
        if let Some((_, start, shown)) = &self.forum_hiding {
            let t = start.elapsed().as_secs_f32() / super::SLIDE_DURATION.as_secs_f32();
            if t < 1. {
                return (1. - ease_out_circ(t)) * shown;
            }
            self.forum_hiding = None;
        }
        0.
    }

    /// [`Self::forum_shown`] as it is now.
    pub(super) fn forum_shown_now(&self) -> f32 {
        if let Some(forum) = &self.forum {
            return forum_open_progress(forum);
        }
        self.forum_hiding.as_ref().map_or(0., |(_, start, shown)| {
            let t = start.elapsed().as_secs_f32() / super::SLIDE_DURATION.as_secs_f32();
            if t < 1. {
                (1. - ease_out_circ(t)) * shown
            } else {
                0.
            }
        })
    }

    /// The forum whose topics are shown (or slide out).
    pub(super) fn forum_peer_shown(&self) -> Option<PeerKey> {
        (self.forum.as_ref())
            .or(self.forum_hiding.as_ref().map(|h| &h.0))
            .map(|f| f.peer)
    }

    /// The narrowed chat list's top. All chats: the search, that closes the forum;
    /// beside a search in it the back arrow. The archive's and a community's bar stays
    /// (`_subsectionTopBar`): only its back arrow is left, `ratio` of the way to the
    /// strip's middle.
    pub(super) fn render_forum_strip_header(
        &self,
        sub: Option<SubList>,
        ratio: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        if let Some(sub) = sub {
            let badge = (sub == SubList::Archive)
                .then(|| self.archive_back_badge(cx))
                .flatten();
            let left = (lg(FORUM_STRIP_WIDTH) - lg(super::BACK_WIDTH)) / 2. * ratio;
            let back = self.bar_back("strip-back", badge, window, cx, |this, window, cx| {
                this.leave_sub_list(window, cx);
            });
            return div()
                .flex_none()
                .relative()
                .h(px(super::TOP_BAR_HEIGHT))
                .w_full()
                .bg(c(p.window_bg))
                .child(back.absolute().top_0().left(gpui::px(left)));
        }
        // `_searchForNarrowLayout`.
        div()
            .flex_none()
            .relative()
            .h(px(super::TOP_BAR_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(c(p.dialogs_bg))
            // Beside a topic's search: back to all chats.
            .when(self.searching_topic(), |d| {
                d.child(self.icon_button(
                    "forum-strip-back",
                    Icon::Back,
                    (super::chrome::TOP_BAR_BUTTON, super::TOP_BAR_HEIGHT),
                    None,
                    (
                        (0., super::chrome::TOP_BAR_RIPPLE_TOP),
                        super::chrome::TOP_BAR_BUTTON,
                    ),
                    (p.menu_icon_fg, p.menu_icon_fg_over),
                    window,
                    cx,
                    |this, window, cx| {
                        this.leave_search(window, cx);
                        this.close_forum(cx);
                    },
                ))
            })
            .when(!self.searching_topic(), |d| {
                d.child(self.icon_button(
                    "forum-strip-search",
                    Icon::TopBarSearch,
                    (super::chrome::TOP_BAR_BUTTON, super::TOP_BAR_HEIGHT),
                    None,
                    (
                        (0., super::chrome::TOP_BAR_RIPPLE_TOP),
                        super::chrome::TOP_BAR_BUTTON,
                    ),
                    (p.menu_icon_fg, p.menu_icon_fg_over),
                    window,
                    cx,
                    |this, window, cx| {
                        use gpui::Focusable;
                        this.close_forum(cx);
                        window.focus(&this.search.focus_handle(cx));
                    },
                ))
            })
    }

    /// The forum's column: its top bar (back, title, members) and its topics,
    /// sliding in from the right (`_childListShown`).
    /// While it slides (`shown` < 1) the chat list under it darkens and the
    /// column casts the slide's shadow (`Window::SlideAnimation`).
    pub(super) fn render_topics_column(
        &mut self,
        forum: &ForumView,
        shown: f32,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let peer = forum.peer;
        let sliding = shown < 1.;
        if sliding {
            window.request_animation_frame();
        }
        let shift = width * (1. - shown);
        let chat = self.chat_item(peer).cloned();
        let title = chat.as_ref().map(|c| c.name.clone()).unwrap_or_default();
        let status = self
            .members
            .get(&peer)
            .cloned()
            .or_else(|| chat.as_ref().map(|c| c.status.clone()))
            .unwrap_or_default();
        let active = forum.active.filter(|_| self.selected == Some(peer));
        // The search in the forum or its topic (`TopBarWidget::toggleSearch`): the
        // field comes from above, the bar's title goes down; the topics stay until
        // something is asked for.
        let field_shown = self.topic_search_shown(peer);
        if self.topic_search_animating() {
            window.request_animation_frame();
        }
        let results = self.topic_search_results(peer);
        let field = (field_shown > 0.).then(|| self.render_search(window, cx).into_any_element());
        let found = results
            .then(|| self.render_search_panel(width, window, cx))
            .flatten();
        let place_menu = results
            .then(|| self.render_place_menu(lg(super::TOP_BAR_HEIGHT), window, cx))
            .flatten();
        let appear = super::skeleton::appear_opacity(forum.appear);
        if appear < 1. {
            window.request_animation_frame();
        }
        let rows: Vec<AnyElement> = match &forum.topics {
            _ if found.is_some() => Vec::new(),
            Some(topics) => topics
                .iter()
                .map(|t| {
                    div()
                        .opacity(appear)
                        .child(self.render_topic_row(
                            peer,
                            t,
                            active == Some(t.id),
                            width,
                            window,
                            cx,
                        ))
                        .into_any_element()
                })
                .collect(),
            None => vec![self.skeleton_rows(
                &super::skeleton::RowShape {
                    height: TOPIC_ROW_HEIGHT,
                    photo: (TOPIC_ICON_POSITION.0, TOPIC_ICON_POSITION.1, TOPIC_ICON),
                    text_left: TOPIC_NAME_LEFT,
                    name_top: TOPIC_NAME_TOP,
                    text_top: TOPIC_TEXT_TOP,
                },
                width,
                f32::from(window.viewport_size().height),
                forum.start,
                window,
            )],
        };
        // Under the coming field the rest of the bar goes down, out of it.
        let down = lg(super::TOP_BAR_HEIGHT) * field_shown;
        let bar = div()
            .flex_none()
            .relative()
            .h(px(super::TOP_BAR_HEIGHT))
            .w_full()
            .overflow_hidden()
            .flex()
            .bg(c(p.window_bg))
            .child(
                self.bar_back("forum-back", None, window, cx, |this, window, cx| {
                    if this.searching_topic() {
                        this.leave_search(window, cx);
                    }
                    this.close_forum(cx);
                }),
            )
            .child(
                div()
                    .id("forum-info")
                    .relative()
                    .top(gpui::px(down))
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_peer_info(peer, cx);
                        cx.notify();
                    }))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .pr(px(16.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.dialogs_name_fg))
                            .child(one_line(title)),
                    )
                    .when(!status.is_empty(), |d| {
                        d.child(
                            div()
                                .text_color(c(p.window_sub_text_fg))
                                .child(one_line(status)),
                        )
                    }),
            )
            .child(div().relative().top(gpui::px(down)).child(self.icon_button(
                "forum-menu",
                Icon::MenuDots,
                (super::chrome::TOP_BAR_MENU, super::TOP_BAR_HEIGHT),
                Some(super::chrome::TOP_BAR_MENU_ICON),
                (
                    (0., super::chrome::TOP_BAR_RIPPLE_TOP),
                    super::chrome::TOP_BAR_BUTTON,
                ),
                (p.menu_icon_fg, p.menu_icon_fg_over),
                window,
                cx,
                move |this, window, _| {
                    let at = window.mouse_position();
                    this.open_chat_menu(at, peer);
                },
            )))
            .children(field.map(|field| {
                div()
                    .absolute()
                    .left(px(super::BACK_WIDTH))
                    .right(px(SEARCH_RIGHT))
                    .top(gpui::px(down - lg(super::TOP_BAR_HEIGHT)))
                    .h(px(super::TOP_BAR_HEIGHT))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(field)
            }))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(gpui::px(lg(1.)))
                    .bg(c(p.shadow_fg)),
            );
        let opening = self.forum.is_some();
        div()
            .relative()
            .h_full()
            .w(gpui::px(width))
            .flex_none()
            .overflow_hidden()
            .when(sliding, |d| {
                d.child(
                    div()
                        .id("forum-fade")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(c(p.slide_fade_out_bg))
                        .opacity(shown)
                        // The opening list takes the clicks, the closing one doesn't.
                        .when(opening, |d| d.occlude()),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(gpui::px(
                            shift - crate::icons::icon_width(Icon::SlideShadow, window),
                        ))
                        .h_full()
                        .opacity(shown)
                        .child(crate::icons::stretched(
                            Icon::SlideShadow,
                            p.slide_fade_out_shadow_fg,
                            window,
                        )),
                )
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(shift))
                    .w(gpui::px(width))
                    .h_full()
                    .flex()
                    .flex_col()
                    .bg(c(p.dialogs_bg))
                    .border_l_1()
                    .border_color(c(p.shadow_fg))
                    .child(bar)
                    .child(match found {
                        Some(found) => div()
                            .relative()
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_hidden()
                            .child(found)
                            .into_any_element(),
                        None => div()
                            .id("forum-topics")
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .children(rows)
                            .into_any_element(),
                    })
                    .children(place_menu),
            )
            .into_any_element()
    }

    /// A topic's row (`Dialogs::Ui::PaintRow` with `forumTopicRow`): its icon, its
    /// title and time, the last message's sender and text, the unread count.
    /// A topic's icon: its custom emoji or the colored one with its letter.
    pub(super) fn topic_picture(
        &self,
        topic: &TopicItem,
        size: f32,
        color: tdr_theme::Color,
        window: &Window,
    ) -> AnyElement {
        match topic.icon_emoji {
            // `Data::ForumTopic::iconId`: its custom emoji.
            Some(id) => {
                let side = (lg(size) * scale::get()).round() as u32;
                let color: gpui::Hsla = c(color).into();
                gpui::canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        crate::custom_emoji::paint(id, bounds.origin, side, color, window);
                    },
                )
                .size(px(size))
                .into_any_element()
            }
            None => crate::icons::topic_icon(
                topic.icon_color,
                topic.general,
                &topic.title,
                size,
                color,
                window,
            ),
        }
    }

    pub(super) fn render_topic_row(
        &self,
        peer: PeerKey,
        topic: &TopicItem,
        active: bool,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let (bg, name_fg, text_fg, date_fg, service_fg) = if active {
            (
                p.dialogs_bg_active,
                p.dialogs_name_fg_active,
                p.dialogs_text_fg_active,
                p.dialogs_date_fg_active,
                p.dialogs_text_fg_service_active,
            )
        } else {
            (
                p.dialogs_bg,
                p.dialogs_name_fg,
                p.dialogs_text_fg,
                p.dialogs_date_fg,
                p.dialogs_text_fg_service,
            )
        };
        let text_font = scale::font(FONT_SIZE);
        let date_w = text_width(
            window,
            &topic.time,
            super::DATE_FONT_SIZE,
            FontWeight::NORMAL,
        )
        .ceil();
        let badge_text = topic.unread.to_string();
        let badge_w = (text_width(window, &badge_text, UNREAD_FONT_SIZE, FontWeight::BOLD).ceil()
            + 2. * lg(UNREAD_PADDING))
        .max(lg(UNREAD_HEIGHT))
        .round();
        let badge = if topic.unread > 0 {
            Some(self.count_badge(&badge_text, topic.muted, window))
        } else {
            // Never opened, with new messages: a dot in the counter's place.
            topic.dot.then(|| {
                div()
                    .size(px(UNREAD_HEIGHT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(TOPIC_DOT)).rounded_full().bg(c(
                        match (active, topic.muted) {
                            (true, true) => p.dialogs_unread_bg_muted_active,
                            (true, false) => p.dialogs_unread_bg_active,
                            (false, true) => p.dialogs_unread_bg_muted,
                            (false, false) => p.dialogs_unread_bg,
                        },
                    )))
            })
        };
        let text_right = lg(TOPIC_PADDING_RIGHT)
            + if badge.is_some() {
                badge_w + lg(UNREAD_PADDING)
            } else if topic.pinned {
                crate::icons::icon_width(Icon::DialogsPinned, window) + lg(UNREAD_PADDING)
            } else {
                0.
            };
        // A long sender cuts the whole line (`toPreview` is one text).
        let room = width - lg(TOPIC_NAME_LEFT) - text_right;
        let prefix_w = topic.last.prefix.as_ref().map_or(0., |name| {
            text_width(window, &format!("{name}: "), FONT_SIZE, FontWeight::NORMAL)
        });
        let last_line = if prefix_w >= room {
            let name = topic.last.prefix.clone().unwrap_or_default();
            div()
                .w(gpui::px(room.max(0.)))
                .text_color(c(service_fg))
                .child(one_line(format!("{name}:")))
        } else {
            self.render_last_line(&topic.last, text_fg, service_fg, window)
        };
        // `dialogsLockIcon` before the time of a closed topic
        // (`sendStateIcon`, `dialogsSendStateSkip`).
        let lock_w = if topic.closed {
            lg(super::DIALOG_SEND_STATE_SKIP)
        } else {
            0.
        };
        let lock_right = lg(TOPIC_PADDING_RIGHT) + date_w + lg(DIALOG_DATE_SKIP);
        let lock_fg = if active {
            p.dialogs_unread_bg_muted_active
        } else {
            p.dialogs_unread_bg_muted
        };
        let lock = topic.closed.then(|| {
            div()
                .absolute()
                .top(px(TOPIC_NAME_TOP))
                .right(gpui::px(
                    lock_right + lg(super::DIALOG_SEND_STATE_SKIP)
                        - lg(4.)
                        - crate::icons::icon_width(Icon::PremiumLock, window),
                ))
                .child(icon(Icon::PremiumLock, lock_fg, window))
        });
        let item = topic.clone();
        div()
            .id(SharedString::from(format!("topic-{}", topic.id)))
            .relative()
            .h(px(TOPIC_ROW_HEIGHT))
            .w_full()
            .bg(c(bg))
            .when(!active, |d| d.hover(|s| s.bg(c(p.dialogs_bg_over))))
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .left(px(TOPIC_ICON_POSITION.0))
                    .top(px(TOPIC_ICON_POSITION.1))
                    .child(self.topic_picture(topic, TOPIC_ICON, text_fg, window)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(TOPIC_NAME_LEFT))
                    .right(gpui::px(
                        lg(TOPIC_PADDING_RIGHT) + date_w + lg(DIALOG_DATE_SKIP) + lock_w,
                    ))
                    .top(px(TOPIC_NAME_TOP))
                    .h(text_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(name_fg))
                    .child(one_line(topic.title.clone())),
            )
            .child(
                div()
                    .absolute()
                    .right(px(TOPIC_PADDING_RIGHT))
                    .top(px(TOPIC_NAME_TOP))
                    .text_size(scale::font(super::DATE_FONT_SIZE).size)
                    .text_color(c(date_fg))
                    .child(topic.time.clone()),
            )
            .children(lock)
            .child(
                div()
                    .absolute()
                    .left(px(TOPIC_NAME_LEFT))
                    .right(gpui::px(text_right))
                    .top(px(TOPIC_TEXT_TOP))
                    .h(text_font.line_height())
                    .overflow_hidden()
                    .child(last_line),
            )
            .children(badge.map(|b| {
                div()
                    .absolute()
                    .right(px(TOPIC_PADDING_RIGHT))
                    .top(px(TOPIC_TEXT_TOP))
                    .child(b)
            }))
            .when(topic.pinned && topic.unread == 0 && !topic.dot, |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(TOPIC_PADDING_RIGHT))
                        .top(px(TOPIC_TEXT_TOP))
                        .child(icon(Icon::DialogsPinned, p.dialogs_unread_bg_muted, window)),
                )
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(
                cx.listener(move |this, _, window, cx| this.open_topic(peer, &item, window, cx)),
            )
            .into_any_element()
    }

    /// The commenters' userpics on the comments button (`GenerateUserpicsInRow`):
    /// each over the previous one, ringed in the bubble's color.
    pub(super) fn render_commenters(
        &self,
        authors: &[crate::bridge::Author],
        ring: tdr_theme::Color,
    ) -> Div {
        let size = COMMENTS_USERPIC;
        let mut row = div().relative().flex_none().h(px(size)).w(gpui::px(
            lg(size)
                + (authors.len().saturating_sub(1)) as f32
                    * (lg(size) - lg(COMMENTS_USERPIC_SHIFT)),
        ));
        for (i, a) in authors.iter().enumerate() {
            let left = i as f32 * (lg(size) - lg(COMMENTS_USERPIC_SHIFT));
            let stroke = lg(COMMENTS_USERPIC_STROKE);
            row = row.child(
                div()
                    .absolute()
                    .top(gpui::px(-stroke))
                    .left(gpui::px(left - stroke))
                    .size(gpui::px(lg(size) + 2. * stroke))
                    .rounded_full()
                    .bg(c(ring))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.userpic(size, a.key, a.photo, &a.initials, a.color, false)),
            );
        }
        row
    }
}

/// The width of the commenters' userpics row.
pub(super) fn commenters_width(count: usize) -> f32 {
    if count == 0 {
        return 0.;
    }
    lg(COMMENTS_USERPIC) + (count - 1) as f32 * (lg(COMMENTS_USERPIC) - lg(COMMENTS_USERPIC_SHIFT))
}

/// The open forum's slide (`Window::SlideAnimation`, `slideDuration`).
fn forum_open_progress(forum: &ForumView) -> f32 {
    let t = forum.start.elapsed().as_secs_f32() / super::SLIDE_DURATION.as_secs_f32();
    if t < 1. { ease_out_circ(t) } else { 1. }
}
