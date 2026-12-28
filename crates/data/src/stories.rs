//! Who has stories, how many and how many of them are unseen (tdesktop's
//! `Data::Stories`, its sources only: the stories themselves are not shown
//! yet). [`Stories`] is a pure state machine; the requests are at the end.

use std::collections::{BTreeMap, HashMap, HashSet};

use tdr_api::Client;
use tdr_storage::{PeerKey, PeerKind, PeerRow};
use tdr_tl::{enums, functions, types};

use crate::{Result, SERVICE_NOTIFICATIONS_ID, Sync, convert, describe};

/// One story of a peer (`StoryIdDates`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Dates {
    date: i32,
    expires: i32,
    live: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Source {
    ids: BTreeMap<i32, Dates>,
    about: About,
}

/// What the lists need to know about a peer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct About {
    /// Its stories are in the archive (`hasStoriesHidden`).
    pub hidden: bool,
    pub premium: bool,
    /// It is in the strip at all (`appendToStrip`): our channels, contacts,
    /// bots; everyone the server's list names.
    pub listed: bool,
}

/// How many stories a peer has now (`PaintOutlineSegments`'s input).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub total: u32,
    pub unread: u32,
    /// A live story goes on.
    pub live: bool,
}

/// What an update did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    None,
    Changed,
    /// A story of a peer we know nothing of: ask for all of them
    /// (`requestPeerStories`).
    Ask,
}

/// The server's answers of one load.
#[derive(Debug, Default)]
pub struct Loaded {
    pub peers: Vec<PeerRow>,
    pub stories: Vec<types::PeerStories>,
    /// The lists in it are whole: what was known before is dropped.
    pub all: bool,
    /// `stories.getAllReadPeerStories`.
    pub read: Vec<(PeerKey, i32)>,
    /// The newest story of peers that are not in the lists (`RecentStory`).
    pub recent: Vec<(PeerKey, i32, bool)>,
}

#[derive(Debug, Default)]
pub struct Stories {
    me: Option<PeerKey>,
    sources: HashMap<PeerKey, Source>,
    read_till: HashMap<PeerKey, i32>,
    /// Peers outside the lists: the newest story's id, live.
    recent: HashMap<PeerKey, (i32, bool)>,
}

fn dates(story: &enums::StoryItem) -> Option<(i32, Dates)> {
    Some(match story {
        enums::StoryItem::StoryItem(s) => (
            s.id,
            Dates {
                date: s.date,
                expires: s.expire_date,
                live: matches!(s.media, enums::MessageMedia::VideoStream(_)),
            },
        ),
        enums::StoryItem::Skipped(s) => (
            s.id,
            Dates {
                date: s.date,
                expires: s.expire_date,
                live: s.live,
            },
        ),
        enums::StoryItem::Deleted(_) => return None,
    })
}

impl Stories {
    pub fn new(me: PeerKey) -> Self {
        Self {
            me: Some(me),
            ..Default::default()
        }
    }

    /// `parseAndApply(MTPPeerStories)`: all current stories of a peer.
    pub fn put(&mut self, stories: &types::PeerStories, about: About, now: i32) {
        let peer = convert::peer_key(&stories.peer);
        let ids: BTreeMap<_, _> = stories
            .stories
            .iter()
            .filter_map(dates)
            .filter(|(_, d)| d.expires > now)
            .collect();
        let Some((&last, _)) = ids.last_key_value() else {
            self.sources.remove(&peer);
            self.recent.remove(&peer);
            return;
        };
        let till = if Some(peer) == self.me {
            last
        } else {
            stories.max_read_id.unwrap_or(0)
        };
        self.read(peer, till);
        self.recent.remove(&peer);
        self.sources.insert(peer, Source { ids, about });
    }

    /// `updateStory`.
    pub fn update(&mut self, peer: PeerKey, story: &enums::StoryItem, now: i32) -> Change {
        let known = self.sources.contains_key(&peer);
        let deleted = match (story, dates(story)) {
            (enums::StoryItem::Deleted(d), _) => Some(d.id),
            (_, Some((id, d))) if d.expires <= now => Some(id),
            _ => None,
        };
        if let Some(id) = deleted {
            return if self.remove(peer, id) {
                Change::Changed
            } else {
                Change::None
            };
        }
        if !known {
            return Change::Ask;
        }
        let Some((id, dates)) = dates(story) else {
            return Change::None;
        };
        let source = self.sources.get_mut(&peer).expect("known");
        let was = source.ids.insert(id, dates);
        if Some(peer) == self.me {
            self.read(peer, id);
        }
        if was == Some(dates) {
            Change::None
        } else {
            Change::Changed
        }
    }

