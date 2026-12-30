//! The search on the data side: the lists of the empty search
//! (`Dialogs::Suggestions`), chats matched by name, and the server's answers
//! made ready to draw. Requests run in tasks that send their answer back as a
//! command ([`Request::Got`]), so the data loop never waits for them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tdr_api::Client;
use tdr_data::search::{self, Cursor, FoundMessages, FoundPeers, PeerScope, PostsFlood, Scope};
use tdr_data::tdr_storage::{DialogRow, DialogView, MessageRow, PeerKey, PeerKind, PeerRow};
use tdr_data::{Sync, describe};
use tokio::sync::mpsc;
use tracing::{debug, error};

use super::{
    ALL_DIALOGS, ChatKind, Command, Context, DialogItem, LastLine, MessageItem, PeerBadge, Update,
};

/// `Data::RecentPeers`' `kLimit`.
const RECENT_LIMIT: usize = 48;
/// `TopPeers`' `kRequestTimeLimit`; statuses of recent people are asked for
/// again after a minute.
const TOP_AGAIN: Duration = Duration::from_secs(10);
const STATUSES_AGAIN: Duration = Duration::from_secs(60);

const RECENT_KEY: &str = "search_recent";
const TOP_KEY: &str = "search_top";
const APPS_KEY: &str = "search_apps";
const CONTACTS_KEY: &str = "search_contacts";

/// What the window asks for.
#[derive(Debug, Clone)]
pub enum Request {
    /// The search opened: [`Answer::Suggest`] from the cache, then again as
    /// the server's lists come.
    Open,
    /// Chats, channels or apps by a query: [`Answer::Peers`] with what is
    /// known at once, then with the server's.
    /// `server`: ask it too (typing asks only what is here).
    Peers {
        query: String,
        scope: PeerScope,
        server: bool,
    },
    /// Messages: the first page, or the one after the last sent.
    Messages {
        query: String,
        scope: Scope,
        more: bool,
    },
    /// The calendar's pictures from `since` to `till`.
    Days {
        peer: PeerKey,
        /// Only this media (a profile's list), else photos and videos.
        filter: Option<search::MediaFilter>,
        since: i32,
        till: i32,
    },
    /// How many global posts searches are left; a search that costs nothing
    /// (`free`: allowed to) starts at once.
    PostsState {
        query: String,
        free: bool,
    },
    /// A group's members by a query, for "Show messages from".
    Members {
        peer: PeerKey,
        query: String,
    },
    /// The first message since a day (the calendar over the chat).
    Date {
        peer: PeerKey,
        topic: Option<i32>,
        /// When the day starts.
        date: i32,
    },
    /// More of "Grossing apps".
    MorePopular,
    /// A chat was opened from the search (`RecentPeers::bump`).
    Bump(PeerKey),
    RemoveRecent(PeerKey),
    ClearRecent,
    /// "Remove from Recent" of a frequent contact, or of a used app.
    RemoveTop {
        peer: PeerKey,
        app: bool,
    },
    /// "Remove all & Disable" of the frequent contacts.
    DisableTop,
    /// A joined channel's row is shown and its subscribers aren't known.
    Count(PeerKey),
    /// Loads the next part of the chat list (the loop's own): all of it after
    /// the start, as tdesktop does.
    LoadChats,
    /// A task's answer (the loop's own).
    Got(Arc<Got>),
}

#[derive(Debug)]
pub enum Got {
    /// A page of the chat list (`None`: the request failed).
    Chats {
        folder: i32,
        request: Box<tdr_data::tdr_tl::functions::messages::GetDialogs>,
        page: Option<tdr_data::tdr_tl::enums::messages::Dialogs>,
    },
    /// The frequent contacts or used apps (`None`: turned off).
    Top {
        apps: bool,
        list: Option<(Vec<PeerKey>, Vec<PeerRow>)>,
    },
    Recommended(Vec<PeerRow>),
    Popular(Vec<PeerRow>, String),
    Contacts(Vec<PeerRow>),
    Statuses(Vec<PeerRow>),
    /// A channel's full info (`None`: the request failed).
    Full(PeerKey, Option<tdr_data::ChatFull>),
    Peers {
        query: String,
        scope: PeerScope,
        found: FoundPeers,
    },
    Messages {
        query: String,
        scope: Scope,
        more: bool,
        /// `None`: the request failed.
        found: Option<FoundMessages>,
    },
    PostsState {
        query: String,
        free: bool,
        flood: Option<PostsFlood>,
    },
    Days {
        peer: PeerKey,
        days: Vec<search::DayPicture>,
    },
    Members {
        peer: PeerKey,
        query: String,
        rows: Vec<PeerRow>,
    },
    Date {
        peer: PeerKey,
        topic: Option<i32>,
        id: Option<i32>,
    },
}

/// A chat, person or app in the search.
#[derive(Debug, Clone)]
pub struct SearchPeer {
    pub item: DialogItem,
    pub username: Option<String>,
    /// A bot's monthly users.
    pub active_users: Option<i32>,
    /// It has a row in the chat list (or the archive).
    pub listed: bool,
    pub archived: bool,
    /// New messages, or marked as unread.
    pub unread: bool,
    /// A person in the contacts.
    pub contact: bool,
}

/// A message in the search: its chat's row with it as the last message.
#[derive(Debug, Clone)]
pub struct FoundItem {
    pub chat: SearchPeer,
    pub message: Arc<MessageItem>,
    /// In one chat's search: the row with its sender in the chat's place
    /// (`HistoryItem::displayFrom`).
    pub sender: Option<Box<DialogItem>>,
    /// Whose it is, for voice messages: "Sender" and "Sender → Chat".
    pub from: String,
}

/// The lists of the empty search.
#[derive(Debug, Clone, Default)]
pub struct Suggest {
    pub top: Vec<SearchPeer>,
    pub recent: Vec<SearchPeer>,
    /// The channels we are in, the last written to first.
    pub channels: Vec<SearchPeer>,
    pub recommended: Vec<SearchPeer>,
    pub apps: Vec<SearchPeer>,
    pub popular: Vec<SearchPeer>,
    /// More of `popular` can be asked for.
    pub popular_more: bool,
}

#[derive(Debug, Clone)]
pub enum Answer {
    /// The recent chats are gone: lists sent before still had them.
    RecentCleared,
    Suggest(Box<Suggest>),
    /// How many subscribers a joined channel has.
    Count {
        peer: PeerKey,
        status: String,
    },
    Peers {
        query: String,
        scope: PeerScope,
        /// Our chats, those the server found among them included.
        mine: Vec<SearchPeer>,
        global: Vec<SearchPeer>,
        /// The server has answered.
        done: bool,
    },
    Messages {
        query: String,
        scope: Scope,
        more: bool,
        items: Vec<FoundItem>,
        total: i32,
        /// There is a next page.
        next: bool,
    },
    /// The global posts search's state (`None`: it could not be asked).
    /// `searching`: the messages follow.
    PostsState {
        query: String,
        flood: Option<PostsFlood>,
        searching: bool,
    },
    /// Days of the calendar with their pictures, the newest first.
    Days {
        peer: PeerKey,
        days: Vec<search::DayPicture>,
    },
    Members {
        peer: PeerKey,
        query: String,
        list: Vec<DialogItem>,
    },
    /// The day's message (`None`: there is nothing since).
    Date {
        peer: PeerKey,
        topic: Option<i32>,
        id: Option<i32>,
    },
}

