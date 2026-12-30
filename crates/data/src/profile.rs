//! What a profile shows (`Info::Profile`): the details of a user, bot, group or
//! channel from its cached full info, counters of shared media, pages of media,
//! members and common groups, and what the profile's buttons ask the server.

use std::ops::Range;

use tdr_api::Client;
use tdr_storage::{PeerKey, PeerKind, PeerRow};
use tdr_tl::{enums, functions, types};

use crate::describe::{self, Entity};
use crate::media::{PhotoRef, photo_ref};
use crate::search::{FoundMessages, MediaFilter, PageAt};
use crate::{Applied, Result, Sync, convert};

/// `kSharedMediaLimit`-like pages: a screenful of photos and more.
const MEDIA_PAGE: i32 = 100;
/// `kParticipantsPerPage`, `kCommonGroupsPerPage`.
pub const MEMBERS_PAGE: i32 = 200;
pub const COMMON_PAGE: i32 = 100;

const DAY: i32 = 24 * 60;
const WEEK: i32 = 7 * DAY;

/// `Data::Birthday`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Birthday {
    pub day: u32,
    pub month: u32,
    pub year: Option<i32>,
}

impl Birthday {
    pub fn is_today(self, today: (i32, u32, u32)) -> bool {
        (self.month, self.day) == (today.1, today.2)
    }

    /// `BirthdayAge` on the day `(year, month, day)`.
    pub fn age(self, today: (i32, u32, u32)) -> Option<i32> {
        let year = self.year?;
        if (year, self.month, self.day) >= today {
            return None;
        }
        let passed = (today.1, today.2) >= (self.month, self.day);
        Some(today.0 - year - i32::from(!passed))
    }
}

/// `Data::WorkingHours`: minutes of the week from Monday in the owner's zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkingHours {
    pub timezone: String,
    pub intervals: Vec<(i32, i32)>,
}

/// `ExtractDayIntervals`: the day's intervals, one that began before midnight
/// belongs to the day before.
fn day_intervals(list: &[(i32, i32)], day: i32) -> Vec<(i32, i32)> {
    let (start, end) = (day * DAY, (day + 1) * DAY);
    let mut out: Vec<(i32, i32)> = Vec::new();
    for &(from, till) in list {
        // Whole days in one interval are cut at midnights.
        let from_in = if from < start && till > start && till - from >= DAY {
            start
        } else {
            from
        };
        if from_in >= start && from_in < end {
            let till = if till - from_in > DAY { end } else { till };
            out.push((from_in - start, till - start));
        }
    }
    out
}

impl WorkingHours {
    /// The hours moved by `delta` minutes (`ShiftedIntervals`).
    pub fn shifted(&self, delta: i32) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        for &(from, till) in &self.intervals {
            let length = till - from;
            let from = (from + delta).rem_euclid(WEEK);
            let till = from + length;
            if till > WEEK && from > 0 {
                out.push((0, till - WEEK));
                out.push((from, WEEK));
            } else {
                out.push((from, till));
            }
        }
        out.sort_unstable();
        out
    }

    /// `FormatDayHours`: what a day (Monday is 0) says.
    pub fn day_text(&self, day: i32, delta: i32) -> String {
        let local = day_intervals(&self.intervals, day);
        if local == [(0, DAY)] {
            return "open 24 hours".into();
        }
        let list = if delta == 0 {
            local
        } else {
            day_intervals(&self.shifted(delta), day)
        };
        if list.is_empty() {
            return "closed".into();
        }
        let time = |at: i32| {
            let clock = |v: i32| format!("{:02}:{:02}", v / 60, v % 60);
            if at > DAY {
                format!("{} (next day)", clock(at - DAY))
            } else {
                clock(if at == DAY { 0 } else { at })
            }
        };
        let one = |&(a, b): &(i32, i32)| format!("{} - {}", time(a), time(b));
        list.iter().map(one).collect::<Vec<_>>().join("\n")
    }

    /// `OpensIn`: minutes until it opens, 0 while it is open; `now` is the minute
    /// of our week.
    pub fn opens_in(&self, delta: i32, now: i32) -> i32 {
        let mut closest = WEEK;
        for (from, till) in self.shifted(delta) {
            if from <= now && till > now {
                return 0;
            }
            closest = closest.min((from - now).rem_euclid(WEEK));
        }
        closest
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Location {
    pub address: String,
    pub point: Option<(f64, f64)>,
}

/// Whether a bot can be added to groups or channels, and as an admin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BotInvite {
    /// `cantJoinGroups`.
    pub no_groups: bool,
    pub group_admin: bool,
    pub channel_admin: bool,
}

