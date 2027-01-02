//! Communities: the open list of a community shown as one chat (`openCommunity`),
//! and its box (`Info::Community`, `SetupCommunityContent`).

use std::time::Instant;

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use tdr_data::describe::PeerKind as ChatKind;
use tdr_data::tdr_storage::PeerKey;

use super::archive::ArchiveSlide;
use super::layers::LayerBox;
use super::settings::Lead;
use super::{Area, DIALOG_ROW_HEIGHT, MainView, RowUse, c};
use crate::bridge::community::{CommunityCard, CommunityView, Requestable};
use crate::bridge::{Command, DialogItem};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::popup_menu::{Entry, MenuAction, PopupMenu};
use crate::scale::{self, lg, px};

/// `infoProfileTopBarHeightMax`: the photo, the name, the status, the button.
const COVER_HEIGHT: f32 = 236.;
const COVER_PHOTO: f32 = 80.;
const COVER_PHOTO_TOP: f32 = 23.;
const COVER_NAME_TOP: f32 = 112.;
const COVER_STATUS_TOP: f32 = 133.;
/// `infoProfileTopBarActionButton...`.
const ACTION_HEIGHT: f32 = 52.;
const ACTION_SKIP: f32 = 18.;
const ACTION_BOTTOM: f32 = 16.;
const ACTION_ICON_TOP: f32 = 6.;
const ACTION_TEXT_TOP: f32 = 30.;
/// `communityInfoDialogRow`: the rows' padding over the chat list's.
const ROW_INSET: (f32, f32) = (12., 8.);
/// `defaultVerticalListSkip`.
const SKIP: f32 = 6.;
/// `topBarCommunityInfoButton`.
const INFO_BUTTON: (f32, f32) = (44., 34.);
const INFO_PHOTO_LEFT: f32 = 2.;

impl MainView {
    /// The community's data is needed (its box or its list is shown), or no more.
    fn watch_community(&mut self, peer: PeerKey, on: bool) {
        if self.community_open == Some(peer) || self.layers.community() == Some(peer) {
            // Shown in the other place.
            if !on {
                return;
            }
        }
        let _ = self.commands.send(Command::WatchCommunity { peer, on });
    }

    /// A chat's badge or userpic, "Show info" of the open list: the box.
    pub(super) fn show_community(&mut self, peer: PeerKey) {
        self.watch_community(peer, true);
        self.layers.community_scroll = Default::default();
        self.layers
            .show_layer(LayerBox::Community(CommunityLayer::Info(peer)));
    }

    /// A click on the community's row: its chats take the list's place; again:
    /// back to all chats.
    pub(super) fn toggle_community_list(&mut self, peer: PeerKey, cx: &mut Context<Self>) {
        if self.community_open == Some(peer) {
            self.close_community(cx);
        } else {
            self.open_community(peer, cx);
        }
    }

    fn open_community(&mut self, peer: PeerKey, cx: &mut Context<Self>) {
        if self.archive_open {
            self.close_archive(cx);
        }
        let (_, _, offset) = self.scroll_metrics(Area::Dialogs);
        self.archive_slide = Some(ArchiveSlide {
            start: Instant::now(),
            opening: true,
            old: self.dialogs.clone(),
            old_offset: offset,
            old_row: self.archive_row_shown(),
            community: Some(peer),
            forum: None,
        });
        self.main_list_offset = offset;
        self.keep_open_chat();
        self.watch_community(peer, true);
        self.community_title = self.chat_item(peer).cloned();
        self.community_open = Some(peer);
        self.dialogs = self
            .communities
            .get(&peer)
            .map(|v| v.joined.clone())
            .unwrap_or_default();
        self.set_scroll(Area::Dialogs, 0.);
        cx.notify();
    }

    pub(super) fn close_community(&mut self, cx: &mut Context<Self>) {
        let Some(peer) = self.community_open else {
            return;
        };
        let (_, _, offset) = self.scroll_metrics(Area::Dialogs);
        self.archive_slide = Some(ArchiveSlide {
            start: Instant::now(),
            opening: false,
            old: self.dialogs.clone(),
            old_offset: offset,
            old_row: false,
            community: Some(peer),
            forum: None,
        });
        self.leave_community_list();
        let back = self.main_list_offset;
        self.set_scroll(Area::Dialogs, back);
        cx.notify();
    }

