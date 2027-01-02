//! The search inside a chat or the archive (`Dialogs::Widget::searchInChat`): where it looks
//! and whose messages (`Dialogs::ChatSearchIn`), "Show messages from"
//! (`SearchFromController`) and the calendar that opens the chat at a day
//! (`Ui::CalendarBox`). The results are the search panel's rows
//! (`ui/search.rs`).

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::{Duration, Instant};

use chrono::{Datelike, Days, Months, NaiveDate};
use gpui::{
    AnyElement, Context, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton,
    ScrollHandle, Window, div, prelude::*,
};
use tdr_data::describe::{PeerKind as ChatKind, ReactionKey};
use tdr_data::search::DayPicture;
use tdr_data::tdr_storage::PeerKey;

use super::chrome::{FILTER_PADDING, FILTER_SKIP};
use super::layers::LayerBox;
use super::message_actions::name_matches;
use super::threads::ThreadKind;
use super::{Area, MainView, c, px, text_width};
use crate::anim::{Simple, ease_out_circ, ease_out_quint};
use crate::bridge::search::Request;
use crate::bridge::{Command, DialogItem, TopicItem};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::present;
use crate::scale::{self, lg};
use crate::text_input::TextInput;

/// `dialogsSearchIn*`.
pub(super) const ROW_HEIGHT: f32 = 38.;
pub(super) const LINE: f32 = 1.;
const PHOTO: f32 = 28.;
const PHOTO_LEFT: f32 = 10.;
const SKIP: f32 = 10.;
const NAME_TOP: f32 = 9.;
const DOWN_TOP: f32 = 15.;
const DOWN_SKIP: f32 = 4.;
const CHECK_SKIP: f32 = 8.;
const FONT: f32 = 13.;
/// `dialogsCancelSearchInPeer`.
const CANCEL: f32 = 40.;
const CANCEL_ICON: (f32, f32) = (11., 11.);
const CANCEL_RIPPLE: ((f32, f32), f32) = ((3., 3.), 34.);
/// `dialogsSearchInMenu`.
const MENU_RADIUS: f32 = 8.;
const MENU_PADDING_RIGHT: f32 = 17.;
const MENU_SHOW: f32 = 200.;
/// `dialogsSearchTag*`, `reactionInlineTag*`.
const TAGS_SKIP: (f32, f32) = (8., 4.);
const TAGS_BOTTOM: f32 = 10.;
const TAGS_PROMO_SKIP: f32 = 6.;
const TAG_FONT: f32 = 12.;
const TAG_TEXT: f32 = 26.;
const TAG_PROMO_TEXT: f32 = 20.;
const TAG_TEXT_TOP: f32 = 2.;
const TAG_PROMO_LEFT: f32 = 6.;
const TAG_PROMO_RIGHT: f32 = 1.;
/// `dialogsCalendar`, `dialogsSearchFrom`.
pub(super) const FIELD_CALENDAR: f32 = 32.;
pub(super) const FIELD_FROM: f32 = 29.;
const FIELD_BUTTON_HEIGHT: f32 = 35.;
/// `dialogsCalendarTopBar`, `dialogsSearchFromTopBar`.
pub(super) const BAR_BUTTON: f32 = 26.;
/// The field's text margin, the placeholder's margins and `dialogsFilterPadding`.
const BAR_FIELD_SKIP: f32 = 12. + 4. + 7.;
const FIELD_ICON: (f32, f32) = (1., 6.);
/// `kSearchPeopleDelay`-like pause before members are asked for by a query.
const MEMBERS_DELAY: Duration = Duration::from_millis(300);
/// `boxButtonPadding`'s sides.
const BUTTONS_SIDE: f32 = 10.;
/// `boxWideWidth` and `defaultCalendarSizes`.
const CALENDAR_WIDTH: f32 = 364.;
const CALENDAR_TITLE: f32 = 48.;
const CALENDAR_DAYS: f32 = 40.;
const CELL: (f32, f32) = (48., 40.);
const CELL_INNER: f32 = 34.;
const CALENDAR_PADDING: f32 = 14.;
const CALENDAR_ROWS: f32 = 6.;
const CALENDAR_BUTTON_RIPPLE: ((f32, f32), f32) = ((2., 2.), 44.);
/// `fadeWrapDuration`: a day's picture grows from the middle, a drum turns.
const DAY_SHOW: f32 = 200.;
const DRUM_TURN: f32 = 200.;
/// `settingsWorkingHoursPicker*`.
const DRUM_HEIGHT: f32 = 200.;
const DRUM_ITEM: f32 = 40.;
/// `boxRowPadding` and `boxTextFont`; a little air over the drums.
const DRUM_SIDE: f32 = 24.;
const DRUM_TOP: f32 = 16.;
const DRUM_FONT: f32 = 14.;
/// `defaultInputField.borderActive`.
const DRUM_LINE: f32 = 2.;
/// `kJumpDelay`: an arrow held as long goes to the start or the end.
const HOLD_JUMP: Duration = Duration::from_secs(2);
/// Farther than any month.
const ALL_MONTHS: i32 = 12 * 1000;
/// `boxTitleFont`.
const TITLE_FONT: f32 = 16.;

/// `ChatSearchTab`, as far as a chat has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Topic,
    /// A post's comments (tdesktop searches them in a bar of their own,
    /// `ComposeSearch`).
    Comments,
    Chat,
    Mine,
    Archive,
    /// The chats of a community.
    Community,
}

/// The topic searched in: how its row looks.
#[derive(Clone, Debug)]
pub(super) struct InTopic {
    pub(super) root: i32,
    pub(super) title: String,
    color: i32,
    emoji: Option<i64>,
    general: bool,
    /// Not a topic: a post's comments.
    pub(super) comments: bool,
}

impl InTopic {
    fn place(&self) -> Place {
        if self.comments {
            Place::Comments
        } else {
            Place::Topic
        }
    }
}

/// `SearchState::inChat`.
pub(super) struct InChat {
    /// `None`: the archive or a community.
    pub(super) peer: Option<PeerKey>,
    pub(super) community: Option<PeerKey>,
    pub(super) topic: Option<InTopic>,
    pub(super) place: Place,
    pub(super) from: Option<DialogItem>,
    /// Saved Messages: the tags chosen over the results.
    pub(super) tags: Vec<ReactionKey>,
    /// The topics list (or the community's) was open: it comes back with the
    /// search's end.
    forum: bool,
    menu: Option<PlaceMenu>,
}

struct PlaceMenu {
    shown: Simple,
    hiding: bool,
}

impl InChat {
    fn places(&self) -> Vec<Place> {
        if self.community.is_some() {
            return vec![Place::Community, Place::Mine];
        }
        if self.peer.is_none() {
            return vec![Place::Archive, Place::Mine];
        }
        let topic = self.topic.as_ref().map(InTopic::place);
        topic
            .into_iter()
            .chain([Place::Chat, Place::Mine])
            .collect()
    }

    /// The chat only whose messages are searched.
    pub(super) fn chat(&self) -> Option<PeerKey> {
        self.peer.filter(|_| self.place != Place::Mine)
    }

    /// The topic asked about, when only it is searched.
    pub(super) fn topic_root(&self) -> Option<i32> {
        matches!(self.place, Place::Topic | Place::Comments)
            .then(|| self.topic.as_ref().map(|t| t.root))
            .flatten()
    }
}

/// A pill over the results in Saved Messages.
enum TagPill {
    /// Without Premium: what the tags are for.
    Promo,
    /// A tag, and whether it is chosen.
    Tag(ReactionKey, bool),
}

struct PlacedTag {
    pill: TagPill,
    text: String,
    w: f32,
    at: (f32, f32),
}

/// A click on a tag: the only chosen one, or none; `add` keeps the others.
fn toggle_tag(tags: &mut Vec<ReactionKey>, key: &ReactionKey, add: bool) {
    if let Some(at) = tags.iter().position(|t| t == key) {
        tags.remove(at);
    } else {
        if !add {
            tags.clear();
        }
        tags.push(key.clone());
    }
}

/// `SearchTags::layout`: the pills in lines `room` wide, and their height.
fn place_tags(widths: &[f32], room: f32, line: f32, skip: (f32, f32)) -> (Vec<(f32, f32)>, f32) {
    let (mut x, mut y) = (0., 0.);
    let mut at = Vec::with_capacity(widths.len());
    for w in widths {
        if x > 0. && x + w > room {
            x = 0.;
            y += line + skip.1;
        }
        at.push((x, y));
        x += w + skip.0;
    }
    let height = if at.is_empty() { 0. } else { y + line };
    (at, height)
}

/// `slideWrapDuration`: the field in a forum's bar.
const FIELD_SLIDE: f32 = 150.;

/// "Show messages from".
pub(super) struct FromBox {
    group: PeerKey,
    /// The group itself, then everybody the server named.
    list: Vec<DialogItem>,
    loaded: bool,
    /// Those the server found by the query (by a username, for one).
    matched: HashSet<PeerKey>,
    filtered: Vec<usize>,
    query: String,
    typed: u64,
    search: Entity<TextInput>,
    selected: Option<usize>,
    scroll: gpui::UniformListScrollHandle,
    focus_pending: bool,
}

impl FromBox {
    fn filter(&mut self) {
        let fits =
            |d: &DialogItem| name_matches(&d.name, &self.query) || self.matched.contains(&d.peer);
        self.filtered = (0..self.list.len())
            .filter(|&i| fits(&self.list[i]))
            .collect();
    }
}

/// The calendar over the chat.
pub(super) struct CalendarBox {
    peer: PeerKey,
    topic: Option<i32>,
    /// Over a profile's list: its days, a chosen one scrolls the list.
    media: Option<(super::info::Place, tdr_data::search::MediaFilter)>,
    grid: Grid,
    highlighted: NaiveDate,
    scroll: ScrollHandle,
    focus: FocusHandle,
    focus_pending: bool,
    /// The months whose pictures were asked for, and what came.
    asked: HashSet<NaiveDate>,
    days: HashMap<NaiveDate, DayImage>,
    /// An arrow is held: a later press's timer does not count.
    hold: u64,
    /// The hold jumped to the start or the end: the click does nothing.
    jumped: bool,
    month: Option<MonthPicker>,
    /// "Select days" (`CalendarBox::Context::_selectionMode`).
    selecting: Option<DaySelection>,
}

/// The days chosen in the calendar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DaySelection {
    /// The day pressed first.
    start: Option<NaiveDate>,
    range: Option<(NaiveDate, NaiveDate)>,
    /// The next press ends the range (`_twoPressSelectionStarted`).
    two_press: bool,
    /// The mouse is down since a press on a day.
    held: bool,
}

impl DaySelection {
    fn press(&mut self, day: NaiveDate, shift: bool) {
        self.held = true;
        let one = self.range.is_some_and(|(a, b)| a == b);
        if self.range.is_some() && (shift || (self.two_press && one)) {
            self.extend(day);
            self.two_press = false;
        } else {
            self.start = Some(day);
            self.range = Some((day, day));
            self.two_press = true;
        }
    }

