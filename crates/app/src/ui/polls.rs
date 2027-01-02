//! Polls in messages (`history_view_poll.cpp`): drawn, voted in, their answers as they
//! change, an answer of ours, the explanation of a quiz and the fireworks.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnyElement, AppContext as _, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, canvas,
    div, prelude::FluentBuilder,
};
use resvg::tiny_skia;
use tdr_data::media::{PollAnswerView, PollView};
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;

use super::info::InfoPage;
use super::layers::LayerBox;
use super::media::{format_duration, wrap};
use super::{MainView, c, present, text_width};
use crate::anim::{self, Simple};
use crate::bridge::Command;
use crate::bridge::polls::{Answer, Request};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::popup_menu::{Entry, MenuAction};
use crate::scale::{self, lg, px};
use crate::text_input::{Submit, TextInput};

/// `msgPadding`.
const PAD: [f32; 4] = [11., 8., 11., 8.];
const FONT: f32 = 13.;
const LINES: usize = 20;
/// `historyPoll*` of `boxes/polls.style`.
const QUESTION_TOP: f32 = 7.;
const MEDIA_SKIP: f32 = 10.;
const SUBTITLE_SKIP: f32 = 4.;
const ANSWERS_SKIP: f32 = 2.;
const ANSWER_LEFT: f32 = 32.;
const ANSWER_PADDING: f32 = 10.;
const ANSWER_PADDING_MEDIA: f32 = 6.;
const ANSWER_MEDIA: f32 = 40.;
const ANSWER_MEDIA_SKIP: f32 = 8.;
const ANSWER_MEDIA_RADIUS: f32 = 4.;
const PERCENT_SKIP: f32 = 5.;
const FILLING_MIN: f32 = 4.;
const FILLING_HEIGHT: f32 = 4.;
const FILLING_TOP: f32 = 6.;
const FILLING_RIGHT: f32 = 4.;
const FILLING_RADIUS: f32 = 2.;
const FILLING_BG_OPACITY: f32 = 0.15;
const CHOICE: f32 = 12.;
const RADIO: f32 = 18.;
const RADIO_THICKNESS: f32 = 2.;
const RADIO_OPACITY: f32 = 0.7;
const CHECKBOX_RADIUS: f32 = 3.;
const DURATION: f32 = 300.;
const CHECK_MS: f32 = 150.;
const RIPPLE_OPACITY: f32 = 0.3;
const VOTERS_SKIP: f32 = 4.;
const VOTER: f32 = 18.;
const VOTER_STEP: f32 = 13.;
const VOTERS: usize = 3;
const ANSWER_VOTER: f32 = 16.;
const ANSWER_VOTER_STEP: f32 = 11.;
const TOTAL_SKIP: f32 = 5.;
const BUTTON_SKIP: f32 = 15.;
const BUTTON_TOP: f32 = 4.;
const EXPLANATION_SKIP: f32 = 8.;
const EXPLANATION_TITLE_SKIP: f32 = 4.;
const EXPLANATION_CLOSE: f32 = 20.;
/// `historyPagePreview.padding`.
const PAGE_PADDING: [f32; 4] = [10., 5., 7., 7.];
/// `kRollDuration`, the segments and amplitudes of a wrong answer.
const ROLL_MS: f32 = 400.;
/// `pollOptionsLimit`.
const MAX_ANSWERS: usize = 32;
/// How often a poll on the screen is asked about.
const REFRESH_SECS: u64 = 30;

/// Who may not vote (`PollData::VoteRestriction`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Restriction {
    Subscribers,
    TooRecent,
    Countries,
}

/// `ParseVoteRestrictionError`.
fn restriction_of(error: &str) -> Option<Restriction> {
    const RECENT: [&str; 2] = ["TOO_RECENT", "JOINED_TOO_RECENTLY"];
    const SUBSCRIBERS: [&str; 2] = ["SUBSCRIBER", "POLL_MEMBER_RESTRICTED"];
    const COUNTRIES: [&str; 2] = ["COUNTRIES_ISO2", "COUNTRY_RESTRICTED"];
    let any = |list: &[&str]| list.iter().any(|t| error.contains(t));
    if any(&RECENT) {
        Some(Restriction::TooRecent)
    } else if any(&SUBSCRIBERS) {
        Some(Restriction::Subscribers)
    } else if any(&COUNTRIES) {
        Some(Restriction::Countries)
    } else {
        None
    }
}

/// How an answer is drawn: its percent, the filled part, how visible they are.
type Shown = (f32, f32, f32);

struct Fly {
    from: Vec<Shown>,
    to: Vec<Shown>,
    start: Instant,
}

#[derive(Default)]
pub(super) struct PollsUi {
    /// Newer than what is in the messages.
    now: HashMap<i64, PollView>,
    /// Chosen and not sent yet, where several may be.
    selected: HashMap<i64, HashSet<Vec<u8>>>,
    checks: HashMap<(i64, Vec<u8>), Simple>,
    sending: HashMap<i64, (Vec<Vec<u8>>, Instant)>,
    restricted: HashMap<i64, Restriction>,
    /// The author looks at the results before voting.
    author: HashSet<i64>,
    /// Quizzes with their explanation shown.
    explained: HashSet<i64>,
    /// A vote of this window: the quiz's answer is celebrated.
    voted_here: HashSet<i64>,
    fireworks: HashMap<i64, Rc<RefCell<Fireworks>>>,
    wrong: HashMap<i64, Instant>,
    flies: RefCell<HashMap<i64, Fly>>,
    asked: HashMap<i64, Instant>,
    /// Voters asked about by their ids.
    known: RefCell<HashSet<PeerKey>>,
    /// The box of an answer of ours, or of closing the poll.
    pub(super) at: Option<(PeerKey, i32, i64)>,
    field: Option<Entity<TextInput>>,
}

/// A poll of a message with what decides how it is drawn.
#[derive(Clone, Debug)]
pub(super) struct PollPlan {
    pub(super) poll: Rc<PollView>,
    show_votes: bool,
    can_vote: bool,
    restricted: bool,
    /// Ours, open, without our vote.
    waits: bool,
    admin: bool,
    has_selected: bool,
    explained: bool,
    can_add: bool,
    /// The room of the time at the bubble's corner (`skipBlockWidth`), when the poll
    /// is at its bottom.
    pub(super) info: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Passive,
    /// "Vote", a link when something is chosen.
    Vote(bool),
    View,
    AdminVotes,
    AdminBack,
}

#[derive(Debug)]
struct Footer {
    kind: Kind,
    text: String,
    timer: Option<String>,
    /// The timer has its own line.
    separate: bool,
    text_y: f32,
    height: f32,
}

struct Row {
    top: f32,
    height: f32,
    text_top: f32,
    lines: Vec<String>,
    /// The votes go under the text.
    below: bool,
    media_top: f32,
}

struct Layout {
    media: f32,
    explanation: Option<(f32, f32, Vec<String>)>,
    question_top: f32,
    question: Vec<String>,
    subtitle: f32,
    rows: Vec<Row>,
    add: Option<f32>,
    footer_top: f32,
    footer: Footer,
    height: f32,
}

fn line_height() -> f32 {
    scale::font(FONT).height
}

fn votes_text(poll: &PollView, n: i32, full: bool) -> String {
    let (none, one, many) = if poll.quiz {
        ("No answers", "answer", "answers")
    } else {
        ("No votes", "vote", "votes")
    };
    match n {
        0 => none.into(),
        1 => format!("1 {one}"),
        n if full => format!("{} {many}", present::count_decimal(n)),
        n => format!("{} {many}", present::count_short(n)),
    }
}

/// `closeTimerText`.
fn timer_text(poll: &PollView, now: i64) -> Option<String> {
    let left = i64::from(poll.close_date.filter(|d| *d > 0 && !poll.closed)?) - now;
    if left <= 0 {
        return None;
    }
    let what = if poll.hide_results && !poll.creator {
        "results in"
    } else {
        "ends in"
    };
    let days = left / 86_400;
    Some(match days {
        0 => format!("{what} {}", format_duration(left)),
        1 => format!("{what} 1 day"),
        n => format!("{what} {n} days"),
    })
}

