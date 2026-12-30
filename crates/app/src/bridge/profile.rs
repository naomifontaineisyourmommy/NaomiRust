//! Profiles on the data side (`Info::Profile`): what is cached shows at once, the
//! server's answers come from tasks as commands ([`Request::Got`]) and are kept.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use tdr_api::Client;
use tdr_data::gifts::{self, Gift, GiftsFilter, Post, Traits, Value};
use tdr_data::media::PhotoRef;
use tdr_data::profile::{self, Counts, Found, Member, Members, MembersOf, Profile, Role};
use tdr_data::search::{FoundMessages, MediaFilter, PageAt};
use tdr_data::tdr_storage::{PeerKey, PeerKind, PeerRow, Storage};
use tdr_data::tdr_tl::enums;
use tdr_data::{Sync, describe};
use tokio::sync::mpsc;
use tracing::{debug, error};

use super::search::FoundItem;
use super::{
    ChatKind, Command, Context, DialogItem, LastLine, MessageItem, TextEntity, TextKind, TopicItem,
    Update,
};
use crate::present;

const COLORS_KEY: &str = "profile_colors";
const ZONES_KEY: &str = "profile_timezones";

/// Whose profile: a chat's, or one topic's of a forum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProfileKey {
    pub peer: PeerKey,
    pub topic: Option<i32>,
}

impl ProfileKey {
    pub fn of(peer: PeerKey) -> Self {
        Self { peer, topic: None }
    }
}

/// Which part of a media list is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaPage {
    First,
    /// After what was loaded last.
    Older,
    /// Newer than this message, for a list that begins in the past.
    Newer(i32),
    /// The list anew, from what was sent before this time (the calendar).
    Till(i32),
}

#[derive(Debug, Clone)]
pub enum Request {
    /// The profile is shown: [`Answer::View`] from the cache, then on every change.
    Open(ProfileKey),
    /// It is shown no more.
    Close(ProfileKey),
    Media {
        key: ProfileKey,
        filter: MediaFilter,
        query: String,
        page: MediaPage,
    },
    Members {
        peer: PeerKey,
        of: MembersOf,
        more: bool,
    },
    /// The gifts: the first page, or the one after the last sent.
    Gifts {
        peer: PeerKey,
        filter: GiftsFilter,
        more: bool,
    },
    /// The stories on it, likewise.
    Posts {
        peer: PeerKey,
        more: bool,
    },
    /// What a kind of collectible gifts can look like.
    Traits(i64),
    /// What a collectible costs, by its slug.
    Value(String),
    /// A person's photos.
    Photos(PeerKey),
    /// Groups in common with a person.
    Common(PeerKey),
    Block {
        peer: PeerKey,
        on: bool,
    },
    DeleteContact(PeerKey),
    AddContact {
        peer: PeerKey,
        first: String,
        last: String,
        share_phone: bool,
    },
    /// A task's answer (the loop's own).
    Got(Arc<Got>),
}

#[derive(Debug)]
pub enum Got {
    User(PeerKey, enums::users::UserFull),
    Chat(PeerKey, tdr_data::ChatFull),
    Counts(ProfileKey, Counts),
    Colors(Vec<profile::ProfileColor>),
    Zones(Vec<(String, i32)>),
    Similar(PeerKey, Vec<PeerRow>, i32),
    Common(PeerKey, Vec<PeerRow>),
    Members {
        peer: PeerKey,
        of: MembersOf,
        offset: i32,
        members: Members,
    },
    Media {
        key: ProfileKey,
        filter: MediaFilter,
        query: String,
        page: MediaPage,
        /// `None`: the request failed.
        found: Option<FoundMessages>,
    },
    Blocked(PeerKey, bool, bool),
    Gifts {
        peer: PeerKey,
        filter: GiftsFilter,
        more: bool,
        found: Option<gifts::Gifts>,
    },
    Posts {
        peer: PeerKey,
        more: bool,
        found: Option<gifts::Posts>,
    },
    Traits(i64, Traits, Vec<enums::Document>),
    Value(String, Option<Value>),
    Photos(PeerKey, Vec<PhotoRef>),
}

/// A profile as the window draws it.
#[derive(Debug, Clone)]
pub struct ProfileView {
    pub key: ProfileKey,
    pub item: DialogItem,
    pub topic: Option<TopicItem>,
    pub info: Profile,
    pub about: (String, Vec<TextEntity>),
    pub note: Option<(String, Vec<TextEntity>)>,
    pub counts: Counts,
    /// Formatted; `None`: not shown to us.
    pub phone: Option<String>,
    pub first_name: String,
    pub last_name: String,
    /// The person's own channel with the message shown there.
    pub personal: Option<Box<DialogItem>>,
    pub color: Option<profile::ProfileColor>,
    /// Minutes from the owner's time to ours (working hours).
    pub zone_delta: i32,
    pub contact: bool,
    pub me: bool,
    pub deleted: bool,
    pub bot: bool,
    /// The discussion group of a channel, or a group's channel.
    pub linked: Option<Box<DialogItem>>,
}

#[derive(Debug, Clone)]
pub struct MemberItem {
    pub item: DialogItem,
    pub role: Role,
    pub rank: Option<String>,
    /// A bot that reads every message (`botInfo->readsAllHistory`).
    pub reads: bool,
}

#[derive(Debug, Clone)]
pub enum Answer {
    View(Box<ProfileView>),
    Media {
        key: ProfileKey,
        filter: MediaFilter,
        query: String,
        page: MediaPage,
        items: Vec<FoundItem>,
        /// There is more in the page's direction.
        next: bool,
    },
    Members {
        peer: PeerKey,
        of: MembersOf,
        more: bool,
        list: Vec<MemberItem>,
        total: i32,
        next: bool,
    },
    Common {
        peer: PeerKey,
        list: Vec<DialogItem>,
    },
    /// Chats named by the answer after this one.
    Known(Vec<DialogItem>),
    Gifts {
        peer: PeerKey,
        filter: GiftsFilter,
        more: bool,
        list: Vec<Gift>,
        total: i32,
        next: bool,
    },
    Posts {
        peer: PeerKey,
        more: bool,
        list: Vec<Post>,
        total: i32,
        next: bool,
    },
    Traits(i64, Arc<Traits>),
    /// `None`: it is not known.
    Value(String, Option<Value>),
    Photos(PeerKey, Vec<PhotoRef>),
    /// Similar channels or bots, and how many Premium shows.
    Similar {
        peer: PeerKey,
        list: Vec<DialogItem>,
        total: i32,
    },
}