    fn extend(&mut self, day: NaiveDate) {
        if let Some(start) = self.start {
            self.range = Some((start.min(day), start.max(day)));
        }
    }

    fn count(&self) -> i64 {
        self.range.map_or(0, |(a, b)| (b - a).num_days() + 1)
    }
}

/// A day's picture and since when it is shown.
struct DayImage {
    picture: DayPicture,
    shown: Cell<Option<Instant>>,
}

/// `FillMonthYearPicker`: the month and the year on two drums.
struct MonthPicker {
    months: Drum,
    years: Drum,
    /// The drum the keys turn.
    keys_years: bool,
}

/// `VerticalDrumPicker`: the item in the middle, between items while it turns.
struct Drum {
    /// The first item's number (a month or a year) and how many there are.
    first: i32,
    count: i32,
    at: f32,
    turn: Option<Simple>,
    /// Where the turn ends.
    to: f32,
    /// The mouse holds it: where it was, and whether it moved.
    drag: Option<(f32, bool)>,
}

impl Drum {
    fn new(first: i32, last: i32, value: i32) -> Self {
        let at = (value - first).clamp(0, last - first) as f32;
        Self {
            first,
            count: last - first + 1,
            at,
            turn: None,
            to: at,
            drag: None,
        }
    }

    fn position(&self) -> f32 {
        crate::anim::value(&self.turn, self.at)
    }

    fn value(&self) -> i32 {
        self.first + self.position().round() as i32
    }

    fn clamped(&self, at: f32) -> f32 {
        at.clamp(0., (self.count - 1) as f32)
    }

    /// `PickerAnimation::jumpToOffset`.
    fn turn_to(&mut self, to: f32) {
        let from = self.position();
        self.to = self.clamped(to);
        self.at = self.to;
        self.turn = Some(Simple::new(from, self.to, DRUM_TURN, crate::anim::linear));
    }

    fn skip(&mut self, items: f32) {
        self.turn_to(self.to.round() + items);
    }

    fn press(&mut self, y: f32) {
        self.at = self.position();
        self.turn = None;
        self.drag = Some((y, false));
    }

    fn drag_to(&mut self, y: f32, item: f32) {
        if let Some((was, moved)) = self.drag
            && (moved || was != y)
        {
            self.at = self.clamped(self.at - (y - was) / item);
            self.drag = Some((y, true));
        }
    }

    /// The nearest item comes to the middle, or the clicked one (`y` from the
    /// drum's top).
    fn release(&mut self, y: f32, (item, height): (f32, f32)) {
        if let Some((_, moved)) = self.drag.take() {
            let clicked = ((y - height / 2.) / item).round();
            let to = self.at.round() + if moved { 0. } else { clicked };
            self.turn_to(to);
        }
    }
}

impl MonthPicker {
    fn new(current: NaiveDate, grid: &Grid) -> Self {
        let (first, last) = Self::months(current.year(), grid);
        Self {
            months: Drum::new(first, last, current.month() as i32),
            years: Drum::new(grid.min.year(), grid.max.year(), current.year()),
            keys_years: false,
        }
    }

    /// The year's months the calendar has.
    fn months(year: i32, grid: &Grid) -> (i32, i32) {
        let first = if grid.min.year() == year {
            grid.min.month() as i32
        } else {
            1
        };
        let last = if grid.max.year() == year {
            grid.max.month() as i32
        } else {
            12
        };
        (first, last)
    }

    /// Another year came to the middle: its own months.
    fn follow_year(&mut self, grid: &Grid) {
        let (first, last) = Self::months(self.years.value(), grid);
        if (first, last - first + 1) != (self.months.first, self.months.count) {
            self.months = Drum::new(first, last, self.months.value());
        }
    }

    fn chosen(&self) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(self.years.value(), self.months.value() as u32, 1)
    }
}

/// The weeks from the first month to the last one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grid {
    min: NaiveDate,
    max: NaiveDate,
    /// The first cell: a week's first day.
    first: NaiveDate,
    rows: i64,
}

fn month_of(day: NaiveDate) -> NaiveDate {
    day.with_day(1).unwrap_or(day)
}

impl Grid {
    /// `first_weekday`: 0 is Monday.
    fn new(min: NaiveDate, max: NaiveDate, first_weekday: u32) -> Self {
        let min = min.min(max);
        let start = month_of(min);
        let back = (start.weekday().num_days_from_monday() + 7 - first_weekday) % 7;
        let first = start - Days::new(u64::from(back));
        let end = month_of(max) + Months::new(1);
        let days = (end - first).num_days();
        Self {
            min,
            max,
            first,
            rows: (days + 6) / 7,
        }
    }

    fn row_of(&self, day: NaiveDate) -> i64 {
        (day - self.first).num_days().div_euclid(7)
    }

    fn day(&self, row: i64, column: i64) -> NaiveDate {
        self.first + chrono::Duration::days(row * 7 + column)
    }

    /// The month in the middle of the view (`CalendarBox::processScroll`).
    fn month_at(&self, offset: f32, cell: f32) -> NaiveDate {
        let row = ((offset + CALENDAR_ROWS * cell / 2.) / cell).floor() as i64;
        month_of(
            self.day(row.clamp(0, self.rows - 1), 3)
                .clamp(self.min, self.max),
        )
    }
}

impl MainView {
    // ----- Opening -----

