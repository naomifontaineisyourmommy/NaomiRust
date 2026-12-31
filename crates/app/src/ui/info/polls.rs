//! A chat's polls (`Info::Polls::ListWidget`) and what was saved from it: messages as
//! in the chat, and a button over them ("New poll", "Open Chat").

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ListAlignment, ListState,
    MouseButton, ParentElement, StatefulInteractiveElement, Styled, WeakEntity, Window, div, point,
    prelude::FluentBuilder,
};
use tdr_data::describe::{PeerKind as ChatKind, SendKind};
use tdr_data::tdr_storage::PeerKey;

use super::{InfoPage, ListId, MediaKind, Place, ProfileKey};
use crate::anim::{self, Simple};
use crate::bridge::MessageItem;
use crate::icons::Icon;
use crate::scale::{self, lg, px};
use crate::ui::{
    Area, FONT_SIZE, MainView, PaneRef, TO_DOWN_BOTTOM, TO_DOWN_HEIGHT, c, service_pill, text_width,
};

/// `defaultActiveButton`: its height, the text's padding; `infoPollsNewButtonBottom`.
const BUTTON: f32 = 34.;
const BUTTON_PADDING: f32 = 17.;
const BUTTON_BOTTOM: f32 = 19.;
/// `historyToDownShownAfter / 2`: closer to the end the button goes away.
const BUTTON_AFTER: f32 = 240.;
/// `historyToDownDuration`.
const BUTTON_MS: f32 = 150.;
/// `slideDuration`.
const RISE_MS: f32 = 240.;
/// More polls are asked for with this many over the view.
const BEFORE: usize = 8;
const BOTTOM: f32 = 6.;

/// The page's messages in the order they are drawn.
pub(in crate::ui) struct Polls {
    messages: Vec<MessageItem>,
    /// The oldest is at the top, the list stands at its end.
    up: bool,
    pub(in crate::ui) list: ListState,
    button: Simple,
    /// The round button back to the newest poll, and its scroll.
    to_up: Simple,
    rise: Option<Simple>,
}

impl Polls {
    pub(super) fn new(up: bool) -> Self {
        let from = if up {
            ListAlignment::Bottom
        } else {
            ListAlignment::Top
        };
        Self {
            messages: Vec::new(),
            up,
            list: ListState::new(0, from, gpui::px(400.)),
            button: Simple::new(1., 1., 0., anim::linear),
            to_up: Simple::new(0., 0., 0., anim::linear),
            rise: None,
        }
    }

    /// Older ones come at one end, those there stay in place.
    pub(super) fn set(&mut self, messages: Vec<MessageItem>) {
        let same = |(a, b): (&MessageItem, &MessageItem)| a.id == b.id;
        let (now, was) = (messages.len(), self.messages.len());
        let more = now.checked_sub(was).filter(|_| was > 0);
        match more {
            Some(more) if self.up && messages[more..].iter().zip(&self.messages).all(same) => {
                self.list.splice(0..0, more);
            }
            Some(more) if !self.up && messages.iter().zip(&self.messages).all(same) => {
                self.list.splice(was..was, more);
            }
            _ => self.list.reset(now),
        }
        // Their heights may have changed (a vote).
        for (i, (a, b)) in messages.iter().zip(&self.messages).enumerate() {
            if now == was && a != b {
                self.list.splice(i..i + 1, 1);
            }
        }
        self.messages = messages;
    }

    /// A poll's height may be another one.
    pub(super) fn resized(&self, poll: i64) {
        for (i, m) in self.messages.iter().enumerate() {
            if crate::ui::polls::poll_id(m) == Some(poll) {
                self.list.splice(i..i + 1, 1);
            }
        }
    }

    /// The end is close: it is time for more.
    pub(super) fn wants_more(&self) -> bool {
        let count = self.messages.len();
        let top = self.list.logical_scroll_top().item_ix;
        if !self.up {
            return top + BEFORE + 4 >= count;
        }
        let top = if top >= count {
            count.saturating_sub(4)
        } else {
            top
        };
        top < BEFORE
    }

    /// The scroll: the view's height, how far it goes, where it is.
    pub(in crate::ui) fn metrics(&self) -> (f32, f32, f32) {
        (
            f32::from(self.list.viewport_bounds().size.height),
            f32::from(self.list.max_offset_for_scrollbar().height),
            -f32::from(self.list.scroll_px_offset_for_scrollbar().y),
        )
    }

