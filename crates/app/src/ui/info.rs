//! Profiles of people, bots, groups and channels (`Info::WrapWidget`): a layer
//! over the window, a section in one column, or the third column that follows the
//! open chat. Each place has its own stack of pages.

mod body;
mod header;
mod people;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, ScrollDelta, ScrollHandle, StatefulInteractiveElement, Styled,
    Window, canvas, div, point, prelude::FluentBuilder,
};
use tdr_data::describe::PeerKind as ChatKind;
use tdr_data::profile::MembersOf;
use tdr_data::search::MediaFilter;
use tdr_data::tdr_storage::{PeerKey, PeerKind};

use super::layers::{BOX_RADIUS, Special, box_shadow};
use super::media_list::{ListId, MediaKind, MediaList, message_row};
use super::{Area, MainView, c};
use crate::anim::{self, Simple};
use crate::bridge::profile::{Answer, MemberItem, ProfileKey, ProfileView, Request};
use crate::bridge::search::FoundItem;
use crate::bridge::{Command, DialogItem};
use crate::icons::Icon;
use crate::one_line::one_line;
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
const SIDE_PREF: &str = "info_column";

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
}

impl InfoPage {
    fn key(&self) -> ProfileKey {
        match self {
            InfoPage::Profile(key) | InfoPage::Saved(key) | InfoPage::Media(key, _) => *key,
            InfoPage::Members { peer, .. } | InfoPage::Common(peer) | InfoPage::Similar(peer) => {
                ProfileKey::of(*peer)
            }
        }
    }

    /// It has a search (`Section::Media`'s kinds with texts, the members).
    fn searches(&self) -> bool {
        match self {
            InfoPage::Media(_, kind) => {
                matches!(kind, MediaKind::File | MediaKind::Link | MediaKind::Music)
            }
            InfoPage::Members { admins, .. } => !admins,
            _ => false,
        }
    }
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
    query: String,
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
            query: String::new(),
            hours_open: false,
            hours_theirs: false,
        }
    }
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
    loading: bool,
    loaded: bool,
}

#[derive(Default)]
pub(super) struct InfoUi {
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
    media: HashMap<(ProfileKey, MediaKind, String), Pages>,
    common: HashMap<PeerKey, Vec<DialogItem>>,
    similar: HashMap<PeerKey, (Vec<DialogItem>, i32)>,
    /// The profiles the data side keeps us told about.
    watched: Vec<ProfileKey>,
    /// Whom the open question is about (`LayerBox::InfoBlock`, `InfoDeleteContact`).
    pub(super) asked: Option<PeerKey>,
}

impl InfoUi {
    pub(super) fn new(demo: bool) -> Self {
        Self {
            demo,
            ..Default::default()
        }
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
    }
}

