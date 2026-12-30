//! Lists of people and chats in the profiles: a group's members
//! (`Info::Profile::Members`), groups in common, similar channels.

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Window, canvas, div,
};
use tdr_data::profile::{MembersOf, Role};
use tdr_data::tdr_storage::{PeerKey, PeerKind};

use super::{Entry, InfoPage, People, Place};
use crate::bridge::DialogItem;
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::present;
use crate::scale::{self, lg, px};
use crate::ui::{MainView, c, text_width};

/// `infoMembersHeader`, `infoMembersIconPosition`, `infoBlockHeaderPosition`.
const HEADER: f32 = 56.;
const HEADER_ICON: (f32, f32) = (20., 10.);
const HEADER_TITLE: (f32, f32) = (79., 17.);
const HEADER_BUTTON: f32 = 38.;
const HEADER_RIGHT: f32 = 12.;
/// `infoMembersList.item`.
const ROW: f32 = 54.;
const PHOTO: f32 = 42.;
const PHOTO_AT: (f32, f32) = (18., 6.);
const NAME_AT: (f32, f32) = (79., 9.);
const STATUS_TOP: f32 = 29.;
const FONT: f32 = 14.;
const STATUS_FONT: f32 = 13.;
const RIGHT: f32 = 20.;

/// Which rows of `count` are on the screen: their list starts at `top` of the
/// content, `offset` of it is scrolled away.
fn rows_shown(count: usize, row: f32, top: f32, (offset, view): (f32, f32)) -> (usize, usize) {
    let first = ((offset - top) / row).floor().max(0.) as usize;
    let last = ((offset + view - top) / row).ceil().max(0.) as usize;
    (first.saturating_sub(2).min(count), (last + 2).min(count))
}

struct RowText {
    status: String,
    online: bool,
    right: Option<String>,
}

impl MainView {
    fn person_text(&self, item: &DialogItem, role: Role, rank: Option<&str>) -> RowText {
        let status = match item.lastseen {
            Some(seen) => present::lastseen_text(seen, chrono::Local::now()),
            None if item.kind == tdr_data::describe::PeerKind::Bot => "bot".into(),
            None => item.status.clone(),
        };
        let right = match (rank, role) {
            (Some(rank), _) => Some(rank.to_string()),
            (None, Role::Creator) => Some("owner".into()),
            (None, Role::Admin) => Some("admin".into()),
            (None, Role::Member) => None,
        };
        RowText {
            online: status == "online",
            status,
            right,
        }
    }

