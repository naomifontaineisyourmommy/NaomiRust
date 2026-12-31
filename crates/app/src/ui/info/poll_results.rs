//! "Poll results" (`info_polls_results_inner_widget.cpp`): who chose each answer.

use chrono::Datelike;
use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use tdr_data::tdr_storage::PeerKey;

use super::people::{self, RoleTag, RowText};
use super::{InfoPage, Place};
use crate::bridge::DialogItem;
use crate::bridge::profile::Request;
use crate::scale::{self, lg, px};
use crate::ui::layers::Special;
use crate::ui::media::wrap;
use crate::ui::skeleton::RowShape;
use crate::ui::{MainView, c, present, text_width};

const FONT: f32 = 13.;
const TITLE_FONT: f32 = 16.;
/// `pollResultsHeaderPadding`, `boxLittleSkip`.
const HEADER: [f32; 4] = [22., 22., 22., 8.];
const LITTLE_SKIP: f32 = 10.;
const MORE_HEIGHT: f32 = 40.;
const MORE_LEFT: f32 = 71.;
/// The rows drawn before the first answer comes.
const FIRST_PAGE: i32 = 15;

/// Of a message's poll, those who chose an answer.
pub(in crate::ui) type VotersId = (PeerKey, i32, Vec<u8>);

#[derive(Default)]
pub(in crate::ui) struct Voters {
    pub(super) list: Vec<(DialogItem, i32)>,
    pub(super) total: i32,
    pub(super) next: Option<String>,
    pub(super) loading: bool,
}

impl MainView {
    /// From a message, or from the profile the poll is in.
    pub(in crate::ui) fn show_poll_page(&mut self, page: InfoPage, cx: &mut Context<Self>) {
        let side = |this: &Self| {
            this.info.side_shown
                && matches!(
                    this.info.top(Place::Side).map(|e| &e.page),
                    Some(InfoPage::Media(..))
                )
        };
        if self.layers.special() != Some(Special::Profile) && side(self) {
            self.push_page(Place::Side, page, cx);
        } else {
            self.show_info(page, cx);
        }
    }

    /// The rows of a poll in the profile's lists.
    pub(in crate::ui) fn info_poll_resized(&mut self, poll: i64) {
        for place in [Place::Layer, Place::Side] {
            if let Some(polls) = &self.info.stack(place).polls {
                polls.resized(poll);
            }
        }
    }

    pub(super) fn ask_voters(&mut self, id: VotersId) {
        let voters = self.info.voters.entry(id.clone()).or_default();
        if voters.loading {
            return;
        }
        voters.loading = true;
        let offset = voters.next.clone();
        let (peer, message, option) = id;
        self.send_profile(Request::Voters {
            peer,
            id: message,
            option,
            offset,
        });
    }

    /// The page is opened: the first voters of every answer.
    pub(super) fn poll_results_opened(&mut self, peer: PeerKey, id: i32, poll: i64) {
        let answers = (self.poll_now(poll).into_iter()).flat_map(|p| &p.answers);
        let options: Vec<Vec<u8>> = (answers.filter(|a| a.voters > 0))
            .map(|a| a.option.clone())
            .collect();
        for option in options {
            let key = (peer, id, option);
            if !self.info.voters.contains_key(&key) {
                self.ask_voters(key);
            }
        }
    }