    /// The folder's list is shown again, at once.
    pub(super) fn leave_community_list(&mut self) {
        let Some(peer) = self.community_open.take() else {
            return;
        };
        self.keep_open_chat();
        self.dialogs = self
            .folder_lists
            .get(&self.active_folder)
            .cloned()
            .unwrap_or_default();
        self.more_dialogs_requested = 0;
        self.watch_community(peer, false);
    }

    /// The open chat stays open when the list no longer has it.
    fn keep_open_chat(&mut self) {
        if let Some(peer) = self.selected
            && let Some(item) = self.dialogs.iter().find(|d| d.peer == peer)
        {
            self.extra_chats.insert(peer, item.clone());
        }
    }

    pub(super) fn community_came(&mut self, view: CommunityView, cx: &mut Context<Self>) {
        let peer = view.item.peer;
        if self.community_open == Some(peer) {
            if view.collapsed {
                self.keep_open_chat();
                self.dialogs = view.joined.clone();
                self.community_title = Some(view.item.clone());
            } else {
                // `closeCommunity` once its chats are on their own again.
                self.communities.insert(peer, view);
                self.close_community(cx);
                return;
            }
        }
        self.communities.insert(peer, view);
    }

    /// The open community's "⋮" (`Filler::fillCommunityActions`).
    fn open_community_menu(&mut self, at: gpui::Point<gpui::Pixels>, peer: PeerKey) {
        let entries = vec![
            Entry::action(
                "View community info",
                Icon::MenuInfo,
                MenuAction::Community(CommunityAct::Info(peer)),
            ),
            Entry::action(
                "Search",
                Icon::MenuSearch,
                MenuAction::Community(CommunityAct::Search(peer)),
            ),
        ];
        self.open_popup(PopupMenu::new(entries, true, at).top_right_origin());
    }