    /// The header's search button and Ctrl+F (`Command::Search`).
    pub(super) fn search_in_open_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(peer) = self.selected else {
            // No chat: the usual search.
            window.focus(&self.search.focus_handle(cx));
            return;
        };
        let root = self.thread.as_ref().and_then(|t| match &t.kind {
            ThreadKind::Topic { title } => Some((t.root?, title.clone())),
            ThreadKind::Comments => Some((t.root?, String::new())),
            ThreadKind::Saved { .. } => None,
        });
        let comments =
            (self.thread.as_ref()).is_some_and(|t| matches!(t.kind, ThreadKind::Comments));
        let topic = root.map(|(root, title)| {
            let known = self.forum.as_ref().and_then(|f| f.topics.as_ref());
            let item: Option<&TopicItem> =
                known.and_then(|list| list.iter().find(|t| t.id == root));
            InTopic {
                root,
                title,
                color: item.map_or(0x6F_B9_F0, |t| t.icon_color),
                emoji: item.and_then(|t| t.icon_emoji),
                general: root == 1 && !comments,
                comments,
            }
        });
        let same = self.search_ui.in_chat.as_ref().is_some_and(|i| {
            i.peer == Some(peer)
                && i.topic.as_ref().map(|t| t.root) == topic.as_ref().map(|t| t.root)
        });
        if !(same && self.search_ui.open) {
            // The results are over the chat list: the archive and the topics
            // make place for it.
            if let Some(item) = self.chat_item(peer).cloned() {
                self.extra_chats.insert(peer, item);
            }
            let forum = self.forum.as_ref().is_some_and(|f| f.peer == peer);
            // A topic is searched beside the narrow chat list, in the place of the
            // topics (`_childList` with its own search).
            if self.forum.is_some() && !forum {
                self.close_forum(cx);
            }
            // Beside them the archive (or the community) stays as it is.
            if !forum {
                self.close_archive(cx);
                self.leave_community_list();
            }
            let place = topic.as_ref().map_or(Place::Chat, InTopic::place);
            if self.chat_item(peer).is_some_and(|d| d.is_saved) {
                // Their counts may have changed.
                let _ = self.commands.send(Command::LoadSavedTags);
            }
            self.start_search_in(InChat {
                peer: Some(peer),
                community: None,
                topic,
                place,
                from: None,
                tags: Vec::new(),
                forum,
                menu: None,
            });
            self.ask_search(false, cx);
        }
        if self.one_column() {
            self.start_column_back();
        }
        window.focus(&self.search.focus_handle(cx));
        cx.notify();
    }

    /// "Search" of a community's box (`searchInCommunity`).
    pub(super) fn search_in_community(
        &mut self,
        community: PeerKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.forum.is_some() {
            self.close_forum(cx);
        }
        // In its open list the field comes to its bar (`_subsectionTopBar`).
        let open = self.community_open == Some(community);
        if !open {
            self.close_archive(cx);
            self.leave_community_list();
            self.archive_slide = None;
        }
        self.start_search_in(InChat {
            peer: None,
            community: Some(community),
            topic: None,
            place: Place::Community,
            from: None,
            tags: Vec::new(),
            forum: open,
            menu: None,
        });
        self.ask_search(false, cx);
        if self.one_column() && self.selected.is_some() {
            self.start_column_back();
        }
        window.focus(&self.search.focus_handle(cx));
        cx.notify();
    }

    /// The field stands in a forum's or a community's bar (or leaves it).
    pub(super) fn topic_field_shown(&self) -> bool {
        self.searching_topic()
            || self.searching_community().is_some()
            || (self.forum.is_some() || self.community_open.is_some())
                && self.topic_search_animating()
    }

    /// The open community whose chats are searched.
    pub(super) fn searching_community(&self) -> Option<PeerKey> {
        let inside = self.search_ui.in_chat.as_ref()?.community?;
        (self.search_ui.open && self.community_open == Some(inside)).then_some(inside)
    }

    /// The search is in the bar of this forum or community.
    pub(super) fn bar_searched(&self, peer: PeerKey) -> bool {
        self.searching_community() == Some(peer)
            || self.searching_topic() && self.forum.as_ref().is_some_and(|f| f.peer == peer)
    }

    /// A forum or its topic is searched: the narrow chat list stays, the search is where
    /// the topics were.
    pub(super) fn searching_topic(&self) -> bool {
        let inside = self.search_ui.in_chat.as_ref();
        self.search_ui.open
            && (self.forum.as_ref()).is_some_and(|f| inside.is_some_and(|i| i.peer == Some(f.peer)))
    }

    /// How much of the topics' search field is in their bar (`_searchShown`).
    pub(super) fn topic_search_shown(&self, forum: PeerKey) -> f32 {
        let on = self.bar_searched(forum);
        match &self.search_ui.field {
            Some((peer, to, shown)) if *peer == forum && *to == on => shown.value(),
            _ if on => 1.,
            _ => 0.,
        }
    }

    pub(super) fn topic_search_animating(&self) -> bool {
        (self.search_ui.field.as_ref()).is_some_and(|(_, _, shown)| shown.animating())
    }

    /// The field comes or goes (`slideWrapDuration`).
    pub(super) fn slide_topic_search(&mut self, forum: PeerKey, from: f32, on: bool) {
        let shown = Simple::new(from, f32::from(on), FIELD_SLIDE, ease_out_circ);
        self.search_ui.field = Some((forum, on, shown));
    }

    /// The results are in the topics' place: for a whole forum only once something
    /// is asked (`WidgetState::Filtered`).
    pub(super) fn topic_search_results(&mut self, forum: PeerKey) -> bool {
        if !self.searching_topic() {
            return false;
        }
        let ui = &mut self.search_ui;
        let whole = (ui.in_chat.as_ref()).is_some_and(|i| i.topic.is_none());
        let asked = ui.scope().is_some();
        let known = (self.forum.as_ref())
            .filter(|f| whole && f.peer == forum)
            .and_then(|f| f.topics.as_ref());
        ui.topics = known.map(|topics| {
            topics
                .iter()
                .filter(|t| !ui.query().is_empty() && name_matches(&t.title, ui.query()))
                .cloned()
                .collect()
        });
        !whole || asked
    }

    /// "Search" of a forum's menu (`searchInChat` with its topics open).
    pub(super) fn search_in_forum(
        &mut self,
        peer: PeerKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(item) = self.chat_item(peer).cloned() {
            self.extra_chats.insert(peer, item);
        }
        self.open_forum(peer, cx);
        self.start_search_in(InChat {
            peer: Some(peer),
            community: None,
            topic: None,
            place: Place::Chat,
            from: None,
            tags: Vec::new(),
            forum: true,
            menu: None,
        });
        self.ask_search(false, cx);
        window.focus(&self.search.focus_handle(cx));
        cx.notify();
    }

    /// "Search" in the open archive's menu.
    pub(super) fn search_in_archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_archive(cx);
        // The results are there at once, over the chat list.
        self.archive_slide = None;
        self.start_search_in(InChat {
            peer: None,
            community: None,
            topic: None,
            place: Place::Archive,
            from: None,
            tags: Vec::new(),
            forum: false,
            menu: None,
        });
        self.ask_search(false, cx);
        window.focus(&self.search.focus_handle(cx));
        cx.notify();
    }

    /// A tag under a message of Saved Messages: all messages with it
    /// (`searchMessages` with the reaction).
    pub(super) fn search_tag(
        &mut self,
        key: ReactionKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search_in_open_chat(window, cx);
        if let Some(inside) = &mut self.search_ui.in_chat {
            inside.place = Place::Chat;
            inside.tags = vec![key];
            self.search_in_changed(cx);
        }
    }

    /// The tags are over the results: only Saved Messages have them.
    pub(super) fn search_tags_shown(&self) -> bool {
        (self.search_ui.in_chat.as_ref())
            .filter(|i| i.place == Place::Chat)
            .and_then(|i| self.chat_item(i.peer?))
            .is_some_and(|d| d.is_saved)
    }

    /// A tag over the results (`SearchTags::fill`'s link): with Shift it is
    /// added to the chosen ones.
    fn choose_tag(&mut self, key: &ReactionKey, shift: bool, cx: &mut Context<Self>) {
        if !self.reactions_ui.premium {
            self.show_premium();
        } else if let Some(inside) = &mut self.search_ui.in_chat {
            toggle_tag(&mut inside.tags, key, shift);
            self.search_in_changed(cx);
        }
        cx.notify();
    }

    /// `SearchTags`' pills: what each is and its text.
    fn search_tags(&self) -> Vec<(TagPill, String)> {
        let Some(inside) = &self.search_ui.in_chat else {
            return Vec::new();
        };
        let mine = &self.reactions_ui.my_tags;
        let mut out = Vec::new();
        if !self.reactions_ui.premium {
            let none = mine.iter().all(|t| t.count <= 0) && inside.tags.is_empty();
            let text = if none { "Add tags" } else { "Unlock" };
            out.push((TagPill::Promo, text.to_string()));
        }
        for tag in mine {
            let chosen = inside.tags.contains(&tag.key);
            if tag.count > 0 || chosen {
                let title = tag.title.clone().filter(|t| !t.is_empty());
                let count = (tag.count > 0).then(|| tag.count.to_string());
                let text = [title, count].into_iter().flatten().collect::<Vec<_>>();
                out.push((TagPill::Tag(tag.key.clone(), chosen), text.join(" ")));
            }
        }
        for key in &inside.tags {
            if !mine.iter().any(|t| t.key == *key) {
                out.push((TagPill::Tag(key.clone(), true), String::new()));
            }
        }
        out
    }

    /// The pills with their places, and the height of all.
    fn search_tags_layout(&self, width: f32, window: &Window) -> (Vec<PlacedTag>, f32) {
        let tags = self.search_tags();
        let widths: Vec<f32> = tags
            .iter()
            .map(|(pill, text)| {
                let text = text_width(window, text, TAG_FONT, FontWeight::NORMAL).ceil();
                super::reactions::tag_base_width()
                    + match pill {
                        TagPill::Promo => (text - lg(TAG_PROMO_LEFT) - lg(TAG_PROMO_RIGHT)).max(0.),
                        TagPill::Tag(..) => text,
                    }
            })
            .collect();
        let room = width - 2. * (lg(FILTER_SKIP) + lg(FILTER_PADDING));
        let line = super::reactions::tag_height();
        let skip = (lg(TAGS_SKIP.0), lg(TAGS_SKIP.1));
        let (at, height) = place_tags(&widths, room, line, skip);
        let height = if height > 0. {
            height + lg(TAGS_BOTTOM)
        } else {
            0.
        };
        let placed = (tags.into_iter().zip(widths).zip(at))
            .map(|(((pill, text), w), at)| PlacedTag { pill, text, w, at })
            .collect();
        (placed, height)
    }

    pub(super) fn search_tags_height(&self, width: f32, window: &Window) -> f32 {
        if self.search_tags_shown() {
            self.search_tags_layout(width, window).1
        } else {
            0.
        }
    }

    pub(super) fn render_search_tags(
        &self,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let (tags, height) = self.search_tags_layout(width, window);
        let left = lg(FILTER_SKIP) + lg(FILTER_PADDING);
        let h = super::reactions::tag_height();
        let font = scale::font(TAG_FONT);
        let mut root = div()
            .relative()
            .w_full()
            .h(gpui::px(height))
            .bg(c(p.dialogs_bg))
            .text_size(font.size)
            .line_height(font.line_height());
        let alone = tags.len() == 1;
        for (i, tag) in tags.into_iter().enumerate() {
            let (bg, fg) = match &tag.pill {
                TagPill::Promo => (p.light_button_bg_over, p.light_button_fg_over),
                TagPill::Tag(_, true) => (p.dialogs_bg_active, p.dialogs_text_fg_active),
                TagPill::Tag(_, false) => (p.dialogs_bg_over, p.window_sub_text_fg),
            };
            let (x, y) = (left + tag.at.0, (lg(TAGS_BOTTOM) / 2.).floor() + tag.at.1);
            let (picture, text_left) = match &tag.pill {
                TagPill::Promo => (
                    div()
                        .absolute()
                        .left(px(5.))
                        .top_0()
                        .w(px(18. - TAG_PROMO_LEFT))
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(Icon::MiniTagLock, fg, window))
                        .into_any_element(),
                    TAG_PROMO_TEXT,
                ),
                TagPill::Tag(key, _) => (self.reaction_icon(key, c(fg)), TAG_TEXT),
            };
            if matches!(tag.pill, TagPill::Promo) && alone {
                // `FillAdditionalText`: the longer phrase where it fits.
                let from = x + tag.w + lg(TAGS_PROMO_SKIP);
                let arrow = crate::icons::icon_width(Icon::MiniArrow, window);
                let room = width - left - from - arrow;
                let phrase = ["to your Saved Messages", "to messages"]
                    .into_iter()
                    .find(|t| text_width(window, t, FONT, FontWeight::NORMAL) < room);
                let main = scale::font(FONT);
                root = root.children(phrase.map(|phrase| {
                    div()
                        .id("search-tags-promo")
                        .absolute()
                        .left(gpui::px(from))
                        .top(gpui::px(y))
                        .h(gpui::px(h))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(main.size)
                        .line_height(main.line_height())
                        .text_color(c(p.window_sub_text_fg))
                        .whitespace_nowrap()
                        .child(phrase)
                        .child(div().pt(px(3.)).child(icon(
                            Icon::MiniArrow,
                            p.window_sub_text_fg,
                            window,
                        )))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_premium();
                            cx.notify();
                        }))
                }));
            }
            let key = match tag.pill {
                TagPill::Tag(key, _) => Some(key),
                TagPill::Promo => None,
            };
            root = root.child(
                div()
                    .id(("search-tag", i))
                    .absolute()
                    .left(gpui::px(x))
                    .top(gpui::px(y))
                    .w(gpui::px(tag.w))
                    .h(gpui::px(h))
                    .cursor_pointer()
                    .child(Self::render_tag_shape(c(bg), 1., tag.w, h))
                    .child(picture)
                    .child(
                        div()
                            .absolute()
                            .left(px(text_left))
                            .top(px(TAG_TEXT_TOP))
                            .whitespace_nowrap()
                            .text_color(c(fg))
                            .child(tag.text),
                    )
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(
                        cx.listener(move |this, e: &gpui::ClickEvent, _, cx| match &key {
                            Some(key) => this.choose_tag(key, e.modifiers().shift, cx),
                            None => {
                                this.show_premium();
                                cx.notify();
                            }
                        }),
                    ),
            );
        }
        root.into_any_element()
    }

    /// What the search left behind: the topics list, or (one column) the chat.
    pub(super) fn search_in_left(
        &mut self,
        was: InChat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(community) = was.community {
            if was.forum && self.community_open.is_none() {
                self.toggle_community_list(community, cx);
            }
            return;
        }
        let Some(peer) = was.peer else {
            // The archive was searched: back to its list.
            self.open_archive(cx);
            return;
        };
        if self.selected == Some(peer) && was.forum {
            self.open_forum(peer, cx);
            let root = self.thread.as_ref().and_then(|t| t.root);
            if let Some(forum) = &mut self.forum {
                forum.active = root;
            }
        } else if self.selected.is_none() && self.one_column() {
            self.open(peer, window, cx);
        }
    }

    /// A chosen place (`ChatSearchIn::tabChanges`).
    fn choose_place(&mut self, place: Place, cx: &mut Context<Self>) {
        let Some(inside) = &mut self.search_ui.in_chat else {
            return;
        };
        if inside.place != place {
            inside.place = place;
            // Whose messages is asked only in a chat.
            if place == Place::Mine {
                inside.from = None;
            }
            self.search_in_changed(cx);
        }
        self.hide_place_menu();
        cx.notify();
    }

    fn search_in_changed(&mut self, cx: &mut Context<Self>) {
        self.search_ui.forget_opened();
        self.ask_search(false, cx);
    }

    pub(super) fn hide_place_menu(&mut self) -> bool {
        let menu = self
            .search_ui
            .in_chat
            .as_mut()
            .and_then(|i| i.menu.as_mut());
        match menu {
            Some(menu) if !menu.hiding => {
                menu.shown = Simple::new(menu.shown.value(), 0., MENU_SHOW, ease_out_quint);
                menu.hiding = true;
                true
            }
            _ => false,
        }
    }

    // ----- The rows over the results -----

    fn place_label(&self, inside: &InChat, place: Place) -> &'static str {
        match place {
            Place::Topic => "This Topic",
            Place::Comments => "These Comments",
            Place::Mine => "My Messages",
            Place::Archive => "Archive",
            Place::Community => "This Community",
            Place::Chat => match inside.peer.and_then(|p| self.chat_item(p)).map(|d| d.kind) {
                Some(ChatKind::Channel) => "This Channel",
                Some(ChatKind::Group) => "This Group",
                _ => "This Chat",
            },
        }
    }

    fn place_picture(
        &self,
        inside: &InChat,
        place: Place,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        match (place, &inside.topic) {
            (Place::Topic, Some(topic)) => match topic.emoji {
                Some(id) => {
                    let side = (lg(PHOTO) * scale::get()).round() as u32;
                    let color: gpui::Hsla = c(p.dialogs_text_fg).into();
                    gpui::canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            crate::custom_emoji::paint(id, bounds.origin, side, color, window);
                        },
                    )
                    .size(px(PHOTO))
                    .into_any_element()
                }
                None => crate::icons::topic_icon(
                    topic.color,
                    topic.general,
                    &topic.title,
                    PHOTO,
                    p.dialogs_text_fg,
                    window,
                ),
            },
            (Place::Mine | Place::Archive | Place::Comments, _) => {
                let glyph = match place {
                    Place::Mine => Icon::MenuChats,
                    Place::Archive => Icon::MenuArchive,
                    _ => Icon::MenuDiscussion,
                };
                div()
                    .size(px(PHOTO))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(glyph, p.menu_icon_fg, window))
                    .into_any_element()
            }
            (Place::Community, _) => {
                let known = inside.community.and_then(|p| self.communities.get(&p));
                match known {
                    Some(view) => self.chat_userpic(PHOTO, &view.item),
                    None => div().size(px(PHOTO)).into_any_element(),
                }
            }
            _ => match inside.peer.and_then(|p| self.chat_item(p)) {
                // `MakeUserpicThumbnail`: our own photo for Saved Messages.
                Some(chat) if chat.is_saved => self.active_userpic(PHOTO, cx),
                Some(chat) => self.chat_userpic(PHOTO, chat),
                None => div().size(px(PHOTO)).into_any_element(),
            },
        }
    }

    /// `ChatSearchIn`'s section: where it is searched, or whose messages.
    pub(super) fn render_search_in_row(
        &self,
        from: bool,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let Some(inside) = &self.search_ui.in_chat else {
            return div().into_any_element();
        };
        let (picture, before, name) = match &inside.from {
            Some(who) if from => (self.chat_userpic(PHOTO, who), "From: ", who.name.clone()),
            _ => (
                self.place_picture(inside, inside.place, window, cx),
                "",
                self.place_label(inside, inside.place).to_string(),
            ),
        };
        let font = scale::font(FONT);
        let before_w = text_width(window, before, FONT, FontWeight::NORMAL).ceil();
        let name_w = text_width(window, &name, FONT, FontWeight::SEMIBOLD).ceil() + 1.;
        let left = lg(PHOTO_LEFT) + lg(PHOTO) + lg(SKIP);
        let down_w = crate::icons::icon_width(Icon::IntroCountryDropdown, window);
        let room = width - left - lg(SKIP) - lg(CANCEL) - 2. * lg(DOWN_SKIP) - down_w - before_w;
        let name_w = name_w.min(room.max(0.));
        let id = if from { "search-from" } else { "search-in" };
        let cancel = self.icon_button(
            if from {
                "search-from-cancel"
            } else {
                "search-in-cancel"
            },
            Icon::DialogsCancelSearch,
            (CANCEL, CANCEL),
            Some(CANCEL_ICON),
            CANCEL_RIPPLE,
            (p.dialogs_menu_icon_fg, p.dialogs_menu_icon_fg_over),
            window,
            cx,
            move |this, window, cx| {
                if from {
                    if let Some(inside) = &mut this.search_ui.in_chat {
                        inside.from = None;
                    }
                    this.search_in_changed(cx);
                } else {
                    this.leave_search(window, cx);
                }
            },
        );
        div()
            .id(id)
            .relative()
            .w_full()
            .h(gpui::px(lg(ROW_HEIGHT) + lg(LINE)))
            .bg(c(p.dialogs_bg))
            .cursor_pointer()
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.window_bold_fg))
            .child(
                div()
                    .absolute()
                    .left(px(PHOTO_LEFT))
                    .top(px((ROW_HEIGHT - PHOTO) / 2.))
                    .child(picture),
            )
            .child(
                div()
                    .absolute()
                    .left(gpui::px(left))
                    .top(px(NAME_TOP))
                    .whitespace_nowrap()
                    .child(before),
            )
            .child(
                div()
                    .absolute()
                    .left(gpui::px(left + before_w))
                    .top(px(NAME_TOP))
                    .w(gpui::px(name_w))
                    .h(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(one_line(name)),
            )
            .child(
                div()
                    .absolute()
                    .left(gpui::px(left + before_w + name_w + lg(DOWN_SKIP)))
                    .top(px(DOWN_TOP))
                    .child(icon(Icon::IntroCountryDropdown, p.window_bold_fg, window)),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .h(gpui::px(lg(LINE)))
                    .bg(c(p.shadow_fg)),
            )
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, _, window, cx| {
                if from {
                    this.show_from_box(window, cx);
                } else if let Some(inside) = &mut this.search_ui.in_chat {
                    inside.menu = Some(PlaceMenu {
                        shown: Simple::new(0., 1., MENU_SHOW, ease_out_quint),
                        hiding: false,
                    });
                }
                cx.notify();
            }))
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top(px((ROW_HEIGHT - CANCEL) / 2.))
                    .child(cancel),
            )
            .into_any_element()
    }

    /// The places' menu over the row (`ChatSearchIn::showMenu`), its chosen one
    /// where the row is. `top`: the panel's top.
    pub(super) fn render_place_menu(
        &mut self,
        top: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let offset = self.scroll_metrics(Area::Search).2;
        if !self.search_ui.open {
            return None;
        }
        let inside = self.search_ui.in_chat.as_mut()?;
        let menu = inside.menu.as_ref()?;
        if menu.shown.animating() {
            window.request_animation_frame();
        } else if menu.hiding {
            inside.menu = None;
            return None;
        }
        let shown = menu.shown.value();
        let p = self.palette();
        let inside = self.search_ui.in_chat.as_ref()?;
        let places = inside.places();
        let active = places.iter().position(|x| *x == inside.place).unwrap_or(0);
        let font = scale::font(FONT);
        let left = lg(PHOTO_LEFT) + lg(PHOTO) + lg(SKIP);
        let check_w = crate::icons::icon_width(Icon::PlayerCheck, window);
        let label_w = (places.iter())
            .map(|&x| {
                let label = self.place_label(inside, x);
                text_width(window, label, FONT, FontWeight::SEMIBOLD).ceil()
            })
            .fold(0., f32::max);
        let width = left + label_w + lg(CHECK_SKIP) + check_w + lg(MENU_PADDING_RIGHT);
        let height = places.len() as f32 * lg(ROW_HEIGHT);
        // It unrolls from the bottom when the chosen one is in the lower half.
        let from_bottom = active * 2 >= places.len();
        let visible = (height * shown).round();
        let cut = if from_bottom { height - visible } else { 0. };
        let mut rows = div().absolute().left_0().top(gpui::px(-cut)).w_full();
        for (i, place) in places.into_iter().enumerate() {
            let label = self.place_label(inside, place);
            rows = rows.child(
                div()
                    .id(("search-place", i))
                    .relative()
                    .w_full()
                    .h(px(ROW_HEIGHT))
                    .cursor_pointer()
                    .hover(|s| s.bg(c(p.window_bg_over)))
                    .child(
                        div()
                            .absolute()
                            .left(px(PHOTO_LEFT))
                            .top(px((ROW_HEIGHT - PHOTO) / 2.))
                            .child(self.place_picture(inside, place, window, cx)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(gpui::px(left))
                            .top(px(NAME_TOP))
                            .h(font.line_height())
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .child(label)
                            .when(i == active, |d| {
                                d.child(div().ml(px(CHECK_SKIP)).child(icon(
                                    Icon::PlayerCheck,
                                    p.media_player_active_fg,
                                    window,
                                )))
                            }),
                    )
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_place(place, cx))),
            );
        }
        let width_list = self.dialogs_width(window);
        let tags = self.search_tags_height(width_list, window);
        let top =
            top + tags + lg(super::search::HEADER_HEIGHT) - offset - active as f32 * lg(ROW_HEIGHT);
        Some(
            div()
                .id("search-places")
                .absolute()
                .left_0()
                .top(gpui::px((top + cut).round()))
                .w(gpui::px(width))
                .h(gpui::px(visible))
                .occlude()
                .overflow_hidden()
                .rounded(px(MENU_RADIUS))
                .bg(c(p.window_bg))
                .shadow(super::layers::box_shadow())
                .opacity(shown)
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(p.window_fg))
                .child(rows)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.hide_place_menu();
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    // ----- The field's buttons -----

    /// "Search messages from" stands in the field: in a group, until somebody
    /// is chosen.
    pub(super) fn search_from_available(&self) -> bool {
        self.search_ui.in_chat.as_ref().is_some_and(|i| {
            i.from.is_none()
                && (i.chat().and_then(|p| self.chat_item(p)))
                    .is_some_and(|d| d.kind == ChatKind::Group)
        })
    }

    /// How much of the calendar's button is in a bar's field: with a query it goes,
    /// in a narrow field it isn't (`searchJumpToDateFits`).
    pub(super) fn bar_calendar(&self, has_text: bool, window: &Window) -> f32 {
        let column = self.dialogs_width(window) - lg(super::threads::FORUM_STRIP_WIDTH);
        let field = column - lg(super::BACK_WIDTH) - lg(super::threads::SEARCH_RIGHT);
        let text = super::text_width(window, "Search", FONT, FontWeight::NORMAL).ceil();
        let needed = lg(BAR_FIELD_SKIP) + text + 2. * lg(BAR_BUTTON);
        if field < needed + lg(super::chrome::CANCEL_SIZE) {
            return 0.;
        }
        let shown = &self.search_ui.calendar_shown;
        if shown.as_ref().is_some_and(Simple::animating) {
            window.request_animation_frame();
        }
        crate::anim::value(shown, f32::from(!has_text))
    }

    /// `_jumpToDate` and `_chooseFromUser` at the field's right.
    pub(super) fn render_search_field_buttons(
        &self,
        has_text: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Stateful<gpui::Div>> {
        // Not over all chats and the archive (`_jumpToDate`).
        if (self.search_ui.in_chat.as_ref()).is_none_or(|i| i.peer.is_none()) {
            return Vec::new();
        }
        let p = self.palette();
        let colors = (p.dialogs_menu_icon_fg, p.dialogs_menu_icon_fg_over);
        let mut out = Vec::new();
        // In a bar both stand left of the cross, that is always there; the first one
        // gives its place when the calendar goes.
        let bar = self.topic_field_shown();
        let calendar = if bar {
            self.bar_calendar(has_text, window)
        } else {
            f32::from(!has_text)
        };
        let (calendar_w, from_w) = if bar {
            (BAR_BUTTON, BAR_BUTTON)
        } else {
            (FIELD_CALENDAR, FIELD_FROM)
        };
        let cross = if bar {
            lg(super::chrome::CANCEL_SIZE)
        } else {
            0.
        };
        if calendar > 0. {
            let button = self.icon_button(
                "search-date",
                Icon::DialogsCalendar,
                (calendar_w, FIELD_BUTTON_HEIGHT),
                Some(FIELD_ICON),
                ((0., 0.), 0.),
                colors,
                window,
                cx,
                |this, _, cx| this.show_calendar(cx),
            );
            out.push(
                button
                    .absolute()
                    .top_0()
                    .right(gpui::px(cross))
                    .opacity(calendar),
            );
        }
        if self.search_from_available() {
            let button = self.icon_button(
                "search-choose-from",
                Icon::DialogsSearchFrom,
                (from_w, FIELD_BUTTON_HEIGHT),
                Some(FIELD_ICON),
                ((0., 0.), 0.),
                colors,
                window,
                cx,
                |this, window, cx| this.show_from_box(window, cx),
            );
            let reserved = lg(calendar_w) * if bar { calendar } else { 1. };
            out.push(
                button
                    .absolute()
                    .top_0()
                    .right(gpui::px((cross + reserved).round())),
            );
        }
        out
    }

    // ----- "Show messages from" -----

    fn show_from_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.search_ui.in_chat.as_ref().and_then(|i| i.peer) else {
            return;
        };
        let palette = self.palette();
        let search = cx.new(|cx| {
            let mut field = TextInput::new("Search", palette, cx);
            field.set_single_line(true);
            field
        });
        cx.observe(&search, |this: &mut Self, _, cx| {
            this.members_query_changed(cx)
        })
        .detach();
        cx.subscribe_in(
            &search,
            window,
            |this: &mut Self, _, _: &crate::text_input::Submit, _, cx| {
                if let Some(row) = this.search_ui.from_box.as_ref().and_then(|b| b.selected) {
                    this.choose_from(row, cx);
                }
            },
        )
        .detach();
        let mut b = FromBox {
            group,
            list: self.chat_item(group).cloned().into_iter().collect(),
            loaded: false,
            matched: HashSet::new(),
            filtered: Vec::new(),
            query: String::new(),
            typed: 0,
            search,
            selected: None,
            scroll: gpui::UniformListScrollHandle::new(),
            focus_pending: true,
        };
        b.filter();
        self.search_ui.from_box = Some(b);
        let _ = self.commands.send(Command::Search(Request::Members {
            peer: group,
            query: String::new(),
        }));
        self.layers.show_layer(LayerBox::Search(SearchLayer::From));
        cx.notify();
    }

    fn members_query_changed(&mut self, cx: &mut Context<Self>) {
        let Some(b) = &mut self.search_ui.from_box else {
            return;
        };
        let query = b.search.read(cx).text().trim().to_string();
        if query == b.query {
            return;
        }
        b.query = query;
        b.typed += 1;
        b.matched.clear();
        b.filter();
        b.selected = (!b.query.is_empty() && !b.filtered.is_empty()).then_some(0);
        b.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
        cx.notify();
        // A basic group's members are all here already.
        if b.query.is_empty() || b.group.kind != tdr_data::tdr_storage::PeerKind::Channel {
            return;
        }
        let typed = b.typed;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MEMBERS_DELAY).await;
            let _ = this.update(cx, |this, _| {
                if let Some(b) = &this.search_ui.from_box
                    && b.typed == typed
                {
                    let _ = this.commands.send(Command::Search(Request::Members {
                        peer: b.group,
                        query: b.query.clone(),
                    }));
                }
            });
        })
        .detach();
    }

    pub(super) fn members_came(&mut self, peer: PeerKey, query: &str, list: Vec<DialogItem>) {
        let Some(b) = &mut self.search_ui.from_box else {
            return;
        };
        if b.group != peer {
            return;
        }
        if !query.is_empty() && b.query == query {
            b.matched = list.iter().map(|d| d.peer).collect();
        }
        b.loaded = true;
        for d in list {
            if !b.list.iter().any(|x| x.peer == d.peer) {
                b.list.push(d);
            }
        }
        b.filter();
        if b.selected.is_some_and(|s| s >= b.filtered.len()) {
            b.selected = None;
        }
    }

    fn choose_from(&mut self, row: usize, cx: &mut Context<Self>) {
        let chosen = (self.search_ui.from_box.as_ref())
            .and_then(|b| b.list.get(*b.filtered.get(row)?).cloned());
        let Some(chosen) = chosen else { return };
        if let Some(inside) = &mut self.search_ui.in_chat {
            inside.from = Some(chosen);
        }
        self.search_ui.from_box = None;
        self.layers.hide_layer();
        self.search_in_changed(cx);
    }

    fn members_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(b) = &mut self.search_ui.from_box else {
            return;
        };
        let step: i64 = match e.keystroke.key.as_str() {
            "down" => 1,
            "up" => -1,
            "pagedown" => 7,
            "pageup" => -7,
            _ => return,
        };
        let last = b.filtered.len() as i64 - 1;
        if last >= 0 {
            let at = b.selected.map_or(-1, |s| s as i64) + step;
            let at = at.clamp(0, last) as usize;
            b.selected = Some(at);
            b.scroll.scroll_to_item(at, gpui::ScrollStrategy::Top);
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn render_from_box(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(b) = &mut self.search_ui.from_box else {
            return div().into_any_element();
        };
        if std::mem::take(&mut b.focus_pending) {
            window.focus(&b.search.focus_handle(cx));
        }
        let b = self.search_ui.from_box.as_ref().expect("checked above");
        let (count, all) = (b.filtered.len(), b.list.len());
        let empty = if b.loaded {
            "No members found"
        } else {
            "Loading..."
        };
        let (scroll, search) = (b.scroll.clone(), b.search.clone());
        let rows = cx.processor(|this: &mut Self, range: Range<usize>, _, cx| {
            range
                .filter_map(|row| this.render_from_row(row, cx))
                .collect::<Vec<_>>()
        });
        // Not resized when the members come (`setSearchMode`'s fixed height).
        let all = if b.loaded { all } else { all.max(8) };
        let list = self.peer_box_list("from-rows", (count, all), empty, &scroll, rows, window);
        self.peer_box(
            ("Show messages from", "from-cancel"),
            search,
            list,
            window,
            cx,
        )
        .capture_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.members_key(e, cx)))
        .into_any_element()
    }

    fn render_from_row(
        &self,
        row: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let b = self.search_ui.from_box.as_ref()?;
        let who = b.list.get(*b.filtered.get(row)?)?;
        Some(
            self.peer_box_row("from-row", row, who, b.selected == Some(row))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if let Some(b) = &mut this.search_ui.from_box {
                        if *hovered {
                            b.selected = Some(row);
                        } else if b.selected == Some(row) {
                            b.selected = None;
                        }
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.choose_from(row, cx))),
        )
    }

    // ----- The calendar -----

    fn show_calendar(&mut self, cx: &mut Context<Self>) {
        let Some(inside) = &self.search_ui.in_chat else {
            return;
        };
        if let (Some(peer), topic) = (inside.peer, inside.topic_root()) {
            self.show_calendar_of(peer, topic, None, cx);
        }
    }

    /// A click on a date over the messages (`Window::DateClickHandler`).
    pub(super) fn show_calendar_at(&mut self, day: NaiveDate, cx: &mut Context<Self>) {
        let Some(peer) = self.selected else { return };
        let topic = (self.thread.as_ref())
            .filter(|t| matches!(t.kind, super::threads::ThreadKind::Topic { .. }))
            .and_then(|t| t.root);
        self.show_calendar_of(peer, topic, Some(day), cx);
    }

    /// `SessionController::showCalendar`.
    fn show_calendar_of(
        &mut self,
        peer: PeerKey,
        topic: Option<i32>,
        asked: Option<NaiveDate>,
        cx: &mut Context<Self>,
    ) {
        let today = chrono::Local::now().date_naive();
        // Telegram was launched in August 2013.
        let mut min = NaiveDate::from_ymd_opt(2013, 8, 1).unwrap_or(today);
        let (mut max, mut highlighted) = (today, None);
        let shown = self.thread.as_ref().and_then(|t| t.root);
        if self.selected == Some(peer) && shown == topic && !self.messages.is_empty() {
            let day = |i: usize| {
                let date = self.messages.get(i).map(|m| m.date).filter(|d| *d > 0)?;
                present::day_of(date)
            };
            if self.history_complete {
                min = day(0).unwrap_or(min);
            }
            if !self.newer_available {
                max = day(self.messages.len() - 1).unwrap_or(max);
            }
            highlighted = day(self.messages_state.logical_scroll_top().item_ix);
        }
        let highlighted = asked.or(highlighted).unwrap_or(max);
        self.open_calendar(peer, topic, None, (min, max), highlighted, cx);
    }

    /// The calendar with the days of a profile's media.
    pub(super) fn open_calendar(
        &mut self,
        peer: PeerKey,
        topic: Option<i32>,
        media: Option<(super::info::Place, tdr_data::search::MediaFilter)>,
        (min, max): (NaiveDate, NaiveDate),
        highlighted: NaiveDate,
        cx: &mut Context<Self>,
    ) {
        let grid = Grid::new(min, max, present::first_weekday());
        let highlighted = highlighted.clamp(grid.min, grid.max);
        let scroll = ScrollHandle::new();
        let to = grid.row_of(month_of(highlighted)) as f32 * lg(CELL.1);
        scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(-to)));
        self.search_ui.calendar = Some(CalendarBox {
            peer,
            topic,
            media,
            grid,
            highlighted,
            scroll,
            focus: cx.focus_handle(),
            focus_pending: true,
            asked: HashSet::new(),
            days: HashMap::new(),
            hold: 0,
            jumped: false,
            month: None,
            selecting: None,
        });
        self.layers
            .show_layer(LayerBox::Search(SearchLayer::Calendar));
        cx.notify();
    }

    /// To the month `skip` months away (`skipMonth`, `setExactScroll`).
    fn calendar_skip(&mut self, skip: i32, cx: &mut Context<Self>) {
        let Some(b) = &self.search_ui.calendar else {
            return;
        };
        let cell = lg(CELL.1);
        let month = b.grid.month_at(-f32::from(b.scroll.offset().y), cell);
        let by = Months::new(skip.unsigned_abs());
        let to = if skip < 0 {
            month.checked_sub_months(by)
        } else {
            month.checked_add_months(by)
        };
        self.calendar_show_month(to.unwrap_or(month), cx);
    }

    fn calendar_show_month(&mut self, month: NaiveDate, cx: &mut Context<Self>) {
        let Some(b) = &self.search_ui.calendar else {
            return;
        };
        let cell = lg(CELL.1);
        let to = month.clamp(month_of(b.grid.min), month_of(b.grid.max));
        let max = (b.grid.rows as f32 - CALENDAR_ROWS).max(0.) * cell;
        let y = (b.grid.row_of(to).max(0) as f32 * cell).min(max);
        b.scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(-y)));
        cx.notify();
    }

    /// An arrow is pressed: held long enough, it goes to the start or the end.
    fn calendar_arrow_held(&mut self, skip: i32, cx: &mut Context<Self>) {
        let Some(b) = &mut self.search_ui.calendar else {
            return;
        };
        b.hold += 1;
        b.jumped = false;
        let hold = b.hold;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOLD_JUMP).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(b) = &mut this.search_ui.calendar
                    && b.hold == hold
                {
                    b.jumped = true;
                    this.calendar_skip(skip * ALL_MONTHS, cx);
                }
            });
        })
        .detach();
    }

    /// The pictures of the month shown and those beside it.
    fn ask_calendar_days(&mut self, month: NaiveDate) {
        let Some(b) = &mut self.search_ui.calendar else {
            return;
        };
        // Only for whole chats, as in tdesktop.
        if b.topic.is_some() {
            return;
        }
        let around = [
            Some(month),
            month.checked_sub_months(Months::new(1)),
            month.checked_add_months(Months::new(1)),
        ];
        for month in around.into_iter().flatten() {
            let inside = month >= month_of(b.grid.min) && month <= b.grid.max;
            if inside && b.asked.insert(month) {
                let _ = self.commands.send(Command::Search(Request::Days {
                    peer: b.peer,
                    filter: b.media.map(|m| m.1),
                    since: present::start_of_day(month),
                    till: present::start_of_day(month + Months::new(1)) - 1,
                }));
            }
        }
    }

    pub(super) fn calendar_days_came(&mut self, peer: PeerKey, days: Vec<DayPicture>) {
        let Some(b) = &mut self.search_ui.calendar else {
            return;
        };
        if b.peer != peer {
            return;
        }
        for picture in days {
            if let Some(day) = present::day_of(picture.date) {
                b.days.entry(day).or_insert(DayImage {
                    picture,
                    shown: Cell::new(None),
                });
            }
        }
    }

    /// A day's picture, as far as it is shown (0: not loaded yet).
    fn render_day_picture(
        &self,
        peer: PeerKey,
        day: &DayImage,
        side: f32,
        window: &mut Window,
    ) -> Option<(AnyElement, f32)> {
        let picture = &day.picture;
        self.media_ui.set_origin(Some((peer, picture.id)));
        let loaded = (picture.file.as_ref()).is_some_and(|f| self.media_picture(f).is_some());
        if !loaded && picture.stripped.is_none() {
            // Its answer paints the window again.
            crate::repaint::after_ms(100);
            self.media_ui.set_origin(None);
            return None;
        }
        let since = day.shown.get().unwrap_or_else(|| {
            day.shown.set(Some(Instant::now()));
            Instant::now()
        });
        let t = (since.elapsed().as_secs_f32() * 1000. / DAY_SHOW).min(1.);
        if t < 1. {
            window.request_animation_frame();
        }
        let p = self.palette();
        let size = (side * crate::anim::ease_out_cubic(t)).max(1.);
        let stripped = (picture.stripped.clone()).map(|(id, b)| (format!("stripped:day:{id}"), b));
        let image = self.cover_canvas(
            picture.file.clone(),
            stripped,
            p.image_bg,
            gpui::Corners::all(gpui::px(size / 2.)),
            false,
            Some(p.song_cover_overlay_fg),
        );
        self.media_ui.set_origin(None);
        let at = (side - size) / 2.;
        let element = div()
            .absolute()
            .left(gpui::px(at))
            .top(gpui::px(at))
            .size(gpui::px(size))
            .child(image)
            .into_any_element();
        Some((element, t))
    }

    // ----- The month and the year -----

    fn show_month_picker(&mut self, month: NaiveDate, cx: &mut Context<Self>) {
        if let Some(b) = &mut self.search_ui.calendar {
            b.month = Some(MonthPicker::new(month, &b.grid));
            b.focus_pending = true;
            self.layers.show_layer(LayerBox::Search(SearchLayer::Month));
            cx.notify();
        }
    }

    fn month_picked(&mut self, cx: &mut Context<Self>) {
        let month = (self.search_ui.calendar.as_ref())
            .and_then(|b| b.month.as_ref())
            .and_then(MonthPicker::chosen);
        if let Some(month) = month {
            self.calendar_show_month(month, cx);
        }
        self.leave_month_picker(cx);
    }

    fn leave_month_picker(&mut self, cx: &mut Context<Self>) {
        if let Some(b) = &mut self.search_ui.calendar {
            b.focus_pending = true;
        }
        self.layers.hide_layer();
        cx.notify();
    }

    fn turn_drum(&mut self, years: bool, cx: &mut Context<Self>, turn: impl FnOnce(&mut Drum)) {
        if let Some(b) = &mut self.search_ui.calendar
            && let Some(m) = &mut b.month
        {
            m.keys_years = years;
            turn(if years { &mut m.years } else { &mut m.months });
            cx.notify();
        }
    }

    fn month_picker_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let years = (self.search_ui.calendar.as_ref())
            .and_then(|b| b.month.as_ref())
            .is_some_and(|m| m.keys_years);
        let page = DRUM_HEIGHT / DRUM_ITEM;
        match e.keystroke.key.as_str() {
            "up" => self.turn_drum(years, cx, |d| d.skip(-1.)),
            "down" => self.turn_drum(years, cx, |d| d.skip(1.)),
            "pageup" => self.turn_drum(years, cx, |d| d.skip(-page)),
            "pagedown" => self.turn_drum(years, cx, |d| d.skip(page)),
            "left" => self.turn_drum(false, cx, |_| {}),
            "right" | "tab" => self.turn_drum(true, cx, |_| {}),
            "enter" => self.month_picked(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn render_calendar_month(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(b) = &mut self.search_ui.calendar else {
            return div().into_any_element();
        };
        if std::mem::take(&mut b.focus_pending) {
            window.focus(&b.focus);
        }
        let grid = b.grid;
        let Some(m) = &mut b.month else {
            return div().into_any_element();
        };
        m.follow_year(&grid);
        if [&m.months, &m.years]
            .iter()
            .any(|d| d.turn.as_ref().is_some_and(Simple::animating))
        {
            window.request_animation_frame();
        }
        let focus = b.focus.clone();
        let p = self.palette();
        let font = scale::font(DRUM_FONT);
        let width = lg(CALENDAR_WIDTH) - 2. * lg(DRUM_SIDE);
        let half = (width / 2.).floor();
        let (item, height) = (lg(DRUM_ITEM), lg(DRUM_HEIGHT));
        let mut body = div()
            .relative()
            .mx(px(DRUM_SIDE))
            .h(gpui::px(height))
            .overflow_hidden()
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.window_fg));
        for years in [false, true] {
            let m = self
                .search_ui
                .calendar
                .as_ref()
                .and_then(|b| b.month.as_ref());
            let Some(m) = m else { break };
            let drum = if years { &m.years } else { &m.months };
            let at = drum.position();
            let mut column = div()
                .id(if years { "drum-years" } else { "drum-months" })
                .absolute()
                .top_0()
                .left(gpui::px(if years { half } else { 0. }))
                .w(gpui::px(half))
                .h(gpui::px(height))
                .overflow_hidden()
                .cursor_pointer();
            for i in 0..drum.count {
                let away = (i as f32 - at) * item;
                let opacity = 1. - (away / (height / 2.)).abs();
                if opacity <= 0. {
                    continue;
                }
                let value = drum.first + i;
                let text = if years {
                    value.to_string()
                } else {
                    NaiveDate::from_ymd_opt(2024, value as u32, 1)
                        .map(|d| d.format("%B").to_string())
                        .unwrap_or_default()
                };
                column = column.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(gpui::px((height - item) / 2. + away))
                        .w_full()
                        .h(gpui::px(item))
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(opacity)
                        .child(text),
                );
            }
            // The drum's top in the window, for the clicked item.
            let top = std::rc::Rc::new(Cell::new(0.));
            let top_out = top.clone();
            let column = column
                .child(
                    gpui::canvas(
                        move |bounds, _, _| top_out.set(f32::from(bounds.top())),
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
                .on_scroll_wheel(cx.listener(move |this, e: &gpui::ScrollWheelEvent, _, cx| {
                    let lines = match e.delta {
                        gpui::ScrollDelta::Lines(l) => l.y,
                        gpui::ScrollDelta::Pixels(d) => f32::from(d.y) / item,
                    };
                    if lines != 0. {
                        this.turn_drum(years, cx, |d| d.skip(-lines.signum()));
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                        window.prevent_default();
                        let y = f32::from(e.position.y);
                        this.turn_drum(years, cx, |d| d.press(y));
                    }),
                )
                .on_mouse_move(cx.listener(move |this, e: &gpui::MouseMoveEvent, _, cx| {
                    if e.pressed_button == Some(MouseButton::Left) {
                        let y = f32::from(e.position.y);
                        this.turn_drum(years, cx, |d| d.drag_to(y, item));
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, e: &gpui::MouseUpEvent, _, cx| {
                        let y = f32::from(e.position.y) - top.get();
                        this.turn_drum(years, cx, |d| d.release(y, (item, height)));
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.release_drum(years, (item, height), cx);
                    }),
                );
            body = body.child(column);
        }
        for side in [-1., 1.] {
            body = body.child(
                div()
                    .absolute()
                    .left_0()
                    .top(gpui::px((height / 2. + side * item / 2.).floor()))
                    .w_full()
                    .h(px(DRUM_LINE))
                    .bg(c(p.active_line_fg)),
            );
        }
        let cancel = self.box_button(
            "calendar-month-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, cx| this.leave_month_picker(cx),
        );
        let show = self.box_button(
            "calendar-month-show",
            "Show",
            false,
            window,
            cx,
            |this, _, cx| this.month_picked(cx),
        );
        let body = div().pt(px(DRUM_TOP)).child(body);
        self.box_frame(CALENDAR_WIDTH, body, vec![show, cancel])
            .track_focus(&focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.month_picker_key(e, cx)))
            .into_any_element()
    }

    /// The mouse was let go outside a drum it held.
    fn release_drum(&mut self, years: bool, size: (f32, f32), cx: &mut Context<Self>) {
        let held = (self.search_ui.calendar.as_ref())
            .and_then(|b| b.month.as_ref())
            .map(|m| if years { &m.years } else { &m.months })
            .is_some_and(|d| d.drag.is_some());
        if held {
            self.turn_drum(years, cx, |d| {
                d.drag = d.drag.map(|(y, _)| (y, true));
                d.release(0., size);
            });
        }
    }

    fn calendar_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let skip = match e.keystroke.key.as_str() {
            "left" | "up" | "pageup" => -1,
            "right" | "down" | "pagedown" => 1,
            "home" => -ALL_MONTHS,
            "end" => ALL_MONTHS,
            _ => return,
        };
        self.calendar_skip(skip, cx);
        cx.stop_propagation();
    }

    /// Esc leaves the choosing of days first.
    pub(super) fn calendar_cancel_selection(&mut self) -> bool {
        self.layers.shows(LayerBox::Search(SearchLayer::Calendar))
            && (self.search_ui.calendar.as_mut()).is_some_and(|b| b.selecting.take().is_some())
    }

    /// The box over the calendar asking about the chosen days
    /// (`DeleteMessagesBox` with days).
    pub(super) fn render_calendar_clear(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let Some((b, s)) =
            (self.search_ui.calendar.as_ref()).and_then(|b| Some((b, b.selecting.as_ref()?)))
        else {
            return div().into_any_element();
        };
        let Some((first, last)) = s.range else {
            return div().into_any_element();
        };
        let font = scale::font(14.);
        let what = if first == last {
            present::day_divider(first, chrono::Local::now().date_naive())
        } else {
            format!("{} selected days", s.count())
        };
        let start = if first == last {
            "Are you sure you want to delete all messages for "
        } else {
            "Are you sure you want to delete all messages for the "
        };
        let bold = start.len()..start.len() + what.len();
        let text = format!("{start}{what}?");
        let mut color: gpui::Hsla = c(p.box_text_fg).into();
        // Another color: GPUI keeps the previous run's font otherwise.
        color.a -= 1. / 512.;
        let question = gpui::StyledText::new(text).with_highlights([(
            bold,
            gpui::HighlightStyle {
                color: Some(color),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            },
        )]);
        let revoke = self.calendar_revoke_name(b.peer);
        let checked = self.clear_revoke;
        let body = div()
            .px(px(24.))
            .pt(px(24.))
            .pb(px(14.))
            .text_size(font.size)
            .line_height(px(22.))
            .text_color(c(p.box_text_fg))
            .child(question)
            .child(div().mt(px(22.)).child("This action cannot be undone."))
            .children(revoke.map(|name| {
                let label = format!("Also delete for {name}");
                div().mt(px(10.)).ml(px(-22.)).child(
                    self.settings_checkbox("clear-revoke", label, checked, window, cx)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear_revoke = !this.clear_revoke;
                            cx.notify();
                        })),
                )
            }));
        let confirm = self.box_button(
            "clear-confirm",
            "Delete",
            true,
            window,
            cx,
            |this, _, cx| this.calendar_clear_confirmed(cx),
        );
        let cancel = self.box_button("clear-cancel", "Cancel", false, window, cx, |this, _, _| {
            this.layers.hide_layer()
        });
        self.box_frame(320., body, vec![confirm, cancel])
            .into_any_element()
    }

    /// Whom the messages can be deleted for too (`canRevokeFullHistory`).
    fn calendar_revoke_name(&self, peer: PeerKey) -> Option<String> {
        let chat = self.chat_item(peer)?;
        let person = chat.kind == tdr_data::describe::PeerKind::User && !chat.is_saved;
        person.then(|| {
            let first = chat.name.split_whitespace().next();
            first.unwrap_or(&chat.name).to_string()
        })
    }

    fn calendar_clear_confirmed(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.search_ui.calendar.as_ref() else {
            return;
        };
        let peer = b.peer;
        if let Some((first, last)) = b.selecting.and_then(|s| s.range) {
            let _ = self.commands.send(Command::DeleteDays {
                peer,
                from: present::start_of_day(first),
                till: present::start_of_day(last.succ_opt().unwrap_or(last)),
                revoke: self.clear_revoke && self.calendar_revoke_name(peer).is_some(),
            });
        }
        self.layers.hide_with_parent();
        cx.notify();
    }

    fn calendar_day_chosen(&mut self, day: NaiveDate, cx: &mut Context<Self>) {
        let Some(b) = &self.search_ui.calendar else {
            return;
        };
        if let Some((place, _)) = b.media {
            self.layers.hide_layer();
            self.media_list_from(place, day);
            cx.notify();
            return;
        }
        let _ = self.commands.send(Command::Search(Request::Date {
            peer: b.peer,
            topic: b.topic,
            date: present::start_of_day(day),
        }));
        self.layers.hide_layer();
        cx.notify();
    }

    pub(super) fn render_calendar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(b) = &mut self.search_ui.calendar else {
            return div().into_any_element();
        };
        if std::mem::take(&mut b.focus_pending) {
            window.focus(&b.focus);
        }
        let p = self.palette();
        let b = self.search_ui.calendar.as_ref().expect("checked above");
        let grid = b.grid;
        let cell = (lg(CELL.0), lg(CELL.1));
        let offset = -f32::from(b.scroll.offset().y);
        let month = grid.month_at(offset, cell.1);
        let peer = b.peer;
        self.ask_calendar_days(month);
        let b = self.search_ui.calendar.as_ref().expect("checked above");
        let font = scale::font(FONT);
        let title_font = scale::font(TITLE_FONT);
        let view = CALENDAR_ROWS * cell.1;

        let day_w = text_width(window, "Mon", FONT, FontWeight::NORMAL);
        let title_left = lg(CALENDAR_PADDING) + (cell.0 - day_w) / 2.;
        let mut names = div().flex().pl(px(CALENDAR_PADDING)).h(px(CALENDAR_DAYS));
        for i in 0..7 {
            names = names.child(
                div()
                    .w(gpui::px(cell.0))
                    .text_center()
                    .child(grid.day(0, i).format("%a").to_string()),
            );
        }

        let mut days = div()
            .relative()
            .w_full()
            .h(gpui::px(grid.rows as f32 * cell.1));
        let from = ((offset / cell.1).floor() as i64 - 1).max(0);
        let till = (from + CALENDAR_ROWS as i64 + 3).min(grid.rows);
        let selecting = b.selecting;
        let range = selecting.and_then(|s| s.range);
        // The chosen days of a row as one bar.
        if let Some((first, last)) = range {
            for row in from..till {
                let chosen: Vec<i64> = (0..7)
                    .filter(|x| (first..=last).contains(&grid.day(row, *x)))
                    .collect();
                let (Some(a), Some(z)) = (chosen.first(), chosen.last()) else {
                    continue;
                };
                let (inner, line) = (lg(CELL_INNER), lg(LINE));
                let skip = ((cell.0 - inner) / 2., (cell.1 - inner) / 2.);
                days = days.child(
                    div()
                        .absolute()
                        .left(gpui::px(
                            lg(CALENDAR_PADDING) + *a as f32 * cell.0 + skip.0 - line,
                        ))
                        .top(gpui::px(row as f32 * cell.1 + skip.1 - line))
                        .w(gpui::px((z - a) as f32 * cell.0 + inner + 2. * line))
                        .h(gpui::px(inner + 2. * line))
                        .rounded_full()
                        .bg(c(p.active_button_bg)),
                );
            }
        }
        for (row, column) in (from..till).flat_map(|r| (0..7).map(move |x| (r, x))) {
            let day = grid.day(row, column);
            let chosen = range.is_some_and(|(a, z)| (a..=z).contains(&day));
            let grey = !chosen && month_of(day) != month;
            let enabled = day >= grid.min && day <= grid.max;
            let highlighted = selecting.is_none() && day == b.highlighted;
            let color = match (enabled, highlighted, grey) {
                _ if chosen => p.active_button_fg,
                (_, true, false) => p.dialogs_name_fg_active,
                (false, ..) | (_, _, true) => p.window_sub_text_fg,
                _ => p.window_fg,
            };
            let circle = highlighted.then(|| {
                div().absolute().size_full().rounded_full().bg(c(if grey {
                    p.window_bg_over
                } else {
                    p.dialogs_bg_active
                }))
            });
            let index = (row * 7 + column) as usize;
            let ripple: gpui::SharedString = format!("calendar-{index}").into();
            let inner = lg(CELL_INNER);
            let picture =
                (b.days.get(&day)).and_then(|d| self.render_day_picture(peer, d, inner, window));
            // The number is white once the picture is under it.
            let covered = picture.as_ref().is_some_and(|(_, t)| *t > 0.5);
            let pictured = picture.is_some();
            let color = if covered && !(highlighted && grey) {
                p.active_button_fg
            } else {
                color
            };
            let press = ripple.clone();
            let element = div()
                .id(("calendar-day", index))
                .absolute()
                .left(gpui::px(lg(CALENDAR_PADDING) + column as f32 * cell.0))
                .top(gpui::px(row as f32 * cell.1))
                .w(gpui::px(cell.0))
                .h(gpui::px(cell.1))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .relative()
                        .size(gpui::px(inner))
                        .flex()
                        .items_center()
                        .justify_center()
                        .children(picture.map(|(image, _)| {
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .when(grey, |d| d.opacity(0.5))
                                .child(image)
                        }))
                        .children(circle)
                        .children(self.ripple_layer(
                            if selecting.is_some() { "" } else { &ripple },
                            inner,
                            inner,
                            if pictured {
                                p.shadow_fg
                            } else if highlighted && !grey {
                                p.dialogs_ripple_bg_active
                            } else {
                                p.window_bg_over
                            },
                            true,
                        ))
                        .child(
                            div()
                                .relative()
                                .text_color(c(color))
                                .when(pictured, |d| d.font_weight(FontWeight::SEMIBOLD))
                                .child(day.day().to_string()),
                        ),
                );
            days = days.child(if enabled {
                element
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                            window.prevent_default();
                            let b = this.search_ui.calendar.as_mut();
                            match b.and_then(|b| b.selecting.as_mut()) {
                                Some(s) => s.press(day, e.modifiers.shift),
                                None => {
                                    this.press_button(press.clone(), (inner / 2., inner / 2.));
                                }
                            }
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, e: &gpui::MouseMoveEvent, _, cx| {
                        let b = this.search_ui.calendar.as_mut();
                        if let Some(s) = b.and_then(|b| b.selecting.as_mut()) {
                            s.held &= e.pressed_button == Some(MouseButton::Left);
                            let was = *s;
                            if s.held {
                                s.extend(day);
                            }
                            if *s != was {
                                cx.notify();
                            }
                        }
                    }))
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.release_buttons()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.release_buttons();
                        let b = this.search_ui.calendar.as_ref();
                        if b.is_some_and(|b| b.selecting.is_none()) {
                            this.calendar_day_chosen(day, cx);
                        }
                    }))
            } else {
                element
            });
        }

        // The title: a triangle and the month; a click opens the month picker.
        let triangle = lg(LINE) * 6.;
        let color = c(p.window_sub_text_fg);
        let title = div()
            .id("calendar-title")
            .when(selecting.is_none(), |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.show_month_picker(month, cx)))
            })
            .absolute()
            .left(gpui::px(title_left))
            .top_0()
            .h(px(CALENDAR_TITLE))
            .flex()
            .items_center()
            .child(
                gpui::canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| paint_triangle(bounds, color, window),
                )
                .flex_none()
                .w(gpui::px(triangle))
                .h(gpui::px(triangle)),
            )
            .child(
                div()
                    .ml(gpui::px(triangle))
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.box_title_fg))
                    .child(match selecting.map(|s| s.count()) {
                        None => month.format("%B %Y").to_string(),
                        Some(0) => "Select days".into(),
                        Some(1) => "1 day".into(),
                        Some(n) => format!("{n} days"),
                    }),
            );
        let mut arrows = div().absolute().right(px(5.)).top_0().flex();
        for (id, glyph, enabled, skip) in [
            (
                "calendar-previous",
                Icon::CalendarUp,
                month > month_of(grid.min),
                -1,
            ),
            (
                "calendar-next",
                Icon::CalendarDown,
                month < month_of(grid.max),
                1,
            ),
        ] {
            let color = if enabled {
                p.box_title_fg
            } else {
                p.menu_icon_fg
            };
            let tip = if skip < 0 {
                "Press and hold to jump to the start."
            } else {
                "Press and hold to jump to the end."
            };
            let button = self.icon_button(
                id,
                glyph,
                (CALENDAR_TITLE, CALENDAR_TITLE),
                None,
                CALENDAR_BUTTON_RIPPLE,
                (color, color),
                window,
                cx,
                move |this, _, cx| {
                    let jumped = (this.search_ui.calendar.as_mut())
                        .is_some_and(|b| std::mem::take(&mut b.jumped));
                    if enabled && !jumped {
                        this.calendar_skip(skip, cx);
                    }
                },
            );
            let stop = cx.listener(|this, _: &gpui::MouseUpEvent, _, _| {
                if let Some(b) = &mut this.search_ui.calendar {
                    b.hold += 1;
                }
            });
            arrows = arrows.child(
                div()
                    .capture_any_mouse_down(cx.listener(move |this, _, _, cx| {
                        if enabled {
                            this.calendar_arrow_held(skip, cx);
                        }
                    }))
                    .capture_any_mouse_up(stop)
                    .child(button.when(enabled, |b| {
                        b.tooltip(move |_, cx| cx.new(|_| super::settings::SettingTip(tip)).into())
                    })),
            );
        }
        // `FloatingDate`: the month while the title counts days.
        let floating = selecting.map(|_| {
            let text = month.format("%B %Y").to_string();
            let w = text_width(window, &text, FONT, FontWeight::SEMIBOLD).ceil() + 1.;
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(gpui::px(lg(CALENDAR_TITLE) + font.height))
                .flex()
                .justify_center()
                .child(
                    super::service_pill(p, text, w)
                        .bg(c(p.radial_bg))
                        .text_color(c(p.radial_fg)),
                )
        });
        let body = div()
            .relative()
            .flex()
            .flex_col()
            .text_size(font.size)
            .line_height(font.line_height())
            .child(
                div()
                    .relative()
                    .h(px(CALENDAR_TITLE))
                    .child(title)
                    .child(arrows),
            )
            .child(names.text_color(c(p.box_title_additional_fg)))
            .child(
                div()
                    .id("calendar-scroll")
                    .h(gpui::px(view))
                    .overflow_y_scroll()
                    .track_scroll(&b.scroll)
                    .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(days),
            )
            .children(floating);
        let focus = b.focus.clone();
        // The days of a private chat can be cleared (`allowsSelection`).
        let can_select = peer.kind == tdr_data::tdr_storage::PeerKind::User
            && b.topic.is_none()
            && b.media.is_none();
        let right = match selecting {
            Some(_) => self.box_button(
                "calendar-cancel",
                "Cancel",
                false,
                window,
                cx,
                |this, _, cx| {
                    this.calendar_cancel_selection();
                    cx.notify();
                },
            ),
            None => self.box_button(
                "calendar-close",
                "Close",
                false,
                window,
                cx,
                |this, _, _| this.layers.hide_layer(),
            ),
        };
        let left = can_select.then(|| match selecting.map(|s| s.count()) {
            None => self.box_button(
                "calendar-select",
                "Select days",
                false,
                window,
                cx,
                |this, _, cx| {
                    if let Some(b) = &mut this.search_ui.calendar {
                        b.selecting = Some(DaySelection::default());
                    }
                    cx.notify();
                },
            ),
            Some(count) => self
                .box_button(
                    "calendar-clear",
                    "Clear history",
                    true,
                    window,
                    cx,
                    |this, _, cx| {
                        let b = this.search_ui.calendar.as_ref();
                        if b.and_then(|b| b.selecting).is_some_and(|s| s.count() > 0) {
                            this.clear_revoke = false;
                            this.layers.show_layer(LayerBox::Search(SearchLayer::Clear));
                        }
                        cx.notify();
                    },
                )
                .when(count == 0, |d| {
                    d.opacity(0.5).cursor_default().bg(c(p.box_bg))
                }),
        });
        let (right, left) = (right.absolute().right_0(), left);
        // `addLeftButton`: at the other end of the buttons' row.
        let row = div()
            .id("calendar-buttons")
            .relative()
            .w(gpui::px(lg(CALENDAR_WIDTH) - 2. * lg(BUTTONS_SIDE)))
            .h(px(super::layers::BUTTON_HEIGHT))
            .children(left.map(|b| b.absolute().left_0()))
            .child(right);
        self.box_frame(CALENDAR_WIDTH, body, vec![row])
            .track_focus(&focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.calendar_key(e, cx)))
            .into_any_element()
    }
}

