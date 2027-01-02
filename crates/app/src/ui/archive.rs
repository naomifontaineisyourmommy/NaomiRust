//! The archive (`Data::Folder` with `kId`): its row over the chat list
//! (`Dialogs::Ui::PaintRow` with a folder), its menu (`Filler::fillArchiveActions`),
//! its place in the main menu (`MainMenu::setupArchive`, the account's
//! `archiveInMainMenu`) and its own list under a top bar, slid in and out like
//! tdesktop's `Dialogs::Widget::changeOpenedFolder` (`Window::SlideAnimation`).

use std::time::Instant;

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, StatefulInteractiveElement, Styled, Window, div,
};

use super::{
    Area, ColumnSlide, DIALOG_NAME_LEFT, DIALOG_NAME_TOP, DIALOG_PADDING_X, DIALOG_PADDING_Y,
    DIALOG_PHOTO, DIALOG_ROW_HEIGHT, DIALOG_TEXT_TOP, FONT_SIZE, MainView, UNREAD_FONT_SIZE,
    UNREAD_HEIGHT, UNREAD_PADDING, c, text_width,
};
use crate::bridge::{ArchiveInfo, Command, DialogItem};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::popup_menu::{Entry, MenuAction, PopupMenu};
use crate::scale::{self, lg, px};
use tdr_data::tdr_storage::PeerKey;

/// `historySavedFont`: the top bar's "Archived chats".
pub(super) const TITLE_FONT: f32 = 14.;
/// The archive's menu "Move to main menu" toast (`kArchivedToastDuration`).
const TO_MENU_TOAST_MS: f32 = 5000.;

/// `TopBarWidget::titleLeft`: a space after the back button.
pub(super) fn title_left(window: &Window) -> f32 {
    lg(super::BACK_WIDTH) + text_width(window, " ", FONT_SIZE, FontWeight::NORMAL).round()
}

/// The chat list sliding while the archive opens or closes: what was shown before,
/// drawn as it was (tdesktop slides a grab of it).
pub(super) struct ArchiveSlide {
    pub start: Instant,
    /// The archive comes in from the right (`FromRight`), or leaves.
    pub opening: bool,
    pub old: Vec<DialogItem>,
    pub old_offset: f32,
    /// The archive's row was over the old list.
    pub old_row: bool,
    /// The list of a community instead of the archive.
    pub community: Option<PeerKey>,
    /// The forum that was open beside it, left with it.
    pub forum: Option<super::threads::ForumView>,
}

/// A list that took the place of all chats (`_openedFolder`, `_openedCommunity`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum SubList {
    Archive,
    Community(PeerKey),
}

/// `FormatUnreadCounterShort`: "999", "1K", "25M".
pub(super) fn badge_count(n: u32) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{}K", n / 1_000),
        1_000_000..1_000_000_000 => format!("{}M", n / 1_000_000),
        _ => format!("{}B", n / 1_000_000_000),
    }
}

/// `Dialogs::ArchiveSlide`: the archive's row comes to the list or leaves it, the
/// chats under it move along. It waits until no layer covers the list.
pub(super) struct RowSlide {
    appears: bool,
    start: Option<Instant>,
}

/// `slideWrapDuration`.
const ROW_SLIDE_MS: f32 = 150.;

/// Where the archive's menu was opened from: `Section::ContextMenu` in the chat
/// list or the main menu, `Section::ChatsList` from the archive's own top bar.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ArchiveMenu {
    Row,
    MainMenu,
    TopBar,
}

/// The archive row's second line (`ComposeFolderListEntryText`): the names, unread
/// chats' names marked, "… and N more chats".
fn entry_text(info: &ArchiveInfo) -> (String, Vec<std::ops::Range<usize>>) {
    names_text(&info.names, info.more as i32)
}

/// A community's row has the same line (`ComposeCommunityListEntryText`).
pub(super) fn community_text(
    row: Option<&crate::bridge::CommunityRow>,
) -> (String, Vec<std::ops::Range<usize>>) {
    row.map_or_else(Default::default, |r| names_text(&r.names, r.more))
}

fn names_text(names: &[(String, bool)], more: i32) -> (String, Vec<std::ops::Range<usize>>) {
    let mut text = String::new();
    let mut marked = Vec::new();
    for (i, (name, unread)) in names.iter().enumerate() {
        if i > 0 {
            text.push_str(", ");
        }
        let start = text.len();
        text.push_str(name);
        if *unread {
            marked.push(start..text.len());
        }
    }
    if more > 0 && !names.is_empty() {
        let chats = if more == 1 { "chat" } else { "chats" };
        text = format!("{text} and {} more {chats}", more);
    }
    (text, marked)
}