/// The chats by name, as they stood at `made`.
struct Index {
    made: Instant,
    views: HashMap<PeerKey, DialogView>,
    /// Main list, archive, then contacts without a chat.
    order: Vec<(PeerKey, Vec<String>)>,
}

/// The search's state in the data loop.
#[derive(Default)]
pub struct State {
    recommended: Vec<PeerKey>,
    popular: Vec<PeerKey>,
    popular_next: String,
    popular_asked: bool,
    contacts_asked: bool,
    recommended_asked: bool,
    top_asked: Option<Instant>,
    statuses_asked: Option<Instant>,
    loading_chats: bool,
    /// Channels whose full info is asked for, one by one.
    counts: VecDeque<PeerKey>,
    index: Option<Index>,
    cursors: HashMap<(String, Scope), Option<Cursor>>,
    asking: HashSet<(String, Scope)>,
    /// How many messages a supergroup's search found, before the search went
    /// on to the group it was made from.
    before_old: HashMap<(String, Scope), i32>,
    /// The first pages of the media tabs without a query: asked for when the
    /// search opens, so that a tab has its list at once.
    first: HashMap<Scope, First>,
}

/// A media tab's first page.
#[derive(Default)]
struct First {
    asked: Option<Instant>,
    answer: Option<(Vec<FoundItem>, i32)>,
    next: Option<Cursor>,
}

/// The first pages are asked for again when the search opens after this.
const FIRST_AGAIN: Duration = Duration::from_secs(20);

fn write_keys(keys: &[PeerKey]) -> String {
    let one = |k: &PeerKey| {
        let kind = match k.kind {
            PeerKind::User => 'u',
            PeerKind::Chat => 'g',
            PeerKind::Channel => 'c',
        };
        format!("{kind}{}", k.id)
    };
    keys.iter().map(one).collect::<Vec<_>>().join(" ")
}

fn read_keys(text: &str) -> Vec<PeerKey> {
    text.split(' ')
        .filter_map(|part| {
            let id = part.get(1..)?.parse().ok()?;
            Some(match part.as_bytes()[0] {
                b'u' => PeerKey::user(id),
                b'g' => PeerKey::chat(id),
                b'c' => PeerKey::channel(id),
                _ => return None,
            })
        })
        .collect()
}

fn load_keys(sync: &Sync, key: &str) -> Vec<PeerKey> {
    sync.store()
        .meta(key)
        .ok()
        .flatten()
        .and_then(|b| String::from_utf8(b).ok())
        .map(|t| read_keys(&t))
        .unwrap_or_default()
}

/// `RecentPeers::bump`: the chat goes to the top.
fn bump(list: &mut Vec<PeerKey>, peer: PeerKey) {
    list.retain(|p| *p != peer);
    list.insert(0, peer);
    list.truncate(RECENT_LIMIT);
}

/// A row for a chat that is not in the list.
fn bare_view(peer: PeerRow) -> DialogView {
    DialogView {
        dialog: DialogRow {
            peer: peer.key,
            top_message: 0,
            top_date: 0,
            pinned: false,
            folder_id: 0,
            unread_count: 0,
            pts: None,
            read_inbox_max_id: 0,
            read_outbox_max_id: 0,
            mute_until: None,
            unread_mentions: 0,
            unread_mark: false,
            unread_reactions: 0,
        },
        peer: Some(peer),
        top: None,
        draft: None,
    }
}