    pub(super) fn poll_results_page(
        &self,
        place: Place,
        (peer, id, poll): (PeerKey, i32, i64),
        (width, view): (f32, f32),
        since: std::time::Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        let page = div()
            .w(gpui::px(width))
            // The layer is as high as its content.
            .when(place == Place::Side, |d| d.min_h(gpui::px(view)))
            .flex()
            .flex_col();
        let Some(poll) = self.poll_now(poll) else {
            return page;
        };
        let words = |n: i32| {
            let (one, many) = if poll.quiz {
                ("answer", "answers")
            } else {
                ("vote", "votes")
            };
            let what = if n == 1 { one } else { many };
            format!("{} {what}", present::count_decimal(n))
        };
        let title = scale::font(TITLE_FONT);
        let font = scale::font(FONT);
        let room = width - 2. * lg(HEADER[0]);
        let bold = FontWeight::SEMIBOLD;
        let question = wrap(window, &poll.question, TITLE_FONT, bold, room, 20);
        let head = div()
            .px(px(HEADER[0]))
            .pb(px(LITTLE_SKIP))
            .children(question.into_iter().map(|line| {
                div()
                    .text_size(title.size)
                    .line_height(title.line_height())
                    .font_weight(bold)
                    .text_color(c(p.window_bold_fg))
                    .child(line)
            }))
            .child(
                div()
                    .pt(px(LITTLE_SKIP / 2.))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .child(words(poll.total_voters)),
            );
        let sections = (poll.answers.iter().enumerate())
            .filter(|(_, a)| a.voters > 0)
            .map(|(i, answer)| {
                let key = (peer, id, answer.option.clone());
                let voters = self.info.voters.get(&key);
                let percent = i64::from(answer.voters) * 100 / i64::from(poll.total_voters.max(1));
                let count = words(voters.map_or(answer.voters, |v| v.total.max(answer.voters)));
                let count_w = text_width(window, &count, FONT, FontWeight::NORMAL).ceil() + 1.;
                let text = format!("{} \u{2014} {percent}%", answer.text);
                let text_w = room - count_w - lg(16.);
                let lines = wrap(window, &text, FONT, FontWeight::NORMAL, text_w, 20);
                let header = div()
                    .flex()
                    .justify_between()
                    .pl(px(HEADER[0]))
                    .pt(px(HEADER[1]))
                    .pr(px(HEADER[2]))
                    .pb(px(HEADER[3]))
                    .bg(c(p.box_divider_bg))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .child(div().children(lines.into_iter().map(|l| div().child(l))))
                    .child(div().flex_none().w(gpui::px(count_w)).child(count));
                let empty = Vec::new();
                let list = voters.map_or(&empty, |v| &v.list);
                let waits = voters.is_none_or(|v| v.loading);
                let rows: Vec<AnyElement> = if list.is_empty() && waits {
                    let shape = RowShape {
                        height: people::GROUP_ROW,
                        photo: (
                            people::GROUP_PHOTO_AT.0,
                            people::GROUP_PHOTO_AT.1,
                            people::GROUP_PHOTO,
                        ),
                        text_left: people::GROUP_NAME_AT.0,
                        name_top: 13.,
                        text_top: 30.,
                    };
                    let h = answer.voters.min(FIRST_PAGE) as f32 * lg(people::GROUP_ROW);
                    let rows = self.skeleton_rows(&shape, width, h, since, window);
                    vec![
                        div()
                            .h(gpui::px(h))
                            .overflow_hidden()
                            .child(rows)
                            .into_any_element(),
                    ]
                } else {
                    (list.iter())
                        .map(|(item, date)| {
                            let when = vote_time(*date);
                            let text = RowText {
                                status: String::new(),
                                online: false,
                                right: Some(RoleTag {
                                    text: when,
                                    color: p.window_sub_text_fg,
                                    pill: false,
                                }),
                            };
                            let list = format!("voter-{i}");
                            self.person_row(place, &list, item, text, width, window, cx)
                        })
                        .collect()
                };
                let left = voters.map_or(0, |v| v.total - v.list.len() as i32);
                let more = (left > 0 && voters.is_some_and(|v| v.next.is_some())).then(|| {
                    let id = format!("poll-more-{}-{i}", place == Place::Side);
                    div()
                        .id(gpui::SharedString::from(id))
                        .h(px(MORE_HEIGHT))
                        .pl(px(MORE_LEFT))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(c(p.window_bg_over)))
                        .text_size(font.size)
                        .font_weight(bold)
                        .text_color(c(p.light_button_fg))
                        .child(format!("SHOW MORE ({})", present::count_decimal(left)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.ask_voters(key.clone());
                            cx.notify();
                        }))
                });
                div()
                    .flex_none()
                    .child(header)
                    .child(div().py(px(LITTLE_SKIP)).children(rows).children(more))
            });
        let sections: Vec<Div> = sections.collect();
        page.child(head).children(sections)
    }
}

/// The time, and the day when it was not today (`VoterRow::computeTexts`).
fn vote_time(date: i32) -> String {
    if date <= 0 {
        return String::new();
    }
    let (day, time) = present::short_date_and_time(date);
    let today = chrono::Local::now().date_naive();
    let of = present::day_of(date);
    // `langDayOfMonthShort`.
    let day = of.map_or(day, |d| {
        if d.year() == today.year() {
            d.format("%b %-d").to_string()
        } else {
            d.format("%b %-d, %Y").to_string()
        }
    });
    if of == Some(today) {
        time
    } else if of.is_some() && of == today.pred_opt() {
        format!("yesterday\n{time}")
    } else {
        format!("{day}\n{time}")
    }
}
