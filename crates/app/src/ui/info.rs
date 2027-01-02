//! Profiles of people, bots, groups and channels (`Info::WrapWidget`): a layer
//! over the window, a section in one column, or the third column that follows the
//! open chat. Each place has its own stack of pages.

pub(in crate::ui) mod body;
pub(super) mod gift_box;
mod gifts;
mod header;
mod music;
mod nft;
mod people;
mod pills;
mod poll_results;
mod polls;
mod posts;
mod qr;
mod rating;
mod skeleton;
mod tip;
mod wallet;
pub(super) use wallet::CLOSING as WALLET_CLOSING;
pub(super) mod words;

pub(super) use gift_box::stars_gradient;
pub(super) use gifts::{PATTERN, Ribbon, gradient_to, ribbon};

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, ScrollDelta, ScrollHandle, StatefulInteractiveElement, Styled,
    Window, canvas, div, point, prelude::FluentBuilder,
};
use tdr_data::describe::PeerKind as ChatKind;
use tdr_data::gifts::{GiftsFilter, PostsOf};
use tdr_data::profile::MembersOf;
use tdr_data::search::MediaFilter;
use tdr_data::tdr_storage::{PeerKey, PeerKind};

use super::layers::{BOX_RADIUS, Special, box_shadow};
use super::media_list::{self, ListId, MediaKind, MediaList, message_row};
use super::{Area, GiftLayer, MainView, c};
use crate::anim::{self, Simple};
use crate::bridge::profile::{Answer, MediaPage, MemberItem, ProfileKey, ProfileView, Request};
use crate::bridge::search::FoundItem;
use crate::bridge::{Command, DialogItem};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::popup_menu::{Entry as MenuEntry, MenuAction, PopupMenu};
use crate::scale::{self, lg, px};
use crate::text_input::TextInput;

/// `infoLayerTopBarHeight`, `infoTopBarHeight`.
const LAYER_BAR: f32 = 56.;
const SECTION_BAR: f32 = 54.;
/// `infoProfileTopBarHeightMax`, `...ActionButtonsHeight`, `...NoActionsHeightMax`.
const COVER_MAX: f32 = 236.;
const COVER_ACTIONS: f32 = 68.;
const COVER_NO_ACTIONS: f32 = 184.;
/// `kScrollStepTime`-like: the header's steps under the wheel.
const SNAP_MS: f32 = 260.;
/// `SlideAnimation` between two pages.
const PAGE_SLIDE_MS: f32 = 240.;
/// More of a list is asked for this many screens before its end.
const PRELOAD: f32 = 3.;
/// Profiles opened before are shown at once from what is kept of so many.
const KEPT_VIEWS: usize = 40;
const SIDE_PREF: &str = "info_column";
/// `mediaGridZoomStep` of the settings.
const ZOOM_PREF: &str = "media_grid_zoom";
/// `infoLayerMediaSearch`: the search's row under the layer's title.
const SEARCH_ROW: f32 = 46.;
const SEARCH_ICON: (f32, f32) = (17., 15.);
const SEARCH_FIELD: (f32, f32, f32) = (42., 13., 54.);
/// `infoLayerTopBarMenuPosition`.
const MENU_AT: (f32, f32) = (48., 37.);

/// Where a profile is shown (`Info::Wrap`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(crate) enum Place {
    /// The layer (a section in one column).
    Layer,
    /// The third column.
    Side,
}

/// `Info::Section`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum InfoPage {
    Profile(ProfileKey),
    /// Saved Messages: what is kept there.
    Saved(ProfileKey),
    Media(ProfileKey, MediaKind),
    /// The members of a group, the subscribers of a channel, or their admins.
    Members {
        peer: PeerKey,
        admins: bool,
    },
    Common(PeerKey),
    Similar(PeerKey),
    Gifts(PeerKey),
    /// "Posted Stories", our archive of them.
    Posts(PeerKey, PostsOf),
    /// Our own profile from "My Account" (`Info::Stories::MakeMyProfile`): with
    /// what changes it and the stories on it.
    Mine(ProfileKey),
    /// "Playlist": the songs of a person's profile.
    Songs(PeerKey),
    /// "Poll results": of a message, its poll.
    PollResults(PeerKey, i32, i64),
}

impl InfoPage {
    fn key(&self) -> ProfileKey {
        match self {
            InfoPage::Profile(key)
            | InfoPage::Mine(key)
            | InfoPage::Saved(key)
            | InfoPage::Media(key, _) => *key,
            InfoPage::Members { peer, .. }
            | InfoPage::Common(peer)
            | InfoPage::Similar(peer)
            | InfoPage::Gifts(peer)
            | InfoPage::Posts(peer, _)
            | InfoPage::Songs(peer)
            | InfoPage::PollResults(peer, ..) => ProfileKey::of(*peer),
        }
    }

    /// It has a search (`Section::Media`'s kinds with texts, the members).
    fn searches(&self) -> bool {
        match self {
            InfoPage::Media(_, kind) => {
                matches!(
                    kind,
                    MediaKind::File
                        | MediaKind::Link
                        | MediaKind::Music
                        | MediaKind::Poll
                        | MediaKind::Saved
                )
            }
            InfoPage::Members { admins, .. } => !admins,
            _ => false,
        }
    }
}

/// What the "⋮" menu of a list does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ListAct {
    ZoomIn,
    ZoomOut,
    Calendar,
    Voice(MediaFilter),
    Gifts(GiftsFilter),
    /// Copies the link of the collectible of the menu.
    GiftLink,
    Stub,
}

/// A page of a stack, with its own scroll and search.
#[derive(Clone)]
struct Entry {
    page: InfoPage,
    scroll: ScrollHandle,
    /// The scroll at the last frame: where a wheel step began.
    last: Rc<Cell<f32>>,
    /// How tall all of it is, from its last frame.
    height: Rc<Cell<f32>>,
    /// Where the list of people starts in the content.
    list_top: Rc<Cell<f32>>,
    search: Option<Entity<TextInput>>,
    /// It is a row under the title that stays there.
    search_row: bool,
    query: String,
    /// Which voice messages are shown.
    voice: MediaFilter,
    /// Which gifts are shown, their order.
    gifts: GiftsFilter,
    /// The album of the stories, 0: all of them.
    album: i32,
    /// How wide the page was in its last frame.
    width: Rc<Cell<f32>>,
    /// When it was opened.
    since: Instant,
    /// The business hours show every day; in the owner's time.
    hours_open: bool,
    hours_theirs: bool,
}

impl Entry {
    fn new(page: InfoPage) -> Self {
        Self {
            page,
            scroll: ScrollHandle::new(),
            last: Rc::default(),
            height: Rc::default(),
            list_top: Rc::default(),
            search: None,
            search_row: false,
            query: String::new(),
            voice: MediaFilter::RoundVoice,
            gifts: GiftsFilter::default(),
            album: 0,
            width: Rc::default(),
            since: Instant::now(),
            hours_open: false,
            hours_theirs: false,
        }
    }

    fn filter(&self, kind: MediaKind) -> MediaFilter {
        match kind {
            MediaKind::Voice => self.voice,
            _ => filter_of(kind),
        }
    }

    /// The stories of the page.
    fn posts(&self) -> Option<(PeerKey, PostsOf)> {
        match self.page {
            InfoPage::Posts(peer, PostsOf::Archive) => Some((peer, PostsOf::Archive)),
            // `Info::Media::BotPreviews` under a bot's details.
            InfoPage::Profile(ProfileKey {
                peer, topic: None, ..
            }) => Some((peer, PostsOf::Previews)),
            InfoPage::Posts(peer, _) | InfoPage::Mine(ProfileKey { peer, .. }) => {
                Some(match self.album {
                    0 => (peer, PostsOf::Saved),
                    id => (peer, PostsOf::Album(id)),
                })
            }
            _ => None,
        }
    }

    /// The media page's place among the lists loaded.
    fn media_id(&self) -> Option<MediaId> {
        match self.page {
            InfoPage::Media(key, kind) => Some((key, self.filter(kind), self.query.clone())),
            _ => None,
        }
    }
}

type MediaId = (ProfileKey, MediaFilter, String);

/// A sticker by its document (a poll's answer).
pub(super) fn poll_sticker(doc: i64, side: f32) -> gpui::AnyElement {
    gifts::sticker(doc, (0., 0.), side, true).into_any_element()
}

struct PageSlide {
    start: Instant,
    leaving: Entry,
    forward: bool,
}

#[derive(Default)]
struct Stack {
    pages: Vec<Entry>,
    slide: Option<PageSlide>,
    snap: Option<Simple>,
    /// The rows of the media page on top.
    list: MediaList,
    /// The polls page on top.
    polls: Option<polls::Polls>,
    /// It was opened from Settings: the first page goes back there.
    settings: bool,
}

#[derive(Default)]
struct People {
    list: Vec<MemberItem>,
    total: i32,
    next: bool,
    loading: bool,
}

#[derive(Default)]
struct Pages {
    items: Vec<FoundItem>,
    next: bool,
    /// It begins in the past: newer ones can be asked for.
    newer: bool,
    loading: bool,
    loaded: bool,
}