/// The title's triangle, pointing right: an outline inside it, as thick as
/// needed to fill it, with sharp corners.
fn paint_triangle(bounds: gpui::Bounds<gpui::Pixels>, color: gpui::Rgba, window: &mut Window) {
    let side = f32::from(bounds.size.width);
    let (l, t) = (f32::from(bounds.left()), f32::from(bounds.top()));
    // The inscribed circle: its radius, also the distance of its centre to the left.
    let radius = side / (1. + 5f32.sqrt());
    let half = radius * 0.51;
    let inner = |x: f32, y: f32| {
        let k = (radius - half) / radius;
        (
            l + radius + (x * side - radius) * k,
            t + side / 2. + (y - 0.5) * side * k,
        )
    };
    let (a, b, tip) = (inner(0., 0.), inner(0., 1.), inner(1., 0.5));
    crate::vector::paint_strokes(
        &[&[a, tip, b, a, tip]],
        crate::vector::Stroke::new(2. * half).join(crate::vector::Join::Miter),
        color,
        window,
    );
}

/// The boxes of the search and the calendar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SearchLayer {
    /// "Show messages from" (`SearchUi::from_box`).
    From,
    /// The calendar over the chat (`SearchUi::calendar`).
    Calendar,
    /// Its month and year (`FillMonthYearPicker`), back to it when closed.
    Month,
    /// "Clear history" for the days chosen in the calendar.
    Clear,
    /// "Do you want to clear your search history?"
    ClearRecent,
    /// "Remove all & Disable" of the frequent contacts.
    DisableTop,
}

