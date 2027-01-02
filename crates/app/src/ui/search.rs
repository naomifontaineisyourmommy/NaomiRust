//! The search over the chat list: its tabs and the lists of the empty search
//! (`Dialogs::Suggestions`), chats and messages by a query
//! (`Dialogs::InnerWidget`'s filtered state), the media tabs (`ui/media_list.rs`)
//! and the menus of its rows. The data side is `bridge/search.rs`.

use crate::ui::{ChatAct, CommunityAct, SearchLayer};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, Div, FontWeight, MouseButton, Pixels, Point, ScrollHandle, SharedString,
    Window, canvas, div, prelude::*,
};
use tdr_data::chat_actions::ChatAction;
use tdr_data::describe::PeerKind as ChatKind;
use tdr_data::search::{
    ChatFilter, MediaFilter, PeerScope, PostsFlood, Scope, is_tag, posts_query,
};
use tdr_data::tdr_storage::{PeerKey, PeerKind};

use super::layers::LayerBox;
use super::media_list::{ListId, MediaKind, MediaList, message_row};
use super::menus::MenuTag;
use super::search_in::{self, CalendarBox, FromBox, InChat, Place};
use super::{Area, MainView, RowUse, c, px, skeleton, text_width};
use crate::anim::{Simple, ease_in_circ, ease_out_circ, ease_out_quint, linear, mix, value};
use crate::bridge::search::{Answer, FoundItem, Request, SearchPeer, Suggest};
use crate::bridge::{Command, DialogItem, TopicItem};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::popup_menu::{Entry, MenuAction, PopupMenu};
use crate::present;
use crate::scale::{self, lg};

/// `kSearchQueryDelay`: how long a query rests before the server is asked.
const QUERY_DELAY: Duration = Duration::from_millis(900);
/// `PostsSearch`'s `kQueryDelay`.
const POSTS_DELAY: Duration = Duration::from_millis(500);
/// `slideDuration` and `dialogsFilterSlideDuration`-like tab slides.
const SLIDE: f32 = 240.;
const TAB_SLIDE: f32 = 200.;
/// `kCollapsedChannelsCount`, `kCollapsedAppsCount`.
const COLLAPSED: usize = 5;
/// `kQueryPreviewLimit`.
const QUERY_PREVIEW: usize = 32;

/// `dialogsSearchTabs`.
const TABS_FONT: f32 = 13.;
const TABS_HEIGHT: f32 = 33.;
/// `fadeWrapDuration`.
const FADE: f32 = 200.;
const TABS_PADDING: f32 = 9.;
const TABS_SKIP: f32 = 18.;
const TABS_LABEL_TOP: f32 = 7.;
const TABS_BAR_TOP: f32 = 30.;
const TABS_BAR_STROKE: f32 = 6.;
const TABS_BAR_RADIUS: f32 = 2.;
/// `searchedBarHeight`, `searchedBarPosition`.
pub(super) const HEADER_HEIGHT: f32 = 28.;
const HEADER_AT: (f32, f32) = (14., 5.);
/// `topPeers`.
const TOP_PHOTO: f32 = 46.;
const TOP_LEFT: f32 = 10.;
const TOP_TOP: f32 = 8.;
const TOP_HEIGHT: f32 = 77.;
const TOP_NAME_TOP: f32 = 56.;
const TOP_NAME_FONT: f32 = 11.;
/// `recentPeersItem`, `recentPeersList`.
const RECENT_HEIGHT: f32 = 56.;
const RECENT_PHOTO: (f32, f32, f32) = (10., 7., 42.);
const RECENT_NAME: (f32, f32) = (64., 9.);
const RECENT_STATUS_TOP: f32 = 30.;
const LIST_SKIP: f32 = 4.;
/// `recentPeersEmpty*`.
const EMPTY_SIZE: f32 = 100.;
const EMPTY_SKIP: f32 = 10.;
const EMPTY_MARGIN: f32 = 10.;
/// `boxTextStyle`'s lines.
const EMPTY_LINE: f32 = 22.;
const EMPTY_MIN: f32 = 220.;
const FONT: f32 = 13.;

/// `Suggestions::Key`'s tabs, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Tab {
    #[default]
    Chats,
    Channels,
    Apps,
    Posts,
    Media(MediaKind),
    Downloads,
}

const TABS: [Tab; 11] = [
    Tab::Chats,
    Tab::Channels,
    Tab::Apps,
    Tab::Posts,
    Tab::Media(MediaKind::Photo),
    Tab::Media(MediaKind::Video),
    Tab::Downloads,
    Tab::Media(MediaKind::Link),
    Tab::Media(MediaKind::File),
    Tab::Media(MediaKind::Music),
    Tab::Media(MediaKind::Voice),
];

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Chats => "Chats",
            Tab::Channels => "Channels",
            Tab::Apps => "Apps",
            Tab::Posts => "Posts",
            Tab::Downloads => "Downloads",
            Tab::Media(MediaKind::Photo) => "Photos",
            Tab::Media(MediaKind::Video) => "Videos",
            Tab::Media(MediaKind::Link) => "Links",
            Tab::Media(MediaKind::File) => "Files",
            Tab::Media(MediaKind::Music) => "Music",
            Tab::Media(MediaKind::Voice) => "Voice",
            // Not tabs of the search.
            Tab::Media(kind @ (MediaKind::Gif | MediaKind::Poll | MediaKind::Saved)) => {
                kind.title()
            }
        }
    }

    fn peers(self) -> Option<PeerScope> {
        match self {
            Tab::Chats => Some(PeerScope::All),
            Tab::Channels => Some(PeerScope::Channels),
            Tab::Apps => Some(PeerScope::Bots),
            _ => None,
        }
    }
}

/// The messages asked for and what came of them.
struct Messages {
    query: String,
    scope: Scope,
    items: Vec<FoundItem>,
    total: i32,
    /// There is a next page.
    next: bool,
    loading: bool,
}

#[derive(Default)]
struct Peers {
    mine: Vec<SearchPeer>,
    global: Vec<SearchPeer>,
    done: bool,
}

/// Where a chat was chosen (what happens to the search then).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum From {
    /// "Frequent contacts" and "Recent".
    Suggested,
    /// Our chats by the query.
    Filtered,
    MyChannel,
    /// "Global search results", similar channels, popular apps.
    Global,
}

/// A menu's or a link's action.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SearchAct {
    Open(PeerKey),
    RemoveRecent(PeerKey),
    ClearRecent,
    RemoveTop { peer: PeerKey, app: bool },
    DisableTop,
    Filter(ChatFilter),
    FromArchive,
    Chat(PeerKey, ChatAction),
}

/// What a section's link at the right does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Link {
    Strip,
    ClearRecent,
    Expand(Section),
    Filter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    Mine,
    Global,
}

/// A recent-like row's list (its menu and status).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Recent,
    MyChannel,
    GlobalChannel,
    App,
    PopularApp,
    /// A channel or an app found by a query (`GlobalPeersController`).
    Found,
}