impl State {
    fn index<'a>(&'a mut self, sync: &Sync) -> anyhow::Result<&'a Index> {
        /// Names and new chats may have changed since.
        const FRESH: Duration = Duration::from_secs(20);
        if self.index.as_ref().is_none_or(|i| i.made.elapsed() > FRESH) {
            let store = sync.store();
            let me = store.meta_i64("self_id")?.unwrap_or(0);
            let words = |p: &PeerRow| {
                let extra: &[&str] = if p.key == PeerKey::user(me) {
                    &["Saved messages"]
                } else if p.key == PeerKey::user(super::REPLIES_ID) {
                    &["Replies"]
                } else {
                    &[]
                };
                search::name_words(&p.name, p.username.as_deref(), extra)
            };
            let mut views = HashMap::new();
            let mut order = Vec::new();
            for folder in [0, tdr_data::ARCHIVE_FOLDER] {
                for d in store.dialogs(folder, ALL_DIALOGS)? {
                    let Some(p) = d.peer.as_ref().filter(|_| super::in_chat_list(&d)) else {
                        continue;
                    };
                    order.push((p.key, words(p)));
                    views.insert(p.key, d);
                }
            }
            // Contacts come by name (`contactsNoChatsList`, sorted by it).
            let mut contacts: Vec<PeerRow> = load_keys(sync, CONTACTS_KEY)
                .into_iter()
                .filter(|k| !views.contains_key(k))
                .filter_map(|k| store.peer(k).ok().flatten())
                .collect();
            contacts.sort_by_key(|p| p.name.to_lowercase());
            order.extend(contacts.iter().map(|p| (p.key, words(p))));
            self.index = Some(Index {
                made: Instant::now(),
                views,
                order,
            });
        }
        Ok(self.index.as_ref().expect("made above"))
    }

    /// Chats changed (moved to the archive, read, ...).
    pub fn changed(
        &mut self,
        sync: &Sync,
        tx: &mpsc::UnboundedSender<Update>,
    ) -> anyhow::Result<()> {
        self.index = None;
        self.send_suggest(sync, tx)
    }

    fn peers(&mut self, sync: &Sync, keys: &[PeerKey]) -> anyhow::Result<Vec<SearchPeer>> {
        let ctx = Context::load(sync.store());
        let index = self.index(sync)?;
        Ok(keys
            .iter()
            .filter_map(|&key| search_peer(sync, index, &ctx, key))
            .collect())
    }

    /// The empty search's lists as they are known now.
    fn send_suggest(
        &mut self,
        sync: &Sync,
        tx: &mpsc::UnboundedSender<Update>,
    ) -> anyhow::Result<()> {
        let index = self.index(sync)?;
        let mut channels: Vec<(i32, PeerKey)> = index
            .views
            .values()
            .filter(|d| {
                d.peer
                    .as_ref()
                    .is_some_and(|p| describe::peer_info(p).kind == ChatKind::Channel)
            })
            .map(|d| (d.dialog.top_date, d.dialog.peer))
            .collect();
        channels.sort_by_key(|&(date, peer)| (std::cmp::Reverse(date), peer.id));
        let channels: Vec<PeerKey> = channels.into_iter().map(|(_, p)| p).collect();
        let joined: HashSet<PeerKey> = channels.iter().copied().collect();
        let apps = load_keys(sync, APPS_KEY);
        let recommended: Vec<PeerKey> = self
            .recommended
            .iter()
            .filter(|p| !joined.contains(p))
            .copied()
            .collect();
        let popular: Vec<PeerKey> = self
            .popular
            .iter()
            .filter(|p| !apps.contains(p))
            .copied()
            .collect();
        let suggest = Suggest {
            top: self.peers(sync, &load_keys(sync, TOP_KEY))?,
            recent: self.peers(sync, &load_keys(sync, RECENT_KEY))?,
            channels: self.peers(sync, &channels)?,
            recommended: self.peers(sync, &recommended)?,
            apps: self.peers(sync, &apps)?,
            popular: self.peers(sync, &popular)?,
            popular_more: !self.popular_next.is_empty(),
        };
        let _ = tx.send(Update::Search(Answer::Suggest(Box::new(suggest))));
        Ok(())
    }

    /// `InnerWidget::applySearchState` and `peerSearchReceived`: our chats by
    /// name, then those the server says are ours; the others under "Global
    /// search results".
    fn answer_peers(
        &mut self,
        sync: &Sync,
        query: String,
        scope: PeerScope,
        found: Option<&FoundPeers>,
    ) -> anyhow::Result<Answer> {
        let ctx = Context::load(sync.store());
        let words = search::prepare_words(&query);
        let used = load_keys(sync, APPS_KEY);
        let index = self.index(sync)?;
        let fits = |key: PeerKey| {
            let kind = sync
                .store()
                .peer(key)
                .ok()
                .flatten()
                .map(|p| describe::peer_info(&p))
                .unwrap_or_default();
            match scope {
                PeerScope::All => true,
                PeerScope::Channels => kind.kind == ChatKind::Channel,
                PeerScope::Bots => kind.main_app,
            }
        };
        let mut mine: Vec<PeerKey> = match scope {
            // Only the apps used, not every bot chat.
            PeerScope::Bots => used
                .iter()
                .filter_map(|&k| sync.store().peer(k).ok().flatten())
                .filter(|p| {
                    let names = search::name_words(&p.name, p.username.as_deref(), &[]);
                    search::matches(&names, &words)
                })
                .map(|p| p.key)
                .collect(),
            _ => index
                .order
                .iter()
                .filter(|(_, names)| search::matches(names, &words))
                .map(|(key, _)| *key)
                .filter(|&key| fits(key))
                .collect(),
        };
        let mut global = Vec::new();
        if let Some(found) = found {
            for &key in &found.mine {
                if !mine.contains(&key) && fits(key) {
                    mine.push(key);
                }
            }
            for &key in &found.global {
                let ours = mine.contains(&key)
                    || (scope != PeerScope::Bots && index.views.contains_key(&key));
                if !ours && fits(key) {
                    global.push(key);
                }
            }
        }
        let rows = |keys: Vec<PeerKey>| {
            keys.into_iter()
                .filter_map(|key| search_peer(sync, index, &ctx, key))
                .collect()
        };
        Ok(Answer::Peers {
            query,
            scope,
            mine: rows(mine),
            global: rows(global),
            done: found.is_some(),
        })
    }

    pub(super) fn found_items(
        &mut self,
        sync: &Sync,
        rows: &[MessageRow],
        query: &str,
        in_chat: bool,
    ) -> anyhow::Result<Vec<FoundItem>> {
        let store = sync.store();
        let ctx = Context::load(store);
        let index = self.index(sync)?;
        Ok(rows
            .iter()
            .filter_map(|m| {
                let mut chat = search_peer(sync, index, &ctx, m.peer)?;
                let mut view = match index.views.get(&m.peer) {
                    Some(d) => d.clone(),
                    None => bare_view(store.peer(m.peer).ok().flatten()?),
                };
                view.top = Some(m.clone());
                view.draft = None;
                chat.item = super::dialog_item(store, &view, &ctx);
                // `RowPainter::Paint(FakeRow)`: no counters, no pin.
                chat.item.unread = 0;
                chat.item.unread_reactions = 0;
                chat.item.pinned = false;
                // `!context.search`: no badge after the name either.
                chat.item.badge = PeerBadge::None;
                let mut sender = in_chat
                    .then(|| sender_row(sync, index, &ctx, m, &chat.item))
                    .flatten();
                let row = sender.as_mut().unwrap_or(&mut chat.item);
                if !search::is_tag(query) {
                    mark_line(&mut row.last, query);
                }
                let message = super::message_items(store, m.peer, std::slice::from_ref(m)).pop()?;
                Some(FoundItem {
                    from: voice_title(sync, &ctx, m, &chat.item),
                    chat,
                    sender: sender.map(Box::new),
                    message: Arc::new(message),
                })
            })
            .collect())
    }
}

/// A found message's row in one chat's search: whose it is, by
/// `HistoryItem::displayFrom` (in Saved Messages the original sender), without
/// the sender in its line (`hideSender`).
fn sender_row(
    sync: &Sync,
    index: &Index,
    ctx: &Context,
    m: &MessageRow,
    chat: &DialogItem,
) -> Option<DialogItem> {
    let store = sync.store();
    let me = PeerKey::user(ctx.self_id);
    if chat.kind == ChatKind::Channel {
        return None;
    }
    let forward = (chat.is_saved || chat.is_replies)
        .then(|| describe::message_info(m).forward)
        .flatten();
    let mut row = chat.clone();
    row.is_saved = false;
    plain_sender(&mut row);
    row.is_replies = false;
    row.verification = None;
    row.rights.forum = false;
    row.last.prefix = None;
    let hidden = forward
        .as_ref()
        .filter(|f| f.from.is_none())
        .and_then(|f| f.from_name.clone());
    if let Some(name) = hidden {
        let author = super::hidden_author(&name);
        (row.name, row.initials) = (name, author.initials);
        (row.color, row.photo) = (author.color, None);
        row.kind = ChatKind::User;
        return Some(row);
    }
    let from = match (forward.and_then(|f| f.from), m.from, m.out) {
        (Some(from), ..) | (None, Some(from), _) => from,
        (None, None, true) => me,
        (None, None, false) => m.peer,
    };
    if from == me {
        // Not "Saved Messages": the account's own name and photo.
        let peer = store.peer(me).ok().flatten()?;
        let info = describe::peer_info(&peer);
        row.initials = super::initials_of(&peer.name, &info);
        row.color = info.color.unwrap_or_else(|| super::color_index(me.id));
        row.photo = info.photo;
        row.name = peer.name;
        row.kind = ChatKind::User;
    } else {
        let peer = search_peer(sync, index, ctx, from)?.item;
        (row.name, row.initials) = (peer.name, peer.initials);
        (row.color, row.photo, row.kind) = (peer.color, peer.photo, peer.kind);
        (row.badge, row.verification) = (peer.badge, peer.verification);
    }
    row.peer = from;
    Some(row)
}

/// Nothing of the chat stays on its sender's row: counters, status, badge.
fn plain_sender(row: &mut DialogItem) {
    row.badge = Default::default();
    row.lastseen = None;
    row.unread = 0;
    row.unread_reactions = 0;
    row.pinned = false;
    row.muted = false;
    row.draft = None;
}