impl PollPlan {
    /// `showVotersCount`.
    fn shows_count(&self) -> bool {
        let poll = &self.poll;
        if self.restricted {
            return true;
        }
        if poll.voted && !self.show_votes {
            return !poll.public;
        }
        if self.show_votes {
            poll.total_voters == 0 || !poll.public
        } else {
            !poll.multiple
        }
    }

    fn can_send(&self) -> bool {
        self.can_vote && self.has_selected
    }

    fn compact(&self) -> bool {
        let author = self.waits && !self.can_send() && self.poll.total_voters > 0;
        !(self.poll.public || self.poll.multiple) && !author
    }

    /// `Poll::Footer::computeLayout`.
    fn footer(&self, inner: f32, window: &Window) -> Footer {
        let poll = &self.poll;
        let compact = self.compact();
        let timer = timer_text(poll, present::server_now());
        let line = line_height();
        let votes = votes_text(poll, poll.total_voters, false);
        let width = |t: &str, bold: FontWeight| text_width(window, t, FONT, bold).ceil();
        let overlaps = |w: f32| self.info > 0. && (inner + w) / 2. > inner - self.info;
        let kind = if compact {
            Kind::Passive
        } else if self.waits && !self.admin && !self.can_send() {
            if poll.total_voters > 0 {
                Kind::AdminVotes
            } else {
                Kind::Passive
            }
        } else if self.admin && self.waits {
            Kind::AdminBack
        } else if self.shows_count() {
            Kind::Passive
        } else if self.show_votes || (poll.voted && poll.public) {
            Kind::View
        } else {
            Kind::Vote(self.can_send())
        };
        let mut text = match kind {
            Kind::Passive => votes,
            Kind::Vote(_) => "Vote".into(),
            Kind::View => format!("View Votes ({})", present::count_decimal(poll.total_voters)),
            Kind::AdminVotes => {
                let n = poll.total_voters;
                let what = if n == 1 { "vote" } else { "votes" };
                format!("{} {what} \u{203a}", present::count_decimal(n))
            }
            Kind::AdminBack => "\u{2039} Vote".into(),
        };
        let mut separate = false;
        let mut shown_timer = None;
        if let Some(timer) = timer {
            match kind {
                Kind::Passive => {
                    let full = format!("{text} \u{b7} {timer}");
                    let w = width(&full, FontWeight::NORMAL);
                    separate = (poll.voted && !self.show_votes) || w > inner || overlaps(w);
                    if separate {
                        shown_timer = Some(timer);
                    } else {
                        text = full;
                    }
                }
                Kind::Vote(_) | Kind::View => {
                    separate = true;
                    shown_timer = Some(timer);
                }
                _ => {}
            }
        }
        let top = if self.can_add { 0. } else { lg(TOTAL_SKIP) };
        let last = match &shown_timer {
            Some(timer) => width(timer, FontWeight::NORMAL),
            None if kind == Kind::Passive => width(&text, FontWeight::NORMAL),
            None => width(&text, FontWeight::SEMIBOLD),
        };
        let info = if overlaps(last) { line } else { 0. };
        Footer {
            kind,
            text,
            timer: shown_timer,
            separate,
            text_y: if compact {
                lg(PAD[3])
            } else {
                top + lg(PAD[3]) + lg(BUTTON_TOP)
            },
            height: top
                + if compact { 0. } else { lg(BUTTON_SKIP) }
                + line * if separate { 2. } else { 1. }
                + info
                + lg(PAD[3]),
        }
    }

    fn has_media(&self) -> bool {
        (self.poll.answers.iter()).any(|a| a.photo.is_some() || a.document.is_some())
    }

    /// The width the poll would like (`countOptimalSize`).
    pub(super) fn width(&self, window: &Window) -> f32 {
        let pads = lg(PAD[0]) + lg(PAD[2]);
        let poll = &self.poll;
        let media = if self.has_media() {
            lg(ANSWER_MEDIA + ANSWER_MEDIA_SKIP)
        } else {
            0.
        };
        let mut w = pads + text_width(window, &poll.question, FONT, FontWeight::SEMIBOLD);
        for a in &poll.answers {
            let own = text_width(window, &a.text, FONT, FontWeight::NORMAL);
            w = w.max(pads + lg(ANSWER_LEFT) + own + media);
        }
        if poll.photo.is_some() {
            w = w.max(lg(320.));
        }
        w.min(lg(super::MSG_MAX_WIDTH))
    }

    fn layout(&self, w: f32, window: &Window) -> Layout {
        let poll = &self.poll;
        let inner = w - lg(PAD[0]) - lg(PAD[2]);
        let line = line_height();
        let media = poll.photo.as_ref().map_or(0., |photo| {
            let (pw, ph) = photo.dimensions();
            let room = w - 2. * lg(1.);
            (ph as f32 * room / (pw.max(1) as f32)).min(w * 1.5).round()
        });
        let mut y = if media > 0. {
            lg(1.) + media + lg(MEDIA_SKIP)
        } else {
            lg(QUESTION_TOP)
        };
        let explanation = (poll.solution.as_ref().filter(|_| self.explained)).map(|(text, _)| {
            let room = inner - lg(PAGE_PADDING[0]) - lg(PAGE_PADDING[2]);
            let lines = wrap(window, text, FONT, FontWeight::NORMAL, room, 60);
            let h = lg(PAGE_PADDING[1])
                + line * (1 + lines.len()) as f32
                + lg(EXPLANATION_TITLE_SKIP)
                + lg(PAGE_PADDING[3]);
            let top = y;
            y += h + lg(EXPLANATION_SKIP);
            (top, h, lines)
        });
        let question_top = y;
        let bold = FontWeight::SEMIBOLD;
        let question = wrap(window, &poll.question, FONT, bold, inner, LINES);
        y += question.len() as f32 * line + lg(SUBTITLE_SKIP);
        let subtitle = y;
        y += line + lg(ANSWERS_SKIP);
        let text_w = self.answer_width(inner);
        let rows = (poll.answers.iter())
            .map(|a| {
                let row = self.row(a, y, text_w, window);
                y += row.height;
                row
            })
            .collect();
        let add = self.can_add.then(|| {
            y += (lg(CHOICE) - lg(FILLING_HEIGHT)) / 2.;
            let top = y;
            y += 2. * lg(ANSWER_PADDING) + line;
            top
        });
        let footer = self.footer(inner, window);
        Layout {
            media,
            explanation,
            question_top,
            question,
            subtitle,
            rows,
            add,
            footer_top: y,
            height: y + footer.height,
            footer,
        }
    }

    fn answer_width(&self, inner: f32) -> f32 {
        let media = if self.has_media() {
            lg(ANSWER_MEDIA + ANSWER_MEDIA_SKIP)
        } else {
            0.
        };
        (inner - lg(ANSWER_LEFT) - media).max(1.)
    }

    /// `countAnswerGeometry`.
    fn row(&self, a: &PollAnswerView, top: f32, text_w: f32, window: &Window) -> Row {
        let line = line_height();
        let lines = wrap(window, &a.text, FONT, FontWeight::NORMAL, text_w, LINES);
        let text_h = lines.len() as f32 * line;
        let media = if a.photo.is_some() || a.document.is_some() {
            lg(ANSWER_MEDIA)
        } else {
            0.
        };
        let padding = lg(if media > 0. {
            ANSWER_PADDING_MEDIA
        } else {
            ANSWER_PADDING
        });
        let last = lines.last().map_or(0., |l| {
            text_width(window, l, FONT, FontWeight::NORMAL).ceil()
        });
        let below = self.show_votes
            && a.voters > 0
            && last + self.votes_width(a, window) + lg(FILLING_RIGHT + PERCENT_SKIP) > text_w;
        let extra = if below { line } else { 0. };
        let filling = if self.show_votes && (media > 0. || lines.len() > 1 || below) {
            text_h.max(line) + extra + lg(FILLING_TOP) + (lg(FILLING_HEIGHT) + lg(CHOICE)) / 2.
        } else {
            0.
        };
        let text_top = padding + ((media - text_h) / 2.).max(0.);
        let media_top = text_top + (text_h - media) / 2.;
        let bottom = (text_top + text_h.max(filling)).max(media_top + media);
        Row {
            top,
            height: (bottom + padding).round(),
            text_top: text_top.round(),
            lines,
            below,
            media_top: media_top.round(),
        }
    }