#[derive(Default)]
pub(super) struct InfoUi {
    /// What moves in the open QR code's box, and the colors they can have.
    qr: std::cell::RefCell<qr::QrBox>,
    qr_backdrops: Vec<(i32, u32, u32)>,
    /// The wallet's card open or going away.
    wallet: std::rc::Rc<std::cell::RefCell<wallet::WalletFx>>,
    /// Those who voted, by an answer.
    voters: HashMap<poll_results::VotersId, poll_results::Voters>,
    layer: Stack,
    side: Stack,
    /// `thirdSectionInfoEnabled`.
    side_on: bool,
    side_read: bool,
    /// Nothing of it is kept between the demo's runs.
    demo: bool,
    /// It was there in the last frame.
    side_shown: bool,
    views: HashMap<ProfileKey, ProfileView>,
    people: HashMap<(PeerKey, MembersOf), People>,
    media: HashMap<MediaId, Pages>,
    common: HashMap<PeerKey, Vec<DialogItem>>,
    similar: HashMap<PeerKey, (Vec<DialogItem>, i32)>,
    gifts: HashMap<(PeerKey, GiftsFilter), gifts::GiftList>,
    posts: HashMap<(PeerKey, PostsOf), posts::PostList>,
    albums: HashMap<PeerKey, Vec<tdr_data::gifts::Album>>,
    /// Whose sound the header last showed on or off, when it changed.
    muted: Cell<Option<(ProfileKey, bool, Option<Instant>)>>,
    /// The tabs over the gifts.
    collections: HashMap<PeerKey, Vec<tdr_data::gifts::Collection>>,
    music: HashMap<PeerKey, music::Songs>,
    /// Whose gifts and posts were asked for since the profile was opened (what is
    /// there may be from the last time).
    asked_lists: HashSet<PeerKey>,
    pub(super) gift_box: gift_box::GiftBox,
    /// Whose code is to open when the profile comes.
    qr_for: Option<PeerKey>,
    /// The chats of Saved Messages.
    sublists: Option<Vec<DialogItem>>,
    /// The gift asked for by its link, whose it may be.
    gift_asked: Option<(String, PeerKey)>,
    /// The gift as the message told of it.
    gift_told: Option<tdr_data::gifts::Gift>,
    nft: nft::Nft,
    ton: tdr_data::profile::TonConfig,
    ton_asked: bool,
    /// Since when a collectible status is over the header (`tip.rs`).
    tip: std::cell::Cell<Option<(ProfileKey, i64, Instant)>>,
    /// The collectible whose menu is open.
    gift_link: String,
    /// The rating's box shows the one that comes (or ours again), since when.
    rating_ahead: Option<(bool, Instant)>,
    /// The profiles the data side keeps us told about.
    watched: Vec<ProfileKey>,
    /// How large the cells of photos and videos are.
    zoom: Cell<Option<i32>>,
    /// Whom the open question is about (`LayerBox::Profile(ProfileLayer::Block)`, `InfoDeleteContact`).
    pub(super) asked: Option<PeerKey>,
}

impl InfoUi {
    pub(super) fn traits_scroll(&self) -> &gpui::ScrollHandle {
        &self.gift_box.traits_scroll
    }

    pub(super) fn new(demo: bool) -> Self {
        Self {
            demo,
            ..Default::default()
        }
    }

    pub(super) fn zoom(&self) -> i32 {
        let read = || match self.demo {
            true => 0,
            false => crate::device_settings::pref(ZOOM_PREF).parse().unwrap_or(0),
        };
        let zoom = self.zoom.get().unwrap_or_else(read);
        self.zoom.set(Some(zoom));
        zoom
    }

    fn stack(&self, place: Place) -> &Stack {
        match place {
            Place::Layer => &self.layer,
            Place::Side => &self.side,
        }
    }

    fn stack_mut(&mut self, place: Place) -> &mut Stack {
        match place {
            Place::Layer => &mut self.layer,
            Place::Side => &mut self.side,
        }
    }

    fn top(&self, place: Place) -> Option<&Entry> {
        self.stack(place).pages.last()
    }

    pub(super) fn list(&self, place: Place) -> &MediaList {
        &self.stack(place).list
    }

    pub(super) fn list_mut(&mut self, place: Place) -> &mut MediaList {
        &mut self.stack_mut(place).list
    }

    pub(super) fn side_scroll(&self) -> ScrollHandle {
        self.top(Place::Side)
            .map_or_else(ScrollHandle::new, |e| e.scroll.clone())
    }
}

fn filter_of(kind: MediaKind) -> MediaFilter {
    match kind {
        MediaKind::Photo => MediaFilter::Photo,
        MediaKind::Video => MediaFilter::Video,
        MediaKind::File => MediaFilter::File,
        MediaKind::Link => MediaFilter::Link,
        MediaKind::Music => MediaFilter::Music,
        MediaKind::Voice => MediaFilter::RoundVoice,
        MediaKind::Gif => MediaFilter::Gif,
        MediaKind::Poll => MediaFilter::Poll,
        MediaKind::Saved => MediaFilter::Saved,
    }
}

/// Where a wheel step from `from` ends (`SetupFlexibleRegularScroll`): the header
/// folds in whole steps, first its buttons, then the photo. `None`: scrolls plainly.
fn snap_target(from: f32, down: bool, step1: f32, step2: f32) -> Option<f32> {
    if down {
        if from < step1 {
            Some(step1)
        } else if from < step2 {
            Some(step2)
        } else {
            None
        }
    } else if from <= 0. || from > step2 {
        None
    } else if from <= step1 {
        Some(0.)
    } else {
        Some(step1)
    }
}

impl MainView {
    // ----- What opens it -----

    /// `SessionNavigation::showPeerInfo`.
    pub(super) fn show_peer_info(&mut self, peer: PeerKey, cx: &mut Context<Self>) {
        if self.communities.contains_key(&peer) {
            self.show_community(peer);
            cx.notify();
            return;
        }
        let page = if self.chat_item(peer).is_some_and(|c| c.is_replies) {
            self.default_page(ProfileKey::of(peer))
        } else {
            InfoPage::Profile(ProfileKey::of(peer))
        };
        self.show_info(page, cx);
    }

    /// "My Profile" of the main menu, "My Account" of Settings.
    pub(super) fn show_my_profile(&mut self, cx: &mut Context<Self>) {
        let settings = self.layers.settings_shown();
        match self.me_peer() {
            Some(me) => {
                self.show_info(InfoPage::Mine(ProfileKey::of(me)), cx);
                self.info.layer.settings = settings;
            }
            None => self.layers.hide_all(),
        }
    }

    /// There is something to go back to in the layer or the column.
    fn info_goes_back(&self, place: Place) -> bool {
        let stack = self.info.stack(place);
        stack.pages.len() > 1 || stack.settings
    }

    /// `Info::Memento::DefaultSection`, for a chat that is open.
    fn default_page(&self, key: ProfileKey) -> InfoPage {
        match self.chat_item(key.peer) {
            Some(chat) if chat.is_replies => InfoPage::Media(key, MediaKind::Photo),
            Some(chat) if chat.is_saved => InfoPage::Saved(key),
            _ => InfoPage::Profile(key),
        }
    }

    /// `PeerClickHandler::onClick`, `SessionController::showPeer`: a name in a
    /// chat. A group or channel opens itself, a person's profile shows.
    pub(super) fn show_peer(&mut self, peer: PeerKey, window: &mut Window, cx: &mut Context<Self>) {
        if peer.kind != PeerKind::Channel || self.selected == Some(peer) {
            self.show_peer_info(peer, cx);
            return;
        }
        let closed = self
            .chat_item(peer)
            .filter(|c| c.rights.left && !c.rights.public);
        if let Some(chat) = closed {
            let text = if chat.kind == ChatKind::Channel {
                "Sorry, this channel is not accessible."
            } else {
                "Sorry, this group is not accessible."
            };
            self.show_toast(text, None);
            cx.notify();
            return;
        }
        self.layers.hide_all();
        self.go_to_original(peer, None, window, cx);
    }

    /// The open chat's name in the top bar (`TopBarWidget::infoClicked`).
    pub(super) fn header_clicked(&mut self, peer: PeerKey, cx: &mut Context<Self>) {
        // There is nobody behind it: tdesktop shows a stranger's profile here.
        if peer == PeerKey::user(tdr_data::saved::HIDDEN_AUTHOR_ID) {
            self.show_toast(super::threads::ABOUT_HIDDEN, None);
            cx.notify();
            return;
        }
        let key = self.header_key(peer);
        // The column shows it already.
        let page = self.default_page(key);
        if self.side_page().as_ref() == Some(&page) {
            return;
        }
        self.show_info(page, cx);
    }

    fn header_key(&self, peer: PeerKey) -> ProfileKey {
        let forum = self.chat_item(peer).is_some_and(|c| c.rights.forum);
        ProfileKey {
            peer,
            topic: (self.thread.as_ref())
                .filter(|_| forum && self.selected == Some(peer))
                .and_then(|t| t.root),
        }
    }

    fn side_page(&self) -> Option<InfoPage> {
        self.info.side_shown.then_some(())?;
        self.info.top(Place::Side).map(|e| e.page.clone())
    }