/// The details of a profile, from the peer's own object and its full info.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Profile {
    /// The full info has come (now or before).
    pub full: bool,
    pub about: String,
    /// Active usernames, the main one first.
    pub usernames: Vec<String>,
    pub birthday: Option<Birthday>,
    pub hours: Option<WorkingHours>,
    pub location: Option<Location>,
    pub note: Option<(String, Vec<Entity>)>,
    /// A person's own channel and its message shown with it.
    pub personal_channel: Option<(PeerKey, i32)>,
    pub common_groups: i32,
    pub blocked: bool,
    pub can_call: bool,
    pub gifts: i32,
    /// `unofficial_security_risk`.
    pub unofficial: bool,
    pub invite: BotInvite,
    pub privacy_policy: Option<String>,
    /// "help", "settings": the bot has these commands.
    pub help: bool,
    pub settings: bool,
    pub members: Option<i32>,
    pub admins: i32,
    /// `canViewMembers`.
    pub view_members: bool,
    pub linked_chat: Option<i64>,
    /// The color of the profile (`profile_color`) and its pattern's emoji.
    pub color: Option<u8>,
    pub pattern: Option<i64>,
    /// `stars_rating`'s level.
    pub level: Option<i32>,
    /// It has pinned stories or posts.
    pub stories: bool,
    /// `canAddMembers`.
    pub add_members: bool,
    /// Its photo in all the sizes.
    pub photo: Option<PhotoRef>,
}

/// A person's photos, the newest first (`photos.getUserPhotos`).
pub async fn photos(client: &Client, user: enums::InputUser) -> Result<Vec<PhotoRef>> {
    let answer = client
        .invoke(&functions::photos::GetUserPhotos {
            user_id: user,
            offset: 0,
            max_id: 0,
            limit: 48,
        })
        .await?;
    let photos = match &answer {
        enums::photos::Photos::Photos(p) => &p.photos,
        enums::photos::Photos::Slice(p) => &p.photos,
    };
    Ok(photos.iter().filter_map(photo_ref).collect())
}

fn peer_color(color: &Option<enums::PeerColor>) -> (Option<u8>, Option<i64>) {
    match color {
        Some(enums::PeerColor::PeerColor(c)) => (
            c.color.and_then(|c| u8::try_from(c).ok()),
            c.background_emoji_id,
        ),
        _ => (None, None),
    }
}

fn active(main: Option<&String>, list: Option<&[enums::Username]>) -> Vec<String> {
    match list {
        Some(list) if !list.is_empty() => list
            .iter()
            .filter(|enums::Username::Username(u)| u.active)
            .map(|enums::Username::Username(u)| u.username.clone())
            .collect(),
        _ => main
            .filter(|u| !u.is_empty())
            .cloned()
            .into_iter()
            .collect(),
    }
}

fn point(geo: &enums::GeoPoint) -> Option<(f64, f64)> {
    match geo {
        enums::GeoPoint::GeoPoint(g) => Some((g.lat, g.long)),
        _ => None,
    }
}

