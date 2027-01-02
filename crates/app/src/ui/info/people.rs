//! Lists of people and chats in the profiles: a group's members
//! (`Info::Profile::Members`), groups in common, similar channels.

use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window,
    canvas, div, prelude::FluentBuilder,
};
use tdr_data::describe::PeerKind as ChatKind;
use tdr_data::profile::{MembersOf, Role};
use tdr_data::tdr_storage::PeerKey;

use super::words::{self, Lines, Run};
use super::{Entry, InfoPage, People, Place};
use crate::bridge::DialogItem;
use crate::bridge::profile::MemberItem;
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::present;
use crate::scale::{self, lg, px};
use crate::ui::{MainView, c, text_width};

/// `infoMembersHeader`, `infoMembersIconPosition`, `infoBlockHeaderPosition`.
const HEADER: f32 = 56.;
/// `infoProfileSkip`: over the button, that is a part of the header.
const HEADER_SKIP: f32 = 7.;
const HEADER_ICON: (f32, f32) = (20., 3.);
const HEADER_TITLE: (f32, f32) = (79., 10.);
const HEADER_BUTTON: f32 = 38.;
const HEADER_RIGHT: f32 = 12.;
/// `infoMembersList.item`.
const ROW: f32 = 58.;
const PHOTO: f32 = 42.;
const PHOTO_AT: (f32, f32) = (18., 6.);
const NAME_AT: (f32, f32) = (79., 11.);
const STATUS_TOP: f32 = 31.;
const FONT: f32 = 14.;
const STATUS_FONT: f32 = 13.;
const RIGHT: f32 = 20.;
/// `rightActionMargins`: the skip before a role and what is after it.
const ROLE_SKIP: f32 = 8.;
const ROLE_RIGHT: f32 = 18. + ROLE_SKIP;
/// `memberTagPillPadding`.
const ROLE_PADDING: f32 = 5.;
/// `defaultPeerListItem.photoSize`.
const SIMILAR_PHOTO: f32 = 46.;
/// `similarChannelsLock*`: the fade over the last rows, the room round the button
/// and under the text.
const LOCK_FADE: f32 = 58.;
const LOCK_SKIP: f32 = 12.;
/// `recommended_channels_limit_premium`.
const SIMILAR_PREMIUM: i32 = 100;
/// `infoCommonGroupsListItem`: the row, the photo and its place, the name's.
pub(super) const GROUP_ROW: f32 = 52.;
pub(super) const GROUP_PHOTO: f32 = 40.;
pub(super) const GROUP_PHOTO_AT: (f32, f32) = (16., 6.);
pub(super) const GROUP_NAME_AT: (f32, f32) = (71., 15.);
/// `kEnableSearchMembersAfterCount`.
pub(super) const SEARCH_FROM: i32 = 20;

/// Which rows of `count` are on the screen: their list starts at `top` of the
/// content, `offset` of it is scrolled away.
fn rows_shown(count: usize, row: f32, top: f32, (offset, view): (f32, f32)) -> (usize, usize) {
    let first = ((offset - top) / row).floor().max(0.) as usize;
    let last = ((offset + view - top) / row).ceil().max(0.) as usize;
    (first.saturating_sub(2).min(count), (last + 2).min(count))
}

pub(super) struct RowText {
    pub(super) status: String,
    pub(super) online: bool,
    pub(super) right: Option<RoleTag>,
}

/// A member's role: a pill for the owner and the admins, a plain text for a
/// member with a title (`MemberListRow::TagMode`).
pub(super) struct RoleTag {
    pub(super) text: String,
    pub(super) color: tdr_theme::Color,
    pub(super) pill: bool,
}

impl MainView {
    fn person_text(&self, member: &MemberItem) -> RowText {
        let (item, role) = (&member.item, member.role);
        let status = match item.lastseen {
            // `refreshStatus`: what a bot sees in the group.
            _ if item.kind == tdr_data::describe::PeerKind::Bot => {
                if member.reads || role != Role::Member {
                    "has access to messages".into()
                } else {
                    "has no access to messages".into()
                }
            }
            Some(seen) => present::lastseen_text(seen, chrono::Local::now()),
            None => item.status.clone(),
        };
        let p = self.palette();
        let tag = |text: &str, color, pill| {
            Some(RoleTag {
                text: text.to_string(),
                color,
                pill,
            })
        };
        let rank = member.rank.as_deref();
        let right = match role {
            Role::Creator => tag(rank.unwrap_or("owner"), p.rank_owner_fg, true),
            Role::Admin => tag(rank.unwrap_or("admin"), p.rank_admin_fg, true),
            Role::Member => rank.and_then(|r| tag(r, p.rank_user_fg, false)),
        };
        RowText {
            online: status == "online",
            status,
            right,
        }
    }