    /// The top bar of the open community: the back arrow, its userpic, the name,
    /// "⋮". All between the arrow and "⋮" opens its box (`infoClicked`). In a search
    /// the field comes from above in place of the name (`toggleSearch`); tdesktop
    /// leaves the userpic's place empty then, here it stays.
    pub(super) fn render_community_bar(
        &self,
        peer: PeerKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        let font = scale::font(super::archive::TITLE_FONT);
        let item = self.community_title.as_ref().filter(|i| i.peer == peer);
        let narrow = self.narrow(window);
        let bar = div()
            .flex_none()
            .relative()
            .h(px(super::TOP_BAR_HEIGHT))
            .w_full()
            .overflow_hidden()
            .flex()
            .bg(c(p.window_bg))
            .child(
                self.bar_back("community-back", None, window, cx, |this, window, cx| {
                    if this.searching_community().is_some() {
                        this.leave_search(window, cx);
                        this.search_ui.field = None;
                    }
                    this.close_community(cx);
                }),
            );
        let Some(item) = item.filter(|_| !narrow) else {
            return bar;
        };
        let shown = self.topic_search_shown(peer);
        if self.topic_search_animating() {
            window.request_animation_frame();
        }
        let down = lg(super::TOP_BAR_HEIGHT) * shown;
        let field = (shown > 0.).then(|| {
            div()
                .absolute()
                .left(px(super::BACK_WIDTH + INFO_BUTTON.0))
                .right(px(super::threads::SEARCH_RIGHT))
                .top(gpui::px(down - lg(super::TOP_BAR_HEIGHT)))
                .h(px(super::TOP_BAR_HEIGHT))
                .flex()
                .flex_col()
                .justify_center()
                // A click in it is not for what is under it.
                .occlude()
                .child(self.render_search(window, cx))
        });
        bar.child(
            div()
                .id("community-info")
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .flex()
                .items_center()
                .cursor_pointer()
                .child(
                    div()
                        .flex_none()
                        .w(px(INFO_BUTTON.0))
                        .pl(px(INFO_PHOTO_LEFT))
                        .child(self.chat_userpic(INFO_BUTTON.1, item)),
                )
                .child(
                    div()
                        .relative()
                        .top(gpui::px(down))
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.dialogs_name_fg))
                        .child(one_line(item.name.clone())),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.show_community(peer);
                    cx.notify();
                })),
        )
        .child(div().relative().top(gpui::px(down)).child(self.icon_button(
            "community-menu",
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
                this.open_community_menu(at, peer);
            },
        )))
        .children(field)
    }

    /// A chat of the community that can be read without being in it.
    pub(super) fn render_viewable_row(
        &self,
        item: &DialogItem,
        boxed: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if boxed {
            return self.render_boxed_row(item, window, cx);
        }
        let open = item.clone();
        let row = self.render_dialog_row(item, false, RowUse::Community, window, cx);
        div()
            .id(row_id("viewable", item.peer))
            .child(row)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_community_chat(&open, window, cx);
            }))
            .into_any_element()
    }

    /// The same row in the box, with its wider paddings.
    fn render_boxed_row(
        &self,
        item: &DialogItem,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let open = item.clone();
        div()
            .id(row_id("boxed", item.peer))
            .flex_none()
            .w_full()
            .pl(px(ROW_INSET.0))
            .pr(px(ROW_INSET.1))
            .cursor_pointer()
            .hover(|s| s.bg(c(p.dialogs_bg_over)))
            .child(self.render_dialog_row(item, false, RowUse::Boxed, window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.layers.hide_all();
                this.open_community_chat(&open, window, cx);
            }))
            .into_any_element()
    }

    fn open_community_chat(
        &mut self,
        item: &DialogItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_item(item.peer).is_none() {
            self.extra_chats.insert(item.peer, item.clone());
        }
        self.open(item.peer, window, cx);
        cx.notify();
    }

    /// A chat that shows only its name (`MakeCommunityChatRow`).
    pub(super) fn render_requestable_row(
        &self,
        chat: &Requestable,
        boxed: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(super::FONT_SIZE);
        let item = &chat.item;
        let narrow = !boxed && self.narrow(window);
        let left = if boxed { lg(ROW_INSET.0) } else { 0. };
        let chosen = chat.clone();
        let line = |top: f32| {
            div()
                .absolute()
                .left(gpui::px(left + lg(super::DIALOG_NAME_LEFT)))
                .right(px(super::DIALOG_PADDING_X))
                .top(px(top))
                .h(font.line_height())
                .text_size(font.size)
                .line_height(font.line_height())
        };
        div()
            .id(row_id("requestable", item.peer))
            .relative()
            .flex_none()
            .w_full()
            .h(px(DIALOG_ROW_HEIGHT))
            .cursor_pointer()
            .hover(|s| s.bg(c(p.dialogs_bg_over)))
            .child(
                div()
                    .absolute()
                    .left(gpui::px(left + lg(super::DIALOG_PADDING_X)))
                    .top(px(super::DIALOG_PADDING_Y))
                    .child(self.chat_userpic(super::DIALOG_PHOTO, item)),
            )
            .when(!narrow, |d| {
                d.child(
                    line(super::DIALOG_NAME_TOP)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.dialogs_name_fg))
                        .child(one_line(item.name.clone())),
                )
                .child(
                    line(super::DIALOG_TEXT_TOP)
                        .text_color(c(p.contacts_status_fg))
                        .child(one_line(item.status.clone())),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.requestable_clicked(&chosen, window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    /// `OpenCommunityLinkedPeer`, `ShowCommunityChatJoinConfirm`.
    fn requestable_clicked(
        &mut self,
        chat: &Requestable,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bot = chat.item.kind == ChatKind::Bot;
        if bot && !chat.hidden {
            self.layers.hide_all();
            self.open_community_chat(&chat.item, window, cx);
        } else if chat.hidden || bot {
            let what = match chat.item.kind {
                ChatKind::Bot => "You can't use this bot until an admin invites you.",
                ChatKind::Channel => {
                    "You can't join or view this channel until an admin invites you."
                }
                _ => "You can't join or view this group until an admin invites you.",
            };
            self.show_toast(what, None);
        } else {
            self.community_join = Some(chat.item.clone());
            self.layers
                .show_layer(LayerBox::Community(CommunityLayer::Join));
        }
    }

    /// "Do you want to join {group}?".
    pub(super) fn render_community_join(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(item) = &self.community_join else {
            return div().into_any_element();
        };
        let button = if item.kind == ChatKind::Channel {
            "Join Channel"
        } else {
            "Join Group"
        };
        let peer = item.peer;
        self.question_box(
            format!("Do you want to join {}?", item.name),
            ("community-join", button, false),
            window,
            cx,
            move |this, _, cx| {
                let _ = this.commands.send(Command::Join(peer));
                this.layers.hide_layer();
                cx.notify();
            },
        )
    }

    /// The community's box, in the size of the info layer.
    pub(super) fn render_community_box(
        &self,
        peer: PeerKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let size = window.viewport_size();
        let (_, _, width, max_h) = Self::settings_geometry(
            f32::from(size.width),
            f32::from(size.height) - lg(super::TITLE_HEIGHT),
        );
        let frame = div()
            .id("layer-box")
            .occlude()
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .max_h(gpui::px(max_h))
            .rounded(px(8.))
            .overflow_hidden()
            .bg(c(p.box_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let Some(view) = self.communities.get(&peer) else {
            return frame.h(gpui::px(max_h)).into_any_element();
        };
        let mut content = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .child(self.render_community_cover(view, width, window, cx))
            .child(div().flex_none().h(px(SKIP)))
            .child({
                let on = !view.collapsed;
                self.settings_row(
                    "community-as-one",
                    Lead::None,
                    "Show as One Chat",
                    None,
                    Some(view.collapsed),
                    width,
                    window,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.release_buttons();
                    if let Some(view) = this.communities.get_mut(&peer) {
                        view.collapsed = on;
                    }
                    let _ = this.commands.send(Command::CollapseCommunity { peer, on });
                    cx.notify();
                }))
            })
            .child(div().flex_none().h(px(SKIP)))
            .child(self.divider_text(
                "Group all community chats into one item in the chat list.",
                width,
            ));
        let section = |title| {
            div()
                .flex_none()
                .pt(px(SKIP))
                .child(self.subsection_title(title))
        };
        if !view.joined.is_empty() {
            content = content.child(section("Chats you are in"));
            for item in &view.joined {
                content = content.child(self.render_boxed_row(item, window, cx));
            }
        }
        if !view.viewable.is_empty() {
            content = content.child(section("Chats you can view"));
            for item in &view.viewable {
                content = content.child(self.render_viewable_row(item, true, window, cx));
            }
        }
        if !view.requestable.is_empty() {
            content = content.child(section("Hidden chats"));
            for chat in &view.requestable {
                content = content.child(self.render_requestable_row(chat, true, window, cx));
            }
        }
        frame
            .child(
                div()
                    .id("community-scroll")
                    .max_h(gpui::px(max_h))
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.layers.community_scroll)
                    .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                        this.scrolled(Area::Share, cx);
                    }))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        this.area_hovered(Area::Share, *hovered, cx);
                    }))
                    .child(content.pb(px(SKIP))),
            )
            .children(self.render_scrollbar(Area::Share, cx))
            .child(div().absolute().top_0().right_0().child(self.icon_button(
                "community-close",
                Icon::InfoClose,
                (48., 56.),
                None,
                ((4., 8.), 40.),
                (p.box_title_close_fg, p.box_title_close_fg_over),
                window,
                cx,
                |this, _, _| this.layers.hide_layer(),
            )))
            .into_any_element()
    }

    fn render_community_cover(
        &self,
        view: &CommunityView,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        let name_font = scale::font(14.);
        let font = scale::font(13.);
        let label_font = scale::font(11.);
        let photo = lg(COVER_PHOTO);
        let peer = view.item.peer;
        let line = |top: f32| {
            div()
                .absolute()
                .left(px(ACTION_SKIP + 30.))
                .right(px(ACTION_SKIP + 30.))
                .top(px(top))
                .flex()
                .justify_center()
        };
        let name_w = super::text_width_emoji(window, &view.item.name, 14., FontWeight::SEMIBOLD);
        let room = width - 2. * lg(ACTION_SKIP + 30.);
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(px(COVER_HEIGHT))
            .bg(c(p.box_divider_bg))
            .child(
                div()
                    .absolute()
                    .left(gpui::px(((width - photo) / 2.).floor()))
                    .top(px(COVER_PHOTO_TOP))
                    .child(self.community_userpic(COVER_PHOTO, &view.item)),
            )
            .child(
                line(COVER_NAME_TOP)
                    .text_size(name_font.size)
                    .line_height(name_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_bold_fg))
                    .child(
                        div()
                            .w(gpui::px((name_w.ceil() + 1.).min(room)))
                            .child(one_line(view.item.name.clone())),
                    ),
            )
            .child(
                line(COVER_STATUS_TOP)
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .child(crate::present::count_text(view.chats, "chat", "chats")),
            )
            .child(
                div()
                    .id("community-search")
                    .absolute()
                    .left(px(ACTION_SKIP))
                    .right(px(ACTION_SKIP))
                    .bottom(px(ACTION_BOTTOM))
                    .h(px(ACTION_HEIGHT))
                    .rounded(px(8.))
                    .bg(c(p.box_bg))
                    .hover(|s| s.bg(c(p.window_bg_over)))
                    .cursor_pointer()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(ACTION_ICON_TOP))
                            .h(px(23.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(Icon::MenuSearch, p.window_bold_fg, window)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(ACTION_TEXT_TOP))
                            .flex()
                            .justify_center()
                            .text_size(label_font.size)
                            .line_height(label_font.line_height())
                            .text_color(c(p.window_bold_fg))
                            .child("Search"),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.layers.hide_all();
                        this.search_in_community(peer, window, cx);
                    })),
            )
    }
}