/// The profile of `row` with its full info (`peer_full`).
pub fn profile(row: &PeerRow, full: &Option<(i32, Vec<u8>)>) -> Profile {
    let mut out = Profile::default();
    match row.key.kind {
        PeerKind::User => {
            if let Some(enums::User::User(u)) = describe::parse::<enums::User>(&row.raw) {
                out.usernames = active(u.username.as_ref(), u.usernames.as_deref());
                (out.color, out.pattern) = peer_color(&u.profile_color);
                out.invite.no_groups = u.bot_nochats;
            }
            if let Some(enums::UserFull::UserFull(f)) = describe::parse(full) {
                user_details(&mut out, &f);
            }
        }
        PeerKind::Channel | PeerKind::Chat => {
            if let Some(enums::Chat::Channel(c)) = describe::parse::<enums::Chat>(&row.raw) {
                out.usernames = active(c.username.as_ref(), c.usernames.as_deref());
                (out.color, out.pattern) = peer_color(&c.profile_color);
            }
            if let Some(chat) = describe::parse::<enums::Chat>(&row.raw) {
                out.add_members = can_add_members(&chat);
            }
            match describe::parse::<enums::ChatFull>(full) {
                Some(enums::ChatFull::ChannelFull(f)) => {
                    out.full = true;
                    out.about = f.about.clone();
                    out.members = f.participants_count;
                    out.admins = f.admins_count.unwrap_or(0);
                    out.view_members = f.can_view_participants;
                    out.linked_chat = f.linked_chat_id;
                    out.gifts = f.stargifts_count.unwrap_or(0);
                    out.stories = f.stories_pinned_available;
                    out.photo = photo_ref(&f.chat_photo);
                    if let Some(enums::ChannelLocation::ChannelLocation(l)) = &f.location {
                        out.location = Some(Location {
                            address: l.address.clone(),
                            point: point(&l.geo_point),
                        });
                    }
                }
                Some(enums::ChatFull::ChatFull(f)) => {
                    out.full = true;
                    out.about = f.about.clone();
                    out.photo = f.chat_photo.as_ref().and_then(photo_ref);
                    if let enums::ChatParticipants::ChatParticipants(p) = &f.participants {
                        out.members = Some(p.participants.len() as i32);
                        out.view_members = true;
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// `canAddMembers` of a group (`ChatRestriction::AddParticipants`); a channel's
/// needs its admin's right.
fn can_add_members(chat: &enums::Chat) -> bool {
    let banned = |r: &Option<enums::ChatBannedRights>| {
        r.as_ref()
            .is_some_and(|enums::ChatBannedRights::ChatBannedRights(r)| r.invite_users)
    };
    let admin = |r: &Option<enums::ChatAdminRights>| {
        r.as_ref()
            .is_some_and(|enums::ChatAdminRights::ChatAdminRights(r)| r.invite_users)
    };
    match chat {
        enums::Chat::Chat(c) => {
            !c.left
                && !c.deactivated
                && (c.creator || admin(&c.admin_rights) || !banned(&c.default_banned_rights))
        }
        enums::Chat::Channel(c) if c.megagroup => {
            c.creator
                || admin(&c.admin_rights)
                || !(banned(&c.banned_rights) || banned(&c.default_banned_rights))
        }
        enums::Chat::Channel(c) => c.creator || admin(&c.admin_rights),
        _ => false,
    }
}

fn user_details(out: &mut Profile, f: &types::UserFull) {
    out.full = true;
    out.about = f.about.clone().unwrap_or_default();
    out.photo = [&f.personal_photo, &f.profile_photo, &f.fallback_photo]
        .into_iter()
        .flatten()
        .find_map(photo_ref);
    out.birthday = f
        .birthday
        .as_ref()
        .map(|enums::Birthday::Birthday(b)| Birthday {
            day: b.day.max(0) as u32,
            month: b.month.max(0) as u32,
            year: b.year,
        });
    out.hours = f
        .business_work_hours
        .as_ref()
        .map(|enums::BusinessWorkHours::BusinessWorkHours(h)| {
            let one =
                |enums::BusinessWeeklyOpen::BusinessWeeklyOpen(o): &enums::BusinessWeeklyOpen| {
                    (o.start_minute, o.end_minute)
                };
            WorkingHours {
                timezone: h.timezone_id.clone(),
                intervals: h.weekly_open.iter().map(one).collect(),
            }
        })
        .filter(|h| !h.intervals.is_empty());
    out.location =
        f.business_location
            .as_ref()
            .map(|enums::BusinessLocation::BusinessLocation(l)| Location {
                address: l.address.clone(),
                point: l.geo_point.as_ref().and_then(point),
            });
    out.note = f
        .note
        .as_ref()
        .map(|enums::TextWithEntities::TextWithEntities(t)| {
            (t.text.clone(), describe::entities(&t.entities))
        })
        .filter(|(text, _)| !text.is_empty());
    out.personal_channel = f
        .personal_channel_id
        .zip(f.personal_channel_message)
        .map(|(id, message)| (PeerKey::channel(id), message));
    out.common_groups = f.common_chats_count;
    out.blocked = f.blocked;
    out.can_call = f.phone_calls_available;
    out.gifts = f.stargifts_count.unwrap_or(0);
    out.unofficial = f.unofficial_security_risk;
    out.stories = f.stories_pinned_available;
    out.invite.group_admin = f.bot_group_admin_rights.is_some();
    out.invite.channel_admin = f.bot_broadcast_admin_rights.is_some();
    out.level = f
        .stars_rating
        .as_ref()
        .map(|enums::StarsRating::StarsRating(r)| r.level);
    if let Some(enums::BotInfo::BotInfo(info)) = &f.bot_info {
        out.privacy_policy = info.privacy_policy_url.clone();
        let has = |name: &str| {
            info.commands
                .iter()
                .flatten()
                .any(|enums::BotCommand::BotCommand(c)| c.command.eq_ignore_ascii_case(name))
        };
        out.help = has("help");
        out.settings = has("settings");
    }
}

/// What a client finds in a text without marks (`TextUtilities::ParseEntities`):
/// links, e-mails, usernames, hashtags and bot commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    Url,
    Email,
    Mention,
    Hashtag,
    BotCommand,
}

/// Top level domains taken for links without "https://".
const DOMAINS: &[&str] = &[
    "com", "org", "net", "me", "io", "ru", "dev", "app", "info", "biz", "su", "ua", "by", "kz",
    "uk", "de", "fr", "it", "es", "pl", "tv", "cc", "co", "xyz", "site", "online", "store", "shop",
    "club", "pro", "live", "news", "blog", "art", "ai", "gg", "ly", "to", "eu", "us", "ca", "in",
    "jp", "cn", "br", "tr", "ir", "id", "nl", "ch", "at", "se", "no", "fi", "cz", "link", "page",
    "tech", "space", "world", "top", "ph", "am", "ge", "uz", "edu", "gov", "moe", "fm", "sh",
    "cloud", "digital", "media", "agency", "рф",
];

fn name_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// `external`: links to other sites count (`UserBioFlags`: only Telegram's for a
/// person without Premium).
pub fn find_links(text: &str, external: bool, commands: bool) -> Vec<(Range<usize>, Found)> {
    let mut out: Vec<(Range<usize>, Found)> = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let Some(ch) = text[at..].chars().next() else {
            break;
        };
        if ch.is_whitespace() {
            at += ch.len_utf8();
            continue;
        }
        // One word: up to a space.
        let end = text[at..]
            .find(char::is_whitespace)
            .map_or(text.len(), |n| at + n);
        word(text, at..end, external, commands, &mut out);
        at = end;
    }
    out
}

fn word(
    text: &str,
    range: Range<usize>,
    external: bool,
    commands: bool,
    out: &mut Vec<(Range<usize>, Found)>,
) {
    let opening = |c: char| "([{<«\"'“„,.;:!?-–—|•".contains(c);
    let mut start = range.start;
    while let Some(ch) = text[start..range.end]
        .chars()
        .next()
        .filter(|c| opening(*c))
    {
        start += ch.len_utf8();
    }
    let word = &text[start..range.end];
    let name_end = |from: usize| {
        word[from..]
            .find(|c| !name_char(c))
            .map_or(word.len(), |n| from + n)
    };
    match word.chars().next() {
        Some('@') => {
            let end = name_end(1);
            let name = &word[1..end];
            if (4..=32).contains(&name.len()) && name.is_ascii() {
                out.push((start..start + end, Found::Mention));
            }
            return;
        }
        Some('#') => {
            let end = name_end(1);
            if end > 1 && word[1..end].chars().any(|c| !c.is_ascii_digit()) {
                out.push((start..start + end, Found::Hashtag));
            }
            return;
        }
        Some('/') if commands => {
            let end = name_end(1);
            if end > 1 && word[1..end].is_ascii() && !word[end..].starts_with('/') {
                out.push((start..start + end, Found::BotCommand));
            }
            return;
        }
        _ => {}
    }
    // The end's punctuation is not of the link; a closing bracket is when one opens.
    let mut link = word;
    while let Some(last) = link.chars().next_back() {
        let bracket = matches!(last, ')' | ']' | '}');
        let open = match last {
            ')' => '(',
            ']' => '[',
            _ => '{',
        };
        let cut = ".,;:!?\"'»”…>|".contains(last)
            || (bracket && link.matches(open).count() < link.matches(last).count());
        if !cut {
            break;
        }
        link = &link[..link.len() - last.len_utf8()];
    }
    let lower = link.to_lowercase();
    let scheme = ["https://", "http://", "tg://", "ton://"]
        .into_iter()
        .find(|s| lower.starts_with(s));
    let rest = &link[scheme.map_or(0, str::len)..];
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..host_end];
    let host_only = host.split(':').next().unwrap_or(host);
    let mut parts = host_only.rsplit('.');
    let domain = parts.next().unwrap_or_default().to_lowercase();
    let named = host_only.contains('.')
        && host_only.split('.').all(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
        });
    let known = DOMAINS.contains(&domain.as_str());
    if scheme.is_none()
        && let Some(at) = link.find('@')
    {
        let (user, host) = (&link[..at], &link[at + 1..]);
        let user_ok = !user.is_empty()
            && user
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c));
        let host_ok = host.contains('.')
            && host
                .rsplit('.')
                .next()
                .is_some_and(|d| DOMAINS.contains(&d.to_lowercase().as_str()));
        if external && user_ok && host_ok {
            out.push((start..start + link.len(), Found::Email));
        }
        return;
    }
    let internal = matches!(scheme, Some("tg://" | "ton://"))
        || ["t.me", "telegram.me", "telegram.dog", "telesco.pe"]
            .iter()
            .any(|h| {
                host_only.eq_ignore_ascii_case(h) || {
                    let low = host_only.to_lowercase();
                    low.ends_with(&format!(".{h}"))
                }
            });
    let good = match scheme {
        Some("tg://" | "ton://") => !rest.is_empty(),
        Some(_) => named,
        None => named && known,
    };
    if good && (external || internal) {
        out.push((start..start + link.len(), Found::Url));
    }
}