impl SearchLayer {
    /// The box it stands over.
    pub(in crate::ui) fn under(self) -> Option<LayerBox> {
        matches!(self, Self::Month | Self::Clear).then_some(LayerBox::Search(Self::Calendar))
    }
}

impl MainView {
    pub(in crate::ui) fn render_search_layer(
        &mut self,
        layer: SearchLayer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layer {
            SearchLayer::From => self.render_from_box(window, cx),
            SearchLayer::Calendar => self.render_calendar(window, cx),
            SearchLayer::Month => self.render_calendar_month(window, cx),
            SearchLayer::Clear => self.render_calendar_clear(window, cx),
            SearchLayer::ClearRecent => self.render_search_question(false, window, cx),
            SearchLayer::DisableTop => self.render_search_question(true, window, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn tags_go_to_the_next_line() {
        let (at, height) = place_tags(&[60., 60., 60.], 130., 22., (8., 4.));
        assert_eq!(at, [(0., 0.), (68., 0.), (0., 26.)]);
        assert_eq!(height, 48.);
        assert_eq!(place_tags(&[], 130., 22., (8., 4.)).1, 0.);
    }

    #[test]
    fn a_tag_is_chosen_alone_or_added() {
        let (a, b) = (ReactionKey::Custom(1), ReactionKey::Custom(2));
        let mut tags = Vec::new();
        toggle_tag(&mut tags, &a, false);
        toggle_tag(&mut tags, &b, false);
        assert_eq!(tags, std::slice::from_ref(&b));
        toggle_tag(&mut tags, &a, true);
        assert_eq!(tags, [b.clone(), a.clone()]);
        toggle_tag(&mut tags, &b, false);
        assert_eq!(tags, [a]);
    }

    #[test]
    fn the_month_picker_has_the_calendars_months() {
        let grid = Grid::new(day(2013, 8, 1), day(2026, 3, 28), 0);
        let mut m = MonthPicker::new(day(2020, 11, 1), &grid);
        assert_eq!((m.months.first, m.months.count), (1, 12));
        assert_eq!(m.chosen(), Some(day(2020, 11, 1)));
        // The last year ends in March, the first one begins in August.
        m.years = Drum::new(2013, 2026, 2026);
        m.follow_year(&grid);
        assert_eq!(m.chosen(), Some(day(2026, 3, 1)));
        m.years = Drum::new(2013, 2026, 2013);
        m.follow_year(&grid);
        assert_eq!(m.chosen(), Some(day(2013, 8, 1)));
    }

    #[test]
    fn a_drum_stops_at_an_item() {
        let mut d = Drum::new(2013, 2026, 2020);
        d.press(100.);
        d.drag_to(30., 40.);
        d.release(30., (40., 200.));
        assert_eq!(d.to, 9.);
        // A click on the item under the middle one.
        d.press(140.);
        d.release(140., (40., 200.));
        assert_eq!(d.to, 10.);
        d.skip(100.);
        assert_eq!(d.to, 13.);
    }

    #[test]
    fn days_are_chosen_by_two_presses_or_a_drag() {
        let day = |d| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        let mut s = DaySelection::default();
        assert_eq!(s.count(), 0);
        s.press(day(10), false);
        assert_eq!(s.count(), 1);
        s.press(day(7), false);
        assert_eq!(s.range, Some((day(7), day(10))));
        // A third press starts over, Shift goes on.
        s.press(day(20), false);
        assert_eq!(s.range, Some((day(20), day(20))));
        s.extend(day(22));
        assert_eq!(s.count(), 3);
        s.press(day(25), true);
        assert_eq!(s.range, Some((day(20), day(25))));
    }

    #[test]
    fn the_calendar_has_whole_weeks() {
        // August 1, 2013 was a Thursday, December 31, 2026 is one too.
        let grid = Grid::new(day(2013, 8, 1), day(2026, 12, 28), 0);
        assert_eq!(grid.first, day(2013, 7, 29));
        assert_eq!(grid.day(grid.rows - 1, 3), day(2026, 12, 31));
        assert_eq!(grid.row_of(day(2013, 8, 4)), 0);
        assert_eq!(grid.row_of(day(2013, 8, 5)), 1);
        // Weeks from Sunday.
        let sunday = Grid::new(day(2013, 8, 1), day(2013, 8, 9), 6);
        assert_eq!(sunday.first, day(2013, 7, 28));
        assert_eq!(sunday.rows, 5);
    }

    #[test]
    fn the_month_in_the_middle_is_shown() {
        let grid = Grid::new(day(2024, 1, 5), day(2025, 3, 10), 0);
        for month in [
            day(2024, 1, 1),
            day(2024, 2, 1),
            day(2024, 9, 1),
            day(2025, 1, 1),
        ] {
            let offset = grid.row_of(month) as f32 * 40.;
            assert_eq!(grid.month_at(offset, 40.), month);
        }
        // The end can't be scrolled past: still the last month.
        let end = (grid.rows as f32 - CALENDAR_ROWS) * 40.;
        assert_eq!(grid.month_at(end, 40.), day(2025, 3, 1));
    }
}