type MediaKey = (ProfileKey, MediaFilter, String);

/// Where the next page of a media list begins: the chat (a supergroup's list goes
/// on in the basic group it was made from) and the message.
type MediaCursor = (PeerKey, i32);

#[derive(Default)]
pub struct State {
    cursors: HashMap<MediaKey, MediaCursor>,
    asking: HashSet<MediaKey>,
    members: HashSet<(PeerKey, MembersOf)>,
    /// How many members are loaded.
    offsets: HashMap<(PeerKey, MembersOf), i32>,
    /// Where the next page of the gifts, of the stories begins.
    gifts: HashMap<(PeerKey, GiftsFilter), String>,
    posts: HashMap<PeerKey, i32>,
    colors_asked: bool,
    zones_asked: bool,
}

/// The text of a description with what a client finds in it marked
/// (`TextUtilities::ParseEntities`).
fn marked(text: &str, external: bool, commands: bool) -> (String, Vec<TextEntity>) {
    let entities = profile::find_links(text, external, commands)
        .into_iter()
        .map(|(range, found)| TextEntity {
            kind: match found {
                Found::Url => {
                    let url = &text[range.clone()];
                    TextKind::Url(if url.contains("://") {
                        url.to_string()
                    } else {
                        format!("https://{url}")
                    })
                }
                Found::Email => TextKind::Email,
                Found::Mention => TextKind::Mention,
                Found::Hashtag => TextKind::Hashtag,
                Found::BotCommand => TextKind::BotCommand,
            },
            range,
        })
        .collect();
    (text.to_string(), entities)
}

/// A chat's row without its list entry, its own notification setting kept.
fn row_item(store: &Storage, ctx: &Context, peer: PeerKey) -> Option<DialogItem> {
    let row = store.peer(peer).ok().flatten()?;
    let mut view = super::community::empty_view(peer, row);
    view.dialog.mute_until = store.own_mute(peer).ok().flatten();
    Some(super::dialog_item(store, &view, ctx))
}

/// The same for a person in a list of people: us by our own name.
fn person(store: &Storage, ctx: &Context, peer: PeerKey) -> Option<DialogItem> {
    let mut item = row_item(store, ctx, peer)?;
    if item.is_saved {
        let row = store.peer(peer).ok().flatten()?;
        let info = describe::peer_info(&row);
        item.is_saved = false;
        item.initials = super::initials_of(&row.name, &info);
        item.badge = super::PeerBadge::of(&info);
        item.name = row.name;
        item.lastseen = info.lastseen;
        item.status = String::new();
    }
    Some(item)
}

fn zone_delta(store: &Storage, zone: &str) -> i32 {
    let list = store.meta(ZONES_KEY).ok().flatten().unwrap_or_default();
    let offset = std::str::from_utf8(&list)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once(' '))
        .find(|(id, _)| *id == zone)
        .and_then(|(_, o)| o.parse::<i32>().ok());
    let ours = chrono::Local::now().offset().local_minus_utc();
    offset.map_or(0, |theirs| (ours - theirs) / 60)
}

fn counts_of(store: &Storage, key: ProfileKey) -> Counts {
    store
        .meta(&profile::counts_key(key.peer, key.topic))
        .ok()
        .flatten()
        .and_then(|b| Counts::read(&b))
        .unwrap_or_default()
}

pub(super) fn view(store: &Storage, key: ProfileKey) -> Option<ProfileView> {
    let ctx = Context::load(store);
    let peer = key.peer;
    let row = store.peer(peer).ok().flatten()?;
    let info = profile::profile(&row, &store.peer_full(peer).ok().flatten());
    let basic = describe::peer_info(&row);
    let user = describe::user(&row);
    let (first_name, last_name) = match &user {
        Some(enums::User::User(u)) => (
            u.first_name.clone().unwrap_or_default(),
            u.last_name.clone().unwrap_or_default(),
        ),
        _ => Default::default(),
    };
    let me = peer == PeerKey::user(ctx.self_id);
    let item = if me && key.topic.is_none() {
        person(store, &ctx, peer)?
    } else {
        row_item(store, &ctx, peer)?
    };
    let bot = basic.kind == ChatKind::Bot;
    let user_kind = peer.kind == PeerKind::User;
    // `AboutWithEntities`: whose links to other sites are links.
    let external = match basic.kind {
        ChatKind::Channel => true,
        ChatKind::Bot => true,
        ChatKind::Group => false,
        ChatKind::User => basic.premium,
    };
    let topic = key.topic.and_then(|id| {
        let topics = tdr_data::cached_topics(store, peer)?;
        let list = super::topic_items(store, peer, &topics, &ctx);
        list.into_iter().find(|t| t.id == id)
    });
    let countries = super::COUNTRIES
        .get()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let personal = info.personal_channel.and_then(|(channel, id)| {
        let row = store.peer(channel).ok().flatten()?;
        let mut view = super::community::empty_view(channel, row);
        view.top = store.message(channel, id).ok().flatten();
        Some(Box::new(super::dialog_item(store, &view, &ctx)))
    });
    let colors = info.color.and_then(|id| {
        let list = store.meta(COLORS_KEY).ok().flatten()?;
        profile::read_colors(&list).into_iter().find(|c| c.id == id)
    });
    let linked = info
        .linked_chat
        .and_then(|id| row_item(store, &ctx, PeerKey::channel(id)))
        .map(Box::new);
    let hours = info.hours.as_ref();
    Some(ProfileView {
        key,
        topic,
        about: marked(&info.about, external, bot),
        note: info
            .note
            .as_ref()
            .map(|(text, entities)| super::message_text(text, entities)),
        counts: counts_of(store, key),
        phone: basic
            .phone
            .filter(|p| user_kind && !p.is_empty())
            .map(|p| tdr_data::login::format_phone(&p, countries)),
        first_name,
        last_name,
        personal,
        color: colors,
        zone_delta: hours.map_or(0, |h| zone_delta(store, &h.timezone)),
        contact: basic.contact,
        me,
        deleted: basic.deleted,
        bot,
        linked,
        item,
        info,
    })
}