/// How many messages of each kind a chat has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub photos: i32,
    pub videos: i32,
    pub files: i32,
    pub music: i32,
    pub links: i32,
    pub polls: i32,
    pub voice: i32,
    pub gifs: i32,
}

impl Counts {
    const FILTERS: [MediaFilter; 8] = [
        MediaFilter::Photo,
        MediaFilter::Video,
        MediaFilter::File,
        MediaFilter::Music,
        MediaFilter::Link,
        MediaFilter::Poll,
        MediaFilter::RoundVoice,
        MediaFilter::Gif,
    ];

    pub fn of(&self, filter: MediaFilter) -> i32 {
        match filter {
            MediaFilter::Photo => self.photos,
            MediaFilter::Video => self.videos,
            MediaFilter::File => self.files,
            MediaFilter::Music => self.music,
            MediaFilter::Link => self.links,
            MediaFilter::Poll => self.polls,
            MediaFilter::RoundVoice | MediaFilter::Voice | MediaFilter::Round => self.voice,
            MediaFilter::Gif => self.gifs,
        }
    }

    pub fn set(&mut self, filter: MediaFilter, count: i32) {
        *match filter {
            MediaFilter::Photo => &mut self.photos,
            MediaFilter::Video => &mut self.videos,
            MediaFilter::File => &mut self.files,
            MediaFilter::Music => &mut self.music,
            MediaFilter::Link => &mut self.links,
            MediaFilter::Poll => &mut self.polls,
            MediaFilter::RoundVoice | MediaFilter::Voice | MediaFilter::Round => &mut self.voice,
            MediaFilter::Gif => &mut self.gifs,
        } = count;
    }