enum Row<'a> {
    Strip,
    Header(String, Option<(String, Link)>),
    Chat(&'a SearchPeer),
    Topic(&'a TopicItem),
    Global(&'a SearchPeer),
    Found(&'a FoundItem),
    Recent(&'a SearchPeer, Kind),
    Skip,
    Loading,
    AppsAbout,
    NoResults,
    /// Saved Messages' tags, "Search messages in", where, and whose
    /// (`ui/search_in.rs`).
    Tags,
    SearchIn,
    Place,
    From,
    /// Nothing asked in the chat yet.
    Waiting,
    /// An empty list's text.
    Empty(&'static str),
    PostsIntro,
}

#[derive(Default)]
pub(super) struct SearchUi {
    pub(super) media: MediaList,
    /// The panel covers the chat list.
    pub(super) open: bool,
    shown: Option<Simple>,
    focused: bool,
    /// Focus was lost to a layer: it comes back when the layer goes.
    refocus: bool,
    /// Stays open without the focus (`Suggestions::persist`).
    persist: bool,
    /// One chat is searched (`SearchState::inChat`).
    pub(super) in_chat: Option<InChat>,
    pub(super) from_box: Option<FromBox>,
    pub(super) calendar: Option<CalendarBox>,
    /// The field sliding into a forum's bar (`true`) or out of it.
    pub(super) field: Option<(PeerKey, bool, Simple)>,
    /// The calendar's button comes or goes with the query (`_jumpToDate`).
    pub(super) calendar_shown: Option<Simple>,
    /// A whole forum is searched: its topics with such names.
    pub(super) topics: Option<Vec<TopicItem>>,
    /// The day's message came (`Answer::Date`): it opens with the next frame.
    jump: Option<(PeerKey, Option<i32>, Option<i32>)>,
    tab: Tab,
    query: String,
    /// The last typing; an older timer does nothing.
    typed: u64,
    suggest: Suggest,
    /// "Clear" of the recent chats on its way: lists still come with them.
    clearing: usize,
    peers: Peers,
    found: Option<Messages>,
    filter: ChatFilter,
    not_archive: bool,
    /// "Show more" of the tab's sections.
    expanded: [bool; 2],
    strip_open: bool,
    strip: Option<Simple>,
    strip_scroll: ScrollHandle,
    /// The found message shown last (its row is the active one).
    opened: Option<(PeerKey, i32)>,
    /// The tabs' bar: from where it moves, and where it was drawn.
    bar: Option<(Instant, f32, f32)>,
    bar_at: Cell<(f32, f32)>,
    tabs_scroll: ScrollHandle,
    /// A tab's content takes the place of another's.
    slide: Option<TabSlide>,
    /// What the media tabs without a query showed last (tdesktop keeps their
    /// lists): there at once when the tab is chosen again.
    kept: Vec<Leaving>,
    pub(super) scroll: ScrollHandle,
    /// "No Results" plays once from here.
    empty_since: Cell<Option<Instant>>,
    empty_image: KeptFrame,
    /// So does the lens of a search in a chat.
    waiting_since: Cell<Option<Instant>>,
    waiting_image: KeptFrame,
    /// The account has Premium (set each frame).
    pub(super) premium: bool,
    /// How many global posts searches are left.
    flood: Option<PostsFlood>,
    /// The posts wait for the button (`PostsSearchIntro`).
    posts_intro: bool,
    /// Channels whose subscribers were asked for.
    counted: RefCell<HashSet<PeerKey>>,
}

/// `Ui::SlideAnimation` between two tabs.
struct TabSlide {
    /// Linear, the easing is the frame's.
    t: Simple,
    /// The new tab is left of the old one.
    left: bool,
    old: Leaving,
}

/// A tab's content as it was shown.
#[derive(Default)]
struct Leaving {
    tab: Tab,
    media: MediaList,
    peers: Peers,
    found: Option<Messages>,
    expanded: [bool; 2],
    offset: f32,
}

/// The animation's frame on screen: its number and image.
type KeptFrame = std::rc::Rc<RefCell<Option<(usize, Arc<gpui::RenderImage>)>>>;

impl SearchUi {
    /// The Chats tab with a query: the results are over the chat list and stay
    /// there (`tabsOnly`).
    fn filtered(&self) -> bool {
        self.tab == Tab::Chats && !self.query.is_empty()
    }

    fn stays(&self) -> bool {
        self.persist || self.filtered() || self.in_chat.is_some()
    }

    /// Only this chat's messages are searched, not all chats.
    fn inside(&self) -> Option<&InChat> {
        self.in_chat.as_ref().filter(|i| i.chat().is_some())
    }

    /// The chats searched by name in the tab: none once a chat is searched, in
    /// "My Messages" too (`SearchState::filterChatsList`).
    fn peer_scope(&self) -> Option<PeerScope> {
        match &self.in_chat {
            Some(_) => None,
            None => self.tab.peers(),
        }
    }

    /// Another place or sender: no row is the open one.
    pub(super) fn forget_opened(&mut self) {
        self.opened = None;
    }

    pub(super) fn scope(&self) -> Option<Scope> {
        let some = !self.query.is_empty();
        if let Some(inside) = self.inside() {
            let from = inside.from.as_ref().map(|d| d.peer);
            let asked = some || from.is_some() || !inside.tags.is_empty();
            return asked
                .then(|| {
                    Some(Scope::InChat {
                        peer: inside.peer?,
                        topic: inside.topic_root(),
                        from,
                        tags: inside.tags.clone(),
                    })
                })
                .flatten();
        }
        if (self.in_chat.as_ref()).is_some_and(|i| i.place == Place::Archive) {
            return some.then_some(Scope::Archive);
        }
        if let Some(community) = (self.in_chat.as_ref())
            .filter(|i| i.place == Place::Community)
            .and_then(|i| i.community)
        {
            return some.then_some(Scope::Community(community));
        }
        Some(match self.tab {
            Tab::Chats if some => Scope::Messages {
                filter: self.filter,
                from_archive: !self.not_archive,
            },
            Tab::Channels if some => Scope::ChannelPosts,
            Tab::Posts if self.premium => Scope::Posts,
            Tab::Media(kind) => {
                let filter = match kind {
                    MediaKind::Photo => MediaFilter::Photo,
                    MediaKind::Video => MediaFilter::Video,
                    MediaKind::Link => MediaFilter::Link,
                    MediaKind::File => MediaFilter::File,
                    MediaKind::Music => MediaFilter::Music,
                    MediaKind::Voice => MediaFilter::RoundVoice,
                    MediaKind::Gif => MediaFilter::Gif,
                    MediaKind::Poll => MediaFilter::Poll,
                    MediaKind::Saved => MediaFilter::Saved,
                };
                if some && matches!(kind, MediaKind::Photo | MediaKind::Video) {
                    Scope::MediaMessages(filter)
                } else {
                    Scope::Media(filter)
                }
            }
            _ => return None,
        })
    }

    fn keep(&mut self, old: Leaving) {
        let whole = matches!(&old.found, Some(m) if m.query.is_empty() && !m.items.is_empty());
        if whole && matches!(old.tab, Tab::Media(_)) {
            self.kept.retain(|k| k.tab != old.tab);
            self.kept.push(old);
        }
    }

    fn forget(&mut self) {
        self.media.clear();
        self.found = None;
        self.slide = None;
        self.kept.clear();
        self.peers = Peers::default();
    }

    /// The old tab's content in the place of the new one's and back.
    fn swap_leaving(&mut self) {
        if let Some(TabSlide { old, .. }) = &mut self.slide {
            std::mem::swap(&mut self.tab, &mut old.tab);
            std::mem::swap(&mut self.media, &mut old.media);
            std::mem::swap(&mut self.peers, &mut old.peers);
            std::mem::swap(&mut self.found, &mut old.found);
            std::mem::swap(&mut self.expanded, &mut old.expanded);
        }
    }

    /// The search takes the field (`searchHidesTopBarContent`).
    pub(super) fn shows(&self) -> bool {
        self.open || !self.query.is_empty()
    }

    /// The kind of the media list the tab shows, if it is one.
    fn media_kind(&self) -> Option<MediaKind> {
        match (self.tab, self.scope()) {
            (Tab::Media(kind), Some(Scope::Media(_))) => Some(kind),
            _ => None,
        }
    }

    pub(super) fn query(&self) -> &str {
        &self.query
    }

    fn rows(&self) -> Vec<Row<'_>> {
        let mut rows = Vec::new();
        let some = !self.query.is_empty();
        let more = |open: bool| if open { "Show less" } else { "Show more" }.to_string();
        // A section cut to its first five.
        let section = |rows: &mut Vec<Row<'_>>, title: &str, count: usize, part: Section| {
            let open = self.expanded[part as usize];
            let link = (count > COLLAPSED).then(|| (more(open), Link::Expand(part)));
            rows.push(Row::Header(title.into(), link));
            if open { count } else { count.min(COLLAPSED) }
        };
        if let Some(inside) = &self.in_chat {
            if let Some(topics) = &self.topics {
                rows.extend(topics.iter().map(Row::Topic));
            } else {
                rows.push(Row::Tags);
                rows.push(Row::SearchIn);
                rows.push(Row::Place);
            }
            if inside.from.is_some() {
                rows.push(Row::From);
            }
            if self.scope().is_none() {
                rows.push(Row::Waiting);
                return rows;
            }
            if inside.place != Place::Mine {
                self.message_rows(&mut rows);
                return rows;
            }
        }
        match self.tab {
            Tab::Chats if !some => {
                let s = &self.suggest;
                if !s.top.is_empty() {
                    rows.push(Row::Header("Frequent contacts".into(), None));
                    rows.push(Row::Strip);
                }
                if s.recent.is_empty() {
                    rows.push(Row::Empty("Recent search results\nwill appear here."));
                } else {
                    let clear = ("Clear".into(), Link::ClearRecent);
                    rows.push(Row::Header("Recent".into(), Some(clear)));
                    recent(&mut rows, &s.recent, Kind::Recent);
                }
            }
            Tab::Chats => {
                rows.extend(self.peers.mine.iter().map(Row::Chat));
                if !self.peers.global.is_empty() {
                    rows.push(Row::Header("Global search results".into(), None));
                    rows.extend(self.peers.global.iter().map(Row::Global));
                }
                self.message_rows(&mut rows);
            }
            Tab::Channels if !some => {
                let s = &self.suggest;
                if s.channels.is_empty() && s.recommended.is_empty() {
                    rows.push(Row::Empty(
                        "You are not currently subscribed to any channels.",
                    ));
                }
                if !s.channels.is_empty() {
                    let n = section(
                        &mut rows,
                        "Channels you joined",
                        s.channels.len(),
                        Section::Mine,
                    );
                    recent(&mut rows, &s.channels[..n], Kind::MyChannel);
                }
                if !s.recommended.is_empty() {
                    rows.push(Row::Header("Similar channels".into(), None));
                    recent(&mut rows, &s.recommended, Kind::GlobalChannel);
                }
            }
            Tab::Channels => {
                let mine = &self.peers.mine;
                if !mine.is_empty() {
                    let n = section(&mut rows, "Channels you joined", mine.len(), Section::Mine);
                    recent(&mut rows, &mine[..n], Kind::MyChannel);
                }
                let global = &self.peers.global;
                if !global.is_empty() {
                    let n = section(
                        &mut rows,
                        "Global search results",
                        global.len(),
                        Section::Global,
                    );
                    recent(&mut rows, &global[..n], Kind::Found);
                }
                self.message_rows(&mut rows);
            }
            Tab::Apps => {
                let (mine, popular, title) = if some {
                    let p = &self.peers;
                    (&p.mine, &p.global, "Global search results")
                } else {
                    let s = &self.suggest;
                    (&s.apps, &s.popular, "Grossing apps")
                };
                if !mine.is_empty() {
                    let n = section(&mut rows, "Apps you use", mine.len(), Section::Mine);
                    recent(&mut rows, &mine[..n], Kind::App);
                }
                if !popular.is_empty() {
                    rows.push(Row::Header(title.into(), None));
                    let kind = if some { Kind::Found } else { Kind::PopularApp };
                    recent(&mut rows, popular, kind);
                }
                if some && !self.peers.done {
                    rows.push(Row::Loading);
                } else if some && rows.is_empty() {
                    rows.push(Row::NoResults);
                } else if !some && !popular.is_empty() {
                    rows.push(Row::AppsAbout);
                }
            }
            Tab::Posts => match &self.found {
                Some(m) if m.loading && m.items.is_empty() => rows.push(Row::Loading),
                Some(m) if !m.items.is_empty() => {
                    let title = if m.query.is_empty() {
                        "Telegram News"
                    } else {
                        "Public posts"
                    };
                    rows.push(Row::Header(title.into(), None));
                    rows.extend(m.items.iter().map(Row::Found));
                }
                Some(m) if !self.posts_intro && !m.query.is_empty() => rows.push(Row::NoResults),
                _ => rows.push(Row::PostsIntro),
            },
            Tab::Media(_) => self.message_rows(&mut rows),
            Tab::Downloads => {}
        }
        rows
    }

    /// "N messages found" and the messages; "Loading..." or "No Results"
    /// (`InnerWidget::refreshEmpty`).
    fn message_rows<'a>(&'a self, rows: &mut Vec<Row<'a>>) {
        let found = self
            .found
            .as_ref()
            .filter(|m| !m.loading || !m.items.is_empty());
        let peers_done = self.peers.done || self.peer_scope().is_none();
        let nothing = !rows
            .iter()
            .any(|r| !matches!(r, Row::Tags | Row::SearchIn | Row::Place | Row::From));
        match found {
            Some(m) if !m.items.is_empty() => {
                // The wording of Telegram's own language pack: the built-in
                // strings of tdesktop still say "Found N messages".
                let noun = if m.total == 1 { "message" } else { "messages" };
                let text = format!("{} {noun} found", m.total);
                let link = matches!(m.scope, Scope::Messages { .. }).then(|| {
                    let label = if self.filter == ChatFilter::All && self.not_archive {
                        "Non archived"
                    } else {
                        filter_label(self.filter)
                    };
                    (label.to_string(), Link::Filter)
                });
                rows.push(Row::Header(text, link));
                rows.extend(m.items.iter().map(Row::Found));
            }
            Some(_) if peers_done => {
                if nothing {
                    rows.push(Row::NoResults);
                }
            }
            _ => {
                rows.push(Row::Header("Loading...".into(), None));
                rows.push(Row::Loading);
            }
        }
    }
}

/// `PostsSearchIntro`'s button.
const POSTS_BUTTON: &str = "posts-button";
const POSTS_BUTTON_SIZE: (f32, f32) = (200., 42.);

/// What the Posts tab offers while it has no messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PostsIntro {
    /// The account needs Premium.
    Premium,
    /// Nothing typed: no button.
    Start,
    Search,
    /// No free searches left today.
    Limit,
}

impl PostsIntro {
    fn of(premium: bool, flood: Option<PostsFlood>, query: &str) -> Self {
        if !premium {
            Self::Premium
        } else if flood.is_some_and(|f| f.left == 0) {
            Self::Limit
        } else if query.is_empty() {
            Self::Start
        } else {
            Self::Search
        }
    }
}

/// `FormatCountdownTill`.
fn countdown(seconds: i64) -> String {
    let s = seconds.max(0);
    let (h, m, s) = (s / 3600, s % 3600 / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A list of peers with `recentPeersList`'s padding around it.
fn recent<'a>(rows: &mut Vec<Row<'a>>, peers: &'a [SearchPeer], kind: Kind) {
    rows.push(Row::Skip);
    rows.extend(peers.iter().map(|p| Row::Recent(p, kind)));
    rows.push(Row::Skip);
}

fn filter_label(filter: ChatFilter) -> &'static str {
    match filter {
        ChatFilter::All => "All chats",
        ChatFilter::Private => "Private chats",
        ChatFilter::Groups => "Group chats",
        ChatFilter::Channels => "Channels",
    }
}

/// `Dialogs::MakeSearchEmpty`'s query, cut.
fn query_preview(query: &str) -> String {
    if query.chars().count() <= QUERY_PREVIEW + 3 {
        return query.to_string();
    }
    let cut: String = query.chars().take(QUERY_PREVIEW).collect();
    format!("{cut}...")
}

/// The strip's cells: how many in a line, and whether not all fit in one
/// (`TopPeersStrip::updateScrollMax`: the toggle shows then).
fn strip_layout(count: usize, width: f32, single: f32) -> (usize, bool) {
    let columns = ((width / single).floor() as usize).max(1);
    (columns, count as f32 * single > width + single * 2. / 3.)
}

impl MainView {
    pub(super) fn search_scroll(&self) -> &ScrollHandle {
        &self.search_ui.scroll
    }

    /// The found message whose row is the open one.
    pub(super) fn search_opened(&self) -> Option<(PeerKey, i32)> {
        self.search_ui.opened.filter(|_| self.search_ui.open)
    }

    /// The Downloads tab shows the same list as the Downloads window.
    pub(super) fn search_downloads_changed(&mut self) {
        if self.search_ui.tab == Tab::Downloads && self.downloads_empty() {
            self.search_ui.tab = Tab::Chats;
        }
    }

    // ----- Opening, closing -----

    /// `Widget::updateHasFocus` / `processSearchFocusChange`, and what the
    /// panel needs before it is drawn.
    pub(super) fn step_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::Focusable;
        let premium = self.reactions_ui.premium;
        if std::mem::replace(&mut self.search_ui.premium, premium) != premium
            && self.search_ui.open
            && self.search_ui.tab == Tab::Posts
        {
            self.ask_search(false, cx);
        }
        let focused = self.search.focus_handle(cx).is_focused(window);
        if self.layers.any() {
            if self.search_ui.focused && !focused {
                self.search_ui.refocus = true;
            }
        } else if std::mem::take(&mut self.search_ui.refocus) && self.search_ui.open {
            window.focus(&self.search.focus_handle(cx));
        } else if self.search_ui.focused != focused {
            self.search_ui.focused = focused;
            if focused {
                self.open_search();
            } else if !self.search_ui.stays() {
                self.close_search(cx);
            }
        }
        let ui = &mut self.search_ui;
        let done = |a: &Option<Simple>| a.as_ref().is_some_and(|a| !a.animating());
        if done(&ui.shown) && ui.open {
            ui.shown = None;
        }
        if done(&ui.strip) {
            ui.strip = None;
        }
        if ui.slide.as_ref().is_some_and(|s| !s.t.animating())
            && let Some(slide) = ui.slide.take()
        {
            ui.keep(slide.old);
        }
        // Closed: the lists were shown until now.
        if !ui.open && done(&ui.shown) {
            ui.shown = None;
            ui.forget();
        }
        if ui.shown.as_ref().is_some_and(Simple::animating)
            || ui.strip.is_some()
            || ui.slide.is_some()
            || ui.bar.is_some()
        {
            window.request_animation_frame();
        }
        if let Some((peer, topic, id)) = ui.jump.take() {
            self.open_place(peer, topic, id, window, cx);
        }
        let ui = &mut self.search_ui;
        if !ui.open {
            return;
        }
        // The Downloads tab's query (its window has its own).
        if ui.tab == Tab::Downloads && !self.layers.any() && self.downloads_ui.query != ui.query {
            self.downloads_ui.query = ui.query.clone();
            self.refresh_downloads_list();
        }
        let ui = &mut self.search_ui;
        // The next free search came (`PostsSearch::recheck`).
        if ui.tab == Tab::Posts
            && ui.posts_intro
            && let Some(flood) = &mut ui.flood
            && flood.left == 0
            && flood.next_free > 0
            && i64::from(flood.next_free) <= present::server_now()
            && let Some(m) = &ui.found
        {
            flood.next_free = 0;
            let _ = self.commands.send(Command::Search(Request::PostsState {
                query: m.query.clone(),
                free: false,
            }));
        }
        // More when the end is near.
        let (viewport, max, offset) = self.scroll_metrics(Area::Search);
        if viewport > 0. && max - offset < 2. * viewport {
            self.search_more();
        }
    }

    fn search_more(&mut self) {
        let ui = &mut self.search_ui;
        if let Some(m) = &mut ui.found
            && m.next
            && !m.loading
        {
            m.loading = true;
            let _ = self.commands.send(Command::Search(Request::Messages {
                query: m.query.clone(),
                scope: m.scope.clone(),
                more: true,
            }));
        }
        if ui.tab == Tab::Apps && ui.query.is_empty() && ui.suggest.popular_more {
            ui.suggest.popular_more = false;
            let _ = self.commands.send(Command::Search(Request::MorePopular));
        }
    }

    fn open_search(&mut self) {
        let ui = &mut self.search_ui;
        if ui.open {
            return;
        }
        let from = value(&ui.shown, 0.);
        ui.forget();
        ui.open = true;
        ui.tab = Tab::Chats;
        ui.expanded = [false; 2];
        ui.strip_open = false;
        ui.scroll.set_offset(Default::default());
        ui.tabs_scroll.set_offset(Default::default());
        ui.strip_scroll.set_offset(Default::default());
        ui.bar = None;
        // With a query the results are there at once (`tabsOnly`).
        ui.shown = ui
            .query
            .is_empty()
            .then(|| Simple::new(from, 1., SLIDE, ease_out_quint));
        let _ = self.commands.send(Command::Search(Request::Open));
    }

    /// The search of one chat takes the panel at once, without the
    /// suggestions; the query stays.
    pub(super) fn start_search_in(&mut self, inside: InChat) {
        self.open_search();
        let ui = &mut self.search_ui;
        ui.shown = None;
        ui.slide = None;
        ui.persist = false;
        ui.opened = None;
        ui.tab = Tab::Chats;
        ui.waiting_since.set(None);
        ui.calendar_shown = None;
        let peer = inside.peer.or(inside.community);
        let was = match peer {
            Some(peer) if !self.bar_searched(peer) => self.topic_search_shown(peer),
            _ => 1.,
        };
        self.search_ui.topics = None;
        self.search_ui.in_chat = Some(inside);
        if let Some(peer) = peer.filter(|p| was < 1. && self.bar_searched(*p)) {
            self.slide_topic_search(peer, was, true);
        }
    }

    fn close_search(&mut self, cx: &mut Context<Self>) {
        let ui = &mut self.search_ui;
        if !ui.open {
            return;
        }
        let inside = ui.in_chat.take().is_some();
        ui.open = false;
        ui.persist = false;
        ui.opened = None;
        let from = value(&ui.shown, 1.);
        ui.shown =
            (ui.query.is_empty() && !inside).then(|| Simple::new(from, 0., SLIDE, ease_out_quint));
        // Its lists go with the animation (`Suggestions::hide`).
        if ui.shown.is_none() {
            ui.forget();
        }
        ui.query.clear();
        self.search
            .update(cx, |s, cx| s.set_text(String::new(), cx));
        cx.notify();
    }

    /// Esc and the field's cross (`Widget::cancelSearch`): the query first,
    /// then the search itself.
    pub(super) fn cancel_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        use gpui::Focusable;
        if !self.search_ui.open {
            return false;
        }
        if !self.search.read(cx).is_empty() {
            self.search
                .update(cx, |s, cx| s.set_text(String::new(), cx));
            window.focus(&self.search.focus_handle(cx));
            return true;
        }
        self.leave_search(window, cx);
        true
    }

    /// The search closed, the focus back in the chat.
    pub(super) fn leave_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_ui.focused = false;
        // Out of a forum's or a community's bar the field slides.
        let sliding = (self.forum.as_ref().map(|f| f.peer))
            .filter(|_| self.searching_topic())
            .or(self.searching_community())
            .map(|peer| (peer, self.topic_search_shown(peer)));
        let inside = self.search_ui.in_chat.take();
        if inside.is_some() {
            // Without the slide of the suggestions.
            self.search_ui.shown = None;
        }
        self.close_search(cx);
        if self.selected.is_some() {
            self.focus_chat(window, cx);
        } else {
            window.focus(&self.focus);
        }
        if let Some(inside) = inside {
            self.search_ui.shown = None;
            self.search_ui.forget();
            self.search_in_left(inside, window, cx);
        }
        if let Some((peer, shown)) = sliding {
            self.slide_topic_search(peer, shown, false);
        }
    }

    /// The keys are the search's, or will be again once the layers close.
    pub(super) fn search_wants_focus(&self) -> bool {
        self.search_ui.open && (self.search_ui.focused || self.search_ui.refocus)
    }

    pub(super) fn search_focused(&self) -> bool {
        self.search_ui.open && self.search_ui.focused
    }

    // ----- Queries -----

    /// The field's text changed.
    pub(super) fn search_text_changed(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).text().trim().to_string();
        let ui = &mut self.search_ui;
        if ui.query == query || !ui.open {
            return;
        }
        if query.is_empty() != ui.query.is_empty() {
            let from = value(&ui.calendar_shown, f32::from(ui.query.is_empty()));
            let to = f32::from(query.is_empty());
            ui.calendar_shown = Some(Simple::new(from, to, FADE, |t| t));
        }
        ui.query = query;
        // `consumeSearchQuery`.
        ui.persist = ui.tab != Tab::Chats && !ui.query.is_empty();
        ui.opened = None;
        ui.expanded = [false; 2];
        ui.shown = None;
        ui.slide = None;
        ui.kept.clear();
        self.ask_search(true, cx);
    }

    /// Asks for what the tab shows: chats that are here at once, the server
    /// after a pause in typing.
    pub(super) fn ask_search(&mut self, typed: bool, cx: &mut Context<Self>) {
        let ui = &mut self.search_ui;
        ui.typed += 1;
        ui.scroll.set_offset(Default::default());
        ui.empty_since.set(None);
        if !ui.query.is_empty() {
            ui.waiting_since.set(None);
        }
        ui.media.clear();
        ui.posts_intro = false;
        ui.found = ui.scope().map(|scope| Messages {
            query: match scope {
                Scope::Posts => posts_query(&ui.query),
                _ => ui.query.clone(),
            },
            scope,
            items: Vec::new(),
            total: 0,
            next: false,
            loading: true,
        });
        ui.peers.done = false;
        if ui.query.is_empty() {
            ui.peers = Peers::default();
        } else if let Some(scope) = ui.peer_scope() {
            if !typed {
                ui.peers = Peers::default();
            }
            let _ = self.commands.send(Command::Search(Request::Peers {
                query: ui.query.clone(),
                scope,
                server: false,
            }));
        } else {
            ui.peers = Peers::default();
        }
        let now = !typed || ui.query.is_empty();
        if now {
            self.ask_search_server();
            cx.notify();
            return;
        }
        let typed = ui.typed;
        let delay = if ui.tab == Tab::Posts {
            POSTS_DELAY
        } else {
            QUERY_DELAY
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, _| {
                if this.search_ui.typed == typed {
                    this.ask_search_server();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn ask_search_server(&mut self) {
        let ui = &self.search_ui;
        if let Some(m) = &ui.found {
            let query = m.query.clone();
            // A posts search is counted: first, does this one cost nothing?
            let request = if m.scope == Scope::Posts && !query.is_empty() {
                Request::PostsState { query, free: true }
            } else {
                Request::Messages {
                    query,
                    scope: m.scope.clone(),
                    more: false,
                }
            };
            let _ = self.commands.send(Command::Search(request));
        }
        if let Some(scope) = ui.peer_scope()
            && !ui.query.is_empty()
        {
            let _ = self.commands.send(Command::Search(Request::Peers {
                query: ui.query.clone(),
                scope,
                server: true,
            }));
        }
    }

    pub(super) fn search_answered(&mut self, answer: Answer) {
        let ui = &mut self.search_ui;
        match answer {
            Answer::Suggest(mut lists) => {
                if ui.clearing > 0 {
                    lists.recent.clear();
                }
                ui.suggest = *lists;
            }
            Answer::RecentCleared => ui.clearing = ui.clearing.saturating_sub(1),
            Answer::Count { peer, status } => {
                let rows = ui.suggest.channels.iter_mut().chain(&mut ui.peers.mine);
                for row in rows.filter(|r| r.item.peer == peer) {
                    row.item.status = status.clone();
                }
            }
            Answer::Peers {
                query,
                scope,
                mine,
                global,
                done,
            } => {
                if ui.query != query || ui.peer_scope() != Some(scope) || (ui.peers.done && !done) {
                    return;
                }
                // Until the server answers, its last results stay.
                if done || global.is_empty() && ui.peers.global.is_empty() {
                    ui.peers.global = global;
                }
                ui.peers.mine = mine;
                ui.peers.done = done;
            }
            Answer::Messages {
                query,
                scope,
                more,
                items,
                total,
                next,
            } => {
                let Some(m) = ui.found.as_mut() else { return };
                if m.query != query || m.scope != scope {
                    return;
                }
                if !more {
                    m.items.clear();
                }
                for item in items {
                    let key = (item.chat.item.peer, item.message.id);
                    let had = |i: &FoundItem| (i.chat.item.peer, i.message.id) == key;
                    if !m.items.iter().any(had) {
                        m.items.push(item);
                    }
                }
                m.total = total.max(m.items.len() as i32);
                let counted = matches!(
                    scope,
                    Scope::Messages { .. }
                        | Scope::InChat { .. }
                        | Scope::Archive
                        | Scope::Community(_)
                );
                if !next && !counted {
                    // Loaded to the end (`searchListReceived`).
                    m.total = m.items.len() as i32;
                }
                m.next = next;
                m.loading = false;
                // The messages' chats are known to the window from now on.
                let chats: Vec<_> = m.items.iter().map(|i| i.chat.item.clone()).collect();
                if let Some(kind) = ui.media_kind() {
                    let m = ui.found.as_ref().expect("set above");
                    let rows = m
                        .items
                        .iter()
                        .filter_map(|i| {
                            message_row(kind, i.chat.item.peer, &i.message, i.from.clone())
                        })
                        .collect();
                    ui.media.set_rows(rows);
                }
                for chat in chats {
                    if self.chat_item(chat.peer).is_none() {
                        self.extra_chats.insert(chat.peer, chat);
                    }
                }
            }
            Answer::PostsState {
                query,
                flood,
                searching,
            } => {
                let known = flood.is_some();
                if known {
                    ui.flood = flood;
                }
                if let Some(m) = &mut ui.found
                    && m.scope == Scope::Posts
                    && m.query == query
                    && !searching
                {
                    m.loading = false;
                    ui.posts_intro = known;
                }
            }
            Answer::Members { peer, query, list } => self.members_came(peer, &query, list),
            Answer::Days { peer, days } => self.calendar_days_came(peer, days),
            Answer::Date { peer, topic, id } => ui.jump = Some((peer, topic, id)),
        }
    }

    // ----- Tabs -----

    fn search_tabs(&self) -> Vec<Tab> {
        TABS.into_iter()
            .filter(|t| *t != Tab::Downloads || !self.downloads_empty())
            .collect()
    }

    fn choose_search_tab(&mut self, tab: Tab, width: f32, window: &Window, cx: &mut Context<Self>) {
        let tabs = self.search_tabs();
        let place = |t: Tab| tabs.iter().position(|x| *x == t).unwrap_or(0);
        let offset = self.scroll_metrics(Area::Search).2;
        let ui = &mut self.search_ui;
        if ui.tab == tab {
            ui.scroll.set_offset(Default::default());
            cx.notify();
            return;
        }
        let left = place(tab) < place(ui.tab);
        let carried = !ui.query.is_empty() && (tab == Tab::Chats || ui.tab == Tab::Chats);
        let (bar_left, bar_w) = ui.bar_at.get();
        ui.bar = Some((Instant::now(), bar_left, bar_w));
        if let Some(slide) = ui.slide.take() {
            ui.keep(slide.old);
        }
        let old = Leaving {
            tab: ui.tab,
            media: std::mem::take(&mut ui.media),
            peers: std::mem::take(&mut ui.peers),
            found: ui.found.take(),
            expanded: ui.expanded,
            offset,
        };
        ui.slide = (!carried).then(|| TabSlide {
            t: Simple::new(0., 1., TAB_SLIDE, linear),
            left,
            old,
        });
        ui.tab = tab;
        ui.opened = None;
        ui.expanded = [false; 2];
        ui.persist = tab != Tab::Chats && !ui.query.is_empty();
        // The chosen tab comes to the middle (`ScrollToButton`).
        let mut x = lg(TABS_PADDING);
        for t in &tabs {
            let w = lg(TABS_SKIP) + text_width(window, t.label(), TABS_FONT, FontWeight::SEMIBOLD);
            if *t == tab {
                let to = (x + w / 2. - width / 2.).max(0.);
                let max = f32::from(ui.tabs_scroll.max_offset().width);
                ui.tabs_scroll
                    .set_offset(gpui::point(gpui::px(-to.min(max)), gpui::px(0.)));
            }
            x += w;
        }
        self.ask_search(false, cx);
        // Shown at once, asked for again behind.
        let ui = &mut self.search_ui;
        if let Some(i) = ui.kept.iter().position(|k| k.tab == tab)
            && let Some(m) = ui.found.as_mut().filter(|m| m.query.is_empty())
        {
            let kept = ui.kept.remove(i);
            if let Some(was) = kept.found {
                m.items = was.items;
                m.total = was.total;
                ui.media = kept.media;
            }
        }
    }

    fn render_search_tabs(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let ui = &self.search_ui;
        let font = scale::font(TABS_FONT);
        let height = lg(TABS_HEIGHT);
        let mut x = lg(TABS_PADDING);
        let mut target = (0., 0.);
        let mut strip = div().relative().flex_none().h(gpui::px(height));
        for (i, tab) in self.search_tabs().into_iter().enumerate() {
            let active = tab == ui.tab;
            let content = text_width(window, tab.label(), TABS_FONT, FontWeight::SEMIBOLD);
            let w = (lg(TABS_SKIP) + content).round();
            if active {
                target = (x + (w - content) / 2., content);
            }
            let ripple: SharedString = format!("search-tab-{i}").into();
            let press = ripple.clone();
            strip = strip.child(
                div()
                    .id(("search-tab", i))
                    .absolute()
                    .left(gpui::px(x.floor()))
                    .top_0()
                    .w(gpui::px(w))
                    .h(gpui::px(height))
                    .overflow_hidden()
                    .cursor_pointer()
                    .children(self.ripple_layer(
                        &ripple,
                        w,
                        height,
                        if active {
                            p.light_button_bg_over
                        } else {
                            p.window_bg_over
                        },
                        false,
                    ))
                    .child(
                        div()
                            .absolute()
                            .left(gpui::px((w - content) / 2.))
                            .top(px(TABS_LABEL_TOP))
                            .text_size(font.size)
                            .line_height(font.line_height())
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .text_color(c(if active {
                                p.light_button_fg
                            } else {
                                p.window_sub_text_fg
                            }))
                            .child(tab.label()),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            // The field keeps the focus.
                            window.prevent_default();
                            this.press_button(press.clone(), (w / 2., height / 2.));
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.release_buttons()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.release_buttons();
                        this.choose_search_tab(tab, width, window, cx);
                    })),
            );
            x += w;
        }
        let (left, bar_w) = match ui.bar {
            Some((start, from_left, from_w)) => {
                let t = (start.elapsed().as_secs_f32() * 1000. / TAB_SLIDE).min(1.);
                (mix(from_left, target.0, t), mix(from_w, target.1, t))
            }
            None => target,
        };
        ui.bar_at.set((left, bar_w));
        let add = lg(TABS_BAR_STROKE) / 2.;
        strip = strip.w(gpui::px(x + lg(TABS_PADDING))).child(
            div()
                .absolute()
                .left(gpui::px((left - add).max(0.)))
                .top(px(TABS_BAR_TOP))
                .w(gpui::px(bar_w + 2. * add))
                .h(px(TABS_BAR_STROKE))
                .rounded(px(TABS_BAR_RADIUS))
                .bg(c(p.slider_bg_active)),
        );
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(gpui::px(height))
            .overflow_hidden()
            .bg(c(p.dialogs_bg))
            .child(
                div()
                    .id("search-tabs-scroll")
                    .size_full()
                    .overflow_x_scroll()
                    .track_scroll(&ui.tabs_scroll)
                    .child(strip),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(gpui::px(lg(1.)))
                    .bg(c(p.shadow_fg)),
            )
    }

    // ----- Drawing -----

    /// The panel over the chat list, `width` wide.
    pub(super) fn render_search_panel(
        &mut self,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let ui = &mut self.search_ui;
        let shown = value(&ui.shown, if ui.open { 1. } else { 0. });
        if shown <= 0. {
            return None;
        }
        if ui
            .bar
            .is_some_and(|b| b.0.elapsed().as_secs_f32() * 1000. >= TAB_SLIDE)
        {
            ui.bar = None;
        }
        let p = self.palette();
        let ui = &self.search_ui;
        let (viewport, max, offset) = self.scroll_metrics(Area::Search);
        let viewport = if viewport > 0. {
            viewport
        } else {
            f32::from(window.viewport_size().height)
        };
        let _ = max;
        let _ = ui;
        let (content, media) = self.render_search_content(width, (offset, viewport), window, cx);
        let selection = media
            .and_then(|(id, kind)| self.render_media_selection(id, kind, TABS_HEIGHT, window, cx));
        // `Ui::SlideAnimation::paintFrame`, as the folders' slide.
        let slide = (self.search_ui.slide.as_ref()).map(|s| (s.t.value(), s.left, s.old.offset));
        let leaving = slide.map(|(_, _, offset)| {
            self.search_ui.swap_leaving();
            let old = self.render_search_content(width, (offset, viewport), window, cx);
            self.search_ui.swap_leaving();
            (old.0, offset)
        });
        let (inn, out) = slide.map_or((1., 1.), |(t, ..)| (ease_in_circ(t), ease_out_circ(t)));
        let (new_x, old_x) = match slide {
            Some((_, true, _)) => (-width * (1. - out), width * inn),
            Some(_) => (width * (1. - out), -width * inn),
            None => (0., 0.),
        };
        let leaving = leaving.map(|(old, offset)| {
            div()
                .id("search-leaving")
                .absolute()
                .top_0()
                .left(gpui::px(old_x.round()))
                .w(gpui::px(width))
                .h_full()
                .overflow_hidden()
                .opacity(1. - out)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(gpui::px(-offset))
                        .w(gpui::px(width))
                        .child(old),
                )
        });
        let tabs =
            (self.search_ui.in_chat.is_none()).then(|| self.render_search_tabs(width, window, cx));
        let ui = &self.search_ui;
        let area = div()
            .id("search-area")
            .relative()
            .flex_1()
            .min_h(gpui::px(0.))
            .overflow_hidden()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.area_hovered(Area::Search, *hovered, cx);
            }))
            .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                this.scrolled(Area::Search, cx);
            }))
            .children(leaving)
            .child(
                div()
                    .id("search-scroll-area")
                    .absolute()
                    .top_0()
                    .left(gpui::px(new_x.round()))
                    .w(gpui::px(width))
                    .h_full()
                    .opacity(inn)
                    .overflow_y_scroll()
                    .track_scroll(&ui.scroll)
                    .child(content),
            )
            .children(self.render_scrollbar(Area::Search, cx));
        // `Suggestions::paintEvent`: all of it comes from above, over the chat
        // list that goes down by as much (`search_list_shift`).
        let above = self.search_slide() * (1. - shown);
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .top(gpui::px(-above.round()))
                        .left_0()
                        .size_full()
                        .occlude()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .bg(c(p.dialogs_bg))
                        .opacity(shown)
                        .children(tabs)
                        .child(area)
                        .children(selection),
                ),
        )
    }

    fn search_slide(&self) -> f32 {
        lg(TOP_HEIGHT) + lg(HEADER_HEIGHT)
    }

    /// How far the chat list is moved down under the opening search.
    pub(super) fn search_list_shift(&self) -> f32 {
        let ui = &self.search_ui;
        match &ui.shown {
            Some(shown) => (self.search_slide() * shown.value()).round(),
            None => 0.,
        }
    }

    /// The tab's content for the part of it in view, and its media list.
    fn render_search_content(
        &self,
        width: f32,
        (offset, viewport): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (Div, Option<(ListId, MediaKind)>) {
        let ui = &self.search_ui;
        let media = match ui.tab {
            Tab::Downloads => Some((ListId::Downloads, MediaKind::File)),
            _ => ui.media_kind().map(|kind| (ListId::Search, kind)),
        };
        let loading = ui
            .found
            .as_ref()
            .is_some_and(|m| m.loading && m.items.is_empty());
        let content = match media {
            Some((ListId::Search, _)) if loading => div(),
            Some((id, kind)) => {
                let query = !ui.query.is_empty();
                self.render_media_list(id, kind, width, (offset, viewport), query, window, cx)
            }
            None => self.render_search_rows(width, (offset, viewport), window, cx),
        };
        (content, media)
    }

    fn strip_height(&self, width: f32) -> f32 {
        let single = lg(TOP_PHOTO) + 2. * lg(TOP_LEFT);
        let ui = &self.search_ui;
        let count = ui.suggest.top.len();
        let (columns, _) = strip_layout(count, width, single);
        let lines = count.div_ceil(columns).max(1) as f32;
        let open = value(&ui.strip, if ui.strip_open { 1. } else { 0. });
        lg(TOP_HEIGHT) * mix(1., lines, open)
    }

    fn search_row_height(
        &self,
        row: &Row<'_>,
        (width, viewport): (f32, f32),
        used: f32,
        window: &Window,
    ) -> f32 {
        match row {
            Row::Tags => self.search_tags_height(width, window),
            Row::Strip => self.strip_height(width),
            Row::Header(..) | Row::SearchIn => lg(HEADER_HEIGHT),
            Row::Place | Row::From => lg(search_in::ROW_HEIGHT) + lg(search_in::LINE),
            Row::Chat(_) | Row::Global(_) | Row::Found(_) => lg(super::DIALOG_ROW_HEIGHT),
            Row::Topic(_) => lg(super::threads::TOPIC_ROW_HEIGHT),
            Row::Recent(..) => lg(RECENT_HEIGHT),
            Row::Skip => lg(LIST_SKIP),
            Row::Loading => 2. * lg(super::DIALOG_ROW_HEIGHT),
            Row::AppsAbout => lg(38.),
            Row::NoResults | Row::Waiting | Row::Empty(_) | Row::PostsIntro => {
                (viewport - used).max(lg(EMPTY_MIN))
            }
        }
    }

    fn render_search_rows(
        &self,
        width: f32,
        (offset, viewport): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (from, till) = (offset - viewport, offset + 2. * viewport);
        let mut y = 0.;
        let mut root = div().relative().w(gpui::px(width)).flex_none();
        for row in self.search_ui.rows() {
            let h = self.search_row_height(&row, (width, viewport), y, window);
            if h > 0. && y + h >= from && y <= till {
                root = root.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(gpui::px(y))
                        .w(gpui::px(width))
                        .h(gpui::px(h))
                        .child(self.render_search_row(&row, width, h, window, cx)),
                );
            }
            y += h;
        }
        root.h(gpui::px(y))
    }

    fn render_search_row(
        &self,
        row: &Row<'_>,
        width: f32,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(FONT);
        match row {
            Row::Skip => div().into_any_element(),
            Row::Strip => self.render_top_strip(width, height, window, cx),
            Row::Header(text, link) => {
                let link = match link {
                    None if text == "Frequent contacts" => self.strip_link(width),
                    link => link.clone(),
                };
                self.render_search_header(text, link, window, cx)
            }
            Row::Topic(topic) => match self.forum.as_ref() {
                Some(forum) => {
                    let open = forum.active == Some(topic.id) && self.selected == Some(forum.peer);
                    self.render_topic_row(forum.peer, topic, open, width, window, cx)
                }
                None => div().into_any_element(),
            },
            Row::Chat(peer) => {
                self.render_dialog_row(&peer.item, false, RowUse::Filtered(peer), window, cx)
            }
            Row::Found(found) => {
                let row = found.sender.as_deref().unwrap_or(&found.chat.item);
                self.render_dialog_row(row, false, RowUse::Found(found), window, cx)
            }
            Row::Global(peer) => self.render_global_peer(peer, window, cx),
            Row::Recent(peer, kind) => self.render_recent(peer, *kind, window, cx),
            Row::Loading => self.skeleton_rows(
                &skeleton::RowShape {
                    height: super::DIALOG_ROW_HEIGHT,
                    photo: (
                        super::DIALOG_PADDING_X,
                        super::DIALOG_PADDING_Y,
                        super::DIALOG_PHOTO,
                    ),
                    text_left: super::DIALOG_NAME_LEFT,
                    name_top: super::DIALOG_NAME_TOP,
                    text_top: super::DIALOG_TEXT_TOP,
                },
                width,
                height,
                self.list_wait,
                window,
            ),
            Row::AppsAbout => div()
                .px(px(10.))
                .pt(px(8.))
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(p.window_sub_text_fg))
                .child("Which apps are included here?")
                .into_any_element(),
            Row::Empty(text) => {
                if self.search_ui.tab == Tab::Chats {
                    self.render_waiting(text, height)
                } else {
                    self.render_empty(&NO_RESULTS, text, height)
                }
            }
            Row::Tags => self.render_search_tags(width, window, cx),
            Row::SearchIn => self.render_search_header("Search messages in", None, window, cx),
            Row::Place => self.render_search_in_row(false, width, window, cx),
            Row::From => self.render_search_in_row(true, width, window, cx),
            Row::Waiting => self.render_waiting("Search for messages", height),
            Row::NoResults => self.render_no_results(height, window, cx),
            Row::PostsIntro => self.render_posts_intro(width, height, window, cx),
        }
    }

    fn strip_link(&self, width: f32) -> Option<(String, Link)> {
        let single = lg(TOP_PHOTO) + 2. * lg(TOP_LEFT);
        let ui = &self.search_ui;
        let (_, more) = strip_layout(ui.suggest.top.len(), width, single);
        (more || ui.strip_open).then(|| {
            let label = if ui.strip_open {
                "Collapse"
            } else {
                "Show more"
            };
            (label.to_string(), Link::Strip)
        })
    }

    /// `searchedBar`: a section's title with its link.
    pub(super) fn render_search_header(
        &self,
        text: &str,
        link: Option<(String, Link)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(FONT);
        let link_w = link.as_ref().map_or(0., |(label, _)| {
            text_width(window, label, FONT, FontWeight::NORMAL).ceil() + lg(HEADER_AT.0)
        });
        let id: SharedString = format!("search-link-{text}").into();
        let over = self.button_hovered.as_ref() == Some(&id);
        div()
            .relative()
            .size_full()
            .bg(c(p.searched_bar_bg))
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.searched_bar_fg))
            .child(
                div()
                    .absolute()
                    .left(px(HEADER_AT.0))
                    .right(gpui::px(lg(HEADER_AT.0) + link_w))
                    .top(px(HEADER_AT.1))
                    .h(font.line_height())
                    .child(one_line(text.to_string())),
            )
            .children(link.map(|(label, act)| {
                let hover = id.clone();
                div()
                    .id(id)
                    .absolute()
                    .right(px(HEADER_AT.0))
                    .top(px(HEADER_AT.1))
                    .cursor_pointer()
                    .whitespace_nowrap()
                    .when(over, |d| d.underline())
                    .child(label)
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.button_hovered = hovered.then(|| hover.clone());
                        cx.notify();
                    }))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                        this.search_link(act, e.position());
                        cx.notify();
                    }))
            }))
            .into_any_element()
    }

    fn search_link(&mut self, link: Link, at: Point<Pixels>) {
        let ui = &mut self.search_ui;
        match link {
            Link::Strip => {
                let from = value(&ui.strip, if ui.strip_open { 1. } else { 0. });
                ui.strip_open = !ui.strip_open;
                let to = if ui.strip_open { 1. } else { 0. };
                ui.strip = Some(Simple::new(from, to, SLIDE, ease_out_quint));
                ui.strip_scroll.set_offset(Default::default());
            }
            Link::Expand(part) => {
                let open = &mut ui.expanded[part as usize];
                *open = !*open;
            }
            Link::ClearRecent => self
                .layers
                .show_layer(LayerBox::Search(SearchLayer::ClearRecent)),
            Link::Filter => {
                let (now, archive) = (ui.filter, !ui.not_archive);
                let mut e = vec![
                    Entry::checked(
                        "From archive",
                        Icon::MenuArchive,
                        MenuAction::Search(SearchAct::FromArchive),
                        archive,
                    ),
                    Entry::WideSeparator,
                ];
                for (filter, icon) in [
                    (ChatFilter::All, Icon::MenuChatBubble),
                    (ChatFilter::Private, Icon::MenuProfile),
                    (ChatFilter::Groups, Icon::MenuGroups),
                    (ChatFilter::Channels, Icon::MenuChannel),
                ] {
                    e.push(Entry::checked(
                        filter_label(filter),
                        icon,
                        MenuAction::Search(SearchAct::Filter(filter)),
                        filter == now,
                    ));
                }
                self.open_popup(PopupMenu::new(e, true, at).top_right_origin());
            }
        }
    }

    fn peer_photo(&self, size: f32, d: &crate::bridge::DialogItem) -> AnyElement {
        self.chat_userpic(size, d)
    }

    /// A name in a `PeerListRow`: an emoji status stands in the check's place
    /// (`PeerBadge::Descriptor::bothVerifyAndStatus` is off there).
    fn peer_row_name(&self, d: &crate::bridge::DialogItem, window: &Window) -> AnyElement {
        use crate::bridge::PeerBadge;
        let badge = match d.badge {
            PeerBadge::Status { id, .. } => PeerBadge::Status {
                id,
                verified: false,
            },
            other => other,
        };
        self.name_with_verification((&d.name, badge, d.verification), false, 0., window)
    }

    /// The green dot at a userpic's corner (`size` wide, over `bg`).
    fn online_dot(&self, d: &crate::bridge::DialogItem, size: f32) -> Option<Div> {
        let p = self.palette();
        let online = d
            .lastseen
            .is_some_and(|l| present::is_online(l, chrono::Local::now()));
        (online && !d.is_saved).then(|| {
            div()
                .absolute()
                .left(px(size - 11.))
                .top(px(size - 13.))
                .size(px(12.))
                .rounded_full()
                .bg(c(p.dialogs_bg))
                .p(px(2.))
                .child(
                    div()
                        .size_full()
                        .rounded_full()
                        .bg(c(p.dialogs_online_badge_fg)),
                )
        })
    }

    /// `TopPeersStrip`.
    fn render_top_strip(
        &self,
        width: f32,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let ui = &self.search_ui;
        let single = lg(TOP_PHOTO) + 2. * lg(TOP_LEFT);
        let count = ui.suggest.top.len();
        let (columns, _) = strip_layout(count, width, single);
        // Wrapped while open or moving; one scrolled line when closed.
        let wrapped = ui.strip_open || ui.strip.is_some();
        let step = if wrapped {
            width / columns as f32
        } else {
            single
        };
        let font = scale::font(TOP_NAME_FONT);
        let cells = ui.suggest.top.iter().enumerate().map(|(i, peer)| {
            let (line, column) = if wrapped {
                (i / columns, i % columns)
            } else {
                (0, i)
            };
            let d = &peer.item;
            let ripple: SharedString = format!("top-peer-{i}").into();
            let press = ripple.clone();
            let name = if d.is_saved {
                d.name.clone()
            } else {
                d.name.split(' ').next().unwrap_or(&d.name).to_string()
            };
            let badge = (d.unread > 0).then(|| {
                let text = if d.unread > 99 {
                    "99+".to_string()
                } else {
                    d.unread.to_string()
                };
                div()
                    .absolute()
                    .right(px(6.))
                    .top(px(5.))
                    .rounded(px(11.))
                    .border_2()
                    .border_color(c(p.dialogs_bg))
                    .child(self.count_badge(&text, d.muted, window))
            });
            let (inner_w, inner_h) = (single - 2. * lg(3.), lg(TOP_HEIGHT) - lg(7.));
            let (chosen, menu) = (peer.clone(), peer.clone());
            div()
                .id(("top-peer", i))
                .absolute()
                .left(gpui::px(
                    (column as f32 * step + (step - single) / 2.).round(),
                ))
                .top(gpui::px(line as f32 * lg(TOP_HEIGHT)))
                .w(gpui::px(single))
                .h(px(TOP_HEIGHT))
                .cursor_pointer()
                .group("top-peer")
                .child(
                    div()
                        .absolute()
                        .left(px(3.))
                        .top(px(3.))
                        .w(gpui::px(inner_w))
                        .h(gpui::px(inner_h))
                        .rounded(px(4.))
                        .overflow_hidden()
                        .group_hover("top-peer", |s| s.bg(c(p.window_bg_over)))
                        .children(self.ripple_layer(
                            &ripple,
                            inner_w,
                            inner_h,
                            p.window_bg_ripple,
                            false,
                        )),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(TOP_LEFT))
                        .top(px(TOP_TOP))
                        .child(self.peer_photo(TOP_PHOTO, d))
                        .children(self.online_dot(d, TOP_PHOTO)),
                )
                .children(badge)
                .child(
                    div()
                        .absolute()
                        .left(px(4.))
                        .right(px(4.))
                        .top(px(TOP_NAME_TOP))
                        .h(font.line_height())
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .text_color(c(p.dialogs_name_fg))
                        .child(one_line(name).centered()),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        window.prevent_default();
                        this.press_button(press.clone(), (inner_w / 2., inner_h / 2.));
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, _| this.release_buttons()),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                        window.prevent_default();
                        this.open_suggested_menu(&menu, Menu::Top, e.position);
                        cx.notify();
                    }),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.release_buttons();
                    this.open_found_peer(&chosen, From::Suggested, window, cx);
                }))
        });
        let inner = div()
            .relative()
            .flex_none()
            .h(gpui::px(if wrapped {
                count.div_ceil(columns) as f32 * lg(TOP_HEIGHT)
            } else {
                lg(TOP_HEIGHT)
            }))
            .w(gpui::px(if wrapped {
                width
            } else {
                (count as f32 * single).max(width)
            }))
            .children(cells);
        div()
            .id("top-peers")
            .w(gpui::px(width))
            .h(gpui::px(height))
            .when(wrapped, |d| d.overflow_hidden())
            .when(!wrapped, |d| {
                d.overflow_x_scroll().track_scroll(&ui.strip_scroll)
            })
            .child(inner)
            .into_any_element()
    }

    /// `RecentRow` and the channels' and apps' rows (`recentPeersItem`).
    fn render_recent(
        &self,
        peer: &SearchPeer,
        kind: Kind,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let d = &peer.item;
        let font = scale::font(FONT);
        let (mut status, online) = recent_status(peer, kind);
        if status.is_empty() && kind == Kind::MyChannel {
            status = "channel".into();
            if self.search_ui.counted.borrow_mut().insert(d.peer) {
                let _ = self.commands.send(Command::Search(Request::Count(d.peer)));
            }
        }
        // Only `RecentRow` has one, the channels' rows are plain `PeerListRow`s.
        let badge = (d.unread > 0 && kind == Kind::Recent)
            .then(|| self.count_badge(&d.unread.to_string(), d.muted, window));
        // `RecentRow`: "Open" of a bot with a mini app where a counter would be.
        let app = (kind == Kind::Recent && badge.is_none() && d.extra.main_app).then(|| {
            let id = format!("open-recent-{}", d.peer.id);
            self.render_open_app(false, id, window, cx)
        });
        let right = if let Some((_, width)) = &app {
            width + lg(16. + 10.)
        } else if badge.is_some() {
            text_width(
                window,
                &d.unread.to_string(),
                super::UNREAD_FONT_SIZE,
                FontWeight::BOLD,
            ) + lg(30.)
        } else {
            lg(10.)
        };
        let from = match kind {
            Kind::Recent | Kind::App => From::Suggested,
            Kind::MyChannel => From::MyChannel,
            Kind::GlobalChannel | Kind::PopularApp | Kind::Found => From::Global,
        };
        let ripple: SharedString =
            format!("recent-{kind:?}-{:?}-{}", d.peer.kind, d.peer.id).into();
        let press = ripple.clone();
        let (chosen, menu) = (peer.clone(), peer.clone());
        div()
            .id(ripple.clone())
            .relative()
            .w_full()
            .h(px(RECENT_HEIGHT))
            .overflow_hidden()
            .cursor_pointer()
            .hover(|s| s.bg(c(p.dialogs_bg_over)))
            .children(self.ripple_layer(
                &ripple,
                lg(400.),
                lg(RECENT_HEIGHT),
                p.dialogs_ripple_bg,
                false,
            ))
            .child(
                div()
                    .absolute()
                    .left(px(RECENT_PHOTO.0))
                    .top(px(RECENT_PHOTO.1))
                    .child(self.peer_photo(RECENT_PHOTO.2, d)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(RECENT_NAME.0))
                    .right(gpui::px(right))
                    .top(px(RECENT_NAME.1))
                    .h(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.dialogs_name_fg))
                    .child(self.peer_row_name(d, window)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(RECENT_NAME.0))
                    .right(gpui::px(right))
                    .top(px(RECENT_STATUS_TOP))
                    .h(font.line_height())
                    .text_color(c(if online {
                        p.contacts_status_fg_online
                    } else {
                        p.contacts_status_fg
                    }))
                    .child(one_line(status)),
            )
            .children(badge.map(|b| div().absolute().right(px(16.)).top(px(19.)).child(b)))
            .children(app.map(|(button, _)| {
                div()
                    .absolute()
                    .right(px(16.))
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(button)
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                    window.prevent_default();
                    this.press_button(
                        press.clone(),
                        (f32::from(e.position.x) - this.filters_width(), lg(28.)),
                    );
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.release_buttons()),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                    window.prevent_default();
                    match kind {
                        Kind::Recent => this.open_suggested_menu(&menu, Menu::Recent, e.position),
                        Kind::App => this.open_suggested_menu(&menu, Menu::App, e.position),
                        Kind::MyChannel => this.open_list_menu(&menu, false, e.position),
                        // Channels and apps we don't have give no menu.
                        Kind::GlobalChannel | Kind::PopularApp | Kind::Found => {}
                    }
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.release_buttons();
                this.open_found_peer(&chosen, from, window, cx);
            }))
            .into_any_element()
    }

    /// `InnerWidget::paintPeerSearchResult`: someone we have no chat with.
    fn render_global_peer(
        &self,
        peer: &SearchPeer,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let d = &peer.item;
        let active = self.selected == Some(d.peer);
        let (bg, name_fg, text_fg, service_fg) = if active {
            (
                p.dialogs_bg_active,
                p.dialogs_name_fg_active,
                p.dialogs_text_fg_active,
                p.dialogs_text_fg_service_active,
            )
        } else {
            (
                p.dialogs_bg,
                p.dialogs_name_fg,
                p.dialogs_text_fg,
                p.dialogs_text_fg_service,
            )
        };
        let font = scale::font(FONT);
        let username = peer.username.clone().unwrap_or_default();
        let query = self.search_ui.query.trim_start_matches('@').to_lowercase();
        // What was typed of the username stands out.
        let typed = username.to_lowercase().starts_with(&query) && !query.is_empty();
        let marked = if typed {
            1 + query.len()
        } else {
            1 + username.len()
        };
        let verified = self
            .verification(d.verification, active, super::CHAT_TYPE_SKIP)
            .map(|(icon, _)| icon);
        let kind = super::chat_type_icon(d).filter(|_| verified.is_none());
        let type_icon = kind.map(|(kind, offset)| {
            div()
                .flex_none()
                .w(gpui::px(
                    lg(offset) + super::icon_width(kind, window) + lg(super::CHAT_TYPE_SKIP),
                ))
                .pl(px(offset))
                .pt(px(4.))
                .child(crate::icons::icon(
                    kind,
                    if active {
                        p.dialogs_chat_icon_fg_active
                    } else {
                        p.dialogs_chat_icon_fg
                    },
                    window,
                ))
        });
        let chosen = peer.clone();
        div()
            .id(SharedString::from(format!(
                "global-{:?}-{}",
                d.peer.kind, d.peer.id
            )))
            .relative()
            .w_full()
            .h(px(super::DIALOG_ROW_HEIGHT))
            .bg(c(bg))
            .when(!active, |row| row.hover(|s| s.bg(c(p.dialogs_bg_over))))
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .left(px(super::DIALOG_PADDING_X))
                    .top(px(super::DIALOG_PADDING_Y))
                    .child(self.peer_photo(super::DIALOG_PHOTO, d)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(super::DIALOG_NAME_LEFT))
                    .right(px(super::DIALOG_PADDING_X))
                    .top(px(super::DIALOG_NAME_TOP))
                    .h(font.line_height())
                    .flex()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(name_fg))
                    .children(type_icon)
                    .children(verified)
                    .child(
                        div()
                            .flex_1()
                            .min_w(gpui::px(0.))
                            .child(self.name_with_badge(&d.name, d.badge, active, window)),
                    ),
            )
            .when(!username.is_empty(), |row| {
                row.child(
                    div()
                        .absolute()
                        .left(px(super::DIALOG_NAME_LEFT))
                        .right(px(super::DIALOG_PADDING_X))
                        .top(px(super::DIALOG_TEXT_TOP))
                        .h(font.line_height())
                        .text_color(c(text_fg))
                        .child(one_line(format!("@{username}")).colored_start(marked, service_fg)),
                )
            })
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_found_peer(&chosen, From::Global, window, cx);
            }))
            .into_any_element()
    }

    /// `MakeSearchEmpty`: the animation once, "No Results" and what to try.
    /// `SearchEmptyIcon::Search`: the lens looking for tracks.
    fn render_waiting(&self, text: &str, height: f32) -> AnyElement {
        self.render_empty(&LENS, text, height)
    }

    /// Where the picture starts. One chat's search is `InnerWidget`'s: the
    /// least height, under the place of its bar (`searchedOffset`).
    fn empty_top(&self, height: f32) -> f32 {
        let (skip, height) = if self.search_ui.in_chat.is_some() {
            (lg(HEADER_HEIGHT), lg(EMPTY_MIN))
        } else {
            (0., height)
        };
        let picture = lg(EMPTY_SIZE) + 2. * lg(EMPTY_MARGIN);
        skip + ((height - picture) / 3.).max(0.).floor() + lg(EMPTY_MARGIN)
    }

    /// `SearchEmpty`: a picture that plays once and the text under it.
    fn render_empty(&self, picture: &'static Picture, text: &str, height: f32) -> AnyElement {
        let p = self.palette();
        let ui = &self.search_ui;
        let font = scale::font(FONT);
        let since = ui.waiting_since.get().unwrap_or_else(|| {
            let now = Instant::now();
            ui.waiting_since.set(Some(now));
            now
        });
        let top = self.empty_top(height);
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(gpui::px(top))
            .text_size(font.size)
            .line_height(px(EMPTY_LINE))
            .text_color(c(p.window_sub_text_fg))
            .child(empty_picture(picture, since, ui.waiting_image.clone()))
            .child(div().h(px(EMPTY_SKIP + EMPTY_MARGIN)))
            .children(text.split('\n').map(|l| div().child(l.to_string())))
            .into_any_element()
    }

    fn render_no_results(
        &self,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let ui = &self.search_ui;
        let font = scale::font(FONT);
        let since = ui.empty_since.get().unwrap_or_else(|| {
            let now = Instant::now();
            ui.empty_since.set(Some(now));
            now
        });
        let restricted = ui
            .scope()
            .is_some_and(|s| matches!(s, Scope::Messages { .. }))
            && (ui.filter != ChatFilter::All || ui.not_archive);
        let about = if ui.query.is_empty() {
            // Only whose messages was asked.
            String::new()
        } else if is_tag(&ui.query) {
            "Try another hashtag.".to_string()
        } else {
            format!(
                "There were no results for \"{}\".",
                query_preview(&ui.query)
            )
        };
        let _ = window;
        let top = self.empty_top(height);
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(gpui::px(top))
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.window_sub_text_fg))
            .child(empty_picture(&NO_RESULTS, since, ui.empty_image.clone()))
            .child(
                div()
                    .mt(px(EMPTY_SKIP))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_fg))
                    .child("No Results"),
            )
            .child(
                div()
                    .mt(px(4.))
                    .w_full()
                    .px(px(20.))
                    .text_center()
                    .child(about),
            )
            .when(restricted, |d| {
                d.child(
                    div()
                        .id("search-in-all")
                        .mt(px(8.))
                        .cursor_pointer()
                        .text_color(c(p.window_active_text_fg))
                        .child("Search in All Chats")
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.search_ui.filter = ChatFilter::All;
                            this.search_ui.not_archive = false;
                            this.ask_search(false, cx);
                        })),
                )
            })
            .into_any_element()
    }

    /// `PostsSearchIntro`: what the search needs, or how many are left today.
    fn render_posts_intro(
        &self,
        width: f32,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let ui = &self.search_ui;
        let intro = PostsIntro::of(ui.premium, ui.flood, &ui.query);
        let font = scale::font(FONT);
        let title = scale::font(16.);
        let small = scale::font(12.);
        let over = self
            .button_hovered
            .as_ref()
            .is_some_and(|h| h.as_ref() == POSTS_BUTTON);
        let left = ui.flood.map_or(0, |f| f.left);
        let (head, lines) = match (&intro, ui.flood) {
            (PostsIntro::Limit, Some(f)) => {
                let noun = if f.per_day == 1 { "query" } else { "queries" };
                (
                    "Limit Reached",
                    [
                        format!("You can make up to {}", f.per_day),
                        format!("search {noun} per day."),
                    ],
                )
            }
            _ => (
                "Global Search",
                [
                    "Type a keyword to search for".to_string(),
                    "posts from public channels.".to_string(),
                ],
            ),
        };
        // `setTryMakeSimilarLines`: two lines only when one is not enough.
        let one = lines.join(" ");
        let room = width - 2. * lg(20.);
        let lines = if text_width(window, &one, FONT, FontWeight::NORMAL).ceil() <= room {
            vec![one]
        } else {
            lines.to_vec()
        };
        let footer = match intro {
            PostsIntro::Premium => "Global search is a Premium feature.".to_string(),
            PostsIntro::Limit => String::new(),
            _ if ui.flood.is_none() => String::new(),
            _ => {
                let noun = if left == 1 { "search" } else { "searches" };
                format!("{left} free {noun} remaining today")
            }
        };
        let fg = c(if over {
            p.active_button_fg_over
        } else {
            p.active_button_fg
        });
        let label = |text: &str| div().whitespace_nowrap().child(text.to_string());
        let button = match intro {
            PostsIntro::Start => None,
            PostsIntro::Premium => Some(label("Subscribe to Premium").into_any_element()),
            PostsIntro::Search => {
                // `SetSearchButtonLabel`: the lens, the query, an arrow.
                let mut faded = fg;
                faded.a *= 0.6;
                let glyph = p.window_fg_active;
                let icons = crate::icons::icon_width(Icon::BoxSearch, window)
                    + crate::icons::icon_width(Icon::MiniArrow, window)
                    + lg(12.)
                    + lg(6.)
                    + lg(2.)
                    + lg(8.);
                let word = text_width(window, "Search ", FONT, FontWeight::SEMIBOLD).ceil();
                let room = lg(POSTS_BUTTON_SIZE.0) - icons - word;
                let w = text_width(window, &ui.query, FONT, FontWeight::SEMIBOLD).ceil() + 1.;
                Some(
                    div()
                        .flex()
                        .items_center()
                        .child(div().ml(px(12.)).mr(px(6.)).mt(px(1.)).child(icon(
                            Icon::BoxSearch,
                            glyph,
                            window,
                        )))
                        .child(div().flex_none().w(gpui::px(word)).child(label("Search ")))
                        .child(
                            div()
                                .flex_none()
                                .w(gpui::px(w.min(room)))
                                .h(font.line_height())
                                .text_color(faded)
                                .child(one_line(ui.query.clone())),
                        )
                        .child(div().ml(px(2.)).mr(px(8.)).mt(px(1.)).child(icon(
                            Icon::MiniArrow,
                            glyph,
                            window,
                        )))
                        .into_any_element(),
                )
            }
            PostsIntro::Limit => {
                let flood = ui.flood.unwrap_or_default();
                let wait = i64::from(flood.next_free) - present::server_now();
                if wait > 0 {
                    crate::repaint::after_ms(1000);
                }
                let mut faded = fg;
                faded.a *= 0.7;
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .child(label("Search for "))
                                .child(icon(Icon::PremiumStar, p.window_fg_active, window))
                                .child(label(&format!(" {}", flood.stars))),
                        )
                        .child(
                            div()
                                .text_size(scale::font(11.).size)
                                .line_height(scale::font(11.).line_height())
                                .font_weight(FontWeight::NORMAL)
                                .text_color(faded)
                                .child(label(&format!(
                                    "free search unlocks in {}",
                                    countdown(wait)
                                ))),
                        )
                        .into_any_element(),
                )
            }
        };
        let content = f32::from(title.line_height())
            + lines.len() as f32 * f32::from(font.line_height())
            + lg(4. + 4. + 16. + 12.)
            + if button.is_some() {
                lg(POSTS_BUTTON_SIZE.1)
            } else {
                0.
            }
            + f32::from(small.line_height());
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(gpui::px(((height - content) / 3.).max(0.).floor()))
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.window_sub_text_fg))
            .child(
                div()
                    .text_size(title.size)
                    .line_height(title.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_bold_fg))
                    .child(label(head)),
            )
            .child(
                div()
                    .mt(px(8.))
                    .mb(px(16.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .children(lines.iter().map(|l| label(l))),
            )
            .children(button.map(|content| {
                // `defaultActiveButton`.
                div()
                    .id(POSTS_BUTTON)
                    .w(px(POSTS_BUTTON_SIZE.0))
                    .h(px(POSTS_BUTTON_SIZE.1))
                    .rounded(px(4.))
                    .overflow_hidden()
                    .flex()
                    .justify_center()
                    .items_center()
                    .cursor_pointer()
                    .bg(c(if over {
                        p.active_button_bg_over
                    } else {
                        p.active_button_bg
                    }))
                    .text_color(fg)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(content)
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        this.button_hovered = hovered.then(|| POSTS_BUTTON.into());
                        cx.notify();
                    }))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(|this, _, _, cx| this.posts_button_clicked(cx)))
            }))
            .child(
                div()
                    .mt(px(12.))
                    .text_size(small.size)
                    .line_height(small.line_height())
                    .child(label(&footer)),
            )
            .into_any_element()
    }

    // ----- Clicks -----

    /// "Subscribe to Premium", or the search itself.
    fn posts_button_clicked(&mut self, cx: &mut Context<Self>) {
        let ui = &mut self.search_ui;
        match PostsIntro::of(ui.premium, ui.flood, &ui.query) {
            PostsIntro::Premium => self.show_premium(),
            PostsIntro::Search => self.search_posts_now(),
            // Stars are never spent from here.
            PostsIntro::Limit => {
                self.show_toast("Paid searches are not supported yet.", None);
            }
            PostsIntro::Start => {}
        }
        cx.notify();
    }

    /// `PostsSearch::requestSearch`: one of the day's searches is used.
    fn search_posts_now(&mut self) {
        let ui = &mut self.search_ui;
        let Some(m) = &mut ui.found else { return };
        if m.scope != Scope::Posts || m.loading {
            return;
        }
        m.loading = true;
        ui.posts_intro = false;
        let _ = self.commands.send(Command::Search(Request::Messages {
            query: m.query.clone(),
            scope: Scope::Posts,
            more: false,
        }));
    }

    fn remember_found(&mut self, peer: &SearchPeer) {
        if self.chat_item(peer.item.peer).is_none() {
            self.extra_chats.insert(peer.item.peer, peer.item.clone());
        }
    }

    /// `Widget::chosenRow` for a chat.
    fn open_found_peer(
        &mut self,
        peer: &SearchPeer,
        from: From,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui::Focusable;
        self.remember_found(peer);
        let key = peer.item.peer;
        if from == From::Suggested || !self.search_ui.query.is_empty() {
            let _ = self.commands.send(Command::Search(Request::Bump(key)));
        }
        self.search_ui.opened = None;
        self.search_ui.persist = from == From::Global;
        self.open(key, window, cx);
        match from {
            From::Global => {}
            // The query goes, then the panel (`Widget::escape`,
            // `_clearSearchQueryRequests`).
            _ => {
                self.search_ui.focused = false;
                self.close_search(cx);
            }
        }
        if self.selected == Some(key) {
            window.focus(&self.input.focus_handle(cx));
        }
        cx.notify();
    }

    /// A found message: its chat at it, the results stay.
    pub(super) fn open_found_message(
        &mut self,
        found: &FoundItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = found.chat.item.peer;
        let query = self.search_ui.query.clone();
        self.highlight_query = (!query.is_empty()).then_some((found.message.id, query));
        if let Some(inside) = self.search_ui.inside() {
            let topic = inside.topic_root();
            self.search_ui.opened = Some((key, found.message.id));
            self.open_place(key, topic, Some(found.message.id), window, cx);
            return;
        }
        if self.chat_item(key).is_none() {
            // The row's item has the found message as its last one: good enough
            // for the header; the chat's own comes when it opens.
            self.remember_found(&found.chat);
        }
        let _ = self.commands.send(Command::Search(Request::Bump(key)));
        self.search_ui.persist = true;
        self.search_ui.opened = Some((key, found.message.id));
        self.show_message(key, found.message.id, window, cx);
        cx.notify();
    }

    pub(super) fn open_filtered_peer(
        &mut self,
        peer: &SearchPeer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_found_peer(peer, From::Filtered, window, cx);
    }

    // ----- Menus -----

    /// `FillEntryMenu`: a frequent contact's, a recent chat's or an app's menu.
    fn open_suggested_menu(&mut self, peer: &SearchPeer, menu: Menu, at: Point<Pixels>) {
        self.remember_found(peer);
        let d = &peer.item;
        let key = d.peer;
        let stub = |label: &str, icon| Entry::action(label, icon, MenuAction::ChatStub);
        let act = |act| MenuAction::Search(act);
        let (open, open_icon, view, view_icon) = match d.kind {
            ChatKind::Group => (
                "Open Group",
                Icon::MenuChatBubble,
                "View group info",
                Icon::MenuInfo,
            ),
            ChatKind::Channel => (
                "Open Channel",
                Icon::MenuChannel,
                "View channel info",
                Icon::MenuInfo,
            ),
            _ => (
                "Send Message",
                Icon::MenuChatBubble,
                "View profile",
                Icon::MenuProfile,
            ),
        };
        let mut e = vec![
            stub("Open in new window", Icon::MenuNewWindow),
            Entry::WideSeparator,
            Entry::action(open, open_icon, act(SearchAct::Open(key))),
        ];
        if peer.listed && self.folders.len() > 1 {
            e.push(stub("Add to folder", Icon::MenuAddToFolder));
        }
        e.push(stub(view, view_icon));
        e.push(Entry::WideSeparator);
        let remove = match menu {
            Menu::Recent => SearchAct::RemoveRecent(key),
            Menu::Top => SearchAct::RemoveTop {
                peer: key,
                app: false,
            },
            Menu::App => SearchAct::RemoveTop {
                peer: key,
                app: true,
            },
        };
        e.push(Entry::attention(
            "Remove from Recent",
            Icon::MenuDelete,
            act(remove),
        ));
        match menu {
            Menu::Recent => e.push(Entry::attention(
                "Clear all",
                Icon::MenuCancel,
                act(SearchAct::ClearRecent),
            )),
            Menu::Top => e.push(Entry::attention(
                "Remove all & Disable",
                Icon::MenuCancel,
                act(SearchAct::DisableTop),
            )),
            Menu::App => {}
        }
        self.open_menu(e, at, MenuTag::Other);
    }

    /// The right button on a row of the chat list; not `listed`: a chat of an open
    /// community we are not in.
    pub(super) fn open_row_menu(&mut self, item: &DialogItem, listed: bool, at: Point<Pixels>) {
        let peer = SearchPeer {
            username: None,
            active_users: None,
            listed,
            archived: item.extra.archived,
            unread: item.unread > 0 || item.extra.marked,
            contact: item.extra.contact,
            item: item.clone(),
        };
        self.open_list_menu(&peer, false, at);
    }

    /// `Filler::fillContextMenuActions` (a chat's row), or
    /// `fillSearchResultMenuActions` (a found message's).
    pub(super) fn open_list_menu(&mut self, peer: &SearchPeer, message: bool, at: Point<Pixels>) {
        self.remember_found(peer);
        let d = &peer.item;
        let (key, r) = (d.peer, d.rights);
        // Inside of a community shown as one chat: no archive, pin and folders
        // (`InsideCollapsedCommunity`).
        let grouped = d.extra.grouped;
        let community = d.extra.community.as_ref();
        let stub = |label: &str, icon| Entry::action(label, icon, MenuAction::ChatStub);
        let act = |act| MenuAction::Search(SearchAct::Chat(key, act));
        let channel = key.kind == PeerKind::Channel;
        let group = d.kind == ChatKind::Group;
        let mut e = vec![stub("Open in new window", Icon::MenuNewWindow)];
        if channel && r.left && !peer.listed && community.is_none() {
            self.open_menu(e, at, MenuTag::Other);
            return;
        }
        e.push(Entry::WideSeparator);
        let service = key == PeerKey::user(tdr_data::SERVICE_NOTIFICATIONS_ID);
        if community.is_some() {
            e.push(Entry::action(
                "Ungroup",
                Icon::MenuExpand,
                MenuAction::Community(CommunityAct::Ungroup(key)),
            ));
        } else if grouped {
            // Neither archived nor unarchived.
        } else if peer.archived {
            e.push(Entry::action(
                "Unarchive",
                Icon::MenuUnarchive,
                act(ChatAction::Archive(false)),
            ));
        } else if peer.listed && !d.is_saved && !service {
            // `CanArchive`.
            e.push(Entry::action(
                "Archive",
                Icon::MenuArchive,
                act(ChatAction::Archive(true)),
            ));
        }
        if !message && peer.listed && !grouped {
            let (label, icon) = if d.pinned {
                ("Unpin", Icon::MenuUnpin)
            } else {
                ("Pin", Icon::MenuPin)
            };
            // Pinning in the archive and in folders comes later.
            if peer.archived || self.active_folder != 0 {
                e.push(stub(label, icon));
            } else {
                e.push(Entry::action(label, icon, act(ChatAction::Pin(!d.pinned))));
            }
        }
        // `addToggleMuteSubmenu`: a forum's topics have their own.
        if !d.is_saved && !r.forum {
            e.push(if community.map_or(d.muted, |c| c.muted) {
                Entry::action(
                    "Unmute",
                    Icon::MenuUnmute,
                    MenuAction::Chat(ChatAct::Mute(key, false)),
                )
            } else {
                Entry::action_submenu(
                    "Mute notifications",
                    Icon::MenuMute,
                    vec![
                        stub("Select tone", Icon::MenuSoundSelect),
                        stub("Disable sound", Icon::MenuSoundOff),
                        stub("Mute for...", Icon::MenuMuteFor),
                        Entry::attention(
                            "Mute forever",
                            Icon::MenuMute,
                            MenuAction::Chat(ChatAct::Mute(key, true)),
                        ),
                    ],
                )
            });
        }
        if !message && peer.listed && (peer.unread || !r.forum && community.is_none()) {
            e.push(if peer.unread {
                Entry::action(
                    "Mark as read",
                    Icon::MenuMarkRead,
                    act(ChatAction::MarkRead),
                )
            } else {
                Entry::action(
                    "Mark as unread",
                    Icon::MenuMarkUnread,
                    act(ChatAction::MarkUnread),
                )
            });
        }
        if peer.listed && self.folders.len() > 1 && !grouped {
            e.push(stub("Add to folder", Icon::MenuAddToFolder));
        }
        if message || community.is_some() {
            self.open_menu(e, at, MenuTag::Other);
            return;
        }
        if key.kind == PeerKind::User && !peer.contact && !d.is_saved && !d.is_replies {
            e.push(if d.kind == ChatKind::Bot {
                stub("Stop and block bot", Icon::MenuBlock)
            } else {
                stub("Block user", Icon::MenuBlock)
            });
        }
        let clear =
            !channel || (!r.left && (r.delete_messages || (group && !r.public && !r.forum)));
        if clear {
            e.push(stub("Clear history", Icon::MenuClear));
        }
        match key.kind {
            PeerKind::User => e.push(Entry::attention(
                "Delete chat",
                Icon::MenuDelete,
                MenuAction::ChatStub,
            )),
            PeerKind::Chat => e.push(Entry::attention(
                "Delete and leave",
                Icon::MenuDelete,
                MenuAction::Chat(ChatAct::Leave(key)),
            )),
            PeerKind::Channel if !r.left => e.push(Entry::attention(
                if group {
                    "Leave group"
                } else {
                    "Leave channel"
                },
                Icon::MenuLeave,
                MenuAction::Chat(ChatAct::Leave(key)),
            )),
            PeerKind::Channel => {}
        }
        self.open_menu(e, at, MenuTag::Other);
    }

    pub(super) fn search_act(
        &mut self,
        act: SearchAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let send = |request| {
            let _ = self.commands.send(Command::Search(request));
        };
        match act {
            SearchAct::Open(key) => {
                self.open(key, window, cx);
                if self.search_ui.open && !self.search_ui.stays() {
                    self.search_ui.focused = false;
                    self.close_search(cx);
                }
            }
            SearchAct::RemoveRecent(peer) => send(Request::RemoveRecent(peer)),
            SearchAct::RemoveTop { peer, app } => send(Request::RemoveTop { peer, app }),
            SearchAct::ClearRecent => self
                .layers
                .show_layer(LayerBox::Search(SearchLayer::ClearRecent)),
            SearchAct::DisableTop => self
                .layers
                .show_layer(LayerBox::Search(SearchLayer::DisableTop)),
            SearchAct::Filter(filter) => {
                self.search_ui.filter = filter;
                self.ask_messages_again(cx);
            }
            SearchAct::FromArchive => {
                self.search_ui.not_archive = !self.search_ui.not_archive;
                self.ask_messages_again(cx);
            }
            SearchAct::Chat(peer, action) => {
                let _ = self.commands.send(Command::ChatAction { peer, action });
                // The rows of a query are made anew when it is asked again.
                if !self.search_ui.query.is_empty()
                    && let Some(scope) = self.search_ui.tab.peers()
                {
                    let _ = self.commands.send(Command::Search(Request::Peers {
                        query: self.search_ui.query.clone(),
                        scope,
                        server: true,
                    }));
                }
            }
        }
        cx.notify();
    }

    /// The filter changed: the chats stay, the messages are asked for again.
    fn ask_messages_again(&mut self, cx: &mut Context<Self>) {
        let ui = &mut self.search_ui;
        let Some(scope) = ui.scope() else { return };
        ui.empty_since.set(None);
        ui.found = Some(Messages {
            query: ui.query.clone(),
            scope: scope.clone(),
            items: Vec::new(),
            total: 0,
            next: false,
            loading: true,
        });
        let _ = self.commands.send(Command::Search(Request::Messages {
            query: ui.query.clone(),
            scope,
            more: false,
        }));
        cx.notify();
    }

    /// "Do you want to clear your search history?" and `lng_recent_hide_sure`.
    pub(super) fn render_search_question(
        &self,
        top: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (text, button) = if top {
            (
                "Are you sure you want to clear and disable\nfrequent contacts list?\n\n\
                 You can always turn this feature back on in\nSettings > Privacy > Suggest \
                 Frequent Contacts.",
                ("top-disable", "Remove all & Disable", true),
            )
        } else {
            (
                "Do you want to clear your search history?",
                ("recent-clear", "OK", false),
            )
        };
        self.question_box(text.into(), button, window, cx, move |this, _, cx| {
            let request = if top {
                Request::DisableTop
            } else {
                this.search_ui.clearing += 1;
                this.search_ui.suggest.recent.clear();
                Request::ClearRecent
            };
            let _ = this.commands.send(Command::Search(request));
            this.layers.hide_layer();
            cx.notify();
        })
    }
}