/// `msgServiceGiftBoxSize`, `...Radius`, `...ButtonHeight`,
/// `msgServiceCommunityAddedPhoto`.
const CARD_WIDTH: f32 = 236.;
const CARD_RADIUS: f32 = 20.;
const CARD_BUTTON: f32 = 30.;
const CARD_PHOTO: f32 = 66.;

impl MainView {
    /// "... added this group to the ... community" (`GenerateCommunityAddedMedia`):
    /// the userpic, the text and "View" in one service bubble.
    pub(super) fn render_community_card(
        &self,
        id: i32,
        card: &CommunityCard,
        window: &Window,
        view: &gpui::WeakEntity<Self>,
    ) -> Div {
        let p = self.palette();
        let font = scale::font(12.);
        let peer = card.item.peer;
        let open = |view: &gpui::WeakEntity<Self>| {
            let view = view.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                let _ = view.update(cx, |this, cx| {
                    this.show_community(peer);
                    cx.notify();
                });
            }
        };
        let mut text = String::new();
        let mut bold = Vec::new();
        for (part, strong) in &card.text {
            let start = text.len();
            text.push_str(part);
            if *strong {
                bold.push((start..text.len(), FontWeight::BOLD.into()));
            }
        }
        let button_w = super::text_width(window, "View", 13., FontWeight::SEMIBOLD).ceil();
        div()
            .w(px(CARD_WIDTH))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .rounded(px(CARD_RADIUS))
            .bg(c(p.msg_service_bg))
            .text_color(c(p.msg_service_fg))
            .child(
                div()
                    .id(("community-card-photo", id as u32 as usize))
                    .mt(px(20.))
                    .mb(px(20.))
                    .cursor_pointer()
                    .child(self.service_community_userpic(CARD_PHOTO, &card.item, window))
                    .on_click(open(view)),
            )
            .child(
                div()
                    .w(px(CARD_WIDTH - 22.))
                    .mb(px(7.))
                    .text_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .child(gpui::StyledText::new(text).with_highlights(bold)),
            )
            .child(
                div()
                    .id(("community-card-view", id as u32 as usize))
                    .mt(px(10.))
                    .mb(px(20.))
                    .w(gpui::px(button_w + lg(CARD_BUTTON)))
                    .h(px(CARD_BUTTON))
                    .rounded(px(CARD_BUTTON / 2.))
                    .bg(c(p.msg_service_bg))
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .child("View")
                    .on_click(open(view)),
            )
    }
}