/// The id of an open community's list: no folder has it.
const COMMUNITY_LIST: i32 = -2;

impl MainView {
    /// The archive's row is over "All chats" while it has chats and is not in the
    /// main menu (`fixedOnTopIndex`).
    pub(super) fn archive_row_shown(&self) -> bool {
        !self.archive_open
            && self.community_open.is_none()
            && self.active_folder == 0
            && self.archive.as_ref().is_some_and(|a| !a.in_menu)
    }

    /// Rows over the chats in the list (the archive's).
    pub(super) fn list_skip(&self) -> usize {
        usize::from(self.archive_row_shown())
    }

    /// The list the window shows: the open folder's or the archive's.
    /// The shown chat list has not come yet (a folder or the archive opened
    /// for the first time): placeholders stand in.
    pub(super) fn list_loading(&self) -> bool {
        if let Some(peer) = self.community_open {
            return !self.communities.contains_key(&peer);
        }
        self.dialogs.is_empty() && !self.folder_lists.contains_key(&self.shown_list_id())
    }

    pub(super) fn shown_list_id(&self) -> i32 {
        if self.archive_open {
            crate::bridge::ARCHIVE_LIST
        } else if self.community_open.is_some() {
            COMMUNITY_LIST
        } else {
            self.active_folder
        }
    }

