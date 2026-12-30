//! A chat's polls (`Info::Polls::ListWidget`): its messages as in the chat, the newest
//! at the bottom, and the "New poll" button over them.

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ListAlignment, ListState,
    MouseButton, ParentElement, StatefulInteractiveElement, Styled, WeakEntity, Window, div,
    prelude::FluentBuilder,
};
use tdr_data::describe::{PeerKind as ChatKind, SendKind};
use tdr_data::tdr_storage::PeerKey;

use super::{ListId, Place};
use crate::anim::{self, Simple};
use crate::bridge::MessageItem;
use crate::scale::{self, lg, px};
use crate::ui::{Area, FONT_SIZE, MainView, PaneRef, c, service_pill, text_width};

/// `defaultActiveButton`: its height, the text's padding; `infoPollsNewButtonBottom`.
const BUTTON: f32 = 34.;
const BUTTON_PADDING: f32 = 17.;
const BUTTON_BOTTOM: f32 = 19.;
/// `historyToDownShownAfter / 2`: closer to the end the button goes away.
const BUTTON_AFTER: f32 = 240.;
/// `historyToDownDuration`.
const BUTTON_MS: f32 = 150.;
/// More polls are asked for with this many over the view.
const BEFORE: usize = 8;
const BOTTOM: f32 = 6.;

/// The page's messages, the oldest first.
pub(in crate::ui) struct Polls {
    messages: Vec<MessageItem>,
    pub(in crate::ui) list: ListState,
    button: Simple,
}

impl Default for Polls {
    fn default() -> Self {
        Self {
            messages: Vec::new(),
            list: ListState::new(0, ListAlignment::Bottom, gpui::px(400.)),
            button: Simple::new(0., 0., 0., anim::linear),
        }
    }
}

impl Polls {
    /// Older ones come over those there, which stay in place.
    pub(super) fn set(&mut self, messages: Vec<MessageItem>) {
        let same = |a: &MessageItem, b: &MessageItem| a.id == b.id;
        let more = messages.len().checked_sub(self.messages.len());
        match more {
            Some(more)
                if !self.messages.is_empty()
                    && (messages[more..].iter().zip(&self.messages)).all(|(a, b)| same(a, b)) =>
            {
                self.list.splice(0..0, more);
            }
            _ => self.list.reset(messages.len()),
        }
        self.messages = messages;
    }

    /// The first ones are close: it is time for more.
    pub(super) fn wants_more(&self) -> bool {
        let count = self.messages.len();
        let top = self.list.logical_scroll_top().item_ix;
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
        let shown = if offset + lg(BUTTON_AFTER) >= max {
            0.
        } else {
            1.
        };
        if self.button.to() != shown {
            self.button = Simple::new(self.button.value(), shown, BUTTON_MS, anim::linear);
        }
        self.button.animating()
    }
}

impl MainView {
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
        peer: PeerKey,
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
            let text = "No polls found";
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
        .pb(px(BOTTOM));
        let button = self.can_create_polls(peer).then(|| {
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
                        .child("New poll")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_toast("Creating polls is not available yet.", None);
                            cx.notify();
                        })),
                )
        });
        page.child(div().absolute().top_0().left_0().size_full().child(list))
            .children(button)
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
            thread_root: None,
        };
        let key = (peer, polls.messages[i].id);
        let row = self.render_message_wide(pane, i, width, window, view);
        let view = view.clone();
        div()
            .w_full()
            .on_mouse_down(MouseButton::Right, move |e, _, cx| {
                cx.stop_propagation();
                let _ = view.update(cx, |this, cx| {
                    this.open_media_row_menu(ListId::Profile(place), key, e.position);
                    cx.notify();
                });
            })
            .child(row)
            .into_any_element()
    }
}