    /// The topic whose media the open page lists.
    pub(super) fn list_topic(&self, peer: PeerKey) -> Option<i32> {
        let layer = self.layers.special() == Some(Special::Profile);
        let places = [(Place::Layer, layer), (Place::Side, !layer)];
        places.into_iter().find_map(|(place, open)| {
            match self.info.top(place).filter(|_| open)?.page {
                InfoPage::Media(key, _) if key.peer == peer => key.topic,
                _ => None,
            }
        })
    }

    /// "Photos" or "Videos" of a chat (the media viewer's "View all photos").
    pub(super) fn show_photos_of(&mut self, peer: PeerKey, videos: bool, cx: &mut Context<Self>) {
        let kind = if videos {
            MediaKind::Video
        } else {
            MediaKind::Photo
        };
        let page = InfoPage::Media(ProfileKey::of(peer), kind);
        self.show_info(page, cx);
    }

    /// Opens a page over the window, on top of the pages there.
    fn show_info(&mut self, page: InfoPage, cx: &mut Context<Self>) {
        let layer = self.layers.special() == Some(Special::Profile);
        if !layer {
            self.info.layer = Stack::default();
        }
        self.layers.close_box();
        self.push_page(Place::Layer, page, cx);
        if !layer {
            self.layers.show_special(Special::Profile);
        }
        self.use_layer_scroll();
        cx.notify();
    }

    /// The layer's scrollbar belongs to the page on top.
    fn use_layer_scroll(&mut self) {
        if self.layers.special() == Some(Special::Profile)
            && let Some(entry) = self.info.top(Place::Layer)
        {
            self.layers.settings_scroll = entry.scroll.clone();
        }
    }

    /// `WrapWidget::showNewContent`.
    fn push_page(&mut self, place: Place, page: InfoPage, cx: &mut Context<Self>) {
        let stack = self.info.stack_mut(place);
        if stack.pages.last().is_some_and(|e| e.page == page) {
            return;
        }
        if let Some(leaving) = stack.pages.last().cloned() {
            stack.slide = Some(PageSlide {
                start: Instant::now(),
                leaving,
                forward: true,
            });
        }
        stack.snap = None;
        stack.polls = None;
        stack.list.clear();
        stack.pages.push(Entry::new(page));
        self.page_opened(place);
        cx.notify();
    }

    /// `showBackFromStack`. `false`: there is nothing to go back to.
    pub(super) fn info_back(
        &mut self,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let stack = self.info.stack_mut(place);
        if stack.pages.len() < 2 {
            if stack.settings {
                self.layers.show_special(Special::Settings);
                cx.notify();
                return true;
            }
            return false;
        }
        if let Some(leaving) = stack.pages.pop() {
            stack.slide = Some(PageSlide {
                start: Instant::now(),
                leaving,
                forward: false,
            });
        }
        stack.snap = None;
        stack.polls = None;
        stack.list.clear();
        self.page_opened(place);
        self.restore_focus(window, cx);
        cx.notify();
        true
    }