/// The query's words marked in a found message's line, which starts a little
/// before the first of them (`MessageView::prepare` with the search text): the
/// sender, the icon and the media's name are cut away with the text. Before
/// pictures and the forward arrow the sender stands on its own.
fn mark_line(line: &mut LastLine, query: &str) {
    const BEFORE: usize = 15;
    const DOTS: &str = "\u{2026}";
    let sender = (line.prefix.as_ref())
        .filter(|_| line.images.is_empty() && !line.forwarded)
        .map(|name| format!("{name}:"));
    let mut full = String::new();
    // What is in the service color anyway.
    let mut marks: Vec<Range<usize>> = Vec::new();
    if let Some(sender) = &sender {
        full.push_str(sender);
        marks.push(0..full.len());
        full.push(' ');
    }
    // An icon is one character of tdesktop's line.
    let icon = (line.type_icon.is_some() || line.unread_dot).then_some(full.len());
    if let Some(accent) = &line.accent {
        let start = full.len();
        full.push_str(accent);
        marks.push(start..start + line.accent_colored());
        if !line.text.is_empty() {
            full.push(' ');
        }
    }
    let text_at = full.len();
    full.push_str(&line.text);

    let found = search::highlights(&full, query);
    let Some(first) = found.first().map(|r| r.start) else {
        return;
    };
    let place = |at: usize| {
        let units: usize = full[..at].chars().map(char::len_utf16).sum();
        units + usize::from(icon.is_some_and(|i| i < at))
    };
    let from = place(first).saturating_sub(BEFORE);
    if from == 0 {
        line.marks = found
            .iter()
            .filter(|r| r.start >= text_at)
            .map(|r| r.start - text_at..r.end - text_at)
            .collect();
        return;
    }
    let cut = (full.char_indices())
        .map(|(i, _)| i)
        .find(|&i| place(i) + usize::from(icon == Some(i)) >= from)
        .unwrap_or(first);
    let shift = |r: &Range<usize>| {
        let place = |i: usize| i.saturating_sub(cut) + DOTS.len();
        (r.end > cut).then(|| place(r.start)..place(r.end))
    };
    let in_full = |r: &Range<usize>| r.start + text_at..r.end + text_at;
    marks.extend(found);
    marks.sort_by_key(|r| r.start);
    line.marks = Vec::new();
    for r in marks.iter().filter_map(shift) {
        match line.marks.last_mut() {
            Some(last) if r.start < last.end => last.end = last.end.max(r.end),
            _ => line.marks.push(r),
        }
    }
    line.spoilers = (line.spoilers.iter())
        .filter_map(|r| shift(&in_full(r)))
        .collect();
    // A custom emoji cut in half is left out.
    line.custom = (line.custom.iter())
        .map(|(r, id)| (in_full(r), *id))
        .filter(|(r, _)| r.start >= cut)
        .filter_map(|(r, id)| Some((shift(&r)?, id)))
        .collect();
    line.formats = (line.formats.iter())
        .filter_map(|(r, f)| Some((shift(&in_full(r))?, *f)))
        .collect();
    line.text = format!("{DOTS}{}", &full[cut..]);
    line.accent = None;
    line.type_icon = None;
    line.unread_dot = false;
    if sender.is_some() {
        line.prefix = None;
    }
}

/// `Overview::Layout::SearchTitle`: a private chat's voice message is named by
/// its sender, a group's by the sender's first name and the group.
fn voice_title(sync: &Sync, ctx: &Context, m: &MessageRow, chat: &DialogItem) -> String {
    let store = sync.store();
    let me = PeerKey::user(ctx.self_id);
    let from = match (m.from, m.out) {
        (_, true) => me,
        (Some(from), _) => from,
        (None, _) => m.peer,
    };
    if m.peer.kind == PeerKind::User {
        if m.peer == me {
            // Saved from someone: by them.
            let forward = describe::message_info(m).forward;
            let saved = forward
                .and_then(|f| f.original)
                .map_or(me, |(peer, _)| peer);
            return super::peer_name(store, saved);
        }
        return super::peer_name(store, from);
    }
    if from.kind != PeerKind::User {
        return chat.name.clone();
    }
    let row = store.peer(from).ok().flatten();
    let first = row
        .as_ref()
        .and_then(|r| describe::peer_info(r).first_name)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| super::peer_name(store, from));
    format!("{first} \u{2192} {}", chat.name)
}

fn search_peer(sync: &Sync, index: &Index, ctx: &Context, key: PeerKey) -> Option<SearchPeer> {
    let store = sync.store();
    let listed = index.views.get(&key);
    let view = match listed {
        Some(d) => d.clone(),
        None => bare_view(store.peer(key).ok().flatten()?),
    };
    let info = view.peer.as_ref().map(describe::peer_info)?;
    Some(SearchPeer {
        username: view.peer.as_ref().and_then(|p| p.username.clone()),
        active_users: info.active_users,
        listed: listed.is_some(),
        archived: listed.is_some_and(|d| d.dialog.folder_id != 0),
        unread: view.dialog.unread_count > 0 || view.dialog.unread_mark,
        contact: info.contact,
        item: super::dialog_item(store, &view, ctx),
    })
}

/// A request's task: its answer goes back to the loop.
fn spawn(
    commands: &mpsc::UnboundedSender<Command>,
    job: impl std::future::Future<Output = Option<Got>> + Send + 'static,
) {
    let commands = commands.clone();
    tokio::spawn(async move {
        if let Some(got) = job.await {
            let _ = commands.send(Command::Search(Request::Got(Arc::new(got))));
        }
    });
}

fn or_log<T>(what: &'static str, result: tdr_data::Result<T>) -> Option<T> {
    result.map_err(|e| debug!("search {what}: {e}")).ok()
}