    fn votes_width(&self, a: &PollAnswerView, window: &Window) -> f32 {
        let n = a.recent.len();
        let pics = if n > 0 {
            lg(VOTERS_SKIP) + lg(ANSWER_VOTER) + (n - 1) as f32 * lg(ANSWER_VOTER_STEP)
        } else {
            0.
        };
        let text = present::count_decimal(a.voters);
        text_width(window, &text, FONT, FontWeight::NORMAL).ceil() + pics
    }

    pub(super) fn height(&self, w: f32, window: &Window) -> f32 {
        self.layout(w, window).height
    }

    /// What the answers show now.
    fn targets(&self) -> Vec<Shown> {
        let poll = &self.poll;
        let votes: Vec<i32> = poll.answers.iter().map(|a| a.voters).collect();
        let percents = tdr_data::polls::percents(&votes, poll.total_voters);
        let shown = if self.show_votes { 1. } else { 0. };
        percents
            .into_iter()
            .map(|percent| {
                // `answer.filling`: of all the votes, not of the most chosen.
                let share = percent as f32 / 100.;
                (percent as f32 * shown, share * shown, shown)
            })
            .collect()
    }
}

impl PollsUi {
    fn current<'a>(&'a self, poll: &'a PollView) -> &'a PollView {
        self.now.get(&poll.id).unwrap_or(poll)
    }

    /// Where each answer is on its way to `to`.
    fn shown(&self, id: i64, to: Vec<Shown>) -> Vec<Shown> {
        let mut flies = self.flies.borrow_mut();
        let now = |fly: &Fly| -> Vec<Shown> {
            let t = (fly.start.elapsed().as_secs_f32() * 1000. / DURATION).min(1.);
            (fly.from.iter().zip(&fly.to))
                .map(|(a, b)| {
                    let filling = if b.2 > 0. { anim::ease_out_circ(t) } else { t };
                    (
                        anim::mix(a.0, b.0, t),
                        anim::mix(a.1, b.1, filling),
                        anim::mix(a.2, b.2, t),
                    )
                })
                .collect()
        };
        match flies.get_mut(&id) {
            Some(fly) if fly.to.len() == to.len() => {
                if fly.to != to {
                    fly.from = now(fly);
                    fly.to = to;
                    fly.start = Instant::now();
                }
                if fly.start.elapsed().as_secs_f32() * 1000. < DURATION {
                    crate::repaint::after_ms(16);
                }
                now(fly)
            }
            _ => {
                let fly = Fly {
                    from: to.clone(),
                    to: to.clone(),
                    start: Instant::now(),
                };
                flies.insert(id, fly);
                to
            }
        }
    }

    /// The bubble's turn and nothing else after a wrong answer.
    pub(super) fn shake(&self, poll: i64) -> f32 {
        let Some(start) = self.wrong.get(&poll) else {
            return 0.;
        };
        let t = start.elapsed().as_secs_f32() * 1000. / ROLL_MS;
        if t >= 1. {
            return 0.;
        }
        crate::repaint::after_ms(16);
        (t * std::f32::consts::TAU * 2.).sin() * lg(6.) * (1. - t)
    }
}

impl MainView {
    pub(super) fn poll_plan(
        &self,
        poll: &PollView,
        peer: Option<PeerKey>,
        id: i32,
        out: bool,
        forwarded: bool,
    ) -> PollPlan {
        let ui = &self.polls;
        let poll = ui.current(poll);
        let regular = id > 0;
        let left = peer
            .and_then(|p| self.chat_item(p))
            .is_some_and(|c| c.rights.left);
        let known = ui.restricted.contains_key(&poll.id) || (poll.subscribers_only && left);
        let waits =
            !poll.voted && !poll.closed && if poll.hide_results { poll.creator } else { out };
        let admin = ui.author.contains(&poll.id) && !poll.voted;
        let restricted = regular && !poll.voted && !admin && !poll.closed && known;
        let show_votes = admin
            || if poll.hide_results {
                poll.closed || (poll.voted && poll.creator)
            } else {
                poll.voted || poll.closed || restricted
            };
        PollPlan {
            show_votes,
            can_vote: !show_votes && !poll.voted && regular && !known,
            restricted,
            waits,
            admin,
            has_selected: ui.selected.get(&poll.id).is_some_and(|s| !s.is_empty()),
            explained: ui.explained.contains(&poll.id),
            can_add: regular
                && poll.open
                && !poll.closed
                && !forwarded
                && poll.answers.len() < MAX_ANSWERS,
            info: 0.,
            poll: Rc::new(poll.clone()),
        }
    }

    /// `Poll::draw`.
    pub(super) fn render_poll(
        &self,
        plan: &PollPlan,
        key: (PeerKey, i32),
        (w, h): (f32, f32),
        out: bool,
        corners: gpui::Corners<gpui::Pixels>,
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let poll = &plan.poll;
        let lay = plan.layout(w, window);
        let line = line_height();
        let left = lg(PAD[0]);
        let inner = w - left - lg(PAD[2]);
        let (text_fg, date_fg, file_bg, link_fg, icon_fg) = if out {
            (
                p.history_text_out_fg,
                p.msg_out_date_fg,
                p.msg_file_out_bg,
                p.msg_file_thumb_link_out_fg,
                p.history_file_out_icon_fg,
            )
        } else {
            (
                p.history_text_in_fg,
                p.msg_in_date_fg,
                p.msg_file_in_bg,
                p.msg_file_thumb_link_in_fg,
                p.history_file_in_icon_fg,
            )
        };
        let normal = FontWeight::NORMAL;
        let bold = FontWeight::SEMIBOLD;
        let words = |text: String, at: (f32, f32), room: f32, fg: Color, weight: FontWeight| {
            div()
                .absolute()
                .left(gpui::px(at.0))
                .top(gpui::px(at.1))
                .w(gpui::px(room.max(1.)))
                .h(scale::font(FONT).line_height())
                .font_weight(weight)
                .text_color(c(fg))
                .child(one_line(text))
        };
        let shift = self.polls.shake(poll.id);
        let mut root = div()
            .relative()
            .left(gpui::px(shift))
            .w(gpui::px(w))
            .h(gpui::px(h))
            .text_size(scale::font(FONT).size)
            .line_height(scale::font(FONT).line_height());

        if let Some(photo) = &poll.photo {
            let loc = photo.large().map(|s| photo.file(s));
            let stripped =
                (photo.stripped.clone()).map(|b| (format!("stripped:photo:{}", photo.id), b));
            let side = lg(1.);
            root = root.child(
                div()
                    .absolute()
                    .left(gpui::px(side))
                    .top(gpui::px(side))
                    .w(gpui::px(w - 2. * side))
                    .h(gpui::px(lay.media))
                    .child(self.picture_canvas(loc, stripped, p.msg_file_in_bg, corners, false)),
            );
        }
        if let Some((top, height, lines)) = &lay.explanation {
            let id = poll.id;
            let mut bg = c(link_fg);
            bg.a = 0.1;
            let x = left + lg(PAGE_PADDING[0]);
            let room = inner - lg(PAGE_PADDING[0]) - lg(PAGE_PADDING[2]);
            let mut ty = top + lg(PAGE_PADDING[1]);
            let title_room = room - lg(EXPLANATION_CLOSE);
            root = root
                .child(
                    div()
                        .absolute()
                        .left(gpui::px(left))
                        .top(gpui::px(*top))
                        .w(gpui::px(inner))
                        .h(gpui::px(*height))
                        .rounded(px(5.))
                        .overflow_hidden()
                        .bg(bg)
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .h_full()
                                .w(px(3.))
                                .bg(c(link_fg)),
                        ),
                )
                .child(words(
                    "Explanation".into(),
                    (x, ty),
                    title_room,
                    link_fg,
                    bold,
                ));
            let close = div()
                .absolute()
                .left(gpui::px(x + title_room))
                .top(gpui::px(ty))
                .w(px(EXPLANATION_CLOSE))
                .h(gpui::px(line))
                .child(cross(link_fg));
            root = root.child(self.poll_button(
                close,
                format!("poll-explained-{}-{}", key.0.id, key.1),
                key,
                move |this, _, _| {
                    this.polls.explained.remove(&id);
                    this.poll_resized(id);
                },
            ));
            ty += line + lg(EXPLANATION_TITLE_SKIP);
            for (i, text) in lines.iter().enumerate() {
                let y = ty + i as f32 * line;
                root = root.child(words(text.clone(), (x, y), room, text_fg, normal));
            }
        }
        for (i, text) in lay.question.iter().enumerate() {
            let y = lay.question_top + i as f32 * line;
            root = root.child(words(text.clone(), (left, y), inner, text_fg, bold));
        }