    pub fn add(&mut self, other: &Counts) {
        for f in Self::FILTERS {
            self.set(f, self.of(f) + other.of(f));
        }
    }

    pub fn write(&self) -> Vec<u8> {
        let list: Vec<String> = Self::FILTERS
            .iter()
            .map(|f| self.of(*f).to_string())
            .collect();
        list.join(" ").into_bytes()
    }

    pub fn read(bytes: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(bytes).ok()?;
        let mut out = Self::default();
        let mut parts = text.split(' ');
        for f in Self::FILTERS {
            out.set(f, parts.next()?.parse().ok()?);
        }
        Some(out)
    }
}

/// The key the counters are kept under in the cache.
pub fn counts_key(peer: PeerKey, topic: Option<i32>) -> String {
    let topic = topic.map(|t| format!(":{t}")).unwrap_or_default();
    format!("profile_counts:{}:{}{topic}", peer.kind as i64, peer.id)
}

/// `messages.getSearchCounters`.
pub async fn counts(client: &Client, peer: enums::InputPeer, topic: Option<i32>) -> Result<Counts> {
    let filters: Vec<_> = Counts::FILTERS.iter().map(|f| f.tl()).collect();
    let answer = client
        .invoke(&functions::messages::GetSearchCounters {
            peer,
            saved_peer_id: None,
            top_msg_id: topic,
            filters: filters.clone(),
        })
        .await?;
    let mut out = Counts::default();
    for enums::messages::SearchCounter::SearchCounter(c) in &answer {
        if let Some(i) = filters
            .iter()
            .position(|f| f.constructor_id() == c.filter.constructor_id())
        {
            out.set(Counts::FILTERS[i], c.count);
        }
    }
    Ok(out)
}

/// A page of a chat's media of one kind.
pub async fn media(
    client: &Client,
    peer: enums::InputPeer,
    topic: Option<i32>,
    filter: MediaFilter,
    query: &str,
    at: PageAt,
) -> Result<FoundMessages> {
    crate::search::in_chat_filtered(client, peer, (topic, filter.tl(), MEDIA_PAGE), query, at).await
}

/// `messages.getCommonChats` after `max_id`.
pub async fn common_groups(
    client: &Client,
    user: enums::InputUser,
    max_id: i64,
) -> Result<Vec<PeerRow>> {
    let answer = client
        .invoke(&functions::messages::GetCommonChats {
            user_id: user,
            max_id,
            limit: COMMON_PAGE,
        })
        .await?;
    Ok(chat_rows(&answer).0)
}

fn chat_rows(answer: &enums::messages::Chats) -> (Vec<PeerRow>, i32) {
    let (chats, count) = match answer {
        enums::messages::Chats::Chats(c) => (&c.chats, c.chats.len() as i32),
        enums::messages::Chats::Slice(c) => (&c.chats, c.count),
    };
    (chats.iter().filter_map(convert::chat_row).collect(), count)
}