/// Whose menu [`MainView::open_suggested_menu`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Recent,
    Top,
    App,
}

/// The line under a recent-like row's name, and whether it is "online".
fn recent_status(peer: &SearchPeer, kind: Kind) -> (String, bool) {
    let d = &peer.item;
    if kind == Kind::Found {
        let name = peer.username.as_ref().map(|n| format!("@{n}"));
        let users = peer.active_users.filter(|n| *n > 0);
        let count = match (users, d.kind) {
            (Some(n), _) => Some(present::count_text(n, "monthly user", "monthly users")),
            (None, ChatKind::User) => None,
            // `GlobalPeersController`: a bot without users has only its name.
            (None, ChatKind::Bot) => None,
            _ => Some(d.status.clone()).filter(|s| !s.is_empty()),
        };
        let parts: Vec<_> = name.into_iter().chain(count).collect();
        return (parts.join(", "), false);
    }
    if matches!(kind, Kind::App | Kind::PopularApp) {
        if let Some(n) = peer.active_users.filter(|n| *n > 0) {
            let text = present::count_text(n, "monthly user", "monthly users");
            return (text, false);
        }
        return match &peer.username {
            Some(name) if kind == Kind::PopularApp => (format!("@{name}"), false),
            _ => ("bot".into(), false),
        };
    }
    if d.is_saved {
        return ("chat with yourself".into(), false);
    }
    if d.kind == ChatKind::User
        && let Some(seen) = d.lastseen
    {
        let now = chrono::Local::now();
        return (
            present::lastseen_text(seen, now),
            present::is_online(seen, now),
        );
    }
    match &peer.username {
        Some(name) if kind == Kind::GlobalChannel && d.status.is_empty() => {
            (format!("@{name}"), false)
        }
        _ => (d.status.clone(), false),
    }
}