fn kind_of(filter: MediaFilter) -> MediaKind {
    match filter {
        MediaFilter::Photo => MediaKind::Photo,
        MediaFilter::Video => MediaKind::Video,
        MediaFilter::File => MediaKind::File,
        MediaFilter::Link => MediaKind::Link,
        MediaFilter::Music => MediaKind::Music,
        MediaFilter::RoundVoice => MediaKind::Voice,
        MediaFilter::Gif => MediaKind::Gif,
        MediaFilter::Poll => MediaKind::Poll,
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

    /// "My Profile" of the main menu.
    pub(super) fn show_my_profile(&mut self, cx: &mut Context<Self>) {
        match self.me_peer() {
            Some(me) => self.show_info(InfoPage::Profile(ProfileKey::of(me)), cx),
            None => self.layers.hide_all(),
        }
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
        if self
            .info
            .top(Place::Layer)
            .is_some_and(|e| e.search.is_some())
        {
            self.close_info_search(Place::Layer, window, cx);
            return true;
        }
        self.info_back(Place::Layer, window, cx)
    }

    /// The page on top asks for what it shows.
    fn page_opened(&mut self, place: Place) {
        self.use_layer_scroll();
        self.watch_profiles();
        let Some(entry) = self.info.top(place) else {
            return;
        };
        let query = entry.query.clone();
        match entry.page.clone() {
            InfoPage::Profile(_) | InfoPage::Saved(_) => {}
            InfoPage::Media(key, kind) => {
                let id = (key, kind, query);
                if !self.info.media.contains_key(&id) {
                    self.ask_media(id, false);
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
        }
    }

    fn send_profile(&self, request: Request) {
        let _ = self.commands.send(Command::Profile(request));
    }

    fn ask_media(&mut self, id: (ProfileKey, MediaKind, String), more: bool) {
        let pages = self.info.media.entry(id.clone()).or_default();
        if pages.loading {
            return;
        }
        pages.loading = true;
        let (key, kind, query) = id;
        self.send_profile(Request::Media {
            key,
            filter: filter_of(kind),
            query,
            more,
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
        for key in std::mem::take(&mut self.info.watched) {
            if !wanted.contains(&key) {
                self.send_profile(Request::Close(key));
                self.info.media.retain(|(k, _, _), _| *k != key);
                self.info
                    .people
                    .retain(|(p, of), _| *p != key.peer || *of == MembersOf::Recent);
                self.info.views.remove(&key);
            } else {
                self.info.watched.push(key);
            }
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
        for place in [Place::Layer, Place::Side] {
            let stack = self.info.stack_mut(place);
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
        let view = f32::from(entry.scroll.bounds().size.height);
        let left = f32::from(entry.scroll.max_offset().height) + f32::from(entry.scroll.offset().y);
        if view <= 0. || left > PRELOAD * view {
            return;
        }
        let query = entry.query.clone();
        match entry.page.clone() {
            InfoPage::Media(key, kind) => {
                let id = (key, kind, query);
                if (self.info.media.get(&id)).is_some_and(|p| p.next && !p.loading) {
                    self.ask_media(id, true);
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
            InfoPage::Profile(key) if key.topic.is_none() => {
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
                if self.info.watched.contains(&view.key) {
                    self.info.views.insert(view.key, *view);
                }
            }
            Answer::Media {
                key,
                filter,
                query,
                more,
                items,
                next,
            } => {
                let pages = self
                    .info
                    .media
                    .entry((key, kind_of(filter), query))
                    .or_default();
                if !more {
                    pages.items.clear();
                }
                pages.items.extend(items);
                pages.next = next;
                pages.loading = false;
                pages.loaded = true;
                for place in [Place::Layer, Place::Side] {
                    self.media_rows(place);
                }
            }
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
            Answer::Similar { peer, list, total } => {
                list.iter().for_each(|c| self.know_chat(c));
                self.info.similar.insert(peer, (list, total));
            }
        }
        cx.notify();
    }

    fn know_chat(&mut self, chat: &DialogItem) {
        if self.chat_item(chat.peer).is_none() {
            self.extra_chats.insert(chat.peer, chat.clone());
        }
    }

    /// The rows of the media page on top.
    fn media_rows(&mut self, place: Place) {
        let Some(entry) = self.info.top(place) else {
            return;
        };
        let InfoPage::Media(key, kind) = entry.page else {
            return;
        };
        let rows = self
            .info
            .media
            .get(&(key, kind, entry.query.clone()))
            .map(|pages| {
                let row = |i: &FoundItem| {
                    let name = match &i.sender {
                        Some(sender) => sender.name.clone(),
                        None => i.from.clone(),
                    };
                    message_row(kind, i.chat.item.peer, &i.message, name)
                };
                pages.items.iter().filter_map(row).collect()
            })
            .unwrap_or_default();
        self.info.list_mut(place).set_rows(rows);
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
        if let Some(entry) = self.info.stack_mut(place).pages.last_mut() {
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
        let cover = matches!(entry.page, InfoPage::Profile(_));
        let bar = lg(if !cover && (section || place == Place::Side) {
            SECTION_BAR
        } else {
            LAYER_BAR
        });
        let full = match &entry.page {
            InfoPage::Profile(key) => {
                if key.topic.is_none() && self.has_actions(place, *key) {
                    lg(COVER_MAX)
                } else {
                    lg(COVER_NO_ACTIONS)
                }
            }
            _ => bar,
        };
        (bar, full)
    }

    /// Our own chat.
    fn me_peer(&self) -> Option<PeerKey> {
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
        let heights = self.header_heights(place, entry, section);
        let (bar, full) = heights;
        let scrolled = -f32::from(entry.scroll.offset().y);
        let header_h = (full - scrolled).clamp(bar, full);
        let viewport = (scrolled, (max_h - bar).max(1.));
        let content = match &entry.page {
            InfoPage::Profile(key) => {
                self.profile_body(place, entry, *key, width, viewport, window, cx)
            }
            InfoPage::Saved(key) => self.saved_body(place, *key, width, window, cx),
            InfoPage::Media(key, kind) => {
                let id = (*key, *kind, entry.query.clone());
                let loaded = self.info.media.get(&id).is_some_and(|p| p.loaded);
                if loaded && live {
                    self.render_media_list(
                        ListId::Profile(place),
                        *kind,
                        width,
                        viewport,
                        !entry.query.is_empty(),
                        window,
                        cx,
                    )
                } else {
                    div().h(gpui::px((max_h - bar).max(1.)))
                }
            }
            InfoPage::Members { peer, admins } => {
                self.members_page(place, entry, *peer, *admins, width, viewport, window, cx)
            }
            InfoPage::Common(peer) => self.chats_page(
                place,
                self.info.common.get(peer).map(Vec::as_slice),
                width,
                viewport.1,
                window,
                cx,
            ),
            InfoPage::Similar(peer) => self.chats_page(
                place,
                self.info.similar.get(peer).map(|s| s.0.as_slice()),
                width,
                viewport.1,
                window,
                cx,
            ),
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
        let back = section || self.info.stack(place).pages.len() > 1;
        let left = if back {
            if layer { 60. } else { 54. }
        } else {
            24.
        };
        let colors = (p.box_title_close_fg, p.box_title_close_fg_over);
        let ripple = ((4., (bar - 40.) / 2.), 40.);
        let ids = match place {
            Place::Layer => ("info-search", "info-search-cancel"),
            Place::Side => ("info-side-search", "info-side-search-cancel"),
        };
        let mut right = div().absolute().top_0().right_0().flex();
        let middle = match &entry.search {
            Some(field) => {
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
            None => {
                if entry.page.searches() {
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
                right = right.children(self.close_button(place, section, colors, window, cx));
                one_line(title).into_any_element()
            }
        };
        div()
            .relative()
            .w_full()
            .h(px(bar))
            .bg(c(p.box_bg))
            .children(back.then(|| self.back_button(place, section, colors, window, cx)))
            .child(
                div()
                    .absolute()
                    .left(px(left))
                    .right(px(100.))
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(if entry.search.is_some() {
                        FontWeight::NORMAL
                    } else {
                        FontWeight::SEMIBOLD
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