/// Channels like this one (`channels.getChannelRecommendations`) or bots
/// (`bots.getBotRecommendations`), and how many there are for Premium.
pub async fn similar(client: &Client, peer: enums::InputPeer) -> Result<(Vec<PeerRow>, i32)> {
    match peer {
        enums::InputPeer::Channel(c) => {
            let channel = types::InputChannel {
                channel_id: c.channel_id,
                access_hash: c.access_hash,
            };
            let answer = client
                .invoke(&functions::channels::GetChannelRecommendations {
                    channel: Some(channel.into()),
                })
                .await?;
            Ok(chat_rows(&answer))
        }
        enums::InputPeer::User(u) => {
            let answer = client
                .invoke(&functions::bots::GetBotRecommendations {
                    bot: input_user(&u),
                })
                .await?;
            let (users, count) = match answer {
                enums::users::Users::Users(u) => (u.users.clone(), u.users.len() as i32),
                enums::users::Users::Slice(u) => (u.users.clone(), u.count),
            };
            Ok((users.iter().filter_map(convert::user_row).collect(), count))
        }
        _ => Ok((Vec::new(), 0)),
    }
}

fn input_user(u: &types::InputPeerUser) -> enums::InputUser {
    enums::InputUser::InputUser(types::InputUser {
        user_id: u.user_id,
        access_hash: u.access_hash,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Role {
    #[default]
    Member,
    Admin,
    Creator,
}

/// A row of a members list.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub peer: PeerKey,
    pub role: Role,
    /// The admin's own title.
    pub rank: Option<String>,
}

#[derive(Debug, Default)]
pub struct Members {
    pub list: Vec<Member>,
    pub peers: Vec<PeerRow>,
    /// All there are, more pages included.
    pub total: i32,
}

/// Whom a members list shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MembersOf {
    Recent,
    Admins,
    Query(String),
}

fn channel_member(p: &enums::ChannelParticipant) -> Option<Member> {
    use enums::ChannelParticipant as P;
    let member = |id: i64, role, rank: &Option<String>| Member {
        peer: PeerKey::user(id),
        role,
        rank: rank.clone().filter(|r| !r.is_empty()),
    };
    Some(match p {
        P::ChannelParticipant(p) => member(p.user_id, Role::Member, &p.rank),
        P::ChannelParticipantSelf(p) => member(p.user_id, Role::Member, &p.rank),
        P::Creator(p) => member(p.user_id, Role::Creator, &p.rank),
        P::Admin(p) => member(p.user_id, Role::Admin, &p.rank),
        _ => return None,
    })
}

/// A page of a group's or channel's members (`channels.getParticipants`), or all
/// of a basic group's.
pub async fn members(
    client: &Client,
    group: &enums::InputPeer,
    of: &MembersOf,
    offset: i32,
) -> Result<Members> {
    match group {
        enums::InputPeer::Chat(c) => {
            let enums::messages::ChatFull::ChatFull(full) = client
                .invoke(&functions::messages::GetFullChat { chat_id: c.chat_id })
                .await?;
            let list = basic_members(&full.full_chat);
            Ok(Members {
                total: list.len() as i32,
                list,
                peers: full.users.iter().filter_map(convert::user_row).collect(),
            })
        }
        enums::InputPeer::Channel(c) => {
            let filter = match of {
                MembersOf::Recent => enums::ChannelParticipantsFilter::ChannelParticipantsRecent,
                MembersOf::Admins => enums::ChannelParticipantsFilter::ChannelParticipantsAdmins,
                MembersOf::Query(q) => types::ChannelParticipantsSearch { q: q.clone() }.into(),
            };
            let answer = client
                .invoke(&functions::channels::GetParticipants {
                    channel: types::InputChannel {
                        channel_id: c.channel_id,
                        access_hash: c.access_hash,
                    }
                    .into(),
                    filter,
                    offset,
                    limit: MEMBERS_PAGE,
                    hash: 0,
                })
                .await?;
            let enums::channels::ChannelParticipants::ChannelParticipants(p) = answer else {
                return Ok(Members::default());
            };
            Ok(Members {
                list: p.participants.iter().filter_map(channel_member).collect(),
                peers: p.users.iter().filter_map(convert::user_row).collect(),
                total: p.count,
            })
        }
        _ => Ok(Members::default()),
    }
}

/// A basic group's members from its full info.
pub fn basic_members(full: &enums::ChatFull) -> Vec<Member> {
    let enums::ChatFull::ChatFull(f) = full else {
        return Vec::new();
    };
    let enums::ChatParticipants::ChatParticipants(p) = &f.participants else {
        return Vec::new();
    };
    p.participants
        .iter()
        .map(|p| {
            let (id, role, rank) = match p {
                enums::ChatParticipant::ChatParticipant(p) => (p.user_id, Role::Member, &p.rank),
                enums::ChatParticipant::Creator(p) => (p.user_id, Role::Creator, &p.rank),
                enums::ChatParticipant::Admin(p) => (p.user_id, Role::Admin, &p.rank),
            };
            Member {
                peer: PeerKey::user(id),
                role,
                rank: rank.clone().filter(|r| !r.is_empty()),
            }
        })
        .collect()
}

/// A color of profiles: the background's one or two colors, light and dark.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileColor {
    pub id: u8,
    pub light: Vec<u32>,
    pub dark: Vec<u32>,
}