/// Sends the profiles the window shows.
pub(super) fn send(store: &Storage, shown: &[ProfileKey], tx: &mpsc::UnboundedSender<Update>) {
    for key in shown {
        if let Some(view) = view(store, *key) {
            let _ = tx.send(Update::Profile(Answer::View(Box::new(view))));
        }
    }
}

fn spawn(
    commands: &mpsc::UnboundedSender<Command>,
    job: impl std::future::Future<Output = Option<Got>> + Send + 'static,
) {
    let commands = commands.clone();
    tokio::spawn(async move {
        if let Some(got) = job.await {
            let _ = commands.send(Command::Profile(Request::Got(Arc::new(got))));
        }
    });
}

fn or_log<T>(what: &'static str, result: tdr_data::Result<T>) -> Option<T> {
    result.map_err(|e| debug!("profile {what}: {e}")).ok()
}

/// The basic group a supergroup was made from.
fn migrated_from(sync: &Sync, peer: PeerKey) -> Option<PeerKey> {
    describe::full_info(&sync.store().peer_full(peer).ok()?)?.migrated_from
}

/// The value by which people are sorted (`Data::SortByOnlineValue`).
fn online_value(item: &DialogItem) -> i64 {
    use describe::Lastseen as L;
    let now = chrono::Utc::now().timestamp();
    let day = 86_400;
    match item.lastseen {
        _ if item.kind == ChatKind::Bot => -1,
        Some(L::Online { until }) => i64::from(until),
        Some(L::Offline { was }) => i64::from(was),
        Some(L::Recently) => now - 3 * day,
        Some(L::WithinWeek) => now - 7 * day,
        Some(L::WithinMonth) => now - 30 * day,
        _ => 0,
    }
}

pub(super) fn sort_by_online(list: &mut [MemberItem]) {
    list.sort_by_cached_key(|m| std::cmp::Reverse(online_value(&m.item)));
}

fn member_items(store: &Storage, list: Vec<Member>) -> Vec<MemberItem> {
    let ctx = Context::load(store);
    list.into_iter()
        .filter_map(|m| {
            Some(MemberItem {
                item: person(store, &ctx, m.peer)?,
                role: m.role,
                rank: m.rank,
                reads: store.peer(m.peer).ok().flatten().is_some_and(|r| {
                    matches!(describe::user(&r), Some(enums::User::User(u)) if u.bot_chat_history)
                }),
            })
        })
        .collect()
}

/// The first page of a group's members as it was last time.
fn members_key(peer: PeerKey) -> String {
    format!("profile_members:{}", peer.id)
}

fn write_members(list: &[Member], total: i32) -> Vec<u8> {
    let mut out = total.to_string();
    for m in list {
        let role = match m.role {
            Role::Member => 0,
            Role::Admin => 1,
            Role::Creator => 2,
        };
        let rank = m.rank.clone().unwrap_or_default().replace('\n', " ");
        out.push_str(&format!("\n{} {role} {rank}", m.peer.id));
    }
    out.into_bytes()
}

fn read_members(bytes: &[u8]) -> Option<(Vec<Member>, i32)> {
    let mut lines = std::str::from_utf8(bytes).ok()?.lines();
    let total = lines.next()?.parse().ok()?;
    let one = |line: &str| {
        let mut parts = line.splitn(3, ' ');
        Some(Member {
            peer: PeerKey::user(parts.next()?.parse().ok()?),
            role: match parts.next()? {
                "2" => Role::Creator,
                "1" => Role::Admin,
                _ => Role::Member,
            },
            rank: parts.next().filter(|r| !r.is_empty()).map(str::to_string),
        })
    };
    Some((lines.filter_map(one).collect(), total))
}

fn cached_members(store: &Storage, peer: PeerKey) -> Option<Answer> {
    let (list, total) = if peer.kind == PeerKind::Chat {
        let (layer, raw) = store.peer_full(peer).ok()??;
        let full = tdr_data::tdr_tl::from_stored::<enums::ChatFull>(layer, &raw)?;
        let list = profile::basic_members(&full);
        let total = list.len() as i32;
        (list, total)
    } else {
        read_members(&store.meta(&members_key(peer)).ok()??)?
    };
    let mut list = member_items(store, list);
    if list.is_empty() {
        return None;
    }
    sort_by_online(&mut list);
    Some(Answer::Members {
        peer,
        of: MembersOf::Recent,
        more: false,
        next: false,
        total,
        list,
    })
}

fn ask_members(
    sync: &Sync,
    state: &mut State,
    commands: &mpsc::UnboundedSender<Command>,
    (peer, of, more): (PeerKey, MembersOf, bool),
) {
    let id = (peer, of.clone());
    let offset = if more {
        state.offsets.get(&id).copied().unwrap_or(0)
    } else {
        0
    };
    let Some(input) = sync.input_peer(peer) else {
        return;
    };
    if !state.members.insert(id) {
        return;
    }
    let client = sync.client().clone();
    let again = commands.clone();
    tokio::spawn(async move {
        let members = or_log(
            "members",
            profile::members(&client, &input, &of, offset).await,
        )
        .unwrap_or_default();
        let got = Got::Members {
            peer,
            of,
            offset,
            members,
        };
        let _ = again.send(Command::Profile(Request::Got(Arc::new(got))));
    });
}