    /// Esc over the layer: the search first, then the page before.
    pub(super) fn info_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.layers.special() != Some(Special::Profile) || self.layers.current().is_some() {
            return false;
        }
        if !self.info.layer.list.selected.is_empty() {
            self.info.layer.list.selected.clear();
            return true;
        }
        let searching = |e: &Entry| e.search.is_some() && (!e.search_row || !e.query.is_empty());
        if self.info.top(Place::Layer).is_some_and(searching) {
            self.close_info_search(Place::Layer, window, cx);
            return true;
        }
        self.info_back(Place::Layer, window, cx)
    }

    /// The page on top asks for what it shows.
    fn page_opened(&mut self, place: Place) {
        self.use_layer_scroll();
        self.watch_profiles();
        if !self.info.ton_asked {
            self.info.ton_asked = true;
            self.send_profile(Request::TonConfig);
        }
        let Some(entry) = self.info.top(place) else {
            return;
        };
        let query = entry.query.clone();
        match entry.page.clone() {
            InfoPage::Profile(_) => {}
            InfoPage::Saved(_) => self.send_profile(Request::Sublists),
            InfoPage::Media(..) => {
                if let Some(id) = entry.media_id()
                    && !self.info.media.contains_key(&id)
                {
                    self.ask_media(id, MediaPage::First);
                }
                self.media_rows(place);
            }
            InfoPage::Members { peer, admins } => {
                let of = if admins {
                    MembersOf::Admins
                } else if query.is_empty() {
                    MembersOf::Recent
                } else {
                    MembersOf::Query(query)
                };
                if !self.info.people.contains_key(&(peer, of.clone())) {
                    self.ask_people(peer, of, false);
                }
            }
            InfoPage::Common(peer) => self.send_profile(Request::Common(peer)),
            InfoPage::Similar(_) => {}
            InfoPage::Gifts(peer) => {
                let filter = entry.gifts;
                if !self.info.gifts.contains_key(&(peer, filter)) {
                    self.ask_gifts(peer, filter, false);
                }
            }
            InfoPage::Songs(peer) => {
                if !self.info.music.contains_key(&peer) {
                    self.ask_songs(peer, false);
                }
                self.media_rows(place);
            }
            InfoPage::PollResults(peer, id, poll) => self.poll_results_opened(peer, id, poll),
            InfoPage::Posts(peer, _) | InfoPage::Mine(ProfileKey { peer, .. }) => {
                let posts = entry.posts();
                let mine = matches!(entry.page, InfoPage::Mine(_));
                let archive = (peer, PostsOf::Archive);
                for of in posts.into_iter().chain(mine.then_some(archive)) {
                    if !self.info.posts.contains_key(&of) {
                        self.ask_posts(of, false);
                    }
                }
                if posts != Some(archive) && !self.info.albums.contains_key(&peer) {
                    self.info.albums.insert(peer, Vec::new());
                    self.send_profile(Request::Albums(peer));
                }
            }
        }
    }

    pub(super) fn send_profile(&self, request: Request) {
        let _ = self.commands.send(Command::Profile(request));
    }

    fn ask_media(&mut self, id: MediaId, page: MediaPage) {
        let pages = self.info.media.entry(id.clone()).or_default();
        if pages.loading {
            return;
        }
        pages.loading = true;
        let (key, filter, query) = id;
        self.send_profile(Request::Media {
            key,
            filter,
            query,
            page,
        });
    }

    fn ask_people(&mut self, peer: PeerKey, of: MembersOf, more: bool) {
        let people = self.info.people.entry((peer, of.clone())).or_default();
        if people.loading {
            return;
        }
        people.loading = true;
        self.send_profile(Request::Members { peer, of, more });
    }

    /// Tells the data side which profiles are on the screen.
    fn watch_profiles(&mut self) {
        let mut wanted: Vec<ProfileKey> = Vec::new();
        for stack in [&self.info.layer, &self.info.side] {
            for entry in &stack.pages {
                let key = entry.page.key();
                if !wanted.contains(&key) {
                    wanted.push(key);
                }
            }
        }
        let code = match self.layers.current_box() {
            Some(super::layers::LayerBox::Profile(ProfileLayer::Qr(peer))) => Some(peer),
            _ => self.info.qr_for,
        };
        for peer in [self.info.gift_box.short, code].into_iter().flatten() {
            let key = ProfileKey::of(peer);
            if !wanted.contains(&key) {
                wanted.push(key);
            }
        }
        for key in std::mem::take(&mut self.info.watched) {
            if !wanted.contains(&key) {
                // The first pages stay: it opens with them the next time.
                let first = GiftsFilter::default();
                (self.info.gifts).retain(|(p, f), _| *p != key.peer || *f == first);
                self.info.asked_lists.remove(&key.peer);
                self.send_profile(Request::Close(key));
                self.info.media.retain(|(k, _, _), _| *k != key);
                self.info
                    .people
                    .retain(|(p, of), _| *p != key.peer || *of == MembersOf::Recent);
            } else {
                self.info.watched.push(key);
            }
        }
        if self.info.views.len() > KEPT_VIEWS {
            let watched = &self.info.watched;
            self.info.views.retain(|k, _| watched.contains(k));
            let known = |p: &PeerKey| watched.iter().any(|k| k.peer == *p);
            self.info.gifts.retain(|(p, _), _| known(p));
            self.info.posts.retain(|(p, _), _| known(p));
            self.info.albums.retain(|p, _| known(p));
            self.info.collections.retain(|p, _| known(p));
            self.info.music.retain(|p, _| known(p));
        }
        for key in wanted {
            if !self.info.watched.contains(&key) {
                self.info.watched.push(key);
                self.send_profile(Request::Open(key));
            }
        }
    }

    // ----- The third column -----

    /// The top bar's button (`SessionController::toggleInfoSection`).
    pub(super) fn info_button_clicked(
        &mut self,
        peer: PeerKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.info.side_shown {
            self.set_side(false, cx);
        } else if self.can_show_emoji_section(window) {
            self.set_side(true, cx);
        } else {
            let page = self.default_page(self.header_key(peer));
            self.show_info(page, cx);
        }
    }

    pub(super) fn set_side(&mut self, on: bool, cx: &mut Context<Self>) {
        self.info.side_on = on;
        self.info.side_read = true;
        if !self.info.demo {
            crate::device_settings::set_pref(SIDE_PREF, if on { "1" } else { "" });
        }
        if on {
            self.undock_emoji();
        }
        cx.notify();
    }

    /// The column's width (0 when it isn't there).
    pub(super) fn info_column_width(&self, window: &Window) -> f32 {
        let shown = self.info.side_on
            && self.selected.is_some()
            && self.emoji_section_width(window) <= 0.
            && self.can_show_emoji_section(window);
        if shown {
            lg(super::emoji_panel::SECTION_WIDTH)
        } else {
            0.
        }
    }

    /// `updateThirdColumnToCurrentChat`, and what a frame moves on.
    pub(super) fn step_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.info.side_read {
            self.info.side_read = true;
            self.info.side_on = !self.info.demo && crate::device_settings::pref(SIDE_PREF) == "1";
        }
        let shown = self.info_column_width(window) > 0.;
        self.info.side_shown = shown;
        let wanted = self
            .selected
            .filter(|_| shown)
            .map(|peer| self.header_key(peer));
        let now = self.info.side.pages.first().map(|e| e.page.key());
        if wanted != now {
            self.info.side = Stack::default();
            if let Some(key) = wanted {
                let page = self.default_page(key);
                self.push_page(Place::Side, page, cx);
            } else {
                self.watch_profiles();
            }
        }
        // The layer has faded out.
        if self.layers.special_drawn() != Some(Special::Profile)
            && !self.info.layer.pages.is_empty()
        {
            self.info.layer = Stack::default();
            self.watch_profiles();
        }
        // The short profile over a gift is closed.
        if self.info.gift_box.short.is_some()
            && self.layers.current_box()
                != Some(super::layers::LayerBox::Gift(GiftLayer::ShortInfo))
        {
            self.info.gift_box.short = None;
            self.watch_profiles();
        }
        self.step_info_search(window, cx);
        for place in [Place::Layer, Place::Side] {
            let stack = self.info.stack_mut(place);
            if let Some(polls) = &mut stack.polls
                && polls.step()
            {
                window.request_animation_frame();
            }
            if let Some(zoom) = &stack.list.zoom {
                if zoom.progress() >= 1. {
                    stack.list.zoom = None;
                } else {
                    window.request_animation_frame();
                }
            }
            if let Some(slide) = &stack.slide {
                if slide.start.elapsed().as_secs_f32() * 1000. >= PAGE_SLIDE_MS {
                    stack.slide = None;
                } else {
                    window.request_animation_frame();
                }
            }
            if let Some(snap) = &stack.snap {
                let (value, going) = (snap.value(), snap.animating());
                if let Some(entry) = stack.pages.last() {
                    entry
                        .scroll
                        .set_offset(point(gpui::px(0.), gpui::px(-value)));
                }
                if going {
                    window.request_animation_frame();
                } else {
                    stack.snap = None;
                }
            }
            if let Some(entry) = stack.pages.last() {
                entry.last.set(-f32::from(entry.scroll.offset().y));
            }
            self.preload(place);
        }
    }

    /// More of the list on top when its end is near.
    fn preload(&mut self, place: Place) {
        let Some(entry) = self.info.top(place) else {
            return;
        };
        if let Some(polls) = &self.info.stack(place).polls {
            let id = entry.media_id();
            if let Some(id) = id.filter(|_| polls.wants_more())
                && (self.info.media.get(&id)).is_some_and(|p| p.next && !p.loading)
            {
                self.ask_media(id, MediaPage::Older);
            }
            return;
        }
        let view = f32::from(entry.scroll.bounds().size.height);
        // A list that begins in the past: what is before it.
        if let Some(id) = entry.media_id()
            && view > 0.
            && -f32::from(entry.scroll.offset().y) < PRELOAD * view
            && let Some(pages) = self.info.media.get(&id)
            && pages.newer
            && !pages.loading
            && let Some(first) = pages.items.first().map(|i| i.message.id)
        {
            self.ask_media(id, MediaPage::Newer(first));
            return;
        }
        let left = f32::from(entry.scroll.max_offset().height) + f32::from(entry.scroll.offset().y);
        if view <= 0. || left > PRELOAD * view {
            return;
        }
        let query = entry.query.clone();
        match entry.page.clone() {
            InfoPage::Media(..) => {
                let Some(id) = entry.media_id() else { return };
                if (self.info.media.get(&id)).is_some_and(|p| p.next && !p.loading) {
                    self.ask_media(id, MediaPage::Older);
                }
            }
            InfoPage::Members { peer, admins } if !admins => {
                let of = if query.is_empty() {
                    MembersOf::Recent
                } else {
                    MembersOf::Query(query)
                };
                self.more_people(peer, of);
            }
            InfoPage::Gifts(peer) => {
                let filter = entry.gifts;
                if (self.info.gifts.get(&(peer, filter))).is_some_and(|g| g.next && !g.loading) {
                    self.ask_gifts(peer, filter, true);
                }
            }
            InfoPage::Songs(peer) => self.ask_songs(peer, true),
            InfoPage::Posts(..) | InfoPage::Mine(_) => {
                if let Some(of) = entry.posts()
                    && (self.info.posts.get(&of)).is_some_and(|p| p.next && !p.loading)
                {
                    self.ask_posts(of, true);
                }
            }
            InfoPage::Profile(key) if key.topic.is_none() => {
                let of = (key.peer, PostsOf::Previews);
                if (self.info.posts.get(&of)).is_some_and(|p| p.next && !p.loading) {
                    self.ask_posts(of, true);
                }
                self.more_people(key.peer, MembersOf::Recent);
            }
            _ => {}
        }
    }

    fn more_people(&mut self, peer: PeerKey, of: MembersOf) {
        let id = (peer, of);
        if (self.info.people.get(&id)).is_some_and(|p| p.next && !p.loading) {
            self.ask_people(id.0, id.1, true);
        }
    }

    // ----- Answers -----

    pub(super) fn profile_answered(&mut self, answer: Answer, cx: &mut Context<Self>) {
        match answer {
            Answer::View(view) => {
                // Its chat is known to the window from now on.
                let item = view.item.clone();
                if !view.me && !self.dialogs.iter().any(|d| d.peer == item.peer) {
                    self.extra_chats.insert(item.peer, item);
                }
                for other in [&view.linked, &view.personal].into_iter().flatten() {
                    self.know_chat(other);
                }
                let key = view.key;
                let mut view = *view;
                // What came before it was kept in the cache is newer.
                if let Some(old) = self.info.views.remove(&key) {
                    if old.info.full && !view.info.full {
                        let item = view.item;
                        view = ProfileView { item, ..old };
                    } else if old.counted && !view.counted {
                        view.counts = old.counts;
                        view.counted = true;
                    }
                }
                let (gifts, posts) = (view.info.gifts > 0, view.info.stories);
                let previews = view.bot && view.info.main_app;
                let full = view.info.full;
                self.info.views.insert(key, view);
                if self.info.qr_for == Some(key.peer) {
                    self.show_waiting_qr();
                }
                // The pinned gifts are in the header, the posts' count in its row.
                if full
                    && (gifts || posts || previews)
                    && self.info.watched.contains(&key)
                    && self.info.asked_lists.insert(key.peer)
                {
                    if gifts {
                        self.ask_gifts(key.peer, GiftsFilter::default(), false);
                        self.send_profile(Request::Collections(key.peer));
                    }
                    if posts {
                        self.ask_posts((key.peer, PostsOf::Saved), false);
                    }
                    if previews {
                        self.ask_posts((key.peer, PostsOf::Previews), false);
                    }
                }
            }
            Answer::Counts(key, counts) => {
                if let Some(view) = self.info.views.get_mut(&key) {
                    view.counts = counts;
                    view.counted = true;
                }
            }
            Answer::Stars(answer) => self.stars_answered(answer, cx),
            Answer::Collections(peer, list) => {
                self.info.collections.insert(peer, list);
            }
            Answer::Music {
                peer,
                offset,
                list,
                total,
            } => self.music_came(peer, offset, list, total, cx),
            Answer::Bought(item, info) => self.bought_came(item, info, cx),
            Answer::TonConfig(config) => self.info.ton = config,
            Answer::Media {
                key,
                filter,
                query,
                page,
                items,
                next,
            } => self.media_came((key, filter, query), page, items, next),
            Answer::Members {
                peer,
                of,
                more,
                list,
                total,
                next,
            } => {
                let people = self.info.people.entry((peer, of)).or_default();
                if more {
                    for m in list {
                        if !people.list.iter().any(|p| p.item.peer == m.item.peer) {
                            people.list.push(m);
                        }
                    }
                } else if !list.is_empty() || people.list.is_empty() {
                    people.list = list;
                }
                people.total = total;
                people.next = next;
                people.loading = false;
            }
            Answer::Common { peer, list } => {
                list.iter().for_each(|c| self.know_chat(c));
                self.info.common.insert(peer, list);
            }
            Answer::Voters {
                of,
                more,
                list,
                total,
                next,
            } => {
                list.iter().for_each(|(c, _)| self.know_chat(c));
                let voters = self.info.voters.entry(of).or_default();
                if !more {
                    voters.list.clear();
                }
                voters.list.extend(list);
                voters.total = total;
                voters.next = next;
                voters.loading = false;
            }
            Answer::Known(list) => list.iter().for_each(|c| self.know_chat(c)),
            Answer::Gifts {
                peer,
                filter,
                more,
                list,
                total,
                next,
            } => {
                // Not for a profile closed meanwhile.
                if let Some(gifts) = self.info.gifts.get_mut(&(peer, filter)) {
                    if more {
                        tdr_data::gifts::add_page(&mut gifts.list, list);
                    } else {
                        gifts.list = list;
                        gifts.total = total;
                        gifts.came.get_or_insert_with(Instant::now);
                    }
                    gifts.next = next;
                    gifts.loading = false;
                    gifts.loaded = true;
                }
            }
            Answer::Albums(peer, list) => {
                self.info.albums.insert(peer, list);
            }
            Answer::Posts {
                peer,
                of,
                more,
                list,
                total,
                next,
            } => {
                if let Some(posts) = self.info.posts.get_mut(&(peer, of)) {
                    if more {
                        let known =
                            |p: &tdr_data::gifts::Post| posts.list.iter().any(|k| k.id == p.id);
                        let fresh: Vec<_> = list.into_iter().filter(|p| !known(p)).collect();
                        posts.list.extend(fresh);
                    } else {
                        posts.list = list;
                        posts.total = total;
                    }
                    posts.next = next;
                    posts.loading = false;
                    posts.loaded = true;
                }
            }
            Answer::QrBackdrops(list) => self.info.qr_backdrops = list,
            Answer::Traits(kind, traits) => self.info.gift_box.traits_came(kind, traits),
            Answer::Sublists(list) => self.info.sublists = Some(list),
            Answer::Gift(slug, gift) => self.gift_came(&slug, gift.map(|g| *g)),
            Answer::Value(slug, value) => self.info.gift_box.value_came(slug, value),
            Answer::Photos(peer, photos) => self.info.gift_box.photos_came(peer, photos),
            Answer::Similar { peer, list, total } => {
                list.iter().for_each(|c| self.know_chat(c));
                self.info.similar.insert(peer, (list, total));
            }
        }
        cx.notify();
    }

    fn media_came(&mut self, id: MediaId, page: MediaPage, items: Vec<FoundItem>, next: bool) {
        if id.1 == MediaFilter::Poll {
            let messages: Vec<_> = items.iter().map(|i| (*i.message).clone()).collect();
            self.polls_came(&messages);
        }
        let pages = self.info.media.entry(id.clone()).or_default();
        pages.loading = false;
        pages.loaded = true;
        if let MediaPage::Newer(_) = page {
            let known = |i: &FoundItem| pages.items.iter().any(|p| p.message.id == i.message.id);
            let mut items: Vec<_> = items.into_iter().filter(|i| !known(i)).collect();
            pages.newer = next && !items.is_empty();
            items.append(&mut pages.items);
            pages.items = items;
        } else {
            if page != MediaPage::Older {
                pages.items.clear();
            }
            pages.newer = matches!(page, MediaPage::Till(_));
            pages.items.extend(items);
            pages.next = next;
        }
        for place in [Place::Layer, Place::Side] {
            let shown = self
                .info
                .top(place)
                .filter(|e| e.media_id().as_ref() == Some(&id));
            let Some(entry) = shown.cloned() else {
                continue;
            };
            let kept = match page {
                MediaPage::Newer(_) => self.media_place(place, (0., 0.)),
                _ => None,
            };
            self.media_rows(place);
            if matches!(page, MediaPage::Till(_)) {
                entry.scroll.set_offset(Default::default());
                entry.last.set(0.);
            }
            // The rows on the screen stay where they are.
            if let Some(kept) = kept {
                self.keep_media_place(place, kept, 0.);
            }
        }
    }

    /// The row at a point of the view, for a grid.
    fn media_place(
        &self,
        place: Place,
        (x, y): (f32, f32),
    ) -> Option<(super::media_list::RowKey, f32)> {
        let entry = self.info.top(place)?;
        let InfoPage::Media(_, kind) = entry.page else {
            return None;
        };
        let at = (x, y + entry.last.get() - self.above_media(&entry.page));
        kind.zooms().then_some(())?;
        let list = self.info.list(place);
        list.cell_at(kind, entry.width.get(), self.info.zoom(), at)
    }

    /// Scrolls so that a point of a row is `y` under the view's top.
    fn keep_media_place(&self, place: Place, kept: (super::media_list::RowKey, f32), y: f32) {
        let Some(entry) = self.info.top(place) else {
            return;
        };
        let InfoPage::Media(_, kind) = entry.page else {
            return;
        };
        let list = self.info.list(place);
        let zoom = self.info.zoom();
        if let Some((top, height)) = list.cell_top(kind, entry.width.get(), zoom, kept) {
            let above = self.above_media(&entry.page);
            let (top, height) = (top + above, height + above);
            let most = (height - f32::from(entry.scroll.bounds().size.height)).max(0.);
            let to = (top - y).clamp(0., most);
            entry.scroll.set_offset(point(gpui::px(0.), gpui::px(-to)));
            entry.last.set(to);
        }
    }

    // ----- The menu of a list -----

    /// `Wrap::showTopBarMenu` for a list of media.
    fn open_media_menu(&mut self, place: Place, bar: f32) {
        let Some(entry) = self.info.top(place) else {
            return;
        };
        let kind = match entry.page {
            InfoPage::Media(_, kind) => Some(kind),
            InfoPage::Gifts(_) => None,
            _ => return,
        };
        let bounds = entry.scroll.bounds();
        let at = point(
            bounds.right() - px(MENU_AT.0) + px(40.),
            bounds.top() - gpui::px(bar) + px(MENU_AT.1),
        );
        let act = |act| MenuAction::InfoList(place, act);
        let Some(kind) = kind else {
            let e = self.gifts_menu(place, entry.gifts);
            self.open_popup(PopupMenu::new(e, true, at).top_right_origin());
            return;
        };
        let mut e = Vec::new();
        if kind == MediaKind::Voice {
            let (voice, round) = match entry.voice {
                MediaFilter::Voice => (true, false),
                MediaFilter::Round => (false, true),
                _ => (true, true),
            };
            // One of the two always stays (`setChangeAllowed`).
            let then =
                |on: bool, other: bool, own: MediaFilter, rest: MediaFilter| match (on, other) {
                    (true, true) => rest,
                    (true, false) => own,
                    _ => MediaFilter::RoundVoice,
                };
            let (v, r) = (MediaFilter::Voice, MediaFilter::Round);
            let first = act(ListAct::Voice(then(voice, round, v, r)));
            let second = act(ListAct::Voice(then(round, voice, r, v)));
            e.push(MenuEntry::check("Voice Messages", first, voice));
            e.push(MenuEntry::check("Video Messages", second, round));
        } else {
            let (width, zoom) = (entry.width.get(), self.info.zoom());
            if media_list::zoomed(width, kind, zoom, true).is_some() {
                e.push(MenuEntry::action(
                    "Zoom In",
                    Icon::MenuZoomIn,
                    act(ListAct::ZoomIn),
                ));
            }
            if media_list::zoomed(width, kind, zoom, false).is_some() {
                e.push(MenuEntry::action(
                    "Zoom Out",
                    Icon::MenuZoomOut,
                    act(ListAct::ZoomOut),
                ));
            }
            e.push(MenuEntry::action(
                "Calendar",
                Icon::MenuCalendar,
                act(ListAct::Calendar),
            ));
        }
        self.open_popup(PopupMenu::new(e, true, at).top_right_origin());
    }

    pub(super) fn info_list_act(
        &mut self,
        place: Place,
        act: ListAct,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            ListAct::ZoomIn | ListAct::ZoomOut => {
                self.zoom_media(place, act == ListAct::ZoomIn, None, cx);
            }
            ListAct::Calendar => self.show_media_calendar(place, cx),
            ListAct::Gifts(filter) => self.show_gifts(place, filter),
            ListAct::GiftLink => {
                // A username's box gives a whole link.
                let link = match &self.info.gift_link {
                    link if link.starts_with("https://") => link.clone(),
                    slug => format!("https://t.me/nft/{slug}"),
                };
                self.copy_link(&link, cx);
            }
            ListAct::Stub => self.show_toast("This is not available yet.", None),
            ListAct::Voice(filter) => {
                if let Some(entry) = self.info.stack_mut(place).pages.last_mut()
                    && entry.voice != filter
                {
                    entry.voice = filter;
                    entry.scroll.set_offset(Default::default());
                    self.page_opened(place);
                }
            }
        }
        cx.notify();
    }

    /// `ListWidget::applyGridZoom`: the cell under `at` (else in the middle of the
    /// view) stays there. `false`: nothing to zoom.
    fn zoom_media(
        &mut self,
        place: Place,
        closer: bool,
        at: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(entry) = self.info.top(place).cloned() else {
            return false;
        };
        let InfoPage::Media(_, kind) = entry.page else {
            return false;
        };
        if !kind.zooms() || self.info.list(place).rows.is_empty() {
            return false;
        }
        let (width, zoom) = (entry.width.get(), self.info.zoom());
        let Some(next) = media_list::zoomed(width, kind, zoom, closer) else {
            return true;
        };
        let view = f32::from(entry.scroll.bounds().size.height);
        let anchor = at.unwrap_or((width / 2., view / 2.));
        let kept = self.media_place(place, anchor);
        let offset = entry.last.get() - self.above_media(&entry.page);
        self.info.zoom.set(Some(next));
        if !self.info.demo {
            crate::device_settings::set_pref(ZOOM_PREF, &next.to_string());
        }
        self.info.list_mut(place).zoom = Some(media_list::Zoom {
            start: Instant::now(),
            from: zoom,
            offset,
            anchor,
        });
        if let Some(kept) = kept {
            self.keep_media_place(place, kept, anchor.1);
        }
        cx.notify();
        true
    }

    /// Ctrl and a plus or a minus over a grid of photos.
    pub(super) fn zoom_key(
        &mut self,
        e: &gpui::KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !e.keystroke.modifiers.control || self.layers.current().is_some() {
            return false;
        }
        let closer = match e.keystroke.key.as_str() {
            "+" | "=" => true,
            "-" | "_" => false,
            _ => return false,
        };
        let place = if self.layers.special() == Some(Special::Profile) {
            Place::Layer
        } else {
            Place::Side
        };
        self.zoom_media(place, closer, None, cx)
    }

    /// `Media::ShowCalendar`: the days with this media.
    fn show_media_calendar(&mut self, place: Place, cx: &mut Context<Self>) {
        let Some(entry) = self.info.top(place) else {
            return;
        };
        let (Some(id), InfoPage::Media(key, _)) = (entry.media_id(), &entry.page) else {
            return;
        };
        let key = *key;
        let today = chrono::Local::now().date_naive();
        let Some(pages) = self.info.media.get(&id) else {
            return;
        };
        let day = |i: Option<&FoundItem>| crate::present::day_of(i?.message.date);
        let mut min = chrono::NaiveDate::from_ymd_opt(2013, 8, 1).unwrap_or(today);
        let mut max = today;
        if !pages.next {
            min = day(pages.items.last()).unwrap_or(min);
        }
        if !pages.newer {
            max = day(pages.items.first()).unwrap_or(max);
        }
        let top = self.media_place(place, (0., 0.)).map(|(row, _)| row.1);
        let shown = pages.items.iter().find(|i| Some(i.message.id) == top);
        let highlighted = day(shown).unwrap_or(max);
        let media = Some((place, id.1));
        self.open_calendar(key.peer, key.topic, media, (min, max), highlighted, cx);
    }

    /// The list from a day chosen in the calendar.
    pub(super) fn media_list_from(&mut self, place: Place, day: chrono::NaiveDate) {
        let next = day.succ_opt().unwrap_or(day);
        let till = crate::present::start_of_day(next);
        if let Some(id) = self.info.top(place).and_then(Entry::media_id) {
            self.ask_media(id, MediaPage::Till(till));
        }
    }

    pub(super) fn know_chat(&mut self, chat: &DialogItem) {
        if self.chat_item(chat.peer).is_none() {
            self.extra_chats.insert(chat.peer, chat.clone());
        }
    }

    /// The rows of the media page on top.
    fn media_rows(&mut self, place: Place) {
        let Some(entry) = self.info.top(place) else {
            return;
        };
        if let InfoPage::Songs(peer) = entry.page {
            let rows = self.song_rows(peer);
            self.info.stack_mut(place).list.set_rows(rows);
            return;
        }
        let InfoPage::Media(key, kind) = entry.page else {
            return;
        };
        let rows: Vec<super::media_list::MediaRow> = self
            .info
            .media
            .get(&(key, entry.filter(kind), entry.query.clone()))
            .map(|pages| {
                let row = |i: &FoundItem| {
                    // `Voice::updateName`: where it is from, else its sender.
                    let forward = (i.message.forwarded.as_ref())
                        .filter(|_| kind == MediaKind::Voice)
                        .map(|f| format!("Forwarded from {}", f.name));
                    let name = match (forward, &i.sender) {
                        (Some(forward), _) => forward,
                        (None, Some(sender)) => sender.name.clone(),
                        (None, None) => i.from.clone(),
                    };
                    message_row(kind, i.chat.item.peer, &i.message, name)
                };
                pages.items.iter().filter_map(row).collect()
            })
            .unwrap_or_default();
        let stack = self.info.stack_mut(place);
        if kind.messages() {
            let messages = rows.iter().filter_map(|r| r.message.as_deref().cloned());
            // The polls go down from the newest, saved messages up from it.
            let up = kind == MediaKind::Saved;
            let messages = if up {
                messages.rev().collect()
            } else {
                messages.collect()
            };
            let messages: Vec<_> = messages;
            let copy = messages.clone();
            (stack.polls.get_or_insert_with(|| polls::Polls::new(up))).set(messages);
            self.polls_shown(&copy);
            let stack = self.info.stack_mut(place);
            stack.list.set_rows(rows);
            return;
        }
        stack.list.set_rows(rows);
    }

    /// Messages of a chat are gone: the lists shown lose them too.
    pub(super) fn info_deleted(&mut self, peer: PeerKey, ids: &[i32]) {
        for pages in self.info.media.values_mut() {
            pages
                .items
                .retain(|i| i.chat.item.peer != peer || !ids.contains(&i.message.id));
        }
        for place in [Place::Layer, Place::Side] {
            self.media_rows(place);
        }
    }

    // ----- Search in a page -----

    /// `ContentMemento::searchEnabledByContent`: there is something to search in.
    fn page_searches(&self, entry: &Entry) -> bool {
        if !entry.page.searches() {
            return false;
        }
        if !entry.query.is_empty() {
            return true;
        }
        match &entry.page {
            InfoPage::Media(..) => (entry.media_id())
                .and_then(|id| self.info.media.get(&id))
                .is_some_and(|p| !p.items.is_empty()),
            InfoPage::Members { peer, .. } => (self.info.people)
                .get(&(*peer, MembersOf::Recent))
                .is_some_and(|p| p.total >= people::SEARCH_FROM),
            _ => false,
        }
    }

    /// The layer's page has its search under the title from the start
    /// (`WrapWidget`'s `refreshSearchField`), elsewhere it is a button.
    fn step_info_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let section = self.one_column();
        let Some(entry) = self.info.top(Place::Layer) else {
            return;
        };
        if entry.search_row && section {
            self.close_info_search(Place::Layer, window, cx);
        } else if !section && !entry.search_row && self.page_searches(entry) {
            if entry.search.is_none() {
                self.open_info_search(Place::Layer, window, cx);
            }
            if let Some(entry) = self.info.layer.pages.last_mut() {
                entry.search_row = true;
            }
        }
    }

    fn open_info_search(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let palette = self.palette();
        let field = cx.new(|cx| {
            let mut field = TextInput::new("Search", palette, cx);
            field.set_single_line(true);
            field
        });
        window.focus(&gpui::Focusable::focus_handle(field.read(cx), cx));
        cx.observe(&field, move |this: &mut Self, field, cx| {
            let query = field.read(cx).text().trim().to_string();
            let Some(entry) = this.info.stack_mut(place).pages.last_mut() else {
                return;
            };
            if entry.search.as_ref() == Some(&field) && entry.query != query {
                entry.query = query;
                entry.scroll.set_offset(Default::default());
                this.page_opened(place);
            }
            cx.notify();
        })
        .detach();
        if let Some(entry) = self.info.stack_mut(place).pages.last_mut() {
            entry.search = Some(field);
        }
        cx.notify();
    }

    fn close_info_search(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let section = self.one_column();
        if let Some(entry) = self.info.stack_mut(place).pages.last_mut() {
            if entry.search_row
                && !section
                && let Some(field) = entry.search.clone()
            {
                field.update(cx, |f, cx| f.set_text(String::new(), cx));
                return;
            }
            entry.search_row = false;
            entry.search = None;
            entry.query.clear();
        }
        self.page_opened(place);
        if self.layers.any() {
            window.focus(&self.focus);
        } else {
            self.restore_focus(window, cx);
        }
        cx.notify();
    }

    // ----- Drawing -----

    /// How tall the header is with nothing scrolled, over its bar.
    fn header_heights(&self, place: Place, entry: &Entry, section: bool) -> (f32, f32) {
        // A profile's header folds to the same height everywhere.
        let cover = matches!(entry.page, InfoPage::Profile(_) | InfoPage::Mine(_));
        let bar = lg(if !cover && (section || place == Place::Side) {
            SECTION_BAR
        } else {
            LAYER_BAR
        }) + if entry.search_row { lg(SEARCH_ROW) } else { 0. };
        let full = match &entry.page {
            InfoPage::Profile(key) => {
                if self.has_actions(place, *key) {
                    lg(COVER_MAX) + self.pills_reserve(*key)
                } else {
                    lg(COVER_NO_ACTIONS)
                }
            }
            InfoPage::Mine(key) => lg(COVER_MAX) + self.pills_reserve(*key),
            _ => bar,
        };
        (bar, full)
    }

    /// A chat as a person or a group that did something: we are it by our own name,
    /// not "Saved Messages".
    pub(super) fn person_item(
        &self,
        peer: PeerKey,
        cx: &gpui::App,
    ) -> Option<std::borrow::Cow<'_, DialogItem>> {
        use std::borrow::Cow;
        let item = self.chat_item(peer)?;
        if !item.is_saved {
            return Some(Cow::Borrowed(item));
        }
        let me = (self.accounts.read(cx).active()).and_then(|s| s.me.as_ref());
        let Some(me) = me.filter(|m| m.peer == peer) else {
            return Some(Cow::Borrowed(item));
        };
        Some(Cow::Owned(DialogItem {
            is_saved: false,
            name: me.name.clone(),
            initials: me.initials.clone(),
            color: me.color,
            photo: me.photo,
            badge: me.badge,
            status: String::new(),
            ..item.clone()
        }))
    }

    /// Our own chat.
    pub(super) fn me_peer(&self) -> Option<PeerKey> {
        let saved = self.dialogs.iter().chain(self.extra_chats.values());
        (saved.into_iter().find(|d| d.is_saved).map(|d| d.peer))
            .or_else(|| self.info.views.values().find(|v| v.me).map(|v| v.key.peer))
    }

    fn info_wheel(
        &mut self,
        place: Place,
        e: &gpui::ScrollWheelEvent,
        heights: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        if let Some(polls) = &mut self.info.stack_mut(place).polls {
            polls.stay();
        }
        self.scrolled(
            match place {
                Place::Layer => Area::Settings,
                Place::Side => Area::Info,
            },
            cx,
        );
        let ScrollDelta::Lines(lines) = e.delta else {
            return;
        };
        if e.modifiers.control
            && let Some(entry) = self.info.top(place).cloned()
        {
            let bounds = entry.scroll.bounds();
            let at = e.position - bounds.origin;
            // The wheel scrolled the page already.
            let back = point(gpui::px(0.), gpui::px(-entry.last.get()));
            entry.scroll.set_offset(back);
            let at = (f32::from(at.x), f32::from(at.y));
            if lines.y != 0. && self.zoom_media(place, lines.y > 0., Some(at), cx) {
                return;
            }
        }
        let (bar, full) = heights;
        if lines.y.abs() < 1. || full <= bar {
            return;
        }
        let stack = self.info.stack_mut(place);
        let Some(entry) = stack.pages.last() else {
            return;
        };
        let at = entry.last.get();
        // From where the step on its way ends.
        let from = stack.snap.as_ref().map_or(at, |s| s.to());
        let down = lines.y < 0.;
        let step2 = full - bar;
        let step1 = if full >= lg(COVER_MAX) {
            step2 - lg(COVER_ACTIONS)
        } else {
            step2
        };
        let most = f32::from(entry.scroll.max_offset().height);
        match snap_target(from, down, step1, step2) {
            Some(target) => {
                let target = target.min(most);
                entry.scroll.set_offset(point(gpui::px(0.), gpui::px(-at)));
                stack.snap = Some(Simple::new(at, target, SNAP_MS, anim::ease_out_quint));
            }
            None => stack.snap = None,
        }
        cx.notify();
    }

    /// The layer or the section.
    pub(super) fn render_info_layer(
        &self,
        section: bool,
        width: f32,
        max_h: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let frame = div()
            .id("info-layer")
            .occlude()
            .relative()
            .w(gpui::px(width))
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c(self.palette().box_bg))
            .when(section, |d| d.h(gpui::px(max_h)))
            .when(!section, |d| {
                d.max_h(gpui::px(max_h))
                    .rounded(px(BOX_RADIUS))
                    .shadow(box_shadow())
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        self.info_pages(Place::Layer, section, (width, max_h), frame, window, cx)
            .into_any_element()
    }

    /// The third column.
    pub(super) fn render_info_column(
        &self,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let width = self.info_column_width(window);
        if width <= 0. || self.info.side.pages.is_empty() {
            return None;
        }
        let p = self.palette();
        let border = 1.;
        let frame = div()
            .id("info-column")
            .relative()
            .w(gpui::px(width - border))
            .h(gpui::px(height))
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c(p.box_bg));
        Some(
            div()
                .flex_none()
                .w(gpui::px(width))
                .h_full()
                .border_l_1()
                .border_color(c(p.shadow_fg))
                .child(self.info_pages(
                    Place::Side,
                    false,
                    (width - border, height),
                    frame,
                    window,
                    cx,
                ))
                .into_any_element(),
        )
    }

    /// The page on top, or two of them sliding.
    fn info_pages(
        &self,
        place: Place,
        section: bool,
        (width, max_h): (f32, f32),
        frame: gpui::Stateful<gpui::Div>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let stack = self.info.stack(place);
        let Some(entry) = stack.pages.last() else {
            return frame;
        };
        let size = (width, max_h);
        let Some(slide) = &stack.slide else {
            return frame.children(self.info_page(place, section, entry, true, size, window, cx));
        };
        let t = anim::ease_out_circ(
            (slide.start.elapsed().as_secs_f32() * 1000. / PAGE_SLIDE_MS).min(1.),
        );
        let fill = section || place == Place::Side;
        let of = |e: &Entry, other: f32| match e.height.get() {
            h if h > 0. => h.min(max_h),
            _ => other,
        };
        let was = of(&slide.leaving, max_h);
        let now = of(entry, was);
        let h = if fill { max_h } else { anim::mix(was, now, t) };
        // The one on top comes over, the other goes a part of the way.
        let (over, under, shift) = if slide.forward {
            (entry, &slide.leaving, 1. - t)
        } else {
            (&slide.leaving, entry, t)
        };
        let mut page = |e: &Entry, x: f32| {
            div()
                .absolute()
                .top_0()
                .left(gpui::px(x.round()))
                .w(gpui::px(width))
                .h(gpui::px(h))
                .flex()
                .flex_col()
                .overflow_hidden()
                .bg(c(self.palette().box_bg))
                .children(self.info_page(place, section, e, false, size, window, cx))
        };
        let below = page(under, -(1. - shift) * width * 0.3);
        let above = page(over, shift * width);
        frame.child(
            div()
                .relative()
                .flex_none()
                .w(gpui::px(width))
                .h(gpui::px(h))
                .child(below)
                .child(above),
        )
    }

    /// One page: its scrolled content under its header.
    #[allow(clippy::too_many_arguments)]
    fn info_page(
        &self,
        place: Place,
        section: bool,
        entry: &Entry,
        live: bool,
        (width, max_h): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        entry.width.set(width);
        let heights = self.header_heights(place, entry, section);
        let (bar, full) = heights;
        let scrolled = -f32::from(entry.scroll.offset().y);
        let header_h = (full - scrolled).clamp(bar, full);
        let viewport = (scrolled, (max_h - bar).max(1.));
        let content = match &entry.page {
            InfoPage::Profile(key) => {
                self.profile_body(place, entry, *key, width, viewport, window, cx)
            }
            InfoPage::Saved(key) => self.saved_body(place, *key, width, viewport, window, cx),
            InfoPage::Media(key, kind) => {
                let id = (*key, entry.filter(*kind), entry.query.clone());
                let loaded = self.info.media.get(&id).is_some_and(|p| p.loaded);
                if kind.messages() {
                    let size = (width, viewport.1);
                    self.polls_page(place, (key.peer, *kind), loaded && live, size, window, cx)
                } else {
                    let above = self.above_media(&entry.page);
                    let list = if loaded && live {
                        self.render_media_list(
                            ListId::Profile(place),
                            *kind,
                            width,
                            (viewport.0 - above, viewport.1),
                            !entry.query.is_empty(),
                            window,
                            cx,
                        )
                    } else {
                        div().h(gpui::px((max_h - bar - above).max(1.)))
                    };
                    if above > 0. {
                        div()
                            .flex()
                            .flex_col()
                            .child(self.other_media(place, *key, width, window, cx))
                            .child(list)
                    } else {
                        list
                    }
                }
            }
            InfoPage::Members { peer, admins } => {
                self.members_page(place, entry, *peer, *admins, width, viewport, window, cx)
            }
            InfoPage::Gifts(peer) => {
                self.gifts_page(place, *peer, entry.gifts, width, viewport, window, cx)
            }
            InfoPage::Songs(peer) => {
                self.songs_page(place, *peer, width, viewport, live, window, cx)
            }
            InfoPage::PollResults(peer, id, poll) => {
                let since = entry.since;
                let of = (*peer, *id, *poll);
                self.poll_results_page(place, of, (width, viewport.1), since, window, cx)
            }
            InfoPage::Mine(key) => {
                self.my_profile_body(place, entry, *key, width, viewport, window, cx)
            }
            InfoPage::Posts(..) => self.posts_page(place, entry, width, viewport, window, cx),
            InfoPage::Common(peer) => self.chats_page(
                place,
                "chat",
                self.info.common.get(peer).map(Vec::as_slice),
                width,
                viewport.1,
                window,
                cx,
            ),
            InfoPage::Similar(peer) => {
                self.similar_page(place, *peer, width, viewport.1, window, cx)
            }
        };
        let height = entry.height.clone();
        let measure = canvas(
            move |bounds, _, _| height.set(bar + f32::from(bounds.size.height)),
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let area = match place {
            Place::Layer => Area::Settings,
            Place::Side => Area::Info,
        };
        let fill = section || place == Place::Side;
        let name = match place {
            Place::Layer => "info-scroll",
            Place::Side => "info-side-scroll",
        };
        let scroll = div()
            .id(name)
            .flex_shrink()
            .min_h(gpui::px(0.))
            .when(fill, |d| d.flex_1())
            .overflow_y_scroll()
            .track_scroll(&entry.scroll)
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex_none()
                    .pt(gpui::px(full - bar))
                    .child(content)
                    .child(measure),
            );
        let body = div()
            .id("info-body")
            .relative()
            .mt(gpui::px(bar))
            .flex_shrink()
            .min_h(gpui::px(0.))
            .when(fill, |d| d.flex_1())
            .flex()
            .flex_col()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.area_hovered(area, *hovered, cx);
            }))
            .on_scroll_wheel(cx.listener(move |this, e, _, cx| {
                this.info_wheel(place, e, heights, cx);
            }))
            .child(scroll);
        let header = self.info_header(
            place,
            section,
            entry,
            (width, header_h),
            heights,
            window,
            cx,
        );
        let mut parts = vec![body.into_any_element(), header];
        if let Some(of) = entry.posts()
            && let Some(date) =
                self.posts_date(of, width, viewport.0 - entry.list_top.get(), window)
        {
            let date = date.top(gpui::px(bar + lg(posts::DATE_TOP)));
            parts.push(date.into_any_element());
        }
        // The scrollbar is over the header's lower part.
        if live && let Some(scrollbar) = self.render_scrollbar(area, cx) {
            parts.push(
                div()
                    .absolute()
                    .right_0()
                    .top(gpui::px(bar))
                    .bottom_0()
                    .w(px(10.))
                    .child(scrollbar)
                    .into_any_element(),
            );
        }
        parts
    }

    /// The bar of the pages besides the profile: the back arrow, the title (or
    /// the search), the search button and the cross.
    fn plain_bar(
        &self,
        place: Place,
        section: bool,
        entry: &Entry,
        title: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.palette();
        let layer = place == Place::Layer && !section;
        let bar = if layer { LAYER_BAR } else { SECTION_BAR };
        let font = scale::font(if layer { 16. } else { 14. });
        let back = section || self.info_goes_back(place);
        let left = if back {
            if layer { 60. } else { 54. }
        } else {
            24.
        };
        let colors = (p.box_title_close_fg, p.box_title_close_fg_over);
        let ripple = ((4., (bar - 40.) / 2.), 40.);
        let ids = match place {
            Place::Layer => ("info-search", "info-search-cancel", "info-list-menu"),
            Place::Side => (
                "info-side-search",
                "info-side-search-cancel",
                "info-side-list-menu",
            ),
        };
        let mut right = div().absolute().top_0().right_0().flex();
        let row = entry.search.clone().filter(|_| entry.search_row);
        let middle = match &entry.search {
            Some(field) if row.is_none() => {
                right = right.child(self.icon_button(
                    ids.1,
                    Icon::InfoClose,
                    (48., bar),
                    None,
                    ripple,
                    colors,
                    window,
                    cx,
                    move |this, window, cx| this.close_info_search(place, window, cx),
                ));
                div().w_full().child(field.clone()).into_any_element()
            }
            _ => {
                if row.is_none() && self.page_searches(entry) {
                    right = right.child(self.icon_button(
                        ids.0,
                        Icon::TopBarSearch,
                        (40., bar),
                        None,
                        ((0., (bar - 40.) / 2.), 40.),
                        colors,
                        window,
                        cx,
                        move |this, window, cx| this.open_info_search(place, window, cx),
                    ));
                }
                let menu = match entry.page {
                    InfoPage::Media(_, kind) => {
                        (kind.zooms() && !self.info.list(place).rows.is_empty())
                            || kind == MediaKind::Voice
                    }
                    InfoPage::Gifts(_) => true,
                    _ => false,
                };
                if menu {
                    right = right.child(self.icon_button(
                        ids.2,
                        Icon::MenuDots,
                        (40., bar),
                        None,
                        ((0., (bar - 40.) / 2.), 40.),
                        colors,
                        window,
                        cx,
                        move |this, _, _| this.open_media_menu(place, lg(bar)),
                    ));
                }
                right = right.children(self.close_button(place, section, colors, window, cx));
                one_line(title).into_any_element()
            }
        };
        let titled = entry.search.is_none() || row.is_some();
        let search_row =
            row.map(|field| self.info_search_row(place, entry, field, bar, window, cx));
        div()
            .relative()
            .w_full()
            .h(gpui::px(
                lg(bar) + if entry.search_row { lg(SEARCH_ROW) } else { 0. },
            ))
            // Nothing is clipped by a layer's round corners.
            .when(layer, |d| d.rounded_t(px(BOX_RADIUS)))
            .bg(c(p.box_bg))
            .children(search_row)
            .children(back.then(|| self.back_button(place, section, colors, window, cx)))
            .child(
                div()
                    .absolute()
                    .left(px(left))
                    .right(px(100.))
                    .top_0()
                    .h(px(bar))
                    .flex()
                    .items_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(if titled {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(c(p.box_title_fg))
                    .child(middle),
            )
            .child(right)
            .when(place == Place::Side || section, |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .w_full()
                        .h(gpui::px(1.))
                        .bg(c(p.shadow_fg)),
                )
            })
    }

    /// `CreateSearchFieldRow`: the field with lines over and under it.
    fn info_search_row(
        &self,
        place: Place,
        entry: &Entry,
        field: Entity<TextInput>,
        bar: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let line = || {
            div()
                .absolute()
                .left_0()
                .w_full()
                .h(gpui::px(1.))
                .bg(c(p.shadow_fg))
        };
        let font = scale::font(14.);
        let focus = field.clone();
        div()
            .absolute()
            .top(px(bar))
            .left_0()
            .w_full()
            .h(px(SEARCH_ROW))
            .cursor(gpui::CursorStyle::IBeam)
            .child(line().top_0())
            .child(line().bottom_0())
            .child(
                div()
                    .absolute()
                    .left(px(SEARCH_ICON.0))
                    .top(px(SEARCH_ICON.1))
                    .child(icon(Icon::BoxSearch, p.menu_icon_fg, window)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(SEARCH_FIELD.0))
                    .top(px(SEARCH_FIELD.1))
                    .right(px(SEARCH_FIELD.2))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(p.window_fg))
                    .child(field),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, window, cx| {
                    window.focus(&gpui::Focusable::focus_handle(focus.read(cx), cx));
                }),
            )
            .when(!entry.query.is_empty(), |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(6.))
                        .top(px(2.))
                        .child(self.icon_button(
                            "info-search-clear",
                            Icon::InfoClose,
                            (42., 42.),
                            None,
                            ((3., 3.), 36.),
                            (p.menu_icon_fg, p.menu_icon_fg_over),
                            window,
                            cx,
                            move |this, window, cx| this.close_info_search(place, window, cx),
                        )),
                )
            })
            .into_any_element()
    }
}