    /// `PeerListRow`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn person_row(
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
        // Groups in common have a name alone, in the middle.
        let group = text.status.is_empty() && (list == "chat" || list.starts_with("voter"));
        let (row_h, photo, photo_at, name_at) = if list == "similar" {
            (ROW, SIMILAR_PHOTO, PHOTO_AT, NAME_AT)
        } else if group {
            (GROUP_ROW, GROUP_PHOTO, GROUP_PHOTO_AT, GROUP_NAME_AT)
        } else {
            (ROW, PHOTO, PHOTO_AT, NAME_AT)
        };
        let right_w = text.right.as_ref().map_or(lg(RIGHT), |r| {
            let size = if list.starts_with("voter") {
                FONT
            } else {
                STATUS_FONT
            };
            let line = |l| text_width(window, l, size, FontWeight::NORMAL).ceil();
            let own = r.text.split('\n').map(line).fold(0., f32::max);
            let padding = if r.pill { 2. * lg(ROLE_PADDING) } else { 0. };
            own + padding + lg(ROLE_SKIP) + lg(ROLE_RIGHT)
        });
        let known = item.clone();
        self.hovered_row(id, width, Some(lg(row_h)), cx, move |this, window, cx| {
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
                .left(px(photo_at.0))
                .top(px(photo_at.1))
                .child(self.chat_userpic(photo, item)),
        )
        .child(
            div()
                .absolute()
                .left(px(name_at.0))
                .top(px(name_at.1))
                .w(gpui::px((width - lg(name_at.0) - right_w).max(0.)))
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
                .w(gpui::px((width - lg(NAME_AT.0) - right_w).max(0.)))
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
            // A date over its time.
            let lines: Vec<String> = right.text.split('\n').map(str::to_string).collect();
            let count = lines.len();
            let voter = list.starts_with("voter");
            let small = if voter { font } else { small };
            let line = f32::from(small.line_height()) * count as f32;
            let line = if voter && count > 1 {
                line + lg(2.)
            } else {
                line
            };
            // `memberTagPillPadding`: a pixel less at the top.
            let h = if right.pill { line - lg(1.) } else { line };
            let tint = gpui::Rgba {
                a: 0.15,
                ..c(right.color)
            };
            div()
                .absolute()
                .right(px(ROLE_RIGHT))
                .top(gpui::px(((lg(row_h) - h) / 2.).floor()))
                .h(gpui::px(h))
                .flex()
                .items_center()
                .text_size(small.size)
                .line_height(small.line_height())
                .text_color(c(right.color))
                .when(right.pill, |d| {
                    d.px(px(ROLE_PADDING)).rounded_full().bg(tint)
                })
                .child(div().flex().flex_col().items_end().children(
                    lines.into_iter().enumerate().map(|(i, l)| {
                        // `VoterRow`: the time in the text's color.
                        div()
                            .when(voter && i + 1 == count, |d| {
                                d.text_color(c(p.window_fg)).when(i > 0, |d| d.pt(px(2.)))
                            })
                            .child(l)
                    }),
                ))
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
                let text = self.person_text(member);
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
        let total = people.total.max(people.list.len() as i32);
        let title = present::count_text(total, "member", "members").to_uppercase();
        let ids = match place {
            Place::Layer => (
                "info-members-add",
                "info-members-search",
                "info-members-all",
            ),
            Place::Side => (
                "info-side-members-add",
                "info-side-members-search",
                "info-side-members-all",
            ),
        };
        let add =
            (self.info.views.get(&super::ProfileKey::of(peer))).is_some_and(|v| v.info.add_members);
        let page = InfoPage::Members {
            peer,
            admins: false,
        };
        let searched = page.clone();
        let colors = (p.window_bold_fg, p.window_bold_fg);
        let size = (HEADER_BUTTON, HEADER_BUTTON);
        // The buttons take their clicks from the header.
        let buttons = div()
            .absolute()
            .right(px(HEADER_RIGHT))
            .top_0()
            .flex()
            .when(add, |d| {
                d.child(self.icon_button(
                    ids.0,
                    Icon::InfoAddMember,
                    size,
                    None,
                    ((0., 0.), HEADER_BUTTON),
                    colors,
                    window,
                    cx,
                    |this, _, cx| {
                        cx.stop_propagation();
                        this.show_toast("Adding members is not available yet.", None);
                    },
                ))
            })
            .when(total >= SEARCH_FROM, |d| {
                d.child(self.icon_button(
                    ids.1,
                    Icon::InfoSearch,
                    size,
                    None,
                    ((0., 0.), HEADER_BUTTON),
                    colors,
                    window,
                    cx,
                    move |this, window, cx| {
                        cx.stop_propagation();
                        this.push_page(place, searched.clone(), cx);
                        this.open_info_search(place, window, cx);
                    },
                ))
            });
        let header = self
            .hovered_row(
                ids.2.into(),
                width,
                Some(lg(HEADER_BUTTON)),
                cx,
                move |this, _, cx| {
                    this.push_page(place, page.clone(), cx);
                },
            )
            .child(
                div()
                    .absolute()
                    .left(px(HEADER_ICON.0))
                    .top(px(HEADER_ICON.1))
                    .child(icon(Icon::InfoMembers, p.window_bold_fg, window)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(HEADER_TITLE.0))
                    .top(px(HEADER_TITLE.1))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_bold_fg))
                    .child(title),
            )
            .child(buttons);
        Some(
            div()
                .flex()
                .flex_col()
                .pt(px(HEADER_SKIP))
                .child(
                    div()
                        .flex_none()
                        .h(px(HEADER))
                        .pt(px(HEADER_SKIP))
                        .child(header),
                )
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
    #[allow(clippy::too_many_arguments)]
    pub(super) fn chats_page(
        &self,
        place: Place,
        list: &'static str,
        chats: Option<&[DialogItem]>,
        width: f32,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let page = div().w(gpui::px(width)).flex().flex_col().py(px(2.));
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
                status: if list == "similar" {
                    chat.status.clone()
                } else {
                    String::new()
                },
                online: false,
                right: None,
            };
            self.person_row(place, list, chat, text, width, window, cx)
        }))
    }

    /// `Info::SimilarPeers`: without Premium only some of them, and how to see more.
    pub(super) fn similar_page(
        &self,
        place: Place,
        peer: PeerKey,
        width: f32,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (list, total) = (self.info.similar.get(&peer)).map_or((None, 0), |s| (Some(&s.0), s.1));
        let shown = list.map_or(0, |l| l.len() as i32);
        let chats = list.map(Vec::as_slice);
        let page = self.chats_page(place, "similar", chats, width, height, window, cx);
        if shown == 0 || total <= shown || self.have_premium(cx) {
            return page;
        }
        let p = self.palette();
        let channels = list.is_some_and(|l| l.iter().all(|d| d.kind == ChatKind::Channel));
        let (button, what) = if channels {
            ("Show more channels", "similar channels.")
        } else {
            ("Show more bots", "similar bots.")
        };
        let about = [
            Run::new("Subscribe to "),
            self.word_link("Telegram Premium", cx, |this, _, _| this.show_premium())
                .bold(),
            Run::new(" to unlock up to "),
            Run::new(SIMILAR_PREMIUM.to_string()).bold(),
            Run::new(format!(" {what}")),
        ];
        let lines = Lines {
            size: 13.,
            height: 18.,
            room: width - 2. * lg(LOCK_SKIP),
            centered: true,
            similar: true,
        };
        let bg = c(p.window_bg);
        let clear = gpui::Rgba { a: 0., ..bg };
        let lock = div()
            .relative()
            .mt(px(-LOCK_FADE))
            .flex()
            .flex_col()
            .child(div().h(px(LOCK_FADE)).bg(gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(clear, 0.),
                gpui::linear_color_stop(bg, 1.),
            )))
            .child(
                div()
                    .bg(bg)
                    .child(self.box_wide_button(
                        "similar-more",
                        button,
                        Some(Icon::PremiumLock),
                        (width, (LOCK_SKIP, LOCK_SKIP, LOCK_SKIP)),
                        window,
                        cx,
                        |this, _, _| this.show_premium(),
                    ))
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .pb(px(LOCK_SKIP))
                            .text_color(c(p.window_sub_text_fg))
                            .child(words::text("similar-about", &about, lines, window)),
                    ),
            );
        page.pb(gpui::px(0.)).child(lock)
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