        // The kind, the last voters and the quiz's bulb.
        let subtitle = match (poll.closed, poll.quiz, poll.public) {
            (true, ..) => "Final results",
            (_, true, true) => "Quiz",
            (_, true, false) => "Anonymous Quiz",
            (_, false, true) => "Poll",
            _ => "Anonymous Poll",
        };
        let sub_w = text_width(window, subtitle, FONT, normal).ceil();
        root = root.child(words(
            subtitle.into(),
            (left, lay.subtitle),
            inner,
            date_fg,
            normal,
        ));
        let bubble = if out { p.msg_out_bg } else { p.msg_in_bg };
        let y = lay.subtitle + ((line - lg(VOTER)) / 2.).round();
        root = root.children(self.voter_pictures(
            &poll.recent[..poll.recent.len().min(VOTERS)],
            (left + sub_w + lg(VOTERS_SKIP), y),
            (VOTER, VOTER_STEP),
            bubble,
        ));
        if poll.solution.is_some() && !plan.explained && (poll.voted || poll.closed) {
            let id = poll.id;
            let (iw, ih) = crate::icons::style_size(Icon::QuizExplain);
            let bulb = div()
                .absolute()
                .left(gpui::px(left + inner - lg(iw)))
                .top(gpui::px((lay.subtitle + (line - lg(ih)) / 2.).round()))
                .size(px(iw))
                .child(icon(Icon::QuizExplain, link_fg, window));
            root = root.child(self.poll_button(
                bulb,
                format!("poll-explain-{}-{}", key.0.id, key.1),
                key,
                move |this, _, _| {
                    this.polls.explained.insert(id);
                    this.poll_resized(id);
                },
            ));
        }

        let shown = self.polls.shown(poll.id, plan.targets());
        let sending = self.polls.sending.get(&poll.id);
        let text_w = plan.answer_width(inner);
        let aleft = left + lg(ANSWER_LEFT);
        for (i, (row, answer)) in lay.rows.iter().zip(&poll.answers).enumerate() {
            let (percent, filling, opacity) = shown.get(i).copied().unwrap_or_default();
            let top = row.top + row.text_top;
            let id: SharedString = format!("poll-{}-{}-{i}", key.0.id, key.1).into();
            let over = self.button_hovered.as_ref() == Some(&id);
            root = root.children(
                self.ripple_layer_rgba(
                    &id,
                    w,
                    row.height,
                    faded(
                        c(if out {
                            p.msg_waveform_out_inactive
                        } else {
                            p.msg_waveform_in_inactive
                        }),
                        RIPPLE_OPACITY,
                    ),
                    false,
                )
                .map(|d| {
                    div()
                        .absolute()
                        .left_0()
                        .top(gpui::px(row.top))
                        .w(gpui::px(w))
                        .h(gpui::px(row.height))
                        .overflow_hidden()
                        .child(d)
                }),
            );
            if opacity < 1. {
                let waits = sending.filter(|(o, _)| o.contains(&answer.option));
                let selected =
                    (self.polls.selected.get(&poll.id)).is_some_and(|s| s.contains(&answer.option));
                let check = (self.polls.checks.get(&(poll.id, answer.option.clone()))).map_or(
                    if selected { 1. } else { 0. },
                    |s| {
                        if s.animating() {
                            crate::repaint::after_ms(16);
                        }
                        s.value()
                    },
                );
                let check = if answer.chosen { 1. } else { check };
                let radio = Radio {
                    square: poll.multiple,
                    check,
                    over,
                    sending: waits.map(|(_, since)| *since),
                    ring: c(date_fg),
                    fill: c(link_fg),
                };
                root = root.child(
                    div()
                        .absolute()
                        .left(gpui::px(left))
                        .top(gpui::px(top))
                        .size(px(RADIO))
                        .opacity(1. - opacity)
                        .child(radio.element())
                        .children((check > 0. && waits.is_none()).then(|| {
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .opacity(check)
                                .child(icon(Icon::PollSelectCheck, icon_fg, window))
                        })),
                );
            }
            if opacity > 0. {
                root = root.children(self.poll_votes(
                    plan,
                    answer,
                    row,
                    (percent, filling, opacity),
                    (aleft, top, text_w),
                    (text_fg, date_fg, file_bg, icon_fg, bubble),
                    out,
                    window,
                ));
            }
            for (k, text) in row.lines.iter().enumerate() {
                let y = top + k as f32 * line;
                root = root.child(words(text.clone(), (aleft, y), text_w, text_fg, normal));
            }
            root = root.children(self.answer_picture(answer).map(|picture| {
                div()
                    .absolute()
                    .left(gpui::px(left + inner - lg(ANSWER_MEDIA)))
                    .top(gpui::px(row.top + row.media_top))
                    .size(px(ANSWER_MEDIA))
                    .child(picture)
            }));
            let (option, plan) = (answer.option.clone(), plan.clone());
            let area = div()
                .absolute()
                .left_0()
                .top(gpui::px(row.top))
                .w(gpui::px(w - if plan.has_media() { lg(60.) } else { 0. }))
                .h(gpui::px(row.height));
            root = root.child(
                self.poll_button(area, id.to_string(), key, move |this, _, _| {
                    this.poll_answer_clicked(key, &plan, &option);
                }),
            );
        }

        if let Some(top) = lay.add {
            let y = top + lg(ANSWER_PADDING);
            let id = poll.id;
            let row = div()
                .absolute()
                .left_0()
                .top(gpui::px(top))
                .w(gpui::px(w))
                .h(gpui::px(2. * lg(ANSWER_PADDING) + line));
            root = root
                .child(
                    div()
                        .absolute()
                        .left(gpui::px(left))
                        .top(gpui::px(y + ((line - lg(18.)) / 2.).round()))
                        .size(px(18.))
                        .child(icon(Icon::PollAdd, date_fg, window)),
                )
                .child(words(
                    "Add an Option".into(),
                    (aleft, y),
                    text_w,
                    date_fg,
                    normal,
                ))
                .child(self.poll_button(
                    row,
                    format!("poll-add-{}-{}", key.0.id, key.1),
                    key,
                    move |this, window, cx| this.open_poll_option((key.0, key.1, id), window, cx),
                ));
        }

