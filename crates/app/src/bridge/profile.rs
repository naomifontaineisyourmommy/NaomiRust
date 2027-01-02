//! Profiles on the data side (`Info::Profile`): what is cached shows at once, the
//! server's answers come from tasks as commands ([`Request::Got`]) and are kept.

pub mod reader;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use tdr_api::Client;
use tdr_data::gifts::{self, Album, Collection, Gift, GiftsFilter, Post, PostsOf, Traits, Value};
use tdr_data::media::{DocRef, PhotoRef};
use tdr_data::profile::{
    self, Bought, BoughtItem, Counts, Found, Member, Members, MembersOf, Profile, Role,
};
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
        of: PostsOf,
        more: bool,
    },
    /// The albums of its stories.
    Albums(PeerKey),
    /// What a kind of collectible gifts can look like.
    Traits(i64),
    /// The colors QR codes can have.
    QrBackdrops,
    /// What a collectible costs, by its slug.
    Value(String),
    /// A collectible itself, by its slug.
    Gift(String),
    /// One told of by a message: by its saved id, then by its link.
    SavedGift {
        key: String,
        saved: tdr_data::gift_message::SavedAs,
        slug: Option<String>,
    },
    /// A person's photos.
    Photos(PeerKey),
    /// Groups in common with a person.
    Common(PeerKey),
    /// The chats something was saved from.
    Sublists,
    /// Who chose an answer of a poll.
    Voters {
        peer: PeerKey,
        id: i32,
        option: Vec<u8>,
        offset: Option<String>,
    },
    /// Chats known by their ids alone (a poll's last voters).
    Know(Vec<PeerKey>),
    /// The tabs of the gifts.
    Collections(PeerKey),
    /// The songs a person shows.
    Music {
        peer: PeerKey,
        offset: i32,
    },
    /// Who bought a phone number or a username, and for how much.
    Bought(BoughtItem),
    /// The rate of a Gram and the like.
    TonConfig,
    Block {
        peer: PeerKey,
        on: bool,
    },
    /// Stars and affiliate programs.
    Stars(super::stars::Request),
    /// The media viewer's pages.
    MediaView(super::media_view::Request),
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

impl Request {
    /// A person whose full info came.
    pub fn of_person(&self) -> Option<PeerKey> {
        match self {
            Self::Got(got) => match **got {
                Got::User(peer, _) => Some(peer),
                _ => None,
            },
            _ => None,
        }
    }
}

/// An answer of a message's poll.
pub type VotersId = (PeerKey, i32, Vec<u8>);