/// `help.getPeerProfileColors`.
pub async fn colors(client: &Client) -> Result<Vec<ProfileColor>> {
    let answer = client
        .invoke(&functions::help::GetPeerProfileColors { hash: 0 })
        .await?;
    let enums::help::PeerColors::PeerColors(list) = answer else {
        return Ok(Vec::new());
    };
    let bg = |set: &Option<enums::help::PeerColorSet>| match set {
        Some(enums::help::PeerColorSet::PeerColorProfileSet(s)) => {
            s.bg_colors.iter().map(|c| *c as u32 & 0xff_ff_ff).collect()
        }
        _ => Vec::new(),
    };
    Ok(list
        .colors
        .iter()
        .filter_map(|enums::help::PeerColorOption::PeerColorOption(o)| {
            let light: Vec<u32> = bg(&o.colors);
            let dark = bg(&o.dark_colors);
            Some(ProfileColor {
                id: u8::try_from(o.color_id).ok()?,
                dark: if dark.is_empty() { light.clone() } else { dark },
                light,
            })
        })
        .collect())
}

pub fn write_colors(list: &[ProfileColor]) -> Vec<u8> {
    let hex = |l: &[u32]| {
        let one: Vec<String> = l.iter().map(|c| format!("{c:x}")).collect();
        one.join(",")
    };
    let rows: Vec<String> = list
        .iter()
        .map(|c| format!("{} {} {}", c.id, hex(&c.light), hex(&c.dark)))
        .collect();
    rows.join("\n").into_bytes()
}

pub fn read_colors(bytes: &[u8]) -> Vec<ProfileColor> {
    let hex = |s: &str| {
        s.split(',')
            .filter_map(|c| u32::from_str_radix(c, 16).ok())
            .collect()
    };
    std::str::from_utf8(bytes)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut parts = line.split(' ');
            Some(ProfileColor {
                id: parts.next()?.parse().ok()?,
                light: hex(parts.next()?),
                dark: hex(parts.next()?),
            })
        })
        .collect()
}

/// Seconds from UTC of the time zones (`help.getTimezonesList`).
pub async fn timezones(client: &Client) -> Result<Vec<(String, i32)>> {
    let answer = client
        .invoke(&functions::help::GetTimezonesList { hash: 0 })
        .await?;
    Ok(match answer {
        enums::help::TimezonesList::TimezonesList(l) => l
            .timezones
            .iter()
            .map(|enums::Timezone::Timezone(t)| (t.id.clone(), t.utc_offset))
            .collect(),
        _ => Vec::new(),
    })
}

/// A user's full info (`users.getFullUser`).
pub async fn full_user(client: &Client, user: enums::InputUser) -> Result<enums::users::UserFull> {
    Ok(client
        .invoke(&functions::users::GetFullUser { id: user })
        .await?)
}

/// `contacts.block`, `contacts.unblock`.
pub async fn set_blocked(client: &Client, peer: enums::InputPeer, on: bool) -> Result<()> {
    if on {
        client
            .invoke(&functions::contacts::Block {
                my_stories_from: false,
                until_date: None,
                id: peer,
            })
            .await?;
    } else {
        client
            .invoke(&functions::contacts::Unblock {
                my_stories_from: false,
                id: peer,
            })
            .await?;
    }
    Ok(())
}

impl Sync {
    pub fn input_user(&self, peer: PeerKey) -> Option<enums::InputUser> {
        match self.input_peer(peer)? {
            enums::InputPeer::User(u) => Some(input_user(&u)),
            enums::InputPeer::InputPeerSelf => Some(enums::InputUser::InputUserSelf),
            _ => None,
        }
    }

    /// Keeps a user's full info and the people and chats that came with it.
    pub fn keep_full_user(&mut self, peer: PeerKey, full: &enums::users::UserFull) -> Result<()> {
        let enums::users::UserFull::UserFull(full) = full;
        let rows: Vec<PeerRow> = full
            .users
            .iter()
            .filter_map(convert::user_row)
            .chain(full.chats.iter().filter_map(convert::chat_row))
            .collect();
        self.store_peers(&rows)?;
        if let Some(raw) = convert::raw(&full.full_user) {
            self.store.write(|w| w.put_peer_full(peer, &raw))?;
        }
        Ok(())
    }