        let footer = &lay.footer;
        let link = !matches!(footer.kind, Kind::Passive | Kind::Vote(false));
        let y = lay.footer_top + footer.text_y;
        let centered = |text: &str, y: f32, fg: Color, weight: FontWeight| {
            div()
                .absolute()
                .left(gpui::px(left))
                .top(gpui::px(y))
                .w(gpui::px(inner))
                .h(gpui::px(line))
                .font_weight(weight)
                .text_color(c(fg))
                .child(one_line(text.to_string()).centered())
        };
        root = root.child(centered(
            &footer.text,
            y,
            if link { link_fg } else { date_fg },
            if footer.kind == Kind::Passive {
                normal
            } else {
                bold
            },
        ));
        if let Some(timer) = &footer.timer {
            let y = y + if footer.separate { line } else { 0. };
            root = root.child(centered(timer, y, date_fg, normal));
        }
        if poll.close_date.is_some() && !poll.closed {
            crate::repaint::after_ms(1000);
        }
        if link {
            let (kind, plan) = (footer.kind, plan.clone());
            let area = div()
                .absolute()
                .left_0()
                .top(gpui::px(lay.footer_top + lg(TOTAL_SKIP)))
                .w(gpui::px(w))
                .h(gpui::px(footer.height - lg(TOTAL_SKIP) - lg(PAD[3])));
            root = root.child(self.poll_button(
                area,
                format!("poll-footer-{}-{}", key.0.id, key.1),
                key,
                move |this, _, cx| this.poll_footer_clicked(key, &plan, kind, cx),
            ));
        }
        root.children(self.fireworks(poll.id)).into_any_element()
    }

    /// A place of a poll that does something, where messages aren't being selected.
    fn poll_button(
        &self,
        area: Div,
        id: String,
        key: (PeerKey, i32),
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        if key.1 <= 0 {
            return area.into_any_element();
        }
        let id: SharedString = id.into();
        let (me, over, press) = (self.me.clone(), self.me.clone(), self.me.clone());
        let (hover_id, press_id) = (id.clone(), id.clone());
        area.id(id)
            .cursor_pointer()
            .on_hover(move |hovered, _, cx| {
                let _ = over.update(cx, |this, cx| {
                    if *hovered {
                        this.button_hovered = Some(hover_id.clone());
                    } else if this.button_hovered.as_ref() == Some(&hover_id) {
                        this.button_hovered = None;
                    }
                    cx.notify();
                });
            })
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                let _ = press.update(cx, |this, cx| {
                    if !this.select.any() {
                        this.press_button(press_id.clone(), (lg(60.), lg(16.)));
                        cx.notify();
                    }
                });
            })
            .on_click(move |e, window, cx| {
                // A drag over it selects messages.
                if let gpui::ClickEvent::Mouse(m) = e
                    && (m.down.position - m.up.position).magnitude() > 4.
                {
                    return;
                }
                let _ = me.update(cx, |this, cx| {
                    this.release_buttons();
                    if !this.select.any() {
                        act(this, window, cx);
                    }
                    cx.notify();
                });
            })
            .into_any_element()
    }

    /// The percent, the bar with its mark, the count with who voted.
    #[allow(clippy::too_many_arguments)]
    fn poll_votes(
        &self,
        plan: &PollPlan,
        answer: &PollAnswerView,
        row: &Row,
        (percent, filling, opacity): Shown,
        (aleft, top, text_w): (f32, f32, f32),
        (text_fg, date_fg, file_bg, icon_fg, bubble): (Color, Color, Color, Color, Color),
        out: bool,
        window: &Window,
    ) -> Vec<AnyElement> {
        let p = self.palette();
        let poll = &plan.poll;
        let line = line_height();
        let label = format!("{}%", percent.round() as i32);
        let pw = text_width(window, &label, FONT, FontWeight::SEMIBOLD).ceil();
        let mut out_list = Vec::new();
        out_list.push(
            div()
                .absolute()
                .left(gpui::px(aleft - pw - lg(PERCENT_SKIP)))
                .top(gpui::px(top))
                .w(gpui::px(pw + 1.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(text_fg))
                .opacity(opacity)
                .whitespace_nowrap()
                .child(label)
                .into_any_element(),
        );
        let text_h = row.lines.len() as f32 * line;
        if answer.voters > 0 {
            let text = present::count_decimal(answer.voters);
            let own = plan.votes_width(answer, window);
            let right = aleft + text_w - lg(FILLING_RIGHT);
            let y = top + text_h - if row.below { 0. } else { line };
            let number = text_width(window, &text, FONT, FontWeight::NORMAL).ceil();
            out_list.push(
                div()
                    .absolute()
                    .left(gpui::px(right - own))
                    .top(gpui::px(y))
                    .w(gpui::px(number + 1.))
                    .text_color(c(date_fg))
                    .opacity(opacity)
                    .whitespace_nowrap()
                    .child(text)
                    .into_any_element(),
            );
            out_list.extend(
                self.voter_pictures(
                    &answer.recent,
                    (
                        right - own + number + lg(VOTERS_SKIP),
                        y + ((line - lg(ANSWER_VOTER)) / 2.).round(),
                    ),
                    (ANSWER_VOTER, ANSWER_VOTER_STEP),
                    bubble,
                )
                .into_iter()
                .map(|d| div().opacity(opacity).child(d).into_any_element()),
            );
        }
        // `paintFilling`.
        let wrong = answer.chosen && !answer.correct && poll.quiz;
        let good = answer.chosen && answer.correct && poll.quiz && !out;
        let color = if wrong {
            p.box_text_fg_error
        } else if good {
            p.box_text_fg_good
        } else {
            file_bg
        };
        let max = text_w - lg(FILLING_RIGHT);
        let size = anim::mix(lg(FILLING_MIN), max, filling);
        let content = text_h.max(line) + if row.below { line } else { 0. };
        let ftop = top + content + lg(FILLING_TOP);
        let fade = opacity.sqrt();
        let bar = |w: f32, bg: gpui::Rgba| {
            div()
                .absolute()
                .left(gpui::px(aleft))
                .top(gpui::px(ftop))
                .w(gpui::px(w))
                .h(px(FILLING_HEIGHT))
                .rounded(px(FILLING_RADIUS))
                .bg(bg)
                .opacity(fade)
                .into_any_element()
        };
        out_list.push(bar(max, faded(c(color), FILLING_BG_OPACITY)));
        out_list.push(bar(size, c(color)));
        if answer.chosen || answer.correct {
            let (glyph, fg) = if wrong {
                (Icon::PollChoiceWrong, p.active_button_fg)
            } else if good {
                (Icon::PollChoiceRight, p.active_button_fg)
            } else {
                (Icon::PollChoiceRight, icon_fg)
            };
            let side = lg(CHOICE);
            out_list.push(
                div()
                    .absolute()
                    .left(gpui::px(aleft - lg(PERCENT_SKIP) - side))
                    .top(gpui::px(ftop - (side - lg(FILLING_HEIGHT)) / 2.))
                    .size(gpui::px(side))
                    .when(poll.multiple, |d| d.rounded(px(CHECKBOX_RADIUS)))
                    .when(!poll.multiple, |d| d.rounded_full())
                    .bg(c(color))
                    .opacity(fade)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(glyph, fg, window))
                    .into_any_element(),
            );
        }
        out_list
    }

    /// The last voters, the first of them on top.
    fn voter_pictures(
        &self,
        peers: &[PeerKey],
        (x, y): (f32, f32),
        (size, step): (f32, f32),
        bubble: Color,
    ) -> Vec<AnyElement> {
        let unknown: Vec<PeerKey> = (peers.iter().copied())
            .filter(|p| self.chat_item(*p).is_none() && self.polls.known.borrow_mut().insert(*p))
            .collect();
        if !unknown.is_empty() {
            let ask = crate::bridge::profile::Request::Know(unknown);
            let _ = self.commands.send(Command::Profile(ask));
        }
        let line = lg(1.);
        (peers.iter().enumerate().rev())
            .filter_map(|(i, peer)| {
                let item = self.chat_item(*peer)?;
                let left = x + i as f32 * lg(step);
                Some(
                    div()
                        .absolute()
                        .left(gpui::px(left - line))
                        .top(gpui::px(y - line))
                        .size(gpui::px(lg(size) + 2. * line))
                        .rounded_full()
                        .bg(c(bubble))
                        .p(gpui::px(line))
                        .child(self.own_userpic(size, item))
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn answer_picture(&self, answer: &PollAnswerView) -> Option<AnyElement> {
        let p = self.palette();
        let corners = gpui::Corners::all(px(ANSWER_MEDIA_RADIUS));
        if let Some(photo) = &answer.photo {
            let loc = photo.large().map(|s| photo.file(s));
            let stripped =
                (photo.stripped.clone()).map(|b| (format!("stripped:photo:{}", photo.id), b));
            let fill = p.msg_file_in_bg;
            return Some(self.cover_canvas(loc, stripped, fill, corners, false, None));
        }
        let doc = answer.document.as_ref()?;
        if doc.sticker.is_some() {
            if let Some(raw) = &doc.raw {
                crate::bridge::know_document(raw);
            }
            return Some(super::info::poll_sticker(doc.id, lg(ANSWER_MEDIA)));
        }
        let loc = doc.thumb().map(|t| doc.thumb_file(t));
        Some(self.cover_canvas(loc, None, p.msg_file_in_bg, corners, false, None))
    }

    fn fireworks(&self, id: i64) -> Option<AnyElement> {
        let show = self.polls.fireworks.get(&id)?.clone();
        if show.borrow().over() {
            return None;
        }
        crate::repaint::after_ms(16);
        Some(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let k = window.scale_factor();
                    let size = (
                        (f32::from(bounds.size.width) * k).ceil() as u32,
                        (f32::from(bounds.size.height) * k).ceil() as u32,
                    );
                    let Some(mut out) = tiny_skia::Pixmap::new(size.0, size.1) else {
                        return;
                    };
                    let mut show = show.borrow_mut();
                    show.advance();
                    show.paint(&mut out, lg(1.) * k);
                    let at = (
                        f32::from(bounds.origin.x) * k,
                        f32::from(bounds.origin.y) * k,
                    );
                    let at = (at.0.round(), at.1.round());
                    crate::vector::paint_animated("poll-fireworks", at, &out, window);
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    // ----- What clicks do -----

    fn send_poll(&self, request: Request) {
        let _ = self.commands.send(Command::Poll(request));
    }

    fn poll_answer_clicked(&mut self, key: (PeerKey, i32), plan: &PollPlan, option: &[u8]) {
        let poll = &plan.poll;
        if plan.can_vote && poll.multiple {
            if self.polls.sending.contains_key(&poll.id) {
                return;
            }
            let set = self.polls.selected.entry(poll.id).or_default();
            let on = !set.remove(option);
            if on {
                set.insert(option.to_vec());
            }
            let to = if on { 1. } else { 0. };
            let check = Simple::new(1. - to, to, CHECK_MS, anim::linear);
            let id = (poll.id, option.to_vec());
            self.polls.checks.insert(id, check);
            self.poll_resized(poll.id);
        } else if plan.can_vote {
            self.vote(key, poll.id, vec![option.to_vec()]);
        } else if plan.restricted {
            self.vote_restricted(key.0, poll);
        } else if plan.show_votes
            && let Some(a) = poll.answers.iter().find(|a| a.option == option)
        {
            // `elementShowTooltip`: at the top of the messages.
            let text = votes_text(poll, a.voters, true);
            self.text_ui.toast = Some(crate::toast::Toast::info(text));
        }
    }

    fn vote(&mut self, (peer, id): (PeerKey, i32), poll: i64, options: Vec<Vec<u8>>) {
        if self.polls.sending.contains_key(&poll) {
            return;
        }
        if !options.is_empty() {
            self.polls.voted_here.insert(poll);
        }
        let since = Instant::now();
        self.polls.sending.insert(poll, (options.clone(), since));
        self.send_poll(Request::Vote {
            peer,
            id,
            poll,
            options,
        });
    }

    /// `PollVoteRestrictionText`.
    fn vote_restricted(&mut self, peer: PeerKey, poll: &PollView) {
        let kind =
            (self.polls.restricted.get(&poll.id).copied()).unwrap_or(Restriction::Subscribers);
        let text = match kind {
            Restriction::Subscribers => {
                let name = self.chat_item(peer).map(|c| c.name.clone());
                match name.filter(|n| !n.is_empty()) {
                    Some(name) => format!("Only subscribers of {name} can vote."),
                    None => "Only subscribers can vote.".into(),
                }
            }
            Restriction::TooRecent => {
                "Only subscribers who joined more than 24 hours ago can vote.".into()
            }
            Restriction::Countries => {
                let names: Vec<String> = (poll.countries.iter())
                    .filter_map(|iso| crate::bridge::country_name(iso))
                    .collect();
                match names.split_last() {
                    None => "Only users from selected countries can vote.".into(),
                    Some((last, [])) => format!("Only users from {last} can vote."),
                    Some((last, more)) => {
                        format!("Only users from {} and {last} can vote.", more.join(", "))
                    }
                }
            }
        };
        self.show_toast(&text, None);
    }

    fn poll_footer_clicked(
        &mut self,
        key: (PeerKey, i32),
        plan: &PollPlan,
        kind: Kind,
        cx: &mut Context<Self>,
    ) {
        let poll = &plan.poll;
        match kind {
            Kind::Vote(true) => {
                // In the poll's order.
                let chosen = self.polls.selected.get(&poll.id).cloned();
                let chosen = chosen.unwrap_or_default();
                let options = (poll.answers.iter().map(|a| a.option.clone()))
                    .filter(|o| chosen.contains(o))
                    .collect();
                self.vote(key, poll.id, options);
            }
            Kind::View => self.show_poll_results(key, poll, cx),
            Kind::AdminVotes => {
                self.polls.author.insert(poll.id);
                self.poll_resized(poll.id);
            }
            Kind::AdminBack => {
                self.polls.author.remove(&poll.id);
                self.poll_resized(poll.id);
            }
            _ => {}
        }
    }

    fn show_poll_results(
        &mut self,
        (peer, id): (PeerKey, i32),
        poll: &PollView,
        cx: &mut Context<Self>,
    ) {
        self.polls.now.insert(poll.id, poll.clone());
        self.show_poll_page(InfoPage::PollResults(peer, id, poll.id), cx);
    }

    /// The poll as it is now.
    pub(super) fn poll_now(&self, id: i64) -> Option<&PollView> {
        self.polls.now.get(&id)
    }

    /// The poll of a message with what its menu offers: may the vote be taken back,
    /// may it be stopped.
    fn poll_menu(&self, item: &crate::bridge::MessageItem) -> (Option<i64>, bool, bool) {
        let Some(tdr_data::media::MediaView::Poll(poll)) = item.media_view.as_deref() else {
            return (None, false, false);
        };
        let poll = self.polls.current(poll);
        let retract = !poll.closed && poll.voted && !poll.quiz && !poll.no_revote;
        let ours = item.out && item.forwarded.is_none() && item.original.is_none();
        (Some(poll.id), retract, !poll.closed && ours && item.id > 0)
    }

    /// `AddPollActions`.
    pub(super) fn poll_entries(
        &self,
        key: (PeerKey, i32),
        item: &crate::bridge::MessageItem,
    ) -> Vec<Entry> {
        let mut e = Vec::new();
        if let (Some(poll), retract, stop) = self.poll_menu(item) {
            if retract {
                let act = MenuAction::Poll(PollAct::Retract(key.0, key.1, poll));
                e.push(Entry::action("Retract vote", Icon::MenuRetractVote, act));
            }
            if stop {
                let act = MenuAction::Poll(PollAct::Stop(key.0, key.1, poll));
                e.push(Entry::action("Stop poll", Icon::MenuStopPoll, act));
            }
        }
        e
    }

    pub(super) fn retract_vote(&mut self, key: (PeerKey, i32), poll: i64) {
        self.vote(key, poll, Vec::new());
    }

    // ----- What comes -----

    pub(super) fn poll_answered(&mut self, answer: Answer) {
        match answer {
            Answer::Changed(view) => {
                let id = view.id;
                let was = self.polls.now.get(&id).is_some_and(|v| v.voted);
                if view.voted {
                    self.polls.selected.remove(&id);
                    self.polls.author.remove(&id);
                    self.polls.checks.retain(|(p, _), _| *p != id);
                }
                // `checkQuizAnswered`.
                if view.voted && !was && view.quiz && self.polls.voted_here.remove(&id) {
                    let right = view.answers.iter().any(|a| a.chosen && a.correct);
                    if right {
                        let show = Rc::new(RefCell::new(Fireworks::new()));
                        self.polls.fireworks.insert(id, show);
                    } else {
                        self.polls.wrong.insert(id, Instant::now());
                        if view.solution.is_some() {
                            self.polls.explained.insert(id);
                        }
                    }
                }
                self.polls.fireworks.retain(|_, f| !f.borrow().over());
                self.polls.now.insert(id, *view);
                self.poll_resized(id);
            }
            Answer::Done(id, error) => {
                self.polls.sending.remove(&id);
                if let Some(error) = error {
                    self.polls.voted_here.remove(&id);
                    if let Some(kind) = restriction_of(&error) {
                        self.polls.restricted.insert(id, kind);
                        self.poll_resized(id);
                        let place = (self.messages.iter())
                            .any(|m| poll_id(m) == Some(id))
                            .then_some(self.selected)
                            .flatten();
                        if let (Some(peer), Some(poll)) = (place, self.polls.now.get(&id).cloned())
                        {
                            self.vote_restricted(peer, &poll);
                        }
                    } else if error.contains("DUPLICATE") {
                        self.show_toast("This option already exists.", None);
                    } else if error.contains("POLL_CLOSED") {
                        self.show_toast("This poll has been closed.", None);
                    } else {
                        self.show_toast("Could not vote. Please try again.", None);
                    }
                }
            }
        }
    }

    /// The messages came anew: their polls are not older than what we know.
    /// Those shown again from before don't take the place of what came since.
    pub(super) fn polls_shown(&mut self, list: &[crate::bridge::MessageItem]) {
        for m in list {
            if let Some(tdr_data::media::MediaView::Poll(poll)) = m.media_view.as_deref() {
                let now = self.polls.now.entry(poll.id);
                now.or_insert_with(|| poll.clone());
            }
        }
    }

    pub(super) fn polls_came(&mut self, list: &[crate::bridge::MessageItem]) {
        for m in list {
            if let Some(tdr_data::media::MediaView::Poll(poll)) = m.media_view.as_deref() {
                self.polls.now.insert(poll.id, poll.clone());
            }
        }
    }

    /// Its height may be another one now.
    fn poll_resized(&mut self, id: i64) {
        for (i, m) in self.messages.iter().enumerate() {
            if poll_id(m) == Some(id) && i < self.messages_state.item_count() {
                self.messages_state.splice(i..i + 1, 1);
            }
        }
        self.info_poll_resized(id);
    }

    /// `Polls::reloadResults`: an open poll on the screen, now and then.
    pub(super) fn refresh_poll(&mut self, peer: PeerKey, id: i32, poll: i64) {
        let Some((hash, closed)) = self.polls.now.get(&poll).map(|p| (p.hash, p.closed)) else {
            return;
        };
        let due =
            (self.polls.asked.get(&poll)).is_none_or(|t| t.elapsed().as_secs() >= REFRESH_SECS);
        if closed || !due || id <= 0 {
            return;
        }
        self.polls.asked.insert(poll, Instant::now());
        self.send_poll(Request::Refresh { peer, id, hash });
    }

    // ----- The boxes -----

    fn open_poll_option(
        &mut self,
        at: (PeerKey, i32, i64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let palette = self.palette();
        let field = cx.new(|cx| {
            let mut field = TextInput::new("Option text...", palette, cx);
            field.set_single_line(true);
            field
        });
        window.focus(&gpui::Focusable::focus_handle(field.read(cx), cx));
        cx.observe(&field, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&field, |this: &mut Self, _, _: &Submit, cx| {
            this.save_poll_option(cx);
            cx.notify();
        })
        .detach();
        self.polls.at = Some(at);
        self.polls.field = Some(field);
        self.layers.show_layer(LayerBox::Poll(PollLayer::Option));
        cx.notify();
    }

    pub(super) fn save_poll_option(&mut self, cx: &mut Context<Self>) {
        let (Some((peer, id, poll)), Some(field)) = (self.polls.at, &self.polls.field) else {
            return;
        };
        let text = field.read(cx).text().trim().to_string();
        if text.is_empty() {
            return;
        }
        let same = |a: &PollAnswerView| a.text.trim() == text;
        if (self.polls.now.get(&poll)).is_some_and(|p| p.answers.iter().any(same)) {
            self.show_toast("This option already exists.", None);
            return;
        }
        self.send_poll(Request::AddAnswer {
            peer,
            id,
            poll,
            text,
        });
        self.polls.field = None;
        self.layers.hide_layer();
    }

    pub(super) fn render_poll_option(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let title = scale::font(16.);
        let font = scale::font(14.);
        let body = div()
            .px(px(24.))
            .pt(px(20.))
            .pb(px(14.))
            .text_color(c(p.box_text_fg))
            .child(
                div()
                    .text_size(title.size)
                    .line_height(title.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Add an Option"),
            )
            .child(
                div()
                    .mt(px(16.))
                    .pb(px(6.))
                    .border_b_2()
                    .border_color(c(p.active_line_fg))
                    .text_size(font.size)
                    .line_height(px(22.))
                    .children(self.polls.field.clone()),
            );
        let save = self.box_button("poll-option", "Save", false, window, cx, |this, _, cx| {
            this.save_poll_option(cx);
        });
        let cancel = self.box_button(
            "poll-option-no",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| {
                this.layers.hide_layer();
            },
        );
        self.box_frame(320., body, vec![save, cancel])
            .into_any_element()
    }

    pub(super) fn ask_stop_poll(&mut self, key: (PeerKey, i32), poll: i64) {
        self.polls.at = Some((key.0, key.1, poll));
        self.layers.show_layer(LayerBox::Poll(PollLayer::Stop));
    }

    pub(super) fn render_stop_poll(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let text = "If you stop this poll now, nobody will be able to vote in it anymore. \
                    This action cannot be undone.";
        self.question_box(
            text.into(),
            ("poll-stop", "Stop", false),
            window,
            cx,
            |this, _, _| {
                if let Some((peer, id, poll)) = this.polls.at.take() {
                    this.send_poll(Request::Close { peer, id, poll });
                }
                this.layers.hide_layer();
            },
        )
    }
}

pub(super) fn poll_id(m: &crate::bridge::MessageItem) -> Option<i64> {
    match m.media_view.as_deref()? {
        tdr_data::media::MediaView::Poll(poll) => Some(poll.id),
        _ => None,
    }
}

fn faded(mut color: gpui::Rgba, opacity: f32) -> gpui::Rgba {
    color.a *= opacity;
    color
}

/// The explanation's close cross.
fn cross(color: Color) -> impl IntoElement {
    let color = c(color);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let half = lg(4.);
            let x = f32::from(bounds.origin.x) + f32::from(bounds.size.width) / 2.;
            let y = f32::from(bounds.origin.y) + f32::from(bounds.size.height) / 2.;
            let a = [(x - half, y - half), (x + half, y + half)];
            let b = [(x + half, y - half), (x - half, y + half)];
            let stroke = crate::vector::Stroke::new(lg(2.)).cap(crate::vector::Cap::Round);
            crate::vector::paint_strokes(&[&a, &b], stroke, color, window);
        },
    )
    .size_full()
}

/// `paintRadio`: a circle, or a rounded square where several answers may be.
struct Radio {
    square: bool,
    check: f32,
    over: bool,
    sending: Option<Instant>,
    ring: gpui::Rgba,
    fill: gpui::Rgba,
}

impl Radio {
    fn element(self) -> Div {
        let side = lg(RADIO);
        let line = lg(RADIO_THICKNESS);
        let shape = |d: Div| {
            if self.square {
                d.rounded(px(CHECKBOX_RADIUS))
            } else {
                d.rounded_full()
            }
        };
        let base = div().relative().size(gpui::px(side));
        if let (Some(since), false) = (self.sending, self.square) {
            let ms = since.elapsed().as_secs_f32() * 1000.;
            let color = self.fill;
            crate::repaint::after_ms(16);
            return base.child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let (from, length) = super::chrome::radial_arc(ms);
                        let r = (side - line) / 2.;
                        let x = f32::from(bounds.origin.x) + side / 2.;
                        let y = f32::from(bounds.origin.y) + side / 2.;
                        let rad = |v: f32| v / 5760. * std::f32::consts::TAU;
                        let points: Vec<(f32, f32)> = (0..=40)
                            .map(|i| {
                                let a = rad(from + length * i as f32 / 40.);
                                (x + r * a.cos(), y - r * a.sin())
                            })
                            .collect();
                        let stroke =
                            crate::vector::Stroke::new(line).cap(crate::vector::Cap::Round);
                        crate::vector::paint_strokes(&[&points], stroke, color, window);
                    },
                )
                .size_full(),
            );
        }
        let opacity = if self.over { 1. } else { RADIO_OPACITY };
        base.when(self.check < 1., |d| {
            d.child(
                shape(div().absolute().top_0().left_0().size_full())
                    .border(gpui::px(line))
                    .border_color(self.ring)
                    .opacity(opacity),
            )
        })
        .when(self.check > 0., |d| {
            // `removeFull`: the filled part grows from the middle.
            let away = (side / 2. - line) * (1. - self.check);
            d.child(
                shape(div().absolute())
                    .top(gpui::px(away))
                    .left(gpui::px(away))
                    .size(gpui::px(side - 2. * away))
                    .bg(self.fill),
            )
        })
    }
}

/// `Ui::FireworksAnimation`.
struct Fireworks {
    particles: Vec<Particle>,
    last: Option<Instant>,
    falling: usize,
    fall: bool,
    speed: f32,
    seed: u64,
}

#[derive(Default)]
struct Particle {
    x: f32,
    y: f32,
    move_x: f32,
    move_y: f32,
    size: f32,
    rotation: f32,
    color: usize,
    circle: bool,
    right: bool,
    start: u8,
    turned: u8,
    finished: bool,
}

const FIREWORK: (f32, f32) = (480., 320.);
const PARTICLES: usize = 60;
const FALLING: usize = 30;
const FIREWORK_COLORS: [u32; 6] = [0xe8bc2c, 0xd0049e, 0x02cbfe, 0x5723fd, 0xfe8c27, 0x6cb859];

impl Fireworks {
    fn new() -> Self {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let mut made = Self {
            particles: Vec::new(),
            last: None,
            falling: 0,
            fall: false,
            speed: 1.,
            seed: now.map_or(7, |d| d.as_nanos() as u64) | 1,
        };
        for _ in 0..PARTICLES {
            let p = made.particle(false);
            made.particles.push(p);
        }
        made
    }

    fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed % 100_000) as f32 / 100_000.
    }

    fn particle(&mut self, falling: bool) -> Particle {
        let circle = self.random() < 0.5;
        let mut p = Particle {
            color: (self.random() * FIREWORK_COLORS.len() as f32) as usize,
            circle,
            right: self.random() < 0.5,
            start: 1 + (self.random() * 2.) as u8,
            size: 6. + self.random() * if circle { 3. } else { 6. },
            rotation: self.random() * 360.,
            ..Default::default()
        };
        if falling {
            p.y = -self.random() * FIREWORK.1 * 1.2;
            p.x = 5. + self.random() * (FIREWORK.0 - 10.);
            p.turned = p.start;
        } else {
            let x = 4. + self.random() * 10.;
            let y = self.random() * 4.;
            p.x = if p.right { FIREWORK.0 + x } else { -x };
            p.move_x = (if p.right { -1. } else { 1. }) * (1.2 + self.random() * 4.);
            p.move_y = -(4. + self.random() * 4.);
            p.y = FIREWORK.1 / 2. + (if self.random() < 0.5 { 1. } else { -1. }) * y;
        }
        p
    }

    fn over(&self) -> bool {
        self.particles.iter().all(|p| p.finished)
    }

    fn advance(&mut self) {
        let now = Instant::now();
        let passed = self.last.map_or(16., |t| (now - t).as_secs_f32() * 1000.);
        self.last = Some(now);
        self.step(passed.min(100.));
    }

    fn step(&mut self, passed: f32) {
        let k = passed / 16.;
        for p in self.particles.iter_mut().filter(|p| !p.finished) {
            p.x += p.move_x * k;
            p.y += p.move_y * k;
            match p.turned {
                1 => {
                    p.move_x += 0.025 * k;
                    if p.move_x >= 0.5 {
                        p.turned = 2;
                    }
                }
                2 => {
                    p.move_x -= 0.025 * k;
                    if p.move_x <= -0.5 {
                        p.turned = 1;
                    }
                }
                _ => {
                    let side = if p.right { -1. } else { 1. };
                    if p.move_x * side > 0. {
                        p.move_x -= side * 0.05 * k;
                        if p.move_x * side <= 0. {
                            p.move_x = 0.;
                            p.turned = p.start;
                        }
                    }
                }
            }
            let up = p.move_y < -0.5;
            let speed = if p.move_y > -0.5 { self.speed } else { 1. };
            p.move_y += k / 3. * speed;
            if up && p.move_y > -0.5 {
                self.falling += 1;
            }
            if !p.circle {
                p.rotation = (p.rotation + k * 10.) % 360.;
            }
            p.finished = p.y >= FIREWORK.1;
        }
        if self.falling >= PARTICLES / 2 && self.speed > 0.2 {
            if !std::mem::replace(&mut self.fall, true) {
                for _ in 0..FALLING {
                    let p = self.particle(true);
                    self.particles.push(p);
                }
            }
            self.speed = (self.speed - k * 0.15).max(0.2);
        }
    }

    fn paint(&self, out: &mut tiny_skia::Pixmap, unit: f32) {
        let (w, h) = (out.width() as f32, out.height() as f32);
        for p in self.particles.iter().filter(|p| !p.finished) {
            let (x, y) = (p.x * w / FIREWORK.0, p.y * h / FIREWORK.1);
            let size = p.size * unit;
            let rgb = FIREWORK_COLORS[p.color % FIREWORK_COLORS.len()];
            let mut paint = tiny_skia::Paint {
                anti_alias: true,
                ..Default::default()
            };
            paint.set_color_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255);
            let (path, at) = if p.circle {
                let r = size / 2.;
                let path = tiny_skia::PathBuilder::from_circle(x + r, y + r, r);
                (path, tiny_skia::Transform::identity())
            } else {
                let rect = tiny_skia::Rect::from_xywh(-size, -2. * unit, size, 2. * unit);
                let turn = tiny_skia::Transform::from_rotate(p.rotation).post_translate(x, y);
                (rect.map(tiny_skia::PathBuilder::from_rect), turn)
            };
            if let Some(path) = path {
                out.fill_path(&path, &paint, tiny_skia::FillRule::Winding, at, None);
            }
        }
    }
}