fn open(
    key: ProfileKey,
    sync: &mut Sync,
    state: &mut State,
    commands: &mpsc::UnboundedSender<Command>,
    tx: &mpsc::UnboundedSender<Update>,
) {
    let peer = key.peer;
    let client: Client = sync.client().clone();
    send(sync.store(), &[key], tx);
    let row = sync.store().peer(peer).ok().flatten();
    let info = row.as_ref().map(describe::peer_info).unwrap_or_default();
    let group = peer.kind == PeerKind::Chat || info.kind == ChatKind::Group;
    if group
        && key.topic.is_none()
        && let Some(members) = cached_members(sync.store(), peer)
    {
        let _ = tx.send(Update::Profile(members));
    }
    // Its full info.
    if key.topic.is_none() {
        let client = client.clone();
        match peer.kind {
            PeerKind::User => {
                if let Some(user) = sync.input_user(peer) {
                    spawn(commands, async move {
                        let full = profile::full_user(&client, user).await;
                        Some(Got::User(peer, or_log("user", full)?))
                    });
                }
            }
            PeerKind::Channel => {
                if let Some(request) = sync.full_channel_request(peer) {
                    spawn(commands, async move {
                        let full = client.invoke(&request).await.map_err(Into::into);
                        Some(Got::Chat(peer, or_log("channel", full)?))
                    });
                }
            }
            PeerKind::Chat => {
                let request =
                    tdr_data::tdr_tl::functions::messages::GetFullChat { chat_id: peer.id };
                spawn(commands, async move {
                    let full = client.invoke(&request).await.map_err(Into::into);
                    Some(Got::Chat(peer, or_log("group", full)?))
                });
            }
        }
    }
    // What was shared, with the basic group's before the upgrade.
    if let Some(input) = sync.input_peer(peer) {
        let old = migrated_from(sync, peer).and_then(|p| sync.input_peer(p));
        let client = client.clone();
        spawn(commands, async move {
            let counts = profile::counts(&client, input, key.topic).await;
            let mut counts = or_log("counters", counts)?;
            if let Some(old) = old.filter(|_| key.topic.is_none())
                && let Some(more) = or_log("counters", profile::counts(&client, old, None).await)
            {
                counts.add(&more);
            }
            Some(Got::Counts(key, counts))
        });
    }
    if key.topic.is_none() && matches!(info.kind, ChatKind::Channel | ChatKind::Bot) {
        ask_similar(sync, peer, commands);
    }
    if group && key.topic.is_none() && peer.kind == PeerKind::Channel {
        ask_members(sync, state, commands, (peer, MembersOf::Recent, false));
    }
    if !state.colors_asked {
        state.colors_asked = true;
        let client = client.clone();
        spawn(commands, async move {
            Some(Got::Colors(or_log(
                "colors",
                profile::colors(&client).await,
            )?))
        });
    }
}

fn ask_similar(sync: &Sync, peer: PeerKey, commands: &mpsc::UnboundedSender<Command>) {
    let Some(input) = sync.input_peer(peer) else {
        return;
    };
    let client = sync.client().clone();
    spawn(commands, async move {
        let (rows, total) = or_log("similar", profile::similar(&client, input).await)?;
        Some(Got::Similar(peer, rows, total))
    });
}

/// A profile command in the data loop. `true`: the chat list changed too.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle(
    request: Request,
    sync: &mut Sync,
    state: &mut State,
    shown: &mut Vec<ProfileKey>,
    search: &mut super::search::State,
    commands: &mpsc::UnboundedSender<Command>,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<bool> {
    let client: Client = sync.client().clone();
    match request {
        Request::Open(key) => {
            shown.retain(|k| *k != key);
            shown.push(key);
            open(key, sync, state, commands, tx);
        }
        Request::Close(key) => shown.retain(|k| *k != key),
        Request::Media {
            key,
            filter,
            query,
            page,
        } => {
            let id: MediaKey = (key, filter, query.clone());
            let (peer, offset) = match (page, state.cursors.get(&id)) {
                (MediaPage::First, _) => (key.peer, PageAt::Older(0)),
                (MediaPage::Newer(id), _) => (key.peer, PageAt::Newer(id)),
                (MediaPage::Till(date), _) => (key.peer, PageAt::Till(date)),
                (MediaPage::Older, Some((peer, id))) => (*peer, PageAt::Older(*id)),
                (MediaPage::Older, None) => return Ok(false),
            };
            let Some(input) = sync.input_peer(peer) else {
                return Ok(false);
            };
            if !state.asking.insert(id) {
                return Ok(false);
            }
            let topic = key.topic.filter(|_| peer == key.peer);
            spawn(commands, async move {
                let found = profile::media(&client, input, topic, filter, &query, offset).await;
                Some(Got::Media {
                    key,
                    filter,
                    query,
                    page,
                    found: or_log("media", found),
                })
            });
        }
        Request::Members { peer, of, more } => {
            ask_members(sync, state, commands, (peer, of, more));
        }
        Request::Gifts { peer, filter, more } => {
            let offset = match state.gifts.remove(&(peer, filter)) {
                Some(next) if more => next,
                None if more => return Ok(false),
                _ => String::new(),
            };
            if let Some(input) = sync.input_peer(peer) {
                spawn(commands, async move {
                    let found = gifts::saved(&client, input, filter, &offset).await;
                    Some(Got::Gifts {
                        peer,
                        filter,
                        more,
                        found: or_log("gifts", found),
                    })
                });
            }
        }
        Request::Posts { peer, more } => {
            let after = match state.posts.remove(&peer) {
                Some(next) if more => next,
                None if more => return Ok(false),
                _ => 0,
            };
            if let Some(input) = sync.input_peer(peer) {
                spawn(commands, async move {
                    let found = gifts::posts(&client, input, after).await;
                    Some(Got::Posts {
                        peer,
                        more,
                        found: or_log("posts", found),
                    })
                });
            }
        }
        Request::Traits(kind) => spawn(commands, async move {
            let found = gifts::traits(&client, kind).await;
            let (traits, docs) = or_log("gift traits", found)?;
            Some(Got::Traits(kind, traits, docs))
        }),
        Request::Value(slug) => spawn(commands, async move {
            let found = gifts::value(&client, &slug).await;
            Some(Got::Value(slug, or_log("gift value", found)))
        }),
        Request::Photos(peer) => {
            if let Some(user) = sync.input_user(peer) {
                spawn(commands, async move {
                    let found = profile::photos(&client, user).await;
                    Some(Got::Photos(peer, or_log("photos", found)?))
                });
            }
        }
        Request::Common(peer) => {
            if let Some(user) = sync.input_user(peer) {
                spawn(commands, async move {
                    let mut all: Vec<PeerRow> = Vec::new();
                    // Page by page: the next one after the last group's id.
                    loop {
                        let last = all.last().map_or(0, |p: &PeerRow| p.key.id);
                        let page = profile::common_groups(&client, user.clone(), last).await;
                        let page = or_log("common groups", page)?;
                        let size = page.len();
                        let fresh = page
                            .into_iter()
                            .filter(|p| !all.iter().any(|a| a.key == p.key))
                            .collect::<Vec<_>>();
                        let done = fresh.is_empty() || size < profile::COMMON_PAGE as usize;
                        all.extend(fresh);
                        if done {
                            break;
                        }
                    }
                    Some(Got::Common(peer, all))
                });
            }
        }
        Request::Block { peer, on } => {
            if let Some(input) = sync.input_peer(peer) {
                spawn(commands, async move {
                    let result = profile::set_blocked(&client, input, on).await;
                    let ok = or_log("block", result).is_some();
                    Some(Got::Blocked(peer, on, ok))
                });
            }
        }
        Request::DeleteContact(peer) => {
            if let Err(e) = sync.delete_contact(peer).await {
                error!("delete contact: {e}");
                let _ = tx.send(Update::Toast(e.to_string()));
            }
            return Ok(true);
        }
        Request::AddContact {
            peer,
            first,
            last,
            share_phone,
        } => {
            if let Err(e) = sync.add_contact(peer, (first, last), share_phone).await {
                error!("add contact: {e}");
                let _ = tx.send(Update::Toast(e.to_string()));
            }
            return Ok(true);
        }
        Request::Got(got) => match Arc::try_unwrap(got) {
            Ok(got) => return received(got, sync, state, shown, search, commands, tx).await,
            Err(_) => error!("a profile answer is shared"),
        },
    }
    Ok(false)
}