/// An animation of the empty states.
type Picture = std::sync::LazyLock<Option<tdr_lottie::Animation>>;

static NO_RESULTS: Picture = Picture::new(|| {
    tdr_lottie::Animation::from_tgs(include_bytes!(
        "../../../../assets/tdesktop-animations/noresults.tgs"
    ))
    .ok()
});

/// Our cleaned copy of tdesktop's `search.tgs` (`assets/README.md`).
static LENS: Picture = Picture::new(|| {
    tdr_lottie::Animation::from_tgs(include_bytes!("../../../../assets/animations/search.tgs")).ok()
});

/// A frame drawn [`FINER`] times larger and averaged: these drawings repeat
/// the same outline in several layers, and their half covered edge pixels add
/// up to a jagged edge otherwise.
fn smooth_frame(
    animation: &tdr_lottie::Animation,
    index: usize,
    side: u32,
) -> Option<image::RgbaImage> {
    const FINER: u32 = 3;
    let large = animation.render(index, side * FINER, side * FINER)?;
    let (data, line) = (large.data(), (side * FINER * 4) as usize);
    Some(image::RgbaImage::from_fn(side, side, |x, y| {
        let mut sum = [0u32; 4];
        for row in 0..FINER {
            let start = (y * FINER + row) as usize * line + (x * FINER * 4) as usize;
            for pixel in data[start..start + (FINER * 4) as usize].as_chunks::<4>().0 {
                for (to, from) in sum.iter_mut().zip(pixel) {
                    *to += u32::from(*from);
                }
            }
        }
        let [r, g, b, a] = sum.map(|v| ((v + FINER * FINER / 2) / (FINER * FINER)) as u8);
        // GPUI's images are BGRA.
        image::Rgba([b, g, r, a])
    }))
}