/// The boxes of polls.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PollLayer {
    /// An answer of ours for a poll (`ui/polls.rs`).
    Option,
    Stop,
}

impl MainView {
    pub(in crate::ui) fn render_poll_layer(
        &self,
        layer: PollLayer,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layer {
            PollLayer::Option => self.render_poll_option(window, cx),
            PollLayer::Stop => self.render_stop_poll(window, cx),
        }
    }
}

/// A poll's items in its message's menu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PollAct {
    /// Of a message, its poll.
    Retract(PeerKey, i32, i64),
    Stop(PeerKey, i32, i64),
}

impl MainView {
    pub(in crate::ui) fn poll_act(
        &mut self,
        act: PollAct,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        match act {
            PollAct::Retract(peer, id, poll) => self.retract_vote((peer, id), poll),
            PollAct::Stop(peer, id, poll) => self.ask_stop_poll((peer, id), poll),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(poll: PollView) -> PollPlan {
        PollPlan {
            show_votes: poll.voted || poll.closed,
            can_vote: !poll.voted && !poll.closed,
            restricted: false,
            waits: false,
            admin: false,
            has_selected: false,
            explained: false,
            can_add: false,
            info: 80.,
            poll: Rc::new(poll),
        }
    }

    #[test]
    fn who_sees_a_count_at_the_bottom() {
        let poll = PollView {
            total_voters: 5,
            ..Default::default()
        };
        assert!(plan(poll.clone()).compact() && plan(poll.clone()).shows_count());
        let public = PollView {
            public: true,
            voted: true,
            ..poll.clone()
        };
        assert!(!plan(public.clone()).compact() && !plan(public).shows_count());
        // Several answers: "Vote".
        let several = PollView {
            multiple: true,
            ..poll.clone()
        };
        assert!(!plan(several).shows_count());
        // Ours: the author may look first.
        let mut ours = plan(poll);
        ours.waits = true;
        assert!(!ours.compact());
    }

    #[test]
    fn timers() {
        let poll = |date| PollView {
            close_date: Some(date),
            ..Default::default()
        };
        assert_eq!(timer_text(&poll(1000), 1000), None);
        assert_eq!(timer_text(&poll(1065), 1000).unwrap(), "ends in 01:05");
        assert_eq!(timer_text(&poll(180_000), 1000).unwrap(), "ends in 2 days");
        let hidden = PollView {
            hide_results: true,
            ..poll(90_000)
        };
        assert_eq!(timer_text(&hidden, 1000).unwrap(), "results in 1 day");
    }

    #[test]
    fn restrictions_by_error() {
        let of = restriction_of;
        assert_eq!(
            of("400: POLL_SUBSCRIBERS_ONLY"),
            Some(Restriction::Subscribers)
        );
        assert_eq!(
            of("400: SUBSCRIBER_TOO_RECENT"),
            Some(Restriction::TooRecent)
        );
        assert_eq!(of("400: COUNTRY_RESTRICTED"), Some(Restriction::Countries));
        assert_eq!(of("400: MESSAGE_ID_INVALID"), None);
    }

    #[test]
    fn fireworks_end() {
        let mut show = Fireworks::new();
        let mut steps = 0;
        while !show.over() && steps < 5000 {
            show.step(16.);
            steps += 1;
        }
        assert!(show.over() && steps > 30, "{steps}");
        assert_eq!(show.particles.len(), PARTICLES + FALLING);
    }
}