    fn remove(&mut self, peer: PeerKey, id: i32) -> bool {
        let Some(source) = self.sources.get_mut(&peer) else {
            return false;
        };
        let removed = source.ids.remove(&id).is_some();
        if source.ids.is_empty() {
            self.sources.remove(&peer);
        }
        removed
    }

    /// `bumpReadTill`; whether it moved.
    pub fn read(&mut self, peer: PeerKey, till: i32) -> bool {
        let known = self.read_till.entry(peer).or_insert(0);
        let moved = *known < till;
        *known = till.max(*known);
        moved
    }

    /// Stories whose time is over leave (`checkExpired`); whether any did.
    pub fn expire(&mut self, now: i32) -> bool {
        let mut any = false;
        self.sources.retain(|_, s| {
            let was = s.ids.len();
            s.ids.retain(|_, d| d.expires > now);
            any |= s.ids.len() != was;
            !s.ids.is_empty()
        });
        any
    }

    /// When the next story expires.
    pub fn next_expiry(&self) -> Option<i32> {
        self.sources
            .values()
            .flat_map(|s| s.ids.values().map(|d| d.expires))
            .min()
    }

    fn counts_of(&self, peer: PeerKey, source: &Source) -> Counts {
        let till = self.read_till.get(&peer).copied().unwrap_or(0);
        Counts {
            total: source.ids.len() as u32,
            unread: source.ids.range(till.saturating_add(1)..).count() as u32,
            live: source.ids.values().any(|d| d.live),
        }
    }

    /// Everyone with stories now, for the rings around userpics.
    pub fn counts(&self) -> HashMap<PeerKey, Counts> {
        let recent = self.recent.iter().map(|(&peer, &(id, live))| {
            let till = self.read_till.get(&peer).copied().unwrap_or(0);
            let counts = Counts {
                total: 1,
                unread: u32::from(id > till),
                live,
            };
            (peer, counts)
        });
        let sources = self
            .sources
            .iter()
            .map(|(&peer, s)| (peer, self.counts_of(peer, s)));
        recent.chain(sources).collect()
    }

    /// A list of the strip, in tdesktop's order (`Stories::sort`): ours, the
    /// unseen ones, Premium users, the newest.
    pub fn list(&self, hidden: bool) -> Vec<(PeerKey, Counts)> {
        let mut out: Vec<_> = self
            .sources
            .iter()
            .filter(|(_, s)| s.about.listed && s.about.hidden == hidden)
            .map(|(&peer, s)| {
                let counts = self.counts_of(peer, s);
                let last = s.ids.last_key_value().map_or(0, |(_, d)| d.date);
                let first = s.about.premium || peer == PeerKey::user(SERVICE_NOTIFICATIONS_ID);
                let key = (
                    Some(peer) == self.me,
                    counts.unread > 0,
                    first,
                    last,
                    peer.id,
                );
                (key, peer, counts)
            })
            .collect();
        out.sort_by_key(|e| std::cmp::Reverse(e.0));
        out.into_iter().map(|(_, peer, c)| (peer, c)).collect()
    }
}

/// `Stories::parseAndApply`'s `appendToStrip` and the peer's flags.
fn about(row: Option<&PeerRow>, me: PeerKey, from_list: bool) -> About {
    let Some(row) = row else {
        return About {
            listed: from_list,
            ..Default::default()
        };
    };
    let info = describe::peer_info(row);
    About {
        hidden: info.stories_hidden,
        premium: info.premium,
        listed: if row.key.kind == PeerKind::User {
            from_list
                || row.key == me
                || info.contact
                || info.kind == describe::PeerKind::Bot
                || row.key == PeerKey::user(SERVICE_NOTIFICATIONS_ID)
        } else {
            !info.left
        },
    }
}

impl Sync {
    pub fn stories(&self) -> &Stories {
        &self.stories
    }

    pub(crate) fn apply_stories(&mut self, updates: Vec<enums::Update>, now: i32) {
        for update in updates {
            match update {
                enums::Update::Story(u) => {
                    let peer = convert::peer_key(&u.peer);
                    match self.stories.update(peer, &u.story, now) {
                        Change::Changed => self.stories_changed = true,
                        Change::Ask => {
                            self.stories_to_ask.insert(peer);
                        }
                        Change::None => {}
                    }
                }
                enums::Update::ReadStories(u) => {
                    self.stories_changed |= self.stories.read(convert::peer_key(&u.peer), u.max_id);
                }
                _ => {}
            }
        }
    }