/// The boxes of a profile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ProfileLayer {
    /// A phone number or a username bought on Fragment (`info/nft.rs`).
    Bought,
    /// What a rating is made of.
    Rating(tdr_data::tdr_storage::PeerKey),
    /// A person's public wallet.
    WalletCard(tdr_data::tdr_storage::PeerKey),
    /// The QR code of a profile.
    Qr(tdr_data::tdr_storage::PeerKey),
    /// "Do you want to block ...?" (`MainView::info.asked`).
    Block,
    /// "Are you sure you want to delete ... from your contact list?".
    DeleteContact,
}

impl MainView {
    pub(in crate::ui) fn render_profile_layer(
        &self,
        layer: ProfileLayer,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layer {
            ProfileLayer::Block => self.render_info_question(true, window, cx),
            ProfileLayer::DeleteContact => self.render_info_question(false, window, cx),
            ProfileLayer::Bought => self.render_bought(window, cx),
            ProfileLayer::Rating(peer) => self.render_rating_box(peer, window, cx),
            ProfileLayer::WalletCard(peer) => self.render_wallet_card(peer, window, cx),
            ProfileLayer::Qr(peer) => self.render_qr_box(peer, window, cx),
        }
    }
}

/// A profile's "More" menu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ProfileAct {
    /// A profile's "More" menu.
    AddContact(PeerKey),
    DeleteContact(PeerKey),
    /// Block or unblock.
    Block(PeerKey, bool),
    /// The discussion of a channel, the channel of a group.
    Linked(PeerKey),
}

impl MainView {
    pub(in crate::ui) fn profile_act(
        &mut self,
        act: ProfileAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            ProfileAct::AddContact(peer) => self.add_contact(peer),
            ProfileAct::DeleteContact(peer) => self.ask_delete_contact(peer),
            ProfileAct::Block(peer, on) => self.ask_block(peer, on, window, cx),
            ProfileAct::Linked(peer) => self.linked_from_menu(peer, window, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_folds_in_steps() {
        // `infoProfileTopBarStep1`, `...Step2` at 100 %.
        let step = |from, down| snap_target(from, down, 112., 180.);
        assert_eq!(step(0., true), Some(112.));
        assert_eq!(step(112., true), Some(180.));
        assert_eq!(step(180., true), None);
        assert_eq!(step(400., false), None);
        assert_eq!(step(180., false), Some(112.));
        assert_eq!(step(112., false), Some(0.));
        assert_eq!(step(0., false), None);
        // Without buttons there is one step.
        assert_eq!(snap_target(0., true, 128., 128.), Some(128.));
        assert_eq!(snap_target(128., false, 128., 128.), Some(0.));
    }
}