    /// `PeerListRow`.
    #[allow(clippy::too_many_arguments)]
    fn person_row(
        &self,
        place: Place,
        list: &str,
        item: &DialogItem,
        text: RowText,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let id: SharedString = format!(
            "info-{list}-{}-{:?}-{}",
            place == Place::Side,
            item.peer.kind,
            item.peer.id
        )
        .into();
        let peer = item.peer;
        let font = scale::font(FONT);
        let small = scale::font(STATUS_FONT);
        let right_w = text.right.as_ref().map_or(0., |r| {
            text_width(window, r, STATUS_FONT, FontWeight::NORMAL).ceil() + lg(8.)
        });
        let known = item.clone();
        self.hovered_row(id, width, Some(lg(ROW)), cx, move |this, window, cx| {
            this.know_chat(&known);
            use tdr_data::describe::PeerKind as Kind;
            if matches!(known.kind, Kind::User | Kind::Bot) {
                this.push_page(place, InfoPage::Profile(super::ProfileKey::of(peer)), cx);
            } else {
                this.open_from_info(peer, None, window, cx);
            }
        })
        .child(
            div()
                .absolute()
                .left(px(PHOTO_AT.0))
                .top(px(PHOTO_AT.1))
                .child(self.chat_userpic(PHOTO, item)),
        )
        .child(
            div()
                .absolute()
                .left(px(NAME_AT.0))
                .top(px(NAME_AT.1))
                .w(gpui::px(
                    (width - lg(NAME_AT.0) - lg(RIGHT) - right_w).max(0.),
                ))
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(p.contacts_name_fg))
                .child(self.name_sized(
                    (&item.name, item.badge, item.verification),
                    FONT,
                    false,
                    2.,
                    window,
                )),
        )
        .child(
            div()
                .absolute()
                .left(px(NAME_AT.0))
                .right(px(RIGHT))
                .top(px(STATUS_TOP))
                .text_size(small.size)
                .line_height(small.line_height())
                .text_color(c(if text.online {
                    p.contacts_status_fg_online
                } else {
                    p.contacts_status_fg
                }))
                .child(one_line(text.status)),
        )
        .children(text.right.map(|right| {
            div()
                .absolute()
                .right(px(RIGHT))
                .top(px(NAME_AT.1))
                .text_size(small.size)
                .line_height(font.line_height())
                .text_color(c(p.window_sub_text_fg))
                .child(right)
        }))
        .into_any_element()
    }

    /// The members themselves, only those on the screen drawn.
    #[allow(clippy::too_many_arguments)]
    fn people_rows(
        &self,
        place: Place,
        entry: &Entry,
        people: &People,
        width: f32,
        viewport: (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let row = lg(ROW);
        let count = people.list.len();
        let (first, last) = rows_shown(count, row, entry.list_top.get(), viewport);
        let rows: Vec<_> = (people.list[first..last].iter().enumerate())
            .map(|(i, member)| {
                let text = self.person_text(&member.item, member.role, member.rank.as_deref());
                div()
                    .absolute()
                    .left_0()
                    .top(gpui::px((first + i) as f32 * row))
                    .child(self.person_row(place, "member", &member.item, text, width, window, cx))
            })
            .collect();
        // Where the list is in the content: known a frame later.
        let (top, scroll) = (entry.list_top.clone(), entry.scroll.clone());
        let view = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, _, cx| {
                let at = f32::from(bounds.origin.y)
                    - f32::from(scroll.bounds().origin.y)
                    - f32::from(scroll.offset().y);
                if (top.replace(at) - at).abs() > 1. {
                    cx.defer(move |cx| {
                        let _ = view.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div()
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .h(gpui::px(count as f32 * row))
            .children(rows)
            .child(measure)
    }

    /// Under a group's profile: "N MEMBERS" with its buttons, then the list.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn members_block(
        &self,
        place: Place,
        entry: &Entry,
        peer: PeerKey,
        width: f32,
        viewport: (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let people = self.info.people.get(&(peer, MembersOf::Recent))?;
        if people.list.is_empty() {
            return None;
        }
        let p = self.palette();
        let font = scale::font(FONT);
        let id = match place {
            Place::Layer => "info-members-search",
            Place::Side => "info-side-members-search",
        };
        let search = (peer.kind == PeerKind::Channel).then(|| {
            div()
                .absolute()
                .right(px(HEADER_RIGHT))
                .top(gpui::px(((lg(HEADER) - lg(HEADER_BUTTON)) / 2.).floor()))
                .child(self.icon_button(
                    id,
                    Icon::InfoSearch,
                    (HEADER_BUTTON, HEADER_BUTTON),
                    None,
                    ((0., 0.), HEADER_BUTTON),
                    (p.window_bold_fg, p.window_bold_fg),
                    window,
                    cx,
                    move |this, window, cx| {
                        let page = InfoPage::Members {
                            peer,
                            admins: false,
                        };
                        this.push_page(place, page, cx);
                        this.open_info_search(place, window, cx);
                    },
                ))
        });
        let total = people.total.max(people.list.len() as i32);
        let title = present::count_text(total, "member", "members").to_uppercase();
        let header = div()
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .h(px(HEADER))
            .child(
                div()
                    .absolute()
                    .left(px(HEADER_ICON.0))
                    .top(px(HEADER_ICON.1))
                    .child(icon(Icon::InfoMembers, p.window_bold_fg, window)),
            )
            .child(
                div()
                    .id("info-members-title")
                    .absolute()
                    .left(px(HEADER_TITLE.0))
                    .top(px(HEADER_TITLE.1))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_bold_fg))
                    .child(title),
            )
            .children(search);
        Some(
            div()
                .flex()
                .flex_col()
                .child(header)
                .child(self.people_rows(place, entry, people, width, viewport, window, cx))
                .child(div().flex_none().h(px(8.))),
        )
    }

    /// The page of members, subscribers or admins.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn members_page(
        &self,
        place: Place,
        entry: &Entry,
        peer: PeerKey,
        admins: bool,
        width: f32,
        viewport: (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let of = if admins {
            MembersOf::Admins
        } else if entry.query.is_empty() {
            MembersOf::Recent
        } else {
            MembersOf::Query(entry.query.clone())
        };
        let page = div().w(gpui::px(width)).flex().flex_col().pt(px(8.));
        match self.info.people.get(&(peer, of)) {
            Some(people) if !people.list.is_empty() => page
                .child(self.people_rows(place, entry, people, width, viewport, window, cx))
                .child(div().flex_none().h(px(8.))),
            Some(people) if !people.loading => page
                .h(gpui::px(viewport.1))
                .child(self.empty_text("No members found")),
            _ => page.h(gpui::px(viewport.1)),
        }
    }

    /// Groups in common, similar channels.
    pub(super) fn chats_page(
        &self,
        place: Place,
        chats: Option<&[DialogItem]>,
        width: f32,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let page = div().w(gpui::px(width)).flex().flex_col().py(px(8.));
        let Some(chats) = chats else {
            return page.h(gpui::px(height));
        };
        if chats.is_empty() {
            return page
                .h(gpui::px(height))
                .child(self.empty_text("Nothing here yet"));
        }
        page.children(chats.iter().map(|chat| {
            let text = RowText {
                status: chat.status.clone(),
                online: false,
                right: None,
            };
            self.person_row(place, "chat", chat, text, width, window, cx)
        }))
    }

    fn empty_text(&self, text: &'static str) -> Div {
        let font = scale::font(FONT);
        div()
            .w_full()
            .pt(px(60.))
            .flex()
            .justify_center()
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(self.palette().window_sub_text_fg))
            .child(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_rows_on_the_screen() {
        // The list starts under the screen.
        assert_eq!(rows_shown(100, 50., 900., (0., 500.)), (0, 2));
        assert_eq!(rows_shown(100, 50., 100., (0., 500.)), (0, 10));
        assert_eq!(rows_shown(100, 50., 100., (1100., 500.)), (18, 32));
        assert_eq!(rows_shown(3, 50., 0., (9000., 500.)), (3, 3));
    }
}