    /// Whether the lists changed since the last call.
    pub fn take_stories_changed(&mut self) -> bool {
        std::mem::take(&mut self.stories_changed)
    }

    /// Whether all lists must be asked for (once).
    pub fn take_stories_stale(&mut self) -> bool {
        std::mem::take(&mut self.stories_stale)
    }

    /// Whose stories to ask for after an update.
    pub fn take_stories_to_ask(&mut self) -> Vec<enums::InputPeer> {
        let peers: HashSet<PeerKey> = std::mem::take(&mut self.stories_to_ask);
        peers
            .into_iter()
            .filter_map(|p| self.input_peer(p))
            .collect()
    }

    /// The stories whose time is over leave.
    pub fn expire_stories(&mut self, now: i32) {
        self.stories_changed |= self.stories.expire(now);
    }

    /// Chats whose cached user or channel had a story when it was stored: the
    /// server is asked whether they still do.
    pub fn story_candidates(&self, peers: impl Iterator<Item = PeerKey>) -> Vec<enums::InputPeer> {
        peers
            .filter(|p| p.kind != PeerKind::Chat)
            .filter(|&p| {
                let row = self.store.peer(p).ok().flatten();
                row.is_some_and(|r| describe::peer_info(&r).recent_story)
            })
            .filter_map(|p| self.input_peer(p))
            .take(MAX_IDS)
            .collect()
    }

    pub fn apply_loaded_stories(&mut self, loaded: &Loaded, now: i32) -> Result<()> {
        self.store_peers(&loaded.peers)?;
        let me = PeerKey::user(self.self_id);
        if loaded.all {
            let read_till = std::mem::take(&mut self.stories.read_till);
            self.stories = Stories::new(me);
            self.stories.read_till = read_till;
        }
        for &(peer, till) in &loaded.read {
            self.stories.read(peer, till);
        }
        for s in &loaded.stories {
            let peer = convert::peer_key(&s.peer);
            let row = self.store.peer(peer).ok().flatten();
            let about = about(row.as_ref(), me, loaded.all);
            self.stories.put(s, about, now);
        }
        for &(peer, id, live) in &loaded.recent {
            if !self.stories.sources.contains_key(&peer) && peer != me {
                self.stories.recent.insert(peer, (id, live));
            }
        }
        self.stories_changed = true;
        Ok(())
    }
}

/// How many peers one `stories.getPeerMaxIDs` asks about.
const MAX_IDS: usize = 100;
/// Pages of one list: a server that never ends must not hold us.
const MAX_PAGES: usize = 20;

fn rows(chats: &[enums::Chat], users: &[enums::User]) -> Vec<PeerRow> {
    chats
        .iter()
        .filter_map(convert::chat_row)
        .chain(users.iter().filter_map(convert::user_row))
        .collect()
}

/// Both lists (`stories.getAllStories`), what was seen, and the newest
/// stories of `others`.
pub async fn load_all(client: &Client, others: Vec<enums::InputPeer>) -> Result<Loaded> {
    let mut out = Loaded {
        all: true,
        ..Default::default()
    };
    for hidden in [false, true] {
        let mut state = None;
        for _ in 0..MAX_PAGES {
            let answer = client
                .invoke(&functions::stories::GetAllStories {
                    next: state.is_some(),
                    hidden,
                    state: state.clone(),
                })
                .await?;
            let enums::stories::AllStories::AllStories(page) = answer else {
                break;
            };
            out.peers.extend(rows(&page.chats, &page.users));
            out.stories.extend(page.peer_stories.into_iter().map(|p| {
                let enums::PeerStories::PeerStories(p) = p;
                *p
            }));
            if !page.has_more {
                break;
            }
            state = Some(page.state);
        }
    }
    if !others.is_empty() {
        let answer = client
            .invoke(&functions::stories::GetAllReadPeerStories {})
            .await?;
        if let enums::Updates::Updates(u) = answer {
            out.read = u
                .updates
                .iter()
                .filter_map(|u| match u {
                    enums::Update::ReadStories(r) => Some((convert::peer_key(&r.peer), r.max_id)),
                    _ => None,
                })
                .collect();
        }
        let keys: Vec<_> = others.iter().map(input_key).collect();
        let recent = client
            .invoke(&functions::stories::GetPeerMaxIDs { id: others })
            .await?;
        out.recent = keys
            .into_iter()
            .zip(&recent)
            .filter_map(|(key, r)| {
                let enums::RecentStory::RecentStory(r) = r;
                Some((key?, r.max_id.filter(|id| *id > 0)?, r.live))
            })
            .collect();
    }
    Ok(out)
}