    /// `updateNewPollButtonVisibility`. `true`: it moves.
    pub(super) fn step(&mut self) -> bool {
        let (_, max, offset) = self.metrics();
        let shown = if !self.up && offset > lg(BUTTON_AFTER) {
            0.
        } else {
            let _ = max;
            1.
        };
        if self.button.to() != shown {
            self.button = Simple::new(self.button.value(), shown, BUTTON_MS, anim::linear);
        }
        let shown = if !self.up && offset > lg(BUTTON_AFTER) {
            1.
        } else {
            0.
        };
        if self.to_up.to() != shown {
            self.to_up = Simple::new(self.to_up.value(), shown, BUTTON_MS, anim::linear);
        }
        if let Some(rise) = &self.rise {
            let at = point(gpui::px(0.), gpui::px(-rise.value()));
            self.list.set_offset_from_scrollbar(at);
            if !rise.animating() {
                self.rise = None;
                return true;
            }
        }
        self.button.animating() || self.to_up.animating() || self.rise.is_some()
    }

    /// Back to the newest: from no farther than a few screens.
    fn rise(&mut self) {
        let (view, _, offset) = self.metrics();
        let from = offset.min(3. * view);
        self.rise = Some(Simple::new(from, 0., RISE_MS, anim::ease_out_cubic));
    }

    /// The wheel or the scrollbar is stronger.
    pub(super) fn stay(&mut self) {
        self.rise = None;
    }
}

impl MainView {
    /// Where the messages are on the screen: of the layer's page, else the chat's.
    pub(in crate::ui) fn messages_area(&self) -> Option<(f32, f32, f32, f32)> {
        let layer = self.layers.special() == Some(super::Special::Profile);
        let layer = (self.info.layer.polls.as_ref()).filter(|_| layer);
        let list = layer.map_or(&self.messages_state, |p| &p.list);
        let b = list.viewport_bounds();
        (b.size.width > gpui::px(0.)).then(|| {
            (
                f32::from(b.origin.x),
                f32::from(b.origin.y),
                f32::from(b.size.width),
                f32::from(b.size.height),
            )
        })
    }

    /// A message of the open chat or of a profile's page over it.
    pub(in crate::ui) fn message_of(&self, peer: PeerKey, id: i32) -> Option<&MessageItem> {
        let open = (self.messages.iter())
            .find(|m| m.id == id)
            .filter(|_| self.selected == Some(peer));
        open.or_else(|| {
            [Place::Layer, Place::Side].into_iter().find_map(|place| {
                let stack = self.info.stack(place);
                let page = stack.pages.last().map(|e| e.page.key().peer);
                let polls = stack.polls.as_ref().filter(|_| page == Some(peer))?;
                polls.messages.iter().find(|m| m.id == id)
            })
        })
    }

    /// Sends our reaction; the pages of profiles show it at once.
    pub(in crate::ui) fn toggle_reaction(
        &mut self,
        peer: PeerKey,
        msg_id: i32,
        key: tdr_data::describe::ReactionKey,
    ) {
        let premium = self.reactions_ui.premium;
        let mut touched = false;
        for ((of, ..), pages) in &mut self.info.media {
            if of.peer != peer {
                continue;
            }
            for item in &mut pages.items {
                if item.message.id == msg_id {
                    let message = std::sync::Arc::make_mut(&mut item.message);
                    let now = message.reactions.take();
                    message.reactions = crate::bridge::toggled(now, &key, premium);
                    touched = true;
                }
            }
        }
        let command = crate::bridge::Command::ToggleReaction { peer, msg_id, key };
        let _ = self.commands.send(command);
        if touched {
            for place in [Place::Layer, Place::Side] {
                self.media_rows(place);
            }
        }
    }

    /// The author of a message in a page: back to the profile the page is of, or
    /// theirs over it.
    pub(in crate::ui) fn show_page_peer(
        &mut self,
        place: Place,
        peer: PeerKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pages = &self.info.stack(place).pages;
        let below = pages.len().checked_sub(2).map(|i| &pages[i].page);
        if matches!(below, Some(InfoPage::Profile(key)) if key.peer == peer) {
            self.info_back(place, window, cx);
        } else {
            self.push_page(place, InfoPage::Profile(ProfileKey::of(peer)), cx);
        }
        cx.notify();
    }

    /// The polls page an area's scrollbar belongs to.
    pub(in crate::ui) fn polls_of(&self, area: Area) -> Option<&Polls> {
        let place = match area {
            Area::Settings if self.layers.special() == Some(super::Special::Profile) => {
                Place::Layer
            }
            Area::Info => Place::Side,
            _ => return None,
        };
        self.info.stack(place).polls.as_ref()
    }

    /// `PeerData::canCreatePolls`.
    fn can_create_polls(&self, peer: PeerKey) -> bool {
        self.chat_item(peer).is_some_and(|chat| match chat.kind {
            ChatKind::User => chat.is_saved,
            ChatKind::Bot => !chat.is_replies,
            ChatKind::Channel => chat.rights.can_post,
            _ => !chat.rights.left && chat.rights.send.of(SendKind::Polls).is_none(),
        })
    }