    /// The archive's row: its userpic, "Archived chats", the latest chats' names and
    /// a grey badge with the unread chats. A click opens it, the right button its
    /// menu.
    pub(super) fn render_archive_row(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(info) = &self.archive else {
            return div().h(px(DIALOG_ROW_HEIGHT)).into_any_element();
        };
        let p = self.palette();
        let narrow = self.narrow(window);
        let text_font = scale::font(FONT_SIZE);
        let unread_font = scale::font(UNREAD_FONT_SIZE);
        let badge_text = info.unread.to_string();
        let badge_width = (text_width(window, &badge_text, UNREAD_FONT_SIZE, FontWeight::BOLD)
            .ceil()
            + 2. * lg(UNREAD_PADDING))
        .max(lg(UNREAD_HEIGHT))
        .round();
        let badge = (info.unread > 0).then(|| self.count_badge(&badge_text, true, window));
        // `PaintWideCounter`: the badge's top on the text line's baseline.
        let badge_top = {
            let top = scale::device(DIALOG_TEXT_TOP) + text_font.ascent * scale::get()
                - unread_font.ascent * scale::get()
                - ((scale::device(UNREAD_HEIGHT) - unread_font.height * scale::get()) / 2.).floor();
            gpui::px(top.round() / scale::get())
        };
        let userpic = div()
            .absolute()
            .left(px(DIALOG_PADDING_X))
            .top(px(DIALOG_PADDING_Y))
            .child(
                self.with_story_ring(self.stories_ui.archived(), false, |size| {
                    div()
                        .size(px(size))
                        .rounded_full()
                        .bg(c(p.history_peer_archive_userpic_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(
                            Icon::ArchiveUserpic,
                            p.history_peer_userpic_fg,
                            window,
                        ))
                        .into_any_element()
                }),
            );
        let mut row = div()
            .id("archive-row")
            .relative()
            .h(px(DIALOG_ROW_HEIGHT))
            .w_full()
            .bg(c(self.list_bg()))
            .hover(|s| s.bg(c(p.dialogs_bg_over)))
            .cursor_pointer()
            .child(userpic)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                    this.open_archive_menu(e.position, ArchiveMenu::Row);
                    cx.notify();
                }),
            )
            .on_click(cx.listener(|this, _, _, cx| this.open_archive(cx)));
        if narrow {
            // Userpics only: the counter on the userpic's corner.
            return row
                .children(badge.map(|b| {
                    div()
                        .absolute()
                        .top(px(DIALOG_PADDING_Y + DIALOG_PHOTO - UNREAD_HEIGHT))
                        .left(gpui::px(
                            lg(DIALOG_PADDING_X) + lg(DIALOG_PHOTO) - badge_width,
                        ))
                        .child(b)
                }))
                .into_any_element();
        }
        let (text, marked) = entry_text(info);
        let first_w = if badge.is_some() {
            badge_width + lg(UNREAD_PADDING)
        } else {
            0.
        };
        // A chat inside has reactions we have not seen (the folder's
        // `BadgesState::reaction`), always muted (`Folder::chatListBadgesState`).
        let heart = info.reactions.then(|| {
            div()
                .absolute()
                .right(gpui::px(lg(DIALOG_PADDING_X) + first_w))
                .top(badge_top)
                .child(icon(
                    Icon::DialogsUnreadReaction,
                    p.dialogs_unread_bg_muted,
                    window,
                ))
        });
        let text_right = lg(DIALOG_PADDING_X)
            + first_w
            + if heart.is_some() {
                crate::icons::icon_width(Icon::DialogsUnreadReaction, window) + lg(UNREAD_PADDING)
            } else {
                0.
            };
        row = row
            .child(
                div()
                    .absolute()
                    .left(px(DIALOG_NAME_LEFT))
                    .right(px(DIALOG_PADDING_X))
                    .top(px(DIALOG_NAME_TOP))
                    .h(text_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.dialogs_name_fg))
                    .child(one_line("Archived chats")),
            )
            .child(
                div()
                    .absolute()
                    .left(px(DIALOG_NAME_LEFT))
                    .right(gpui::px(text_right))
                    .top(px(DIALOG_TEXT_TOP))
                    .h(text_font.line_height())
                    .text_color(c(p.dialogs_text_fg))
                    .child(one_line(text).marked(marked, p.dialogs_archive_fg)),
            )
            .children(badge.map(|b| {
                div()
                    .absolute()
                    .right(px(DIALOG_PADDING_X))
                    .top(badge_top)
                    .child(b)
            }))
            .children(heart);
        row.into_any_element()
    }

    /// The archive or a community shown instead of all chats.
    pub(super) fn sub_list(&self) -> Option<SubList> {
        if self.archive_open {
            Some(SubList::Archive)
        } else {
            self.community_open.map(SubList::Community)
        }
    }

    /// `TopBarWidget::updateUnreadBadge`: the unread messages outside of the archive
    /// (`unreadBadgeIgnoreOne`), grey when all of them are in muted chats.
    pub(super) fn archive_back_badge(&self, cx: &gpui::App) -> Option<(u32, bool)> {
        let state = self.accounts.read(cx).active()?.state;
        let count = state.unread.saturating_sub(state.archive);
        (count > 0).then_some((count, state.unmuted == 0))
    }

    /// The back arrow of a bar (`historyTopBarBack`: lighter under the mouse, with a
    /// ripple) and the counter on it.
    pub(super) fn bar_back(
        &self,
        id: &'static str,
        badge: Option<(u32, bool)>,
        window: &Window,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        let p = self.palette();
        // Centered in the bar's height.
        let y = ((super::TOP_BAR_HEIGHT - crate::icons::style_size(Icon::Back).1) / 2.).floor();
        self.icon_button(
            id,
            Icon::Back,
            (super::BACK_WIDTH, super::TOP_BAR_HEIGHT),
            Some((super::BACK_ICON_LEFT, y)),
            ((6., 6.), 42.),
            (p.box_title_close_fg, p.box_title_close_fg_over),
            window,
            cx,
            on_click,
        )
        .children(badge.map(|(count, muted)| {
            div()
                .absolute()
                .right_0()
                .top(px(super::BACK_UNREAD_TOP))
                .child(self.count_badge(&badge_count(count), muted, window))
        }))
    }

    /// The back arrow over the userpics beside a forum: out of the archive (or the
    /// community), the forum goes with it (`changeOpenedFolder`).
    pub(super) fn leave_sub_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.searching_topic() {
            self.leave_search(window, cx);
        }
        self.search_ui.field = None;
        let forum = self.forum.take();
        self.forum_hiding = None;
        match self.sub_list() {
            Some(SubList::Archive) => self.close_archive(cx),
            Some(SubList::Community(_)) => self.close_community(cx),
            None => {}
        }
        if let Some(slide) = &mut self.archive_slide {
            slide.forum = forum;
        }
        cx.notify();
    }

    /// The top bar of the open archive (`HistoryView::TopBarWidget` with the
    /// folder): the back arrow, "Archived chats", the "⋮" menu.
    pub(super) fn render_archive_bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let font = scale::font(TITLE_FONT);
        let colors = (p.menu_icon_fg, p.menu_icon_fg_over);
        div()
            .flex_none()
            .relative()
            .h(px(super::TOP_BAR_HEIGHT))
            .w_full()
            .flex()
            .bg(c(p.window_bg))
            .child(self.bar_back(
                "archive-back",
                self.archive_back_badge(cx),
                window,
                cx,
                |this, _, cx| this.close_archive(cx),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .pl(gpui::px(title_left(window) - lg(super::BACK_WIDTH)))
                    .flex()
                    .items_center()
                    .opacity(self.stories_ui.archive_title())
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.dialogs_name_fg))
                    .child(one_line("Archived chats")),
            )
            .child(self.icon_button(
                "archive-menu",
                Icon::MenuDots,
                (super::chrome::TOP_BAR_MENU, super::TOP_BAR_HEIGHT),
                Some(super::chrome::TOP_BAR_MENU_ICON),
                (
                    (0., super::chrome::TOP_BAR_RIPPLE_TOP),
                    super::chrome::TOP_BAR_BUTTON,
                ),
                colors,
                window,
                cx,
                |this, window, _| {
                    // Its top right at the button's bottom right.
                    let x = this.dialogs_right(window);
                    let mut top = lg(super::TITLE_HEIGHT);
                    if this.one_column() {
                        top += lg(this.player_bar_height());
                    }
                    let at = gpui::point(
                        gpui::px(x),
                        gpui::px(top + lg(super::TOP_BAR_HEIGHT) - lg(8.)),
                    );
                    this.open_archive_menu(at, ArchiveMenu::TopBar);
                },
            ))
    }

    /// The right edge of the chat list in the window.
    fn dialogs_right(&self, window: &Window) -> f32 {
        self.filters_width() + self.dialogs_width(window)
    }

    /// The archive's menu at `at`.
    pub(super) fn open_archive_menu(&mut self, at: Point<Pixels>, from: ArchiveMenu) {
        let Some(info) = &self.archive else {
            return;
        };
        let in_menu = info.in_menu;
        let mut entries = Vec::new();
        if from == ArchiveMenu::TopBar {
            entries.push(Entry::action(
                "Search",
                Icon::MenuSearch,
                MenuAction::Archive(ArchiveAct::Search),
            ));
        } else {
            entries.push(Entry::action(
                "Open in new window",
                Icon::MenuNewWindow,
                MenuAction::Archive(ArchiveAct::Stub),
            ));
            entries.push(Entry::WideSeparator);
            if !in_menu {
                entries.push(Entry::action(
                    "Collapse",
                    Icon::MenuCollapse,
                    MenuAction::Archive(ArchiveAct::Stub),
                ));
            }
            entries.push(if in_menu {
                Entry::action(
                    "Move to chat list",
                    Icon::MenuFromMainMenu,
                    MenuAction::Archive(ArchiveAct::InMenu(false)),
                )
            } else {
                Entry::action(
                    "Move to main menu",
                    Icon::MenuToMainMenu,
                    MenuAction::Archive(ArchiveAct::InMenu(true)),
                )
            });
            // `MarkAsReadMenu::AddChatListAction`: while something is unread.
            if info.unread > 0 {
                entries.push(Entry::action(
                    "Mark all chats as read",
                    Icon::MenuMarkRead,
                    MenuAction::Archive(ArchiveAct::Stub),
                ));
            }
        }
        entries.push(Entry::WideSeparator);
        entries.push(Entry::action(
            "Archive settings",
            Icon::MenuManage,
            MenuAction::Archive(ArchiveAct::Stub),
        ));
        entries.push(Entry::action(
            "How does it work?",
            Icon::MenuFaq,
            MenuAction::Archive(ArchiveAct::Stub),
        ));
        let menu = PopupMenu::new(entries, true, at);
        let menu = if from == ArchiveMenu::TopBar {
            menu.top_right_origin()
        } else {
            menu.first_separator_origin()
        };
        self.open_popup(menu);
    }

    /// "Move to main menu" / "Move to chat list": the account's setting, the main
    /// menu and layers hidden (`hideSettingsAndLayer`), a toast when it moves there.
    pub(super) fn set_archive_in_menu(&mut self, in_menu: bool) {
        let was = self.archive_row_shown();
        if let Some(info) = &mut self.archive {
            info.in_menu = in_menu;
        }
        // `InnerWidget::refreshWithArchiveSlide`: only when the row is in view.
        let (_, _, offset) = self.scroll_metrics(Area::Dialogs);
        let shown = self.archive_row_shown();
        self.archive_row_slide =
            (was != shown && offset < lg(DIALOG_ROW_HEIGHT)).then_some(RowSlide {
                appears: shown,
                start: None,
            });
        let _ = self.commands.send(Command::ArchiveInMenu(in_menu));
        if in_menu {
            self.show_long_toast(
                "Archive moved to the main menu!\nRight click the archive button to return the Archive to your chat list.",
                TO_MENU_TOAST_MS,
            );
        }
        self.layers.hide_all();
    }

    /// The chat list while the archive's row comes or leaves
    /// (`ArchiveSlide::shift`, `paintBand`).
    pub(super) fn archive_row_slide_view(
        &mut self,
        list: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let covered = self.layers.any();
        let row_shown = self.archive_row_shown();
        let Some(slide) = &mut self.archive_row_slide else {
            return list;
        };
        if slide.start.is_none() && !covered {
            slide.start = Some(Instant::now());
        }
        let t = slide
            .start
            .map_or(0., |s| s.elapsed().as_secs_f32() * 1000. / ROW_SLIDE_MS);
        let appears = slide.appears;
        // Something else changed the list meanwhile.
        if t >= 1. || appears != row_shown {
            self.archive_row_slide = None;
            return list;
        }
        window.request_animation_frame();
        let row = lg(DIALOG_ROW_HEIGHT);
        let p = crate::anim::ease_out_cubic(t);
        // The row's part in view now, and how far the list is from its place.
        let now = if appears { row * p } else { row * (1. - p) };
        let shift = if appears { now - row } else { now };
        let leaving = (!appears).then(|| {
            let (_, _, offset) = self.scroll_metrics(Area::Dialogs);
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(gpui::px(now - row - offset))
                .h(gpui::px(row))
                .child(self.render_archive_row(window, cx))
        });
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(gpui::px(shift))
                    .bottom_0()
                    .child(list),
            )
            .children(leaving)
            .into_any_element()
    }

    /// Opens the archive: its list slides in from the right over the chats.
    pub(super) fn open_archive(&mut self, cx: &mut Context<Self>) {
        if self.archive_open {
            return;
        }
        let (_, _, offset) = self.scroll_metrics(Area::Dialogs);
        self.archive_slide = Some(ArchiveSlide {
            start: Instant::now(),
            opening: true,
            old: self.dialogs.clone(),
            old_offset: offset,
            old_row: self.archive_row_shown(),
            community: None,
            forum: None,
        });
        self.main_list_offset = offset;
        // The open chat stays open (`changeOpenedFolder` leaves the chat alone): its
        // header data is kept aside while the archive's list is shown.
        if let Some(peer) = self.selected
            && let Some(item) = self.dialogs.iter().find(|d| d.peer == peer)
        {
            self.extra_chats.insert(peer, item.clone());
        }
        self.archive_open = true;
        self.dialogs = self
            .folder_lists
            .get(&crate::bridge::ARCHIVE_LIST)
            .cloned()
            .unwrap_or_default();
        self.more_dialogs_requested = 0;
        self.set_scroll(Area::Dialogs, 0.);
        self.layers.hide_all();
        let _ = self.commands.send(Command::OpenArchive);
        cx.notify();
    }

    /// Back to the chats: the archive slides out to the right.
    pub(super) fn close_archive(&mut self, cx: &mut Context<Self>) {
        if !self.archive_open {
            return;
        }
        let (_, _, offset) = self.scroll_metrics(Area::Dialogs);
        self.archive_slide = Some(ArchiveSlide {
            start: Instant::now(),
            opening: false,
            old: self.dialogs.clone(),
            old_offset: offset,
            old_row: false,
            community: None,
            forum: None,
        });
        // An archived chat open stays open: its header data is kept aside.
        if let Some(peer) = self.selected
            && let Some(item) = self.dialogs.iter().find(|d| d.peer == peer)
        {
            self.extra_chats.insert(peer, item.clone());
        }
        self.archive_open = false;
        self.dialogs = self
            .folder_lists
            .get(&self.active_folder)
            .cloned()
            .unwrap_or_default();
        self.more_dialogs_requested = 0;
        let back = self.main_list_offset;
        self.set_scroll(Area::Dialogs, back);
        let _ = self.commands.send(Command::CloseArchive);
        cx.notify();
    }

    /// The list that was shown, as it was: its top bar and the rows in view.
    fn render_list_snapshot(
        &mut self,
        slide: &ArchiveSlide,
        dialogs_width: f32,
        narrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if let Some(forum) = &slide.forum {
            return self.render_strip_snapshot(slide, forum, dialogs_width, window, cx);
        }
        let p = self.palette();
        let header = if slide.opening {
            self.render_dialogs_header(dialogs_width, narrow, window, cx)
        } else if let Some(peer) = slide.community {
            self.render_community_bar(peer, window, cx)
        } else {
            self.render_archive_bar(window, cx)
        };
        let stories = (!narrow && (slide.opening || slide.community.is_none()))
            .then(|| self.render_stories(!slide.opening, dialogs_width, window, cx))
            .flatten();
        let old = self.render_old_rows(
            &slide.old,
            slide.old_row,
            slide.old_offset,
            true,
            window,
            cx,
        );
        let rows = div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden()
            .children(old);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(c(p.dialogs_bg))
            .child(header)
            .child(rows)
            .children(stories)
    }

    /// The userpics and the topics that were beside them.
    fn render_strip_snapshot(
        &mut self,
        slide: &ArchiveSlide,
        forum: &super::threads::ForumView,
        dialogs_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let strip = lg(super::threads::FORUM_STRIP_WIDTH).min(dialogs_width);
        let sub = slide.community.map_or(SubList::Archive, SubList::Community);
        let header = self.render_forum_strip_header(Some(sub), 1., window, cx);
        self.rows_view.set(Some(super::chat_rows::RowsView {
            narrow: true,
            ratio: 1.,
            shown: 1.,
        }));
        let old = self.render_old_rows(&slide.old, false, slide.old_offset, true, window, cx);
        let bg = self.list_bg();
        self.rows_view.set(None);
        let topics = self.render_topics_column(forum, 1., dialogs_width - strip, window, cx);
        let rows = div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden()
            .bg(c(bg))
            .children(old);
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .w(gpui::px(strip))
                    .flex_none()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(rows),
            )
            .child(topics)
    }

    /// The chat list column's content, sliding while the archive opens or closes.
    pub(super) fn archive_slide_view(
        &mut self,
        live: Div,
        dialogs_width: f32,
        narrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let done = self
            .archive_slide
            .as_ref()
            .is_none_or(|s| s.start.elapsed() >= super::SLIDE_DURATION);
        if done {
            self.archive_slide = None;
            return live.into_any_element();
        }
        let Some(slide) = self.archive_slide.take() else {
            return live.into_any_element();
        };
        let snapshot = self.render_list_snapshot(&slide, dialogs_width, narrow, window, cx);
        let (under, over) = if slide.opening {
            (snapshot, live)
        } else {
            (live, snapshot)
        };
        let view = self.column_slide_view(
            under,
            over,
            ColumnSlide {
                start: slide.start,
                to_chat: slide.opening,
            },
            dialogs_width,
            window,
        );
        self.archive_slide = Some(slide);
        view.into_any_element()
    }

    /// The main menu's archive row was clicked: the archive opens, the menu closes.
    pub(super) fn archive_from_main_menu(&mut self, cx: &mut Context<Self>) {
        self.layers.hide_all();
        if self.archive_open {
            return;
        }
        self.open_archive(cx);
    }
}

/// The archive's menu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ArchiveAct {
    /// The archive's menu: "Move to main menu" (`true`) / "Move to chat list".
    InMenu(bool),
    /// The archive menu's other items (a new window, collapsing, marking read, its
    /// settings and the hint box come later).
    Stub,
    /// "Search" of the open archive.
    Search,
}

impl MainView {
    pub(in crate::ui) fn archive_act(
        &mut self,
        act: ArchiveAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            ArchiveAct::InMenu(in_menu) => self.set_archive_in_menu(in_menu),
            ArchiveAct::Search => self.search_in_archive(window, cx),
            // These come later.
            ArchiveAct::Stub => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_arrow_counter() {
        assert_eq!(badge_count(999), "999");
        assert_eq!(badge_count(1_999), "1K");
        assert_eq!(badge_count(25_400_000), "25M");
    }

    #[test]
    fn entry_text_like_tdesktop() {
        let info = ArchiveInfo {
            in_menu: false,
            names: vec![("Ann".into(), false), ("Bob".into(), true)],
            more: 2,
            unread: 1,
            reactions: false,
        };
        let (text, marked) = entry_text(&info);
        assert_eq!(text, "Ann, Bob and 2 more chats");
        assert_eq!(marked, vec![5..8]);
    }
}