fn input_key(peer: &enums::InputPeer) -> Option<PeerKey> {
    match peer {
        enums::InputPeer::User(u) => Some(PeerKey::user(u.user_id)),
        enums::InputPeer::Channel(c) => Some(PeerKey::channel(c.channel_id)),
        _ => None,
    }
}

/// One peer's stories (`requestPeerStories`).
pub async fn load_peer(client: &Client, peer: enums::InputPeer) -> Result<Loaded> {
    let enums::stories::PeerStories::PeerStories(answer) = client
        .invoke(&functions::stories::GetPeerStories { peer })
        .await?;
    let enums::PeerStories::PeerStories(stories) = answer.stories;
    Ok(Loaded {
        peers: rows(&answer.chats, &answer.users),
        stories: vec![*stories],
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i32 = 1000;

    fn item(id: i32, date: i32, expires: i32) -> enums::StoryItem {
        enums::StoryItem::Skipped(types::StoryItemSkipped {
            close_friends: false,
            live: false,
            id,
            date,
            expire_date: expires,
        })
    }

    fn peer_stories(id: i64, read: i32, stories: Vec<enums::StoryItem>) -> types::PeerStories {
        types::PeerStories {
            peer: enums::Peer::User(types::PeerUser { user_id: id }),
            max_read_id: Some(read),
            stories,
        }
    }

    fn listed() -> About {
        About {
            listed: true,
            ..Default::default()
        }
    }

    fn order(s: &Stories, hidden: bool) -> Vec<i64> {
        s.list(hidden).iter().map(|(p, _)| p.id).collect()
    }

    #[test]
    fn lists_are_sorted_like_tdesktop() {
        let mut s = Stories::new(PeerKey::user(1));
        s.put(&peer_stories(2, 9, vec![item(5, 900, 2000)]), listed(), NOW);
        s.put(&peer_stories(3, 0, vec![item(5, 100, 2000)]), listed(), NOW);
        s.put(&peer_stories(1, 0, vec![item(5, 50, 2000)]), listed(), NOW);
        let premium = About {
            premium: true,
            ..listed()
        };
        s.put(&peer_stories(4, 9, vec![item(5, 10, 2000)]), premium, NOW);
        let hidden = About {
            hidden: true,
            ..listed()
        };
        s.put(&peer_stories(5, 0, vec![item(1, 1, 2000)]), hidden, NOW);
        // Ours, the unseen one, the Premium user, the rest.
        assert_eq!(order(&s, false), [1, 3, 4, 2]);
        assert_eq!(order(&s, true), [5]);
        // Our own are never unseen.
        assert_eq!(s.list(false)[0].1.unread, 0);
    }

    #[test]
    fn reading_and_expiring() {
        let peer = PeerKey::user(2);
        let mut s = Stories::new(PeerKey::user(1));
        let stories = vec![item(3, 1, 1500), item(4, 2, 1600), item(2, 0, 900)];
        s.put(&peer_stories(2, 3, stories), listed(), NOW);
        let counts = s.counts()[&peer];
        assert_eq!((counts.total, counts.unread), (2, 1));
        assert!(s.read(peer, 4));
        assert!(!s.read(peer, 3));
        assert_eq!(s.counts()[&peer].unread, 0);
        assert_eq!(s.next_expiry(), Some(1500));
        assert!(s.expire(1500));
        assert_eq!(s.counts()[&peer].total, 1);
        assert!(s.expire(1600));
        assert!(s.counts().is_empty());
    }

    #[test]
    fn updates_add_and_delete() {
        let peer = PeerKey::user(2);
        let mut s = Stories::new(PeerKey::user(1));
        assert_eq!(s.update(peer, &item(1, 1, 2000), NOW), Change::Ask);
        s.put(&peer_stories(2, 0, vec![item(1, 1, 2000)]), listed(), NOW);
        assert_eq!(s.update(peer, &item(1, 1, 2000), NOW), Change::None);
        assert_eq!(s.update(peer, &item(2, 5, 2000), NOW), Change::Changed);
        assert_eq!(s.counts()[&peer].total, 2);
        let deleted = |id| enums::StoryItem::Deleted(types::StoryItemDeleted { id });
        assert_eq!(s.update(peer, &deleted(7), NOW), Change::None);
        assert_eq!(s.update(peer, &deleted(1), NOW), Change::Changed);
        assert_eq!(s.update(peer, &deleted(2), NOW), Change::Changed);
        assert!(s.list(false).is_empty());
    }
}