    pub(super) fn polls_page(
        &self,
        place: Place,
        (peer, kind): (PeerKey, MediaKind),
        loaded: bool,
        (width, height): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.palette();
        let page = div()
            .relative()
            .w(gpui::px(width))
            .h(gpui::px(height))
            .overflow_hidden()
            .when(place == Place::Layer && !self.one_column(), |d| {
                d.rounded_b(px(crate::ui::layers::BOX_RADIUS))
            })
            .bg(c(tdr_theme::NIGHT_CHAT_BACKGROUND))
            .when(!self.dark, |d| {
                d.child(crate::wallpaper::default_gradient())
                    .children(self.day_background_image(window))
            });
        let polls = (self.info.stack(place).polls.as_ref()).filter(|_| loaded);
        let Some(polls) = polls else {
            return page;
        };
        if polls.messages.is_empty() {
            let text = if kind == MediaKind::Saved {
                "No messages found"
            } else {
                "No polls found"
            };
            let w = text_width(window, text, FONT_SIZE, FontWeight::SEMIBOLD).ceil() + 1.;
            return page.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(scale::font(FONT_SIZE).size)
                    .line_height(scale::font(FONT_SIZE).line_height())
                    .child(service_pill(p, text.into(), w)),
            );
        }
        let (view, weak) = (cx.entity(), cx.weak_entity());
        let list = gpui::list(polls.list.clone(), move |i, window, cx| {
            view.read(cx)
                .render_poll_message(place, peer, i, width, window, &weak)
        })
        .size_full()
        .pb(px(if kind == MediaKind::Saved {
            BUTTON + 2. * BUTTON_BOTTOM
        } else {
            BOTTOM
        }));
        let saved = kind == MediaKind::Saved;
        let label = match self.chat_item(peer).map(|c| c.kind) {
            _ if !saved => "New poll",
            Some(ChatKind::Channel) => "Open Channel",
            Some(ChatKind::Group) => "Open Group",
            _ => "Open Chat",
        };
        let button = (saved || self.can_create_polls(peer)).then(|| {
            let shown = polls.button.value();
            let font = scale::font(FONT_SIZE);
            let bottom = anim::mix(-lg(BUTTON), lg(BUTTON_BOTTOM), shown);
            let id = match place {
                Place::Layer => "info-new-poll",
                Place::Side => "info-side-new-poll",
            };
            div()
                .absolute()
                .left_0()
                .w_full()
                .bottom(gpui::px(bottom))
                .flex()
                .justify_center()
                .child(
                    div()
                        .id(id)
                        .h(px(BUTTON))
                        .px(px(BUTTON_PADDING))
                        .rounded_full()
                        .bg(c(p.active_button_bg))
                        .hover(|s| s.bg(c(p.active_button_bg_over)))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.active_button_fg))
                        .child(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if saved {
                                this.open_from_info(peer, None, window, cx);
                                return;
                            }
                            this.show_toast("Creating polls is not available yet.", None);
                            cx.notify();
                        })),
                )
        });
        // tdesktop shows an arrow down here, though the newest are at the top.
        let up = polls.to_up.value();
        let to_up = (up > 0.).then(|| {
            let slide = (lg(TO_DOWN_HEIGHT) + lg(TO_DOWN_BOTTOM)) * up;
            let id = match place {
                Place::Layer => "info-polls-up",
                Place::Side => "info-side-polls-up",
            };
            self.render_jump_button(id, Icon::UpArrow, 1., window, cx)
                .bottom(gpui::px(slide - lg(TO_DOWN_HEIGHT)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(polls) = &mut this.info.stack_mut(place).polls {
                        polls.rise();
                    }
                    cx.notify();
                }))
        });
        page.child(div().absolute().top_0().left_0().size_full().child(list))
            .children(button)
            .children(to_up)
    }

    fn render_poll_message(
        &self,
        place: Place,
        peer: PeerKey,
        i: usize,
        width: f32,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let polls = self.info.stack(place).polls.as_ref();
        let Some(polls) = polls.filter(|p| i < p.messages.len()) else {
            return div().into_any_element();
        };
        let pane = PaneRef {
            peer: Some(peer),
            messages: &polls.messages,
            unread_bar: None,
            highlight: None,
            live: false,
            page: Some(place),
            thread_root: None,
        };
        let item = polls.messages[i].clone();
        let key = (peer, item.id);
        let row = self.render_message_wide(pane, i, width, window, view);
        let view = view.clone();
        div()
            .w_full()
            .on_mouse_down(MouseButton::Right, move |e, _, cx| {
                cx.stop_propagation();
                let _ = view.update(cx, |this, cx| {
                    this.open_media_message_menu(ListId::Profile(place), key, &item, e.position);
                    cx.notify();
                });
            })
            .child(row)
            .into_any_element()
    }
}