/// A picture played once from `since`; only the frame on screen is kept.
fn empty_picture(picture: &'static Picture, since: Instant, kept: KeptFrame) -> AnyElement {
    const FPS: f32 = 30.;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let Some(animation) = picture.as_ref() else {
                return;
            };
            let last = animation.frame_count().saturating_sub(1);
            // Drawn at 30 of its 60 frames a second.
            let step = (since.elapsed().as_secs_f32() * FPS) as usize;
            let index = (step * 2).min(last);
            if index < last {
                crate::repaint::at(Instant::now() + Duration::from_millis(33));
            }
            let mut kept = kept.borrow_mut();
            if kept.as_ref().is_none_or(|k| k.0 != index) {
                let side = (f32::from(bounds.size.width) * window.scale_factor()).round() as u32;
                let Some(image) = smooth_frame(animation, index, side) else {
                    return;
                };
                let frame = image::Frame::new(image);
                let made = Arc::new(gpui::RenderImage::new(smallvec::smallvec![frame]));
                if let Some((_, old)) = kept.replace((index, made)) {
                    let _ = window.drop_image(old);
                }
            }
            if let Some((_, image)) = kept.as_ref() {
                let _ = window.paint_image(bounds, Default::default(), image.clone(), 0, false);
            }
        },
    )
    .size(px(EMPTY_SIZE))
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posts_wait_for_a_free_search() {
        let flood = |left| {
            Some(PostsFlood {
                per_day: 10,
                left,
                ..Default::default()
            })
        };
        assert_eq!(PostsIntro::of(false, flood(3), "a"), PostsIntro::Premium);
        assert_eq!(PostsIntro::of(true, flood(3), ""), PostsIntro::Start);
        assert_eq!(PostsIntro::of(true, flood(3), "a"), PostsIntro::Search);
        assert_eq!(PostsIntro::of(true, flood(0), "a"), PostsIntro::Limit);
        assert_eq!(countdown(3725), "1:02:05");
        assert_eq!(countdown(65), "1:05");
        assert_eq!(countdown(-4), "0:00");
    }

    #[test]
    fn strip_shows_its_toggle_when_it_does_not_fit() {
        assert_eq!(strip_layout(4, 300., 66.), (4, false));
        assert_eq!(strip_layout(5, 300., 66.), (4, false));
        assert_eq!(strip_layout(6, 300., 66.), (4, true));
    }

    #[test]
    fn long_queries_are_cut() {
        assert_eq!(query_preview("word"), "word");
        assert_eq!(query_preview(&"a".repeat(35)).len(), 35);
        assert_eq!(query_preview(&"a".repeat(36)), "a".repeat(32) + "...");
    }

    #[test]
    fn scopes_of_tabs() {
        let mut ui = SearchUi::default();
        assert_eq!(ui.scope(), None);
        ui.tab = Tab::Media(MediaKind::Photo);
        assert_eq!(ui.scope(), Some(Scope::Media(MediaFilter::Photo)));
        assert_eq!(ui.media_kind(), Some(MediaKind::Photo));
        // Photos by a caption are a list of messages, files stay files.
        ui.query = "word".into();
        assert_eq!(ui.scope(), Some(Scope::MediaMessages(MediaFilter::Photo)));
        assert_eq!(ui.media_kind(), None);
        ui.tab = Tab::Media(MediaKind::File);
        assert_eq!(ui.media_kind(), Some(MediaKind::File));
    }

    #[test]
    fn results_or_nothing() {
        let mut ui = SearchUi {
            query: "word".into(),
            ..Default::default()
        };
        ui.found = Some(Messages {
            query: "word".into(),
            scope: ui.scope().unwrap(),
            items: Vec::new(),
            total: 0,
            next: false,
            loading: true,
        });
        assert!(matches!(ui.rows()[..], [Row::Header(..), Row::Loading]));
        ui.found.as_mut().unwrap().loading = false;
        ui.peers.done = true;
        assert!(matches!(ui.rows()[..], [Row::NoResults]));
    }
}