    /// The person is blocked or not: the cached full info says so too.
    pub fn mark_blocked(&mut self, peer: PeerKey, on: bool) -> Result<()> {
        let full = self.store.peer_full(peer)?;
        if let Some(enums::UserFull::UserFull(mut f)) = describe::parse(&full) {
            f.blocked = on;
            if let Some(raw) = convert::raw(&enums::UserFull::UserFull(f)) {
                self.store.write(|w| w.put_peer_full(peer, &raw))?;
            }
        }
        Ok(())
    }

    /// `contacts.deleteContacts`.
    pub async fn delete_contact(&mut self, peer: PeerKey) -> Result<Applied> {
        let Some(id) = self.input_user(peer) else {
            return Ok(Applied::default());
        };
        let updates = self
            .client()
            .invoke(&functions::contacts::DeleteContacts { id: vec![id] })
            .await?;
        self.feed(updates).await
    }

    /// `contacts.addContact` (`EditContactBox`): names a person and adds them.
    pub async fn add_contact(
        &mut self,
        peer: PeerKey,
        (first, last): (String, String),
        share_phone: bool,
    ) -> Result<Applied> {
        let Some(id) = self.input_user(peer) else {
            return Ok(Applied::default());
        };
        let updates = self
            .client()
            .invoke(&functions::contacts::AddContact {
                add_phone_privacy_exception: share_phone,
                id,
                first_name: first,
                last_name: last,
                phone: String::new(),
                note: None,
            })
            .await?;
        self.feed(updates).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(text: &str) -> Vec<(&str, Found)> {
        find_links(text, true, true)
            .into_iter()
            .map(|(r, k)| (&text[r], k))
            .collect()
    }

    #[test]
    fn finds_links_in_plain_text() {
        assert_eq!(
            links("Канал: @durov, сайт (https://example.com/a(b)). Почта: me@mail.ru!"),
            [
                ("@durov", Found::Mention),
                ("https://example.com/a(b)", Found::Url),
                ("me@mail.ru", Found::Email),
            ]
        );
        assert_eq!(
            links("t.me/telegram #новости #123 /help file.txt v1.2"),
            [
                ("t.me/telegram", Found::Url),
                ("#новости", Found::Hashtag),
                ("/help", Found::BotCommand),
            ]
        );
        // A person without Premium: only Telegram's own links.
        let text = "example.com t.me/a @abc @abcd";
        let own: Vec<_> = find_links(text, false, false)
            .into_iter()
            .map(|(r, _)| &text[r])
            .collect();
        assert_eq!(own, ["t.me/a", "@abcd"]);
    }

    #[test]
    fn birthdays_and_ages() {
        let b = Birthday {
            day: 10,
            month: 10,
            year: Some(1984),
        };
        assert_eq!(b.age((2026, 10, 9)), Some(41));
        assert_eq!(b.age((2026, 10, 10)), Some(42));
        assert!(b.is_today((2026, 10, 10)));
        assert_eq!(b.age((1980, 1, 1)), None);
    }

    #[test]
    fn working_hours() {
        let h = WorkingHours {
            timezone: String::new(),
            // Monday 10-18, Tuesday the whole day, Friday 22 till 2 at night.
            intervals: vec![(600, 1080), (DAY, 2 * DAY), (4 * DAY + 1320, 5 * DAY + 120)],
        };
        assert_eq!(h.day_text(0, 0), "10:00 - 18:00");
        assert_eq!(h.day_text(1, 0), "open 24 hours");
        assert_eq!(h.day_text(2, 0), "closed");
        assert_eq!(h.day_text(4, 0), "22:00 - 02:00 (next day)");
        assert_eq!(h.day_text(0, 120), "12:00 - 20:00");
        assert_eq!(h.opens_in(0, 700), 0);
        assert_eq!(h.opens_in(0, 540), 60);
        assert_eq!(h.opens_in(0, 2 * DAY), 2 * DAY + 1320);
        // Over the end of the week.
        let sunday = WorkingHours {
            timezone: String::new(),
            intervals: vec![(6 * DAY + 1380, 7 * DAY)],
        };
        assert_eq!(sunday.shifted(30), [(0, 30), (6 * DAY + 1410, WEEK)]);
        assert_eq!(sunday.shifted(120), [(60, 120)]);
    }

    #[test]
    fn counts_are_kept() {
        let mut c = Counts::default();
        c.set(MediaFilter::Gif, 7);
        c.set(MediaFilter::Photo, 1200);
        assert_eq!(Counts::read(&c.write()), Some(c));
        assert_eq!(Counts::read(b"1 2"), None);
    }

    #[test]
    fn colors_are_kept() {
        let list = vec![ProfileColor {
            id: 5,
            light: vec![0x123456, 0xffffff],
            dark: vec![0x1],
        }];
        assert_eq!(read_colors(&write_colors(&list)), list);
    }
}