#[derive(Debug)]
pub enum Got {
    User(PeerKey, enums::users::UserFull),
    Chat(PeerKey, tdr_data::ChatFull),
    Counts(ProfileKey, Counts),
    Colors(Vec<profile::ProfileColor>),
    Zones(Vec<(String, i32)>),
    Similar(PeerKey, Vec<PeerRow>, i32),
    Common(PeerKey, Vec<PeerRow>),
    Voters {
        of: VotersId,
        more: bool,
        found: tdr_data::polls::Voters,
    },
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
        of: PostsOf,
        more: bool,
        found: Option<gifts::Posts>,
    },
    Albums(PeerKey, Vec<Album>),
    Traits(i64, Traits, Vec<enums::Document>),
    Gift(String, Option<gifts::Gifts>),
    Sublists(tdr_data::saved::Sublists),
    QrBackdrops(Vec<(i32, u32, u32)>),
    Value(String, Option<Value>),
    Photos(PeerKey, Vec<PhotoRef>),
    Collections(PeerKey, Vec<Collection>, Vec<enums::Document>),
    Music {
        peer: PeerKey,
        offset: i32,
        list: Vec<DocRef>,
        total: i32,
    },
    Bought(BoughtItem, Option<(Bought, Vec<PeerRow>)>),
    TonConfig(profile::TonConfig),
    Stars(super::stars::Got),
    MediaView(super::media_view::Got),
    /// Only to be kept.
    Peers(Vec<PeerRow>),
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
    /// What an organization says of it ("This user was verified by ...").
    pub verified: Option<(String, Vec<TextEntity>)>,
    pub counts: Counts,
    /// The counters are known (`false`: they are still asked for).
    pub counted: bool,
    /// Formatted; `None`: not shown to us.
    pub phone: Option<String>,
    pub first_name: String,
    pub last_name: String,
    /// The person's own channel with the message shown there.
    pub personal: Option<Box<DialogItem>>,
    pub personal_post: Option<i32>,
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
    Counts(ProfileKey, Counts),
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
    /// `more`: after those there.
    Voters {
        of: VotersId,
        more: bool,
        list: Vec<(DialogItem, i32)>,
        total: i32,
        next: Option<String>,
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
    Albums(PeerKey, Vec<Album>),
    Posts {
        peer: PeerKey,
        of: PostsOf,
        more: bool,
        list: Vec<Post>,
        total: i32,
        next: bool,
    },
    Traits(i64, Arc<Traits>),
    /// `None`: there is none, or it did not load.
    Gift(String, Option<Box<Gift>>),
    Sublists(Vec<DialogItem>),
    /// The id, the middle's color, the edge's.
    QrBackdrops(Vec<(i32, u32, u32)>),
    /// `None`: it is not known.
    Value(String, Option<Value>),
    Photos(PeerKey, Vec<PhotoRef>),
    Collections(PeerKey, Vec<Collection>),
    Music {
        peer: PeerKey,
        offset: i32,
        list: Vec<DocRef>,
        total: i32,
    },
    /// `None`: it isn't told.
    Bought(BoughtItem, Option<Box<Bought>>),
    TonConfig(profile::TonConfig),
    Stars(super::stars::Answer),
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
    row_item(store, ctx, peer).map(|item| by_name(store, item))
}