fn row_id(kind: &str, peer: PeerKey) -> SharedString {
    format!("community-{kind}-{:?}-{}", peer.kind, peer.id).into()
}

/// The boxes of communities.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CommunityLayer {
    /// A community's box (`ui/community.rs`).
    Info(tdr_data::tdr_storage::PeerKey),
    /// "Do you want to join ...?" (`ShowCommunityChatJoinConfirm`), over the box.
    Join,
    /// "Ungroup Chats" of a community's row.
    Ungroup(tdr_data::tdr_storage::PeerKey),
}

impl MainView {
    pub(in crate::ui) fn render_community_layer(
        &self,
        layer: CommunityLayer,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layer {
            CommunityLayer::Info(peer) => self.render_community_box(peer, window, cx),
            CommunityLayer::Ungroup(peer) => self.render_ungroup(peer, window, cx),
            CommunityLayer::Join => self.render_community_join(window, cx),
        }
    }
}

/// A community's menus.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CommunityAct {
    /// A community's menus: "Ungroup", "View community info", "Search".
    Ungroup(PeerKey),
    Info(PeerKey),
    Search(PeerKey),
}

impl MainView {
    pub(in crate::ui) fn community_act(
        &mut self,
        act: CommunityAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            CommunityAct::Ungroup(peer) => {
                self.layers.show_layer(super::layers::LayerBox::Community(
                    CommunityLayer::Ungroup(peer),
                ));
            }
            CommunityAct::Info(peer) => self.show_community(peer),
            CommunityAct::Search(peer) => self.search_in_community(peer, window, cx),
        }
    }
}