#[allow(clippy::too_many_arguments)]
async fn received(
    got: Got,
    sync: &mut Sync,
    state: &mut State,
    shown: &[ProfileKey],
    search: &mut super::search::State,
    commands: &mpsc::UnboundedSender<Command>,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<bool> {
    let of_peer = |peer: PeerKey| -> Vec<ProfileKey> {
        shown.iter().filter(|k| k.peer == peer).copied().collect()
    };
    match got {
        Got::User(peer, full) => {
            sync.keep_full_user(peer, &full)?;
            send(sync.store(), &of_peer(peer), tx);
            let row = sync.store().peer(peer)?;
            let info = row.map(|r| {
                let full = sync.store().peer_full(peer).ok().flatten();
                profile::profile(&r, &full)
            });
            let Some(info) = info else {
                return Ok(false);
            };
            // The message shown with the person's channel.
            if let Some((channel, id)) = info.personal_channel
                && sync.store().message(channel, id)?.is_none()
            {
                if let Err(e) = sync.fetch_messages(channel, &[id]).await {
                    debug!("personal channel: {e}");
                }
                send(sync.store(), &of_peer(peer), tx);
            }
            if info.hours.is_some() && !state.zones_asked {
                state.zones_asked = true;
                let client = sync.client().clone();
                spawn(commands, async move {
                    let zones = profile::timezones(&client).await;
                    Some(Got::Zones(or_log("time zones", zones)?))
                });
            }
        }
        Got::Chat(peer, full) => {
            sync.keep_full(peer, &full)?;
            send(sync.store(), &of_peer(peer), tx);
            if peer.kind == PeerKind::Chat
                && let Some(members) = cached_members(sync.store(), peer)
            {
                let _ = tx.send(Update::Profile(members));
            }
        }
        Got::Counts(key, counts) => {
            sync.set_meta(&profile::counts_key(key.peer, key.topic), &counts.write())?;
            send(sync.store(), &of_peer(key.peer), tx);
        }
        Got::Colors(list) => {
            if !list.is_empty() {
                sync.set_meta(COLORS_KEY, &profile::write_colors(&list))?;
                send(sync.store(), shown, tx);
            }
        }
        Got::Zones(list) => {
            let rows: Vec<String> = list.iter().map(|(id, o)| format!("{id} {o}")).collect();
            sync.set_meta(ZONES_KEY, rows.join("\n").as_bytes())?;
            send(sync.store(), shown, tx);
        }
        Got::Similar(peer, rows, total) => {
            sync.store_peers(&rows)?;
            let ctx = Context::load(sync.store());
            let list = rows
                .iter()
                .filter_map(|r| row_item(sync.store(), &ctx, r.key))
                .collect();
            let _ = tx.send(Update::Profile(Answer::Similar { peer, list, total }));
        }
        Got::Gifts {
            peer,
            filter,
            more,
            found,
        } => {
            let found = found.unwrap_or_default();
            found.docs.iter().for_each(super::know_document);
            sync.store_peers(&found.peers)?;
            let ctx = Context::load(sync.store());
            let known = (found.peers.iter())
                .filter_map(|r| row_item(sync.store(), &ctx, r.key))
                .collect();
            let _ = tx.send(Update::Profile(Answer::Known(known)));
            let next = found.next.is_some();
            if let Some(offset) = found.next {
                state.gifts.insert((peer, filter), offset);
            }
            let _ = tx.send(Update::Profile(Answer::Gifts {
                peer,
                filter,
                more,
                list: found.gifts,
                total: found.total,
                next,
            }));
        }
        Got::Posts { peer, more, found } => {
            let found = found.unwrap_or_default();
            if let Some(after) = found.next {
                state.posts.insert(peer, after);
            }
            let _ = tx.send(Update::Profile(Answer::Posts {
                peer,
                more,
                next: found.next.is_some(),
                list: found.list,
                total: found.total,
            }));
        }
        Got::Traits(kind, traits, docs) => {
            docs.iter().for_each(super::know_document);
            let _ = tx.send(Update::Profile(Answer::Traits(kind, Arc::new(traits))));
        }
        Got::Value(slug, value) => {
            let _ = tx.send(Update::Profile(Answer::Value(slug, value)));
        }
        Got::Photos(peer, photos) => {
            let _ = tx.send(Update::Profile(Answer::Photos(peer, photos)));
        }
        Got::Common(peer, rows) => {
            sync.store_peers(&rows)?;
            let ctx = Context::load(sync.store());
            let list = rows
                .iter()
                .filter_map(|r| row_item(sync.store(), &ctx, r.key))
                .collect();
            let _ = tx.send(Update::Profile(Answer::Common { peer, list }));
        }
        Got::Members {
            peer,
            of,
            offset,
            members,
        } => {
            state.members.remove(&(peer, of.clone()));
            sync.store_peers(&members.peers)?;
            let loaded = offset + members.list.len() as i32;
            let next = !members.list.is_empty() && loaded < members.total;
            state.offsets.insert((peer, of.clone()), loaded);
            if of == MembersOf::Recent && offset == 0 && !members.list.is_empty() {
                let raw = write_members(&members.list, members.total);
                sync.set_meta(&members_key(peer), &raw)?;
            }
            let mut list = member_items(sync.store(), members.list);
            if of != MembersOf::Admins {
                sort_by_online(&mut list);
            }
            let _ = tx.send(Update::Profile(Answer::Members {
                peer,
                more: offset > 0,
                next,
                total: members.total,
                of,
                list,
            }));
        }
        Got::Media {
            key,
            filter,
            query,
            page,
            found,
        } => {
            let id: MediaKey = (key, filter, query.clone());
            state.asking.remove(&id);
            let Some(found) = found else {
                // The page ends here until it is opened again.
                let _ = tx.send(Update::Profile(Answer::Media {
                    key,
                    filter,
                    query,
                    page: match page {
                        MediaPage::Newer(_) => page,
                        _ => MediaPage::Older,
                    },
                    items: Vec::new(),
                    next: false,
                }));
                return Ok(false);
            };
            sync.store_peers(&found.peers)?;
            if matches!(page, MediaPage::Newer(_)) {
                let next = found.rows.len() > 1;
                let items = search.found_items(sync, &found.rows, "", false)?;
                let _ = tx.send(Update::Profile(Answer::Media {
                    key,
                    filter,
                    query,
                    page,
                    items,
                    next,
                }));
                return Ok(false);
            }
            let from = if page == MediaPage::Older {
                state.cursors.get(&id).map_or(key.peer, |c| c.0)
            } else {
                key.peer
            };
            // After the supergroup's own messages those of the group before it.
            let next = match &found.next {
                Some(cursor) => Some((from, cursor.id)),
                None if from == key.peer && key.topic.is_none() => {
                    migrated_from(sync, key.peer).map(|old| (old, 0))
                }
                None => None,
            };
            match next {
                Some(cursor) => state.cursors.insert(id, cursor),
                None => state.cursors.remove(&id),
            };
            let items = search.found_items(sync, &found.rows, "", false)?;
            let _ = tx.send(Update::Profile(Answer::Media {
                key,
                filter,
                query,
                page,
                items,
                next: next.is_some(),
            }));
        }
        Got::Blocked(peer, on, ok) => {
            if ok {
                sync.mark_blocked(peer, on)?;
                let text = match (on, sync.store().peer(peer)?) {
                    (true, Some(row)) if describe::peer_info(&row).kind == ChatKind::Bot => None,
                    (true, Some(row)) => Some(format!("{} is now blocked.", row.name)),
                    (false, Some(row)) => Some(format!("{} is no longer blocked.", row.name)),
                    _ => None,
                };
                if let Some(text) = text {
                    let _ = tx.send(Update::Toast(text));
                }
            }
            send(sync.store(), &of_peer(peer), tx);
        }
    }
    Ok(false)
}

/// What the demo's people changed.
#[derive(Default)]
pub struct DemoState {
    blocked: HashSet<PeerKey>,
    contacts: HashMap<PeerKey, bool>,
}

/// The demo's profiles.
pub(super) fn demo(
    request: Request,
    chats: &[DialogItem],
    archived: &[DialogItem],
    sent: &HashMap<PeerKey, Vec<MessageItem>>,
    state: &mut DemoState,
    tx: &mpsc::UnboundedSender<Update>,
) {
    let all = || chats.iter().chain(archived);
    let find = |peer: PeerKey| all().find(|d| d.peer == peer).cloned();
    let messages = |peer: PeerKey| sent.get(&peer).map(Vec::as_slice).unwrap_or_default();
    match request {
        Request::Open(key) => {
            let Some(item) = find(key.peer).or_else(|| demo_author(sent, key.peer)) else {
                return;
            };
            let _ = tx.send(Update::Profile(Answer::View(Box::new(demo_view(
                key,
                item.clone(),
                chats,
                messages(key.peer),
                state,
            )))));
            if item.kind == ChatKind::Group {
                let list = demo_members(chats, MembersOf::Recent);
                let _ = tx.send(Update::Profile(Answer::Members {
                    peer: key.peer,
                    of: MembersOf::Recent,
                    more: false,
                    next: false,
                    total: list.len() as i32,
                    list,
                }));
            }
            if matches!(item.kind, ChatKind::Channel | ChatKind::Bot) {
                let like = all().filter(|d| d.kind == item.kind && d.peer != item.peer);
                let _ = tx.send(Update::Profile(Answer::Similar {
                    peer: key.peer,
                    list: like.cloned().collect(),
                    total: 24,
                }));
            }
        }
        Request::Media {
            key,
            filter,
            query,
            page,
        } => {
            let Some(chat) = find(key.peer) else { return };
            let mut items: Vec<FoundItem> = messages(key.peer)
                .iter()
                .filter(|m| super::search::demo_kind(m, filter))
                .filter(|m| {
                    query.is_empty()
                        || !tdr_data::search::highlights(&m.text, &query).is_empty()
                        || super::search::demo_name(m)
                            .to_lowercase()
                            .contains(&query.to_lowercase())
                })
                .map(|m| super::search::demo_found(&chat, m))
                .collect();
            items.extend(demo_media(&items));
            items.sort_by_key(|i| std::cmp::Reverse(i.message.date));
            match page {
                MediaPage::Till(date) => items.retain(|i| i.message.date <= date),
                MediaPage::Newer(id) => {
                    let since = items.iter().find(|i| i.message.id == id);
                    let since = since.map_or(i32::MAX, |i| i.message.date);
                    items.retain(|i| i.message.date > since);
                }
                _ => {}
            }
            let _ = tx.send(Update::Profile(Answer::Media {
                key,
                filter,
                query,
                page,
                items,
                next: false,
            }));
        }
        Request::Members { peer, of, .. } => {
            let list = demo_members(chats, of.clone());
            let _ = tx.send(Update::Profile(Answer::Members {
                peer,
                more: false,
                next: false,
                total: list.len() as i32,
                of,
                list,
            }));
        }
        Request::Gifts { peer, filter, .. } => {
            let list = super::gifts::demo_gifts(peer, filter);
            let _ = tx.send(Update::Profile(Answer::Gifts {
                peer,
                filter,
                more: false,
                total: list.len() as i32,
                list,
                next: false,
            }));
        }
        Request::Posts { peer, .. } => {
            let list = super::gifts::demo_posts(peer, sent.values().flatten());
            let _ = tx.send(Update::Profile(Answer::Posts {
                peer,
                more: false,
                total: list.len() as i32,
                list,
                next: false,
            }));
        }
        Request::Traits(kind) => {
            let traits = Arc::new(super::gifts::demo_traits());
            let _ = tx.send(Update::Profile(Answer::Traits(kind, traits)));
        }
        Request::Value(slug) => {
            let value = Some(super::gifts::demo_value());
            let _ = tx.send(Update::Profile(Answer::Value(slug, value)));
        }
        Request::Photos(peer) => {
            let photo = |m: &MessageItem| match m.media_view.as_deref()? {
                tdr_data::media::MediaView::Photo { photo, .. } => Some(photo.clone()),
                _ => None,
            };
            let photos = sent.values().flatten().filter_map(photo).take(3).collect();
            let _ = tx.send(Update::Profile(Answer::Photos(peer, photos)));
        }
        Request::Common(peer) => {
            let groups = all().filter(|d| d.kind == ChatKind::Group).cloned();
            let _ = tx.send(Update::Profile(Answer::Common {
                peer,
                list: groups.collect(),
            }));
        }
        Request::Block { peer, on } => {
            if on {
                state.blocked.insert(peer);
            } else {
                state.blocked.remove(&peer);
            }
            if let Some(item) = find(peer) {
                let text = if on { "is now" } else { "is no longer" };
                if item.kind != ChatKind::Bot {
                    let _ = tx.send(Update::Toast(format!("{} {text} blocked.", item.name)));
                }
                let view = demo_view(ProfileKey::of(peer), item, chats, messages(peer), state);
                let _ = tx.send(Update::Profile(Answer::View(Box::new(view))));
            }
        }
        Request::DeleteContact(peer) | Request::AddContact { peer, .. } => {
            let on = matches!(request, Request::AddContact { .. });
            state.contacts.insert(peer, on);
            if let Some(item) = find(peer) {
                let view = demo_view(ProfileKey::of(peer), item, chats, messages(peer), state);
                let _ = tx.send(Update::Profile(Answer::View(Box::new(view))));
            }
        }
        Request::Close(_) | Request::Got(_) => {}
    }
}

/// Copies of a chat's media sent on the days and months before, so that the lists
/// have several sections and something to scroll.
fn demo_media(items: &[FoundItem]) -> Vec<FoundItem> {
    let copy = |i: usize| {
        let mut item = items[i % items.len()].clone();
        let mut message = (*item.message).clone();
        message.id = 500_000 + i as i32;
        message.date -= 86_400 * (1 + (i as i32 * i as i32) / 6);
        item.message = Arc::new(message);
        item
    };
    let count = if items.is_empty() { 0 } else { 40 };
    (0..count).map(copy).collect()
}

/// Someone who only wrote in the demo's groups.
fn demo_author(sent: &HashMap<PeerKey, Vec<MessageItem>>, peer: PeerKey) -> Option<DialogItem> {
    let m = sent
        .values()
        .flatten()
        .find(|m| m.author.key == Some(peer))?;
    let name = m.sender.as_ref().map(|(n, _)| n.clone());
    Some(demo_person(peer, &name.unwrap_or_else(|| "Someone".into())))
}

fn demo_person(peer: PeerKey, name: &str) -> DialogItem {
    DialogItem {
        peer,
        unread_reactions: 0,
        name: name.into(),
        initials: super::initials(name),
        color: super::color_index(peer.id),
        photo: None,
        kind: ChatKind::User,
        is_saved: false,
        is_replies: false,
        badge: Default::default(),
        verification: None,
        last: LastLine::default(),
        last_read: None,
        time: String::new(),
        unread: 0,
        muted: false,
        pinned: false,
        draft: None,
        read_inbox_max_id: 0,
        status: "last seen recently".into(),
        lastseen: Some(describe::Lastseen::Recently),
        compose: Default::default(),
        mute_until: None,
        rights: Default::default(),
        reactions: None,
        extra: Default::default(),
    }
}

fn demo_members(chats: &[DialogItem], of: MembersOf) -> Vec<MemberItem> {
    let people = chats
        .iter()
        .filter(|d| matches!(d.kind, ChatKind::User | ChatKind::Bot) && !d.is_saved)
        .cloned();
    let more = [
        "Emma Clark",
        "Noah Baker",
        "Olivia Reed",
        "Liam Foster",
        "Mia Turner",
        "Lucas Gray",
        "Sofia Bennett",
        "Henry Cole",
    ];
    let more = more
        .iter()
        .zip(9000..)
        .map(|(name, id)| demo_person(PeerKey::user(id), name));
    let mut list: Vec<MemberItem> = people
        .chain(more)
        .enumerate()
        .map(|(i, mut item)| {
            item.last = LastLine::default();
            MemberItem {
                item,
                role: match i {
                    0 => Role::Creator,
                    2 | 4 => Role::Admin,
                    _ => Role::Member,
                },
                rank: match i {
                    4 => Some("designer".to_string()),
                    5 => Some("newcomer".to_string()),
                    _ => None,
                },
                reads: false,
            }
        })
        .filter(|m| match &of {
            MembersOf::Recent => true,
            MembersOf::Admins => m.role != Role::Member,
            MembersOf::Query(q) => m.item.name.to_lowercase().contains(&q.to_lowercase()),
        })
        .collect();
    sort_by_online(&mut list);
    list
}

fn demo_view(
    key: ProfileKey,
    mut item: DialogItem,
    chats: &[DialogItem],
    messages: &[MessageItem],
    state: &DemoState,
) -> ProfileView {
    let user = item.kind == ChatKind::User;
    let bot = item.kind == ChatKind::Bot;
    let alice = item.name.starts_with("Alice");
    let about = match item.kind {
        ChatKind::User if alice => {
            "Designer, coffee lover. My channel is @telegramtips, portfolio: t.me/alice"
        }
        ChatKind::User => "",
        ChatKind::Bot => {
            "I tell the weather and remind you of things. Send /help to see what I can do."
        }
        ChatKind::Group => "Everything about our project.\nRules: be nice. News in @telegramtips",
        ChatKind::Channel => {
            "Tips and tricks for Telegram: https://telegram.org/tips\nWrite to us: @tips_bot"
        }
    };
    let nick = item.name.to_lowercase().replace([' ', '&'], "");
    let mut counts = Counts::default();
    for filter in [
        MediaFilter::Photo,
        MediaFilter::Video,
        MediaFilter::File,
        MediaFilter::Music,
        MediaFilter::Link,
        MediaFilter::Poll,
        MediaFilter::RoundVoice,
        MediaFilter::Gif,
    ] {
        let n = messages
            .iter()
            .filter(|m| super::search::demo_kind(m, filter))
            .count();
        counts.set(filter, n as i32);
    }
    item.last = LastLine::default();
    let channel = chats.iter().find(|d| d.kind == ChatKind::Channel);
    let personal = channel.filter(|_| alice).cloned().map(Box::new);
    let topic = key
        .topic
        .and_then(|id| super::demo_topics().into_iter().find(|t| t.id == id));
    let mut names = item.name.splitn(2, ' ').map(str::to_string);
    let contact = state.contacts.get(&key.peer).copied();
    let info = Profile {
        full: true,
        about: about.into(),
        usernames: match item.kind {
            ChatKind::Group => Vec::new(),
            _ if alice => vec![nick, "alicej".into(), "alice_design".into()],
            _ => vec![nick],
        },
        birthday: alice.then_some(profile::Birthday {
            day: 14,
            month: 2,
            year: Some(1996),
        }),
        hours: alice.then(|| profile::WorkingHours {
            timezone: String::new(),
            intervals: (0..5).map(|d| (d * 1440 + 600, d * 1440 + 1140)).collect(),
        }),
        location: alice.then(|| profile::Location {
            address: "12 Harbour Street, Lisbon".into(),
            point: Some((38.7223, -9.1393)),
        }),
        common_groups: if user { 3 } else { 0 },
        blocked: state.blocked.contains(&key.peer),
        can_call: user,
        gifts: super::gifts::demo_count(key.peer),
        stories: super::gifts::demo_count(key.peer) > 0,
        unofficial: item.name.starts_with("Daniel"),
        privacy_policy: bot.then(|| "https://telegram.org/privacy-tpa".into()),
        help: bot,
        settings: bot,
        members: (item.kind == ChatKind::Group).then_some(14),
        add_members: item.kind == ChatKind::Group,
        view_members: item.kind == ChatKind::Group,
        color: alice.then_some(1),
        level: alice.then_some(5),
        ..Default::default()
    };
    ProfileView {
        key,
        topic,
        about: marked(about, true, bot),
        note: None,
        counts,
        phone: alice.then(|| "+351 912 345 678".into()),
        first_name: names.next().unwrap_or_default(),
        last_name: names.next().unwrap_or_default(),
        personal,
        color: alice.then(|| profile::ProfileColor {
            id: 1,
            light: vec![0xc27c3e, 0xdca148],
            dark: vec![0x8b5a2c, 0xb07b36],
        }),
        zone_delta: 0,
        contact: contact.unwrap_or(alice),
        me: false,
        deleted: false,
        bot,
        linked: None,
        info,
        item,
    }
}

/// The status of a group whose members are known: how many are online
/// (`onlineCountValue`; `only_me` counts nobody).
pub fn online_text(total: i32, list: &[MemberItem], me: Option<PeerKey>) -> Option<String> {
    if total as usize > list.len() {
        return None;
    }
    let now = chrono::Local::now();
    let online: Vec<&MemberItem> = list
        .iter()
        .filter(|m| m.item.lastseen.is_some_and(|l| present::is_online(l, now)))
        .collect();
    let others = online.iter().any(|m| Some(m.item.peer) != me);
    let count = online.len() as i32;
    (others && count > 1).then(|| {
        format!(
            "{}, {count} online",
            present::count_text(total, "member", "members")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn members_are_kept() {
        let list = vec![
            Member {
                peer: PeerKey::user(7),
                role: Role::Creator,
                rank: Some("the boss".into()),
            },
            Member {
                peer: PeerKey::user(9),
                role: Role::Member,
                rank: None,
            },
        ];
        assert_eq!(read_members(&write_members(&list, 300)), Some((list, 300)));
    }

    #[test]
    fn about_text_has_links() {
        let (_, entities) = marked("see t.me/abc and @durov", false, false);
        assert_eq!(entities.len(), 2);
        assert_eq!(entities[0].kind, TextKind::Url("https://t.me/abc".into()));
        assert_eq!(entities[1].kind, TextKind::Mention);
    }
}