/// We are a person here, not "Saved Messages".
fn by_name(store: &Storage, mut item: DialogItem) -> DialogItem {
    if item.is_saved
        && let Ok(Some(row)) = store.peer(item.peer)
    {
        let info = describe::peer_info(&row);
        item.is_saved = false;
        item.initials = super::initials_of(&row.name, &info);
        item.badge = super::PeerBadge::of(&info);
        item.name = row.name;
        item.lastseen = info.lastseen;
        item.status = String::new();
    }
    item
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

fn counts_of(store: &Storage, key: ProfileKey) -> Option<Counts> {
    store
        .meta(&profile::counts_key(key.peer, key.topic))
        .ok()
        .flatten()
        .and_then(|b| Counts::read(&b))
}

pub(super) fn view(store: &Storage, key: ProfileKey) -> Option<ProfileView> {
    let row = store.peer(key.peer).ok().flatten()?;
    view_of(store, key, row, &store.peer_full(key.peer).ok().flatten())
}

/// The same with what may not be in the cache yet.
fn view_of(
    store: &Storage,
    key: ProfileKey,
    row: PeerRow,
    full: &Option<(i32, Vec<u8>)>,
) -> Option<ProfileView> {
    let ctx = Context::load(store);
    let peer = key.peer;
    let info = profile::profile(&row, full);
    info.docs.iter().for_each(super::know_document);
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
    let personal_post = info.personal_channel.map(|(_, id)| id).filter(|id| *id > 0);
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
    let counts = counts_of(store, key);
    Some(ProfileView {
        key,
        topic,
        about: marked(&info.about, external, bot),
        note: info
            .note
            .as_ref()
            .map(|(text, entities)| super::message_text(text, entities)),
        verified: (info.verified_by.as_ref())
            .map(|(text, entities)| super::message_text(text, entities)),
        personal_post,
        counted: counts.is_some(),
        counts: counts.unwrap_or_default(),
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
fn migrated_from(store: &Storage, peer: PeerKey) -> Option<PeerKey> {
    describe::full_info(&store.peer_full(peer).ok()?)?.migrated_from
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
        // The rest of it is the reader's ([`reader::takes`]).
        Request::Open(key) => {
            shown.retain(|k| *k != key);
            shown.push(key);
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
            Ok(got) => return received(got, sync, state, shown, search, tx).await,
            Err(_) => error!("a profile answer is shared"),
        },
        _ => {}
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
        Got::Peers(rows) => sync.store_peers(&rows)?,
        Got::Similar(..)
        | Got::Common(..)
        | Got::Voters { .. }
        | Got::Gifts { .. }
        | Got::Posts { .. }
        | Got::Albums(..)
        | Got::Traits(..)
        | Got::Gift(..)
        | Got::Sublists(..)
        | Got::QrBackdrops(..)
        | Got::Value(..)
        | Got::Photos(..)
        | Got::Collections(..)
        | Got::Music { .. }
        | Got::TonConfig(..)
        | Got::Stars(..)
        | Got::MediaView(..)
        | Got::Bought(..) => {}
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
                    migrated_from(sync.store(), key.peer).map(|old| (old, 0))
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
                super::about::note_blocked(peer, on);
                if let Some(item) = super::chat_info(sync.store(), peer) {
                    let _ = tx.send(Update::ChatInfo(Box::new(item)));
                }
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
                let mut like: Vec<DialogItem> = all()
                    .filter(|d| d.kind == item.kind && d.peer != item.peer)
                    .cloned()
                    .collect();
                if like.is_empty() {
                    // The only bot of the demo: made-up ones like it.
                    let names = [
                        "Weather",
                        "Recipes",
                        "Reminders",
                        "Quizzes",
                        "Maps",
                        "Radio",
                    ];
                    like = (1..)
                        .zip(names)
                        .map(|(i, name)| DialogItem {
                            peer: PeerKey::user(7_000_000 + i),
                            name: format!("{name} Help"),
                            initials: super::initials(name),
                            ..item.clone()
                        })
                        .collect();
                }
                let _ = tx.send(Update::Profile(Answer::Similar {
                    peer: key.peer,
                    list: like,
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
                .filter(|m| {
                    // Four of the chat's stand for those saved from it.
                    let saved = filter == MediaFilter::Saved;
                    (saved && !m.text.is_empty()) || super::search::demo_kind(m, filter)
                })
                .take(if filter == MediaFilter::Saved {
                    4
                } else {
                    usize::MAX
                })
                .filter(|m| {
                    query.is_empty()
                        || !tdr_data::search::highlights(&m.text, &query).is_empty()
                        || super::search::demo_name(m)
                            .to_lowercase()
                            .contains(&query.to_lowercase())
                })
                .map(|m| super::search::demo_found(&chat, m))
                .collect();
            if filter != MediaFilter::Saved {
                items.extend(demo_media(&items));
            }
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
        Request::Albums(peer) => {
            let _ = tx.send(Update::Profile(Answer::Albums(peer, Vec::new())));
        }
        Request::Posts { peer, of, .. } => {
            let list = match of {
                PostsOf::Previews => {
                    let channel = PeerKey::user(4);
                    let mut list = super::gifts::demo_posts(channel, sent.values().flatten());
                    list.truncate(9);
                    list
                }
                PostsOf::Saved => super::gifts::demo_posts(peer, sent.values().flatten()),
                // Our own archive has what Alice shows.
                _ if peer.id == 3 => {
                    super::gifts::demo_posts(PeerKey::user(1), sent.values().flatten())
                }
                _ => Vec::new(),
            };
            let _ = tx.send(Update::Profile(Answer::Posts {
                peer,
                of,
                more: false,
                total: list.len() as i32,
                list,
                next: false,
            }));
        }
        Request::Stars(request) => super::stars::demo(request, chats, tx),
        // (Answered without the profiles: `bridge/media_view.rs`.)
        Request::MediaView(_) => {}
        Request::Collections(peer) => {
            let list = super::gifts::demo_collections(peer);
            let _ = tx.send(Update::Profile(Answer::Collections(peer, list)));
        }
        Request::Music { peer, offset } => {
            let _ = tx.send(Update::Profile(Answer::Music {
                peer,
                offset,
                list: demo_songs(5),
                total: 5,
            }));
        }
        Request::Bought(item) => {
            let phone = matches!(item, BoughtItem::Phone(_));
            let info = Bought {
                owner: Some(PeerKey::user(1)),
                owner_address: super::gifts::DEMO_ADDRESS.into(),
                date: 1_700_000_000,
                currency: "USD".into(),
                amount: 34_529,
                crypto_currency: "TON".into(),
                crypto_amount: 500_000_000_000,
                url: "https://fragment.com".into(),
                backdrop: (!phone).then_some([0x58b4c8, 0x538bc2, 0x07609b, 0xcde8fd]),
            };
            let answer = Answer::Bought(item, Some(Box::new(info)));
            let _ = tx.send(Update::Profile(answer));
        }
        Request::TonConfig => {
            let config = profile::TonConfig {
                usd: 0.6882,
                ..Default::default()
            };
            let _ = tx.send(Update::Profile(Answer::TonConfig(config)));
        }
        Request::QrBackdrops => {
            let list = vec![(1, 0xf0_a8_4a, 0xd8_70_38)];
            let _ = tx.send(Update::Profile(Answer::QrBackdrops(list)));
        }
        Request::Traits(kind) => {
            let traits = Arc::new(super::gifts::demo_traits());
            let _ = tx.send(Update::Profile(Answer::Traits(kind, traits)));
        }
        Request::Sublists => {
            let hidden = PeerKey::user(tdr_data::saved::HIDDEN_AUTHOR_ID);
            let list = (all().filter(|d| d.kind != ChatKind::Group))
                .take(24)
                .enumerate()
                .map(|(i, d)| {
                    let mut item = d.clone();
                    item.unread = 0;
                    item.draft = None;
                    item.pinned = false;
                    item.last_read = None;
                    item.unread_reactions = 0;
                    item.lastseen = None;
                    item.extra = Default::default();
                    if item.is_saved {
                        item.name = "My Notes".into();
                        item.extra.notes = true;
                    } else if i == 2 {
                        item.peer = hidden;
                        item.name = "Author Hidden".into();
                        item.badge = Default::default();
                    } else {
                        item.last.prefix = Some("You".into());
                    }
                    item
                })
                .collect();
            let _ = tx.send(Update::Profile(Answer::Sublists(list)));
        }
        Request::SavedGift { key, .. } => {
            let _ = tx.send(Update::Profile(Answer::Gift(key, None)));
        }
        Request::Gift(slug) => {
            let list = super::gifts::demo_gifts(PeerKey::user(1), GiftsFilter::default());
            let of = |g: &Gift| g.unique.as_ref().is_some_and(|u| u.slug == slug);
            let found = list.into_iter().find(of).map(Box::new);
            let _ = tx.send(Update::Profile(Answer::Gift(slug, found)));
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
        Request::Know(peers) => {
            let list = all().filter(|d| peers.contains(&d.peer)).cloned();
            let _ = tx.send(Update::Profile(Answer::Known(list.collect())));
        }
        Request::Voters {
            peer,
            id,
            option,
            offset,
        } => {
            let now = chrono::Local::now().timestamp() as i32;
            let people = all().filter(|d| d.kind == ChatKind::User && !d.is_saved);
            let list: Vec<_> = (people.enumerate())
                .map(|(i, d)| (d.clone(), now - 40_000 * i as i32))
                .collect();
            let shown = if offset.is_some() {
                4..list.len().max(4)
            } else {
                0..4
            };
            let _ = tx.send(Update::Profile(Answer::Voters {
                of: (peer, id, option),
                more: offset.is_some(),
                total: list.len() as i32,
                next: offset.is_none().then(|| "more".into()),
                list: list.get(shown).unwrap_or_default().to_vec(),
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

/// The songs of Alice's profile.
fn demo_songs(count: i64) -> Vec<DocRef> {
    let names = [
        ("The Demos", "First Light"),
        ("The Demos", "Second Wind"),
        ("Night Train", "Harbour"),
        ("Night Train", "Lighthouse"),
        ("Paper Boats", "Slow River"),
    ];
    (0..count)
        .map(|i| {
            let (performer, title) = names[i as usize % names.len()];
            DocRef {
                id: 7_700 + i,
                size: 3_600_000 + i * 410_000,
                mime: "audio/mpeg".into(),
                name: format!("{title}.mp3"),
                kind: tdr_data::media::DocKind::Audio,
                duration: 184. + 17. * i as f64,
                performer: performer.into(),
                title: title.into(),
                ..super::demo_document()
            }
        })
        .collect()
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
    let me = item.is_saved;
    if me {
        item.is_saved = false;
        item.name = "Naomi Rust".into();
        item.initials = "NR".into();
        item.kind = ChatKind::User;
        item.status = "online".into();
    }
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
    counts.saved = if alice { 4 } else { i32::from(me) * 12 };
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
        main_app: bot,
        star_ref: bot.then(|| super::stars::demo_star_ref(key.peer)),
        invite: profile::BotInvite {
            group_admin: bot,
            ..Default::default()
        },
        members: (item.kind == ChatKind::Group).then_some(14),
        add_members: item.kind == ChatKind::Group,
        view_members: item.kind == ChatKind::Group,
        color: user.then_some(1),
        rating: if alice {
            Some(profile::Rating {
                level: 24,
                this_level: 3_200_000,
                stars: 4_155_000,
                next_level: Some(5_379_000),
            })
        } else if me || item.name.starts_with("Daniel") {
            Some(profile::Rating {
                level: -1,
                this_level: 0,
                stars: if me { -43 } else { -1 },
                next_level: Some(1),
            })
        } else {
            None
        },
        pending_rating: me.then(|| {
            let rating = profile::Rating {
                level: 2,
                this_level: 50,
                stars: 80,
                next_level: Some(200),
            };
            let now = chrono::Utc::now().timestamp() as i32;
            (rating, now + 2 * 24 * 3600)
        }),
        collectible: alice.then(super::gifts::demo_collectible),
        share_theme: if alice {
            let c = super::gifts::demo_collectible();
            Some(profile::ShareTheme {
                gift: Some(profile::ShareGift {
                    model: c.doc,
                    pattern: c.pattern,
                    center: c.center,
                    edge: c.edge,
                    pattern_color: c.pattern_color,
                }),
                ..Default::default()
            })
        } else {
            item.name
                .starts_with("Daniel")
                .then(|| profile::ShareTheme {
                    backdrop: Some(1),
                    emoji: ["\u{1f389}", "\u{1f525}", "\u{1f60d}"]
                        .map(|e| profile::ShareEmoji::Emoji(e.into()))
                        .to_vec(),
                    gift: None,
                })
        },
        collectible_names: alice.then(|| "alicej".into()).into_iter().collect(),
        photo: (super::media_view::demo_portraits(key.peer)
            .into_iter()
            .next())
        .map(|p| p.photo),
        wallet: alice.then(super::gifts::demo_wallet),
        music: (alice.then(|| demo_songs(1).pop()).flatten()).map(Box::new),
        verified_by: alice.then(|| {
            let text = "This user was verified by Demo Trust.";
            (text.to_string(), Vec::new())
        }),
        ..Default::default()
    };
    ProfileView {
        key,
        topic,
        about: marked(about, true, bot),
        note: None,
        verified: (info.verified_by.as_ref())
            .map(|(text, entities)| super::message_text(text, entities)),
        personal_post: alice.then_some(1),
        counts,
        counted: true,
        // Daniel's is an anonymous number from Fragment.
        phone: (alice.then_some("+351 912 345 678"))
            .or(me.then_some("+351 900 000 000"))
            .or((key.peer == PeerKey::user(7)).then_some("+888 0123 4567"))
            .map(Into::into),
        first_name: names.next().unwrap_or_default(),
        last_name: names.next().unwrap_or_default(),
        personal,
        color: user.then(|| profile::ProfileColor {
            id: 1,
            light: vec![0xc27c3e, 0xdca148],
            dark: vec![0x8b5a2c, 0xb07b36],
        }),
        zone_delta: 0,
        contact: contact.unwrap_or(alice),
        me,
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