/// A search command in the data loop.
pub async fn handle(
    request: Request,
    sync: &mut Sync,
    state: &mut State,
    commands: &mpsc::UnboundedSender<Command>,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<()> {
    let client: Client = sync.client().clone();
    match request {
        Request::Open => {
            state.index = None;
            state.send_suggest(sync, tx)?;
            ask_suggestions(sync, state, commands);
            ask_first_pages(&client, state, commands);
            let _ = commands.send(Command::Search(Request::LoadChats));
        }
        Request::Count(peer) => {
            state.counts.push_back(peer);
            if state.counts.len() == 1 {
                ask_count(sync, state, commands);
            }
        }
        Request::LoadChats => {
            // In a task: a long list must not hold up the loop.
            if state.loading_chats {
                return Ok(());
            }
            if let Some((folder, request)) = sync.next_page_request() {
                state.loading_chats = true;
                spawn(commands, async move {
                    let page = client.invoke(&request).await.map_err(Into::into);
                    Some(Got::Chats {
                        folder,
                        request: Box::new(request),
                        page: or_log("chats", page),
                    })
                });
            }
        }
        Request::Peers {
            query,
            scope,
            server,
        } => {
            let answer = state.answer_peers(sync, query.clone(), scope, None)?;
            let asked = search::peer_query(&query);
            let skip = asked.trim().is_empty() || search::is_tag(&query);
            let answer = match answer {
                Answer::Peers {
                    query,
                    scope,
                    mine,
                    global,
                    ..
                } => Answer::Peers {
                    query,
                    scope,
                    mine,
                    global,
                    done: skip && server,
                },
                other => other,
            };
            let _ = tx.send(Update::Search(answer));
            if !skip && server {
                spawn(commands, async move {
                    let found = or_log("people", search::peers(&client, &asked, scope).await)
                        .unwrap_or_default();
                    Some(Got::Peers {
                        query,
                        scope,
                        found,
                    })
                });
            }
        }
        Request::Messages { query, scope, more } => {
            let key = (query.clone(), scope.clone());
            // The list asked for when the search opened.
            if !more
                && query.is_empty()
                && let Some(first) = state.first.get(&scope)
            {
                if let Some((items, total)) = &first.answer {
                    let _ = tx.send(Update::Search(Answer::Messages {
                        query,
                        scope,
                        more,
                        items: items.clone(),
                        total: *total,
                        next: first.next.is_some(),
                    }));
                    state.cursors.insert(key, first.next.clone());
                    return Ok(());
                }
                if state.asking.contains(&key) {
                    // On its way.
                    return Ok(());
                }
            }
            let after = if more {
                match state.cursors.get(&key) {
                    Some(Some(c)) => Some(c.clone()),
                    // Nothing more, or never asked.
                    _ => return Ok(()),
                }
            } else {
                None
            };
            if !state.asking.insert(key) {
                return Ok(());
            }
            if scope == Scope::Posts {
                spawn(commands, async move {
                    let asked = search::posts(&client, &query, after).await;
                    let flood = asked
                        .as_ref()
                        .is_err_and(|e| super::flood_seconds(e).is_some());
                    if flood && !more {
                        // No free search after all: how many are left?
                        let flood = search::posts_flood(&client, &query).await;
                        return Some(Got::PostsState {
                            query,
                            free: false,
                            flood: or_log("posts state", flood),
                        });
                    }
                    Some(Got::Messages {
                        query,
                        scope,
                        more,
                        found: or_log("posts", asked),
                    })
                });
                return Ok(());
            }
            if let Scope::InChat {
                peer,
                topic,
                from,
                tags,
            } = scope.clone()
            {
                // The cursor of the old group (`migrateFrom`) names it.
                let peer = after.as_ref().map_or(peer, |c| c.peer);
                let input = sync.input_peer(peer);
                let from = from.map(|f| sync.input_peer(f));
                let offset = after.map_or(0, |c| c.id);
                spawn(commands, async move {
                    let found = match (input, from) {
                        (Some(input), from) if from != Some(None) => {
                            let from = from.flatten();
                            let asked =
                                search::in_chat(&client, input, from, topic, &tags, &query, offset)
                                    .await;
                            or_log("chat", asked)
                        }
                        _ => None,
                    };
                    Some(Got::Messages {
                        query,
                        scope,
                        more,
                        found,
                    })
                });
                return Ok(());
            }
            let community = match scope {
                Scope::Community(peer) => sync.input_community(peer),
                _ => None,
            };
            spawn(commands, async move {
                let found =
                    search::messages(&client, &query, scope.clone(), community, after).await;
                Some(Got::Messages {
                    query,
                    scope,
                    more,
                    found: or_log("messages", found),
                })
            });
        }
        Request::PostsState { query, free } => {
            spawn(commands, async move {
                let flood = search::posts_flood(&client, &query).await;
                Some(Got::PostsState {
                    query,
                    free,
                    flood: or_log("posts state", flood),
                })
            });
        }
        Request::Members { peer, query } => {
            if let Some(input) = sync.input_peer(peer) {
                spawn(commands, async move {
                    let found = search::members(&client, &input, &query).await;
                    let rows = or_log("members", found).unwrap_or_default();
                    Some(Got::Members { peer, query, rows })
                });
            }
        }
        Request::Date { peer, topic, date } => {
            if let Some(input) = sync.input_peer(peer) {
                spawn(commands, async move {
                    let found = search::first_since(&client, input, topic, date).await;
                    let id = or_log("date", found)?;
                    Some(Got::Date { peer, topic, id })
                });
            }
        }
        Request::Days {
            peer,
            filter,
            since,
            till,
        } => {
            if let Some(input) = sync.input_peer(peer) {
                spawn(commands, async move {
                    let days = search::day_pictures(&client, input, filter, since, till).await;
                    Some(Got::Days {
                        peer,
                        days: or_log("days", days)?,
                    })
                });
            }
        }
        Request::MorePopular => {
            if state.popular_asked && !state.popular_next.is_empty() {
                let offset = std::mem::take(&mut state.popular_next);
                spawn(commands, ask_popular(client, offset));
            }
        }
        Request::Bump(peer) => {
            let mut list = load_keys(sync, RECENT_KEY);
            bump(&mut list, peer);
            sync.set_meta(RECENT_KEY, write_keys(&list).as_bytes())?;
            state.send_suggest(sync, tx)?;
        }
        Request::RemoveRecent(peer) => {
            let mut list = load_keys(sync, RECENT_KEY);
            list.retain(|p| *p != peer);
            sync.set_meta(RECENT_KEY, write_keys(&list).as_bytes())?;
            state.send_suggest(sync, tx)?;
        }
        Request::ClearRecent => {
            sync.set_meta(RECENT_KEY, b"")?;
            let _ = tx.send(Update::Search(Answer::RecentCleared));
            state.send_suggest(sync, tx)?;
        }
        Request::RemoveTop { peer, app } => {
            let key = if app { APPS_KEY } else { TOP_KEY };
            let mut list = load_keys(sync, key);
            list.retain(|p| *p != peer);
            sync.set_meta(key, write_keys(&list).as_bytes())?;
            state.send_suggest(sync, tx)?;
            if let Some(input) = sync.input_peer(peer) {
                tokio::spawn(async move {
                    or_log("top", search::remove_top_peer(&client, input, app).await);
                });
            }
        }
        Request::DisableTop => {
            sync.set_meta(TOP_KEY, b"")?;
            state.send_suggest(sync, tx)?;
            tokio::spawn(async move {
                or_log("top", search::disable_top_peers(&client).await);
            });
        }
        Request::Got(got) => {
            // The only holder: the command was made for this.
            match Arc::try_unwrap(got) {
                Ok(got) => received(got, sync, state, commands, tx)?,
                Err(_) => error!("a search answer is shared"),
            }
        }
    }
    Ok(())
}

/// The basic group a supergroup was made from, by its full info.
fn migrated_from(sync: &Sync, peer: PeerKey) -> Option<PeerKey> {
    describe::full_info(&sync.store().peer_full(peer).ok()?)?.migrated_from
}

async fn ask_popular(client: Client, offset: String) -> Option<Got> {
    let (rows, next) = or_log("apps", search::popular_apps(&client, offset).await)?;
    Some(Got::Popular(rows, next))
}

/// The first pages of the media tabs, all at once.
fn ask_first_pages(client: &Client, state: &mut State, commands: &mpsc::UnboundedSender<Command>) {
    use search::MediaFilter as F;
    for filter in [
        F::Photo,
        F::Video,
        F::Link,
        F::File,
        F::Music,
        F::RoundVoice,
    ] {
        let scope = Scope::Media(filter);
        let first = state.first.entry(scope.clone()).or_default();
        if first.asked.is_some_and(|t| t.elapsed() < FIRST_AGAIN)
            || !state.asking.insert((String::new(), scope.clone()))
        {
            continue;
        }
        first.asked = Some(Instant::now());
        let client = client.clone();
        spawn(commands, async move {
            let found = search::messages(&client, "", scope.clone(), None, None).await;
            Some(Got::Messages {
                query: String::new(),
                scope,
                more: false,
                found: or_log("messages", found),
            })
        });
    }
}

/// The server's lists of the empty search.
fn ask_suggestions(sync: &Sync, state: &mut State, commands: &mpsc::UnboundedSender<Command>) {
    let client = sync.client().clone();
    if state.top_asked.is_none_or(|t| t.elapsed() > TOP_AGAIN) {
        state.top_asked = Some(Instant::now());
        for apps in [false, true] {
            let client = client.clone();
            spawn(commands, async move {
                let list = or_log("top", search::top_peers(&client, apps).await)?;
                Some(Got::Top { apps, list })
            });
        }
    }
    if !state.recommended_asked {
        state.recommended_asked = true;
        let client = client.clone();
        spawn(commands, async move {
            or_log("channels", search::recommended_channels(&client).await).map(Got::Recommended)
        });
    }
    if !state.popular_asked {
        state.popular_asked = true;
        spawn(commands, ask_popular(client.clone(), String::new()));
    }
    if !state.contacts_asked {
        state.contacts_asked = true;
        let client = client.clone();
        spawn(commands, async move {
            or_log("contacts", search::contacts(&client).await).map(Got::Contacts)
        });
    }
    // `RecentPeers::refreshStatuses`.
    if state
        .statuses_asked
        .is_none_or(|t| t.elapsed() > STATUSES_AGAIN)
    {
        let users: Vec<_> = load_keys(sync, RECENT_KEY)
            .into_iter()
            .filter(|k| k.kind == PeerKind::User)
            .filter_map(|k| sync.input_peer(k))
            .collect();
        if !users.is_empty() {
            state.statuses_asked = Some(Instant::now());
            spawn(commands, async move {
                or_log("statuses", search::users(&client, &users).await).map(Got::Statuses)
            });
        }
    }
}

/// `channels.getFullChannel` of the first waiting channel.
fn ask_count(sync: &Sync, state: &mut State, commands: &mpsc::UnboundedSender<Command>) {
    while let Some(&peer) = state.counts.front() {
        if let Some(request) = sync.full_channel_request(peer) {
            let client = sync.client().clone();
            spawn(commands, async move {
                let full = or_log("count", client.invoke(&request).await.map_err(Into::into));
                Some(Got::Full(peer, full))
            });
            return;
        }
        state.counts.pop_front();
    }
}

fn received(
    got: Got,
    sync: &mut Sync,
    state: &mut State,
    commands: &mpsc::UnboundedSender<Command>,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<()> {
    let keys = |rows: &[PeerRow]| rows.iter().map(|p| p.key).collect::<Vec<_>>();
    match got {
        Got::Chats {
            folder,
            request,
            page,
        } => {
            state.loading_chats = false;
            let failed = page.is_none();
            if let Some(page) = page {
                sync.apply_page(folder, &request, page)?;
            }
            if !failed && sync.next_page_request().is_some() {
                let _ = commands.send(Command::Search(Request::LoadChats));
            } else {
                state.index = None;
                state.send_suggest(sync, tx)?;
            }
        }
        Got::Top { apps, list } => {
            let (keys, rows) = list.unwrap_or_default();
            sync.store_peers(&rows)?;
            let key = if apps { APPS_KEY } else { TOP_KEY };
            sync.set_meta(key, write_keys(&keys).as_bytes())?;
            state.send_suggest(sync, tx)?;
        }
        Got::Recommended(rows) => {
            sync.store_peers(&rows)?;
            state.recommended = keys(&rows);
            state.send_suggest(sync, tx)?;
        }
        Got::Popular(rows, next) => {
            sync.store_peers(&rows)?;
            for key in keys(&rows) {
                if !state.popular.contains(&key) {
                    state.popular.push(key);
                }
            }
            state.popular_next = next;
            state.send_suggest(sync, tx)?;
        }
        Got::Contacts(rows) => {
            sync.store_peers(&rows)?;
            sync.set_meta(CONTACTS_KEY, write_keys(&keys(&rows)).as_bytes())?;
            state.index = None;
        }
        Got::Statuses(rows) => {
            sync.store_peers(&rows)?;
            state.index = None;
            state.send_suggest(sync, tx)?;
        }
        Got::Full(peer, full) => {
            state.counts.pop_front();
            let Some(full) = full else {
                // Not the time for more of them (a flood wait).
                state.counts.clear();
                return Ok(());
            };
            if let Some(n) = sync.keep_full(peer, &full)?.and_then(|f| f.members) {
                let status = super::members_text(sync.store(), peer, n);
                let _ = tx.send(Update::Search(Answer::Count { peer, status }));
            }
            ask_count(sync, state, commands);
        }
        Got::Peers {
            query,
            scope,
            found,
        } => {
            sync.store_peers(&found.peers)?;
            let answer = state.answer_peers(sync, query, scope, Some(&found))?;
            let _ = tx.send(Update::Search(answer));
        }
        Got::PostsState { query, free, flood } => {
            state.asking.remove(&(query.clone(), Scope::Posts));
            let searching = free && flood.is_some_and(|f| f.query_is_free);
            let _ = tx.send(Update::Search(Answer::PostsState {
                query: query.clone(),
                flood,
                searching,
            }));
            if searching {
                let _ = commands.send(Command::Search(Request::Messages {
                    query,
                    scope: Scope::Posts,
                    more: false,
                }));
            }
        }
        Got::Days { peer, days } => {
            let _ = tx.send(Update::Search(Answer::Days { peer, days }));
        }
        Got::Members { peer, query, rows } => {
            sync.store_peers(&rows)?;
            let list = state.peers(sync, &keys(&rows))?;
            let _ = tx.send(Update::Search(Answer::Members {
                peer,
                query,
                list: list.into_iter().map(|p| p.item).collect(),
            }));
        }
        Got::Date { peer, topic, id } => {
            let _ = tx.send(Update::Search(Answer::Date { peer, topic, id }));
        }
        Got::Messages {
            query,
            scope,
            more,
            found,
        } => {
            let key = (query.clone(), scope.clone());
            state.asking.remove(&key);
            // A failed page may be asked for again; a failed search is empty.
            let failed = found.is_none();
            let mut found = found.unwrap_or_default();
            sync.store_peers(&found.peers)?;
            if !more {
                state.before_old.remove(&key);
            }
            // After a supergroup's own messages come those of the basic group
            // it was made from (`_migrated`).
            if let Some(before) = state.before_old.get(&key) {
                found.total += before;
            } else if !failed
                && found.next.is_none()
                && let Scope::InChat {
                    peer, topic: None, ..
                } = scope
                && let Some(old) = migrated_from(sync, peer)
            {
                state.before_old.insert(key.clone(), found.total);
                found.next = Some(Cursor {
                    rate: 0,
                    peer: old,
                    input: None,
                    id: 0,
                });
                if found.rows.is_empty() {
                    // Nothing to show yet: on to the old group at once.
                    state.cursors.insert(key.clone(), found.next);
                    let _ = commands.send(Command::Search(Request::Messages {
                        query,
                        scope,
                        more: true,
                    }));
                    return Ok(());
                }
            }
            if let Some(flood) = found.flood {
                let _ = tx.send(Update::Search(Answer::PostsState {
                    query: query.clone(),
                    flood: Some(flood),
                    searching: true,
                }));
            }
            if !(failed && more) {
                let next = found.next.map(|mut c| {
                    c.input = c.input.or_else(|| sync.input_peer(c.peer));
                    c
                });
                state.cursors.insert(key.clone(), next);
            }
            // Their files may be downloaded without the cache knowing them.
            crate::downloads::remember_messages(&found.rows);
            let in_chat = matches!(scope, Scope::InChat { .. });
            let items = state.found_items(sync, &found.rows, &key.0, in_chat)?;
            if !more
                && !failed
                && key.0.is_empty()
                && let Some(first) = state.first.get_mut(&scope)
            {
                first.answer = Some((items.clone(), found.total));
                first.next = state.cursors.get(&key).cloned().flatten();
            }
            let _ = tx.send(Update::Search(Answer::Messages {
                query,
                scope,
                more,
                items,
                total: found.total,
                next: state.cursors.get(&key).is_some_and(Option::is_some) && !failed,
            }));
        }
    }
    Ok(())
}

/// The demo's answers: its chats by name, their messages by text.
pub fn demo(
    request: Request,
    chats: &[DialogItem],
    archived: &[DialogItem],
    sent: &HashMap<PeerKey, Vec<MessageItem>>,
    recent: &mut Vec<PeerKey>,
    tx: &mpsc::UnboundedSender<Update>,
) {
    let peer = |d: &DialogItem| SearchPeer {
        username: (d.kind != ChatKind::Group).then(|| d.name.to_lowercase().replace(' ', "_")),
        active_users: (d.kind == ChatKind::Bot).then_some(1_234_567),
        listed: true,
        archived: archived.iter().any(|a| a.peer == d.peer),
        unread: d.unread > 0,
        contact: d.kind == ChatKind::User,
        item: d.clone(),
    };
    let all = || chats.iter().chain(archived);
    let of_kind = |kind| {
        all()
            .filter(|d| d.kind == kind)
            .map(peer)
            .collect::<Vec<_>>()
    };
    let suggest = |recent: &[PeerKey], tops: bool| {
        let find = |key: &PeerKey| all().find(|d| d.peer == *key).map(peer);
        let list = Suggest {
            top: if tops {
                all()
                    .filter(|d| d.kind == ChatKind::User)
                    .map(peer)
                    .collect()
            } else {
                Vec::new()
            },
            recent: recent.iter().filter_map(find).collect(),
            channels: of_kind(ChatKind::Channel),
            recommended: Vec::new(),
            apps: of_kind(ChatKind::Bot),
            popular: of_kind(ChatKind::Bot),
            popular_more: false,
        };
        let _ = tx.send(Update::Search(Answer::Suggest(Box::new(list))));
    };
    match request {
        Request::Open => suggest(recent, true),
        Request::Bump(key) => {
            bump(recent, key);
            suggest(recent, true);
        }
        Request::RemoveRecent(key) => {
            recent.retain(|k| *k != key);
            suggest(recent, true);
        }
        Request::ClearRecent => {
            let _ = tx.send(Update::Search(Answer::RecentCleared));
            recent.clear();
            suggest(recent, true);
        }
        Request::DisableTop => suggest(recent, false),
        Request::Peers {
            query,
            scope,
            server,
        } => {
            let words = search::prepare_words(&query);
            let mine = all()
                .filter(|d| match scope {
                    PeerScope::All => true,
                    PeerScope::Channels => d.kind == ChatKind::Channel,
                    PeerScope::Bots => d.kind == ChatKind::Bot,
                })
                .filter(|d| search::matches(&search::name_words(&d.name, None, &[]), &words))
                .map(peer)
                .collect();
            let _ = tx.send(Update::Search(Answer::Peers {
                query,
                scope,
                mine,
                global: Vec::new(),
                done: server,
            }));
        }
        Request::Messages { query, scope, more } => {
            let mut items = Vec::new();
            for d in all() {
                for m in sent.get(&d.peer).into_iter().flatten() {
                    let hidden =
                        scope == Scope::Archive && !archived.iter().any(|a| a.peer == d.peer);
                    // Only the server knows a thread's messages: a few stand in.
                    let threaded = matches!(scope, Scope::InChat { topic: Some(_), .. });
                    let hidden = hidden || (threaded && items.len() >= 3);
                    if m.service.is_some() || hidden || !demo_fits(&scope, &query, d, m) {
                        continue;
                    }
                    let mut chat = peer(d);
                    chat.item.unread = 0;
                    chat.item.pinned = false;
                    chat.item.time = crate::present::dialogs_date(m.date, chrono::Local::now());
                    chat.item.last = LastLine {
                        text: m.text.replace('\n', " "),
                        ..Default::default()
                    };
                    mark_line(&mut chat.item.last, &query);
                    let sender = matches!(scope, Scope::InChat { .. })
                        .then(|| demo_sender(&chat.item, m))
                        .flatten();
                    items.push(FoundItem {
                        from: d.name.clone(),
                        chat,
                        sender,
                        message: Arc::new(m.clone()),
                    });
                }
            }
            items.sort_by_key(|i| std::cmp::Reverse(i.message.date));
            if scope == Scope::Posts && query.is_empty() {
                // No news: the introduction shows.
                items.clear();
            }
            let _ = tx.send(Update::Search(Answer::Messages {
                query,
                scope,
                more,
                total: items.len() as i32,
                items,
                next: false,
            }));
        }
        Request::PostsState { query, .. } => {
            let _ = tx.send(Update::Search(Answer::PostsState {
                query,
                flood: Some(PostsFlood {
                    per_day: 10,
                    left: 9,
                    next_free: 0,
                    stars: 10,
                    query_is_free: false,
                }),
                searching: false,
            }));
        }
        Request::Members { peer, query } => {
            // Those who wrote there, then the demo's other people.
            let chat = all().find(|d| d.peer == peer);
            let wrote = sent.get(&peer).into_iter().flatten();
            let mut list: Vec<DialogItem> = Vec::new();
            for m in wrote {
                let who = chat.and_then(|c| demo_sender(c, m));
                if let Some(who) = who
                    && !list.iter().any(|d| d.peer == who.peer)
                {
                    list.push(*who);
                }
            }
            let people = all().filter(|d| d.kind == ChatKind::User && !d.is_saved);
            list.extend(people.cloned());
            let _ = tx.send(Update::Search(Answer::Members { peer, query, list }));
        }
        Request::Days {
            peer, since, till, ..
        } => {
            // The demo's pictures are all of one day: one goes to each day back.
            let list = sent.get(&peer).into_iter().flatten().rev();
            let days = list
                .filter_map(|m| search::DayPicture::of(m.id, m.date, m.media_view.as_deref()?))
                .zip(0..)
                .map(|(mut day, back)| {
                    day.date -= back * 86_400;
                    day
                })
                .filter(|day| (since..=till).contains(&day.date))
                .collect();
            let _ = tx.send(Update::Search(Answer::Days { peer, days }));
        }
        Request::Date { peer, topic, date } => {
            let list = sent.get(&peer).into_iter().flatten();
            let id = list.filter(|m| m.date >= date).map(|m| m.id).min();
            let _ = tx.send(Update::Search(Answer::Date { peer, topic, id }));
        }
        _ => {}
    }
}

fn demo_sender(chat: &DialogItem, m: &MessageItem) -> Option<Box<DialogItem>> {
    if chat.kind == ChatKind::Channel {
        return None;
    }
    let mut row = chat.clone();
    plain_sender(&mut row);
    let (name, _) = match &m.sender {
        Some((name, color)) => (name.clone(), *color),
        None if m.out => ("You".into(), 0),
        None => return Some(Box::new(chat.clone())),
    };
    row.is_saved = false;
    row.peer = m.author.key.unwrap_or(chat.peer);
    row.name = name;
    row.initials = m.author.initials.clone();
    row.color = m.author.color;
    row.photo = None;
    row.kind = ChatKind::User;
    row.rights.forum = false;
    Some(Box::new(row))
}

/// Whether a demo message is in the list of this kind of media.
pub(super) fn demo_kind(m: &MessageItem, want: search::MediaFilter) -> bool {
    use search::MediaFilter as F;
    use tdr_data::media::{DocKind, MediaView};
    match (m.media_view.as_deref(), want) {
        (Some(MediaView::Photo { .. }), F::Photo) => true,
        (Some(MediaView::WebPage(_)), F::Link) => true,
        (Some(MediaView::Poll(_)), F::Poll) => true,
        (Some(MediaView::Document { doc, .. }), want) => match doc.kind {
            DocKind::Video => want == F::Video,
            DocKind::Voice => matches!(want, F::RoundVoice | F::Voice),
            DocKind::Round => matches!(want, F::RoundVoice | F::Round),
            DocKind::Audio => want == F::Music,
            DocKind::File => want == F::File,
            DocKind::Gif => want == F::Gif,
            _ => false,
        },
        _ => false,
    }
}

/// The name of a demo message's file.
pub(super) fn demo_name(m: &MessageItem) -> String {
    match m.media_view.as_deref() {
        Some(tdr_data::media::MediaView::Document { doc, .. }) => {
            format!("{} {} {}", doc.name, doc.performer, doc.title)
        }
        _ => String::new(),
    }
}

/// A demo message as a found one.
pub(super) fn demo_found(chat: &DialogItem, m: &MessageItem) -> FoundItem {
    FoundItem {
        chat: SearchPeer {
            item: chat.clone(),
            username: None,
            active_users: None,
            listed: true,
            archived: false,
            unread: false,
            contact: false,
        },
        message: Arc::new(m.clone()),
        sender: None,
        from: chat.name.clone(),
    }
}

fn demo_fits(scope: &Scope, query: &str, chat: &DialogItem, m: &MessageItem) -> bool {
    use tdr_data::search::ChatFilter;
    let text = query.is_empty() || !search::highlights(&m.text, query).is_empty();
    let kind = |want| demo_kind(m, want);
    match *scope {
        Scope::Archive => text && !m.text.is_empty(),
        Scope::Community(peer) => text && !m.text.is_empty() && chat.extra.linked == Some(peer),
        Scope::Messages { filter, .. } => {
            text && !m.text.is_empty()
                && match filter {
                    ChatFilter::All => true,
                    ChatFilter::Private => matches!(chat.kind, ChatKind::User | ChatKind::Bot),
                    ChatFilter::Groups => chat.kind == ChatKind::Group,
                    ChatFilter::Channels => chat.kind == ChatKind::Channel,
                }
        }
        Scope::InChat {
            peer,
            from,
            ref tags,
            ..
        } => {
            let has = |tag: &describe::ReactionKey| {
                m.reactions
                    .as_ref()
                    .is_some_and(|r| r.buttons.iter().any(|x| x.key == *tag))
            };
            text && chat.peer == peer
                && from.is_none_or(|f| m.author.key == Some(f))
                && tags.iter().all(has)
        }
        Scope::ChannelPosts | Scope::Posts => {
            text && !m.text.is_empty() && chat.kind == ChatKind::Channel
        }
        Scope::Media(f) | Scope::MediaMessages(f) => text && kind(f),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_survive_the_store() {
        let keys = [PeerKey::user(5), PeerKey::chat(7), PeerKey::channel(9)];
        assert_eq!(read_keys(&write_keys(&keys)), keys);
        assert!(read_keys("").is_empty());
        assert!(read_keys("x5 u").is_empty());
    }

    #[test]
    fn found_lines_start_near_the_word() {
        let mut line = LastLine {
            text: "a long beginning of the message, then the word".into(),
            ..Default::default()
        };
        mark_line(&mut line, "word");
        assert!(line.text.starts_with('\u{2026}'));
        assert_eq!(&line.text[line.marks[0].clone()], "word");
        let mut short = LastLine {
            text: "the word".into(),
            ..Default::default()
        };
        mark_line(&mut short, "word");
        assert_eq!(short.text, "the word");
        assert_eq!(short.marks.len(), 1);
        assert_eq!(short.marks[0], 4..8);
    }

    #[test]
    fn found_lines_cut_the_sender_and_the_media() {
        let blue = |l: &LastLine| -> Vec<String> {
            l.marks.iter().map(|r| l.text[r.clone()].into()).collect()
        };
        let mut line = LastLine {
            prefix: Some("Somebody".into()),
            text: "here is the word".into(),
            ..Default::default()
        };
        mark_line(&mut line, "word");
        assert_eq!(line.prefix, None);
        assert_eq!(line.text, "\u{2026}y: here is the word");
        assert_eq!(blue(&line), ["y:", "word"]);
        // The sender before a picture stays.
        let mut line = LastLine {
            prefix: Some("Somebody".into()),
            text: "here is the word".into(),
            forwarded: true,
            ..Default::default()
        };
        mark_line(&mut line, "word");
        assert_eq!(line.prefix.as_deref(), Some("Somebody"));
        assert_eq!(line.text, "here is the word");
        // A song's name goes away with its icon.
        let mut line = LastLine {
            accent: Some("Artist \u{2013} Song,".into()),
            type_icon: Some(super::super::TypeIcon::Audio),
            text: "a caption with the word in it".into(),
            ..Default::default()
        };
        mark_line(&mut line, "word");
        assert_eq!((&line.accent, line.type_icon), (&None, None));
        assert_eq!(line.text, "\u{2026}ption with the word in it");
        assert_eq!(blue(&line), ["word"]);
        // The word is in the name itself: all of it is colored.
        let mut line = LastLine {
            accent: Some("A long question about the word".into()),
            ..Default::default()
        };
        mark_line(&mut line, "word");
        assert_eq!(line.text, "\u{2026}tion about the word");
        assert_eq!(blue(&line), ["tion about the word"]);
    }

    #[test]
    fn a_chosen_chat_goes_first() {
        let mut list: Vec<PeerKey> = (0..RECENT_LIMIT as i64).map(PeerKey::user).collect();
        bump(&mut list, PeerKey::user(3));
        assert_eq!(list[0], PeerKey::user(3));
        assert_eq!(list.len(), RECENT_LIMIT);
        bump(&mut list, PeerKey::user(1000));
        assert_eq!(list.len(), RECENT_LIMIT);
        assert_eq!(list[..2], [PeerKey::user(1000), PeerKey::user(3)]);
    }
}
