//! Communities: their chats as one item of the chat list, and what the open list
//! and the community's box show (`Data::CommunityInfo`, `SetupCommunityContent`).

use super::*;

/// `kShowChatNamesCount`.
const SHOW_NAMES: usize = 20;

/// The chats of a community, for its open list and its box.
#[derive(Debug, Clone)]
pub struct CommunityView {
    /// Its name and userpic.
    pub item: DialogItem,
    /// "Show as One Chat".
    pub collapsed: bool,
    /// How many chats it has ("3 chats").
    pub chats: i32,
    /// "Chats you are in", newest first.
    pub joined: Vec<DialogItem>,
    /// "Chats you can view".
    pub viewable: Vec<DialogItem>,
    /// "Hidden chats" and those to be asked to join.
    pub requestable: Vec<Requestable>,
}

/// A chat of the community we neither are in nor can read
/// (`ShowCommunityChatJoinConfirm`).
#[derive(Debug, Clone)]
pub struct Requestable {
    pub item: DialogItem,
    /// Only invited members see it; its creator may still join.
    pub hidden: bool,
}

/// "... added this group to the ... community" as a card
/// (`GenerateCommunityAddedMedia`).
#[derive(Debug, Clone)]
pub struct CommunityCard {
    pub item: DialogItem,
    /// The text's parts, names bold.
    pub text: Vec<(String, bool)>,
}

impl PartialEq for CommunityCard {
    fn eq(&self, other: &Self) -> bool {
        self.item.peer == other.item.peer
            && self.item.photo == other.item.photo
            && self.text == other.text
    }
}

impl CommunityCard {
    pub(super) fn new(item: DialogItem, from: Option<&str>, channel: bool) -> Self {
        // The names' places are marked, as they can have any characters.
        let marked = present::community_changed(from.map(|_| "\u{1}"), Some("\u{2}"), channel);
        let text = marked
            .split('*')
            .filter(|part| !part.is_empty())
            .map(|part| match part {
                "\u{1}" => (from.unwrap_or_default().to_string(), true),
                "\u{2}" => (item.name.clone(), true),
                other => (other.to_string(), false),
            })
            .collect();
        Self { item, text }
    }
}

/// The service text of a chat's change of community, or of someone who joined
/// through one; its card when it was added to a community we know.
pub(super) fn service(
    store: &Storage,
    m: &MessageRow,
    action: &describe::Service,
    channel: bool,
) -> Option<(String, Option<Arc<CommunityCard>>)> {
    let author = m.from.unwrap_or(m.peer);
    let from = (author != m.peer).then(|| peer_name(store, author));
    let known = |id: i64| {
        let row = store.peer(PeerKey::channel(id)).ok().flatten()?;
        (!row.name.is_empty()).then_some(row)
    };
    match action {
        describe::Service::JoinedViaCommunity { community } => {
            let row = known(*community)?;
            let from = from.unwrap_or_else(|| peer_name(store, author));
            let name = row.name;
            Some((
                format!("{from} joined the group via the {name} community"),
                None,
            ))
        }
        describe::Service::ChangeCommunity { community } => {
            let row = community.and_then(known);
            if community.is_some() && row.is_none() {
                let text = match &from {
                    Some(from) => format!("{from} added this group to a community."),
                    None if channel => "This channel was added to a community.".into(),
                    None => "This chat was added to a community.".into(),
                };
                return Some((text, None));
            }
            let Some(row) = row else {
                let text = present::community_changed(from.as_deref(), None, channel);
                return Some((text.replacen('*', "", 2), None));
            };
            let peer = PeerKey::channel(community.unwrap_or_default());
            let short = (author != m.peer).then(|| short_name(store, author, 0));
            let ctx = Context::load(store);
            let mut item = dialog_item(store, &empty_view(peer, row), &ctx);
            item.extra.community = Some(CommunityRow::default());
            let full = CommunityCard::new(item.clone(), from.as_deref(), channel);
            let card = CommunityCard::new(item, short.as_deref(), channel);
            let text = full.text.into_iter().map(|(part, _)| part).collect();
            Some((text, Some(Arc::new(card))))
        }
        _ => None,
    }
}

/// `Data::CommunityChatJoined`: a chat we are in, a bot we talked to.
fn joined(d: &DialogView, info: &describe::PeerInfo) -> bool {
    match d.dialog.peer.kind {
        PeerKind::User => d.dialog.top_message != 0,
        _ => !info.left,
    }
}

/// "Show as One Chat" is on and we are in it.
pub(super) fn is_collapsed(store: &Storage, id: i64) -> bool {
    collapsed_row(store, PeerKey::channel(id)).is_some()
}

fn collapsed_row(store: &Storage, key: PeerKey) -> Option<tdr_data::tdr_storage::PeerRow> {
    let row = store.peer(key).ok().flatten()?;
    let info = describe::peer_info(&row);
    (info.community == Some(true) && !info.left).then_some(row)
}

/// A collapsed community.
struct Row {
    entry: DialogView,
    /// Its chats' places in [`Groups::chats`].
    chats: Vec<usize>,
    /// How many chats are before it (the order of pinned ones).
    before: usize,
}

/// Every chat, with the communities whose chats are one row of the main list
/// (`Session::chatsListFor`): the server keeps for each of the chats whether it is
/// archived, so once ungrouped they are where they were.
pub(super) struct Groups {
    /// The main list's chats, then the archived ones; no communities.
    pub chats: Vec<DialogView>,
    rows: Vec<Row>,
    /// Chats inside of them.
    inside: HashSet<PeerKey>,
}

impl Groups {
    pub fn new(store: &Storage, all: Vec<DialogView>) -> anyhow::Result<Self> {
        let mut out = Self {
            chats: Vec::with_capacity(all.len()),
            rows: Vec::new(),
            inside: HashSet::new(),
        };
        let mut known: HashMap<i64, Option<usize>> = HashMap::new();
        let mut linked = Vec::new();
        for d in all {
            let info = d.peer.as_ref().map(describe::peer_info).unwrap_or_default();
            if info.community.is_some() {
                // The server's own entry knows whether it is pinned.
                if info.community == Some(true) && !info.left {
                    known.insert(d.dialog.peer.id, Some(out.rows.len()));
                    out.rows.push(Row {
                        entry: d,
                        chats: Vec::new(),
                        before: out.chats.len(),
                    });
                }
                continue;
            }
            if let Some(id) = info.linked_community {
                linked.push((out.chats.len(), id, joined(&d, &info)));
            }
            out.chats.push(d);
        }
        for (at, id, joined) in linked {
            let row = *known.entry(id).or_insert_with(|| {
                // One the server's list didn't name (`ensureRowInChatList`).
                let key = PeerKey::channel(id);
                collapsed_row(store, key).map(|row| {
                    out.rows.push(Row {
                        entry: empty_view(key, row),
                        chats: Vec::new(),
                        before: out.chats.len(),
                    });
                    out.rows.len() - 1
                })
            });
            if let Some(row) = row {
                out.inside.insert(out.chats[at].dialog.peer);
                if joined {
                    out.rows[row].chats.push(at);
                }
            }
        }
        Ok(out)
    }

    pub fn inside(&self, chat: PeerKey) -> bool {
        self.inside.contains(&chat)
    }

    /// The archive's chats: those of a collapsed community are not there.
    pub fn archived(&self) -> impl Iterator<Item = &DialogView> {
        self.in_folder(tdr_data::ARCHIVE_FOLDER)
            .filter(|d| !self.inside(d.dialog.peer))
    }

    /// How many archived chats their communities took.
    pub fn archived_inside(&self) -> usize {
        self.in_folder(tdr_data::ARCHIVE_FOLDER)
            .filter(|d| self.inside(d.dialog.peer))
            .count()
    }

    fn in_folder(&self, folder: i32) -> impl Iterator<Item = &DialogView> {
        self.chats
            .iter()
            .filter(move |d| d.dialog.folder_id == folder)
    }

    /// The communities' rows, with the time each is sorted by.
    pub fn rows(
        &self,
        store: &Storage,
        ctx: &Context,
    ) -> impl Iterator<Item = (PeerKey, i32, DialogItem)> {
        self.rows.iter().map(move |row| {
            let chats = row.chats.iter().map(|at| &self.chats[*at]).collect();
            let (time, item) = community_row(store, &row.entry, chats, ctx);
            (row.entry.dialog.peer, time, item)
        })
    }

    /// The first `shown` rows of "All chats": pinned in their order, the rest by
    /// time (`History::shouldBeInChatList`).
    pub fn main_list(&self, store: &Storage, ctx: &Context, shown: usize) -> Vec<DialogItem> {
        let mut communities: Vec<Option<DialogItem>> = Vec::new();
        // The row, sorted by (unpinned, its place among the pinned or by time).
        type Place<'a> = ((bool, i64), Result<&'a DialogView, usize>);
        let mut order: Vec<Place<'_>> = Vec::new();
        for (row, (_, time, item)) in self.rows.iter().zip(self.rows(store, ctx)) {
            let key = if item.pinned {
                (false, 2 * row.before as i64)
            } else {
                (true, -i64::from(time))
            };
            order.push((key, Err(communities.len())));
            communities.push(Some(item));
        }
        for (i, d) in self.chats.iter().enumerate() {
            if d.dialog.folder_id != 0 || self.inside(d.dialog.peer) {
                continue;
            }
            let key = if d.dialog.pinned {
                (false, 2 * i as i64 + 1)
            } else {
                (true, -i64::from(list_time(d)))
            };
            order.push((key, Ok(d)));
        }
        order.sort_by_key(|(key, _)| *key);
        order
            .into_iter()
            .take(shown)
            .filter_map(|(_, row)| match row {
                Ok(d) => Some(dialog_item(store, d, ctx)),
                Err(i) => communities[i].take(),
            })
            .collect()
    }
}

/// A chat without its chat list entry.
pub(super) fn empty_view(peer: PeerKey, row: tdr_data::tdr_storage::PeerRow) -> DialogView {
    DialogView {
        dialog: tdr_data::tdr_storage::DialogRow {
            peer,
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
        peer: Some(row),
        top: None,
        draft: None,
    }
}

/// The community's row: its chats' names instead of a message, the unread chats
/// (`Dialogs::CountInBadge::Chats`), and the time it is sorted by.
fn community_row(
    store: &Storage,
    d: &DialogView,
    mut chats: Vec<&DialogView>,
    ctx: &Context,
) -> (i32, DialogItem) {
    chats.sort_by_key(|c| std::cmp::Reverse(list_time(c)));
    let traits: Vec<ChatTraits> = chats.iter().map(|c| chat_traits(store, c, ctx)).collect();
    let unread = traits.iter().filter(|t| t.unread).count() as i32;
    let unmuted = traits.iter().any(|t| t.unread && !t.unread_muted);
    let all = store
        .peer_full(d.dialog.peer)
        .ok()
        .flatten()
        .and_then(|raw| describe::community_info(&Some(raw)));
    let more = all.map_or(0, |c| {
        c.peers
            .iter()
            .filter(|p| !chats.iter().any(|d| d.dialog.peer == p.peer))
            .count() as i32
    });
    let names = chats
        .iter()
        .zip(&traits)
        .take(SHOW_NAMES)
        .map(|(c, t)| {
            let name = c.peer.as_ref().map_or_else(String::new, |p| p.name.clone());
            (name, t.unread)
        })
        .collect();
    let time = chats.first().map_or(0, |c| list_time(c));
    let mut item = dialog_item(store, d, ctx);
    item.unread = unread;
    let muted = item.muted;
    item.muted = if unread > 0 { !unmuted } else { item.muted };
    // `PaintDialogDate` is for messages.
    item.time.clear();
    item.extra.community = Some(CommunityRow { names, more, muted });
    (time, item)
}

/// What the community's box and its open list show, from the cache.
pub(super) fn view(store: &Storage, peer: PeerKey) -> anyhow::Result<Option<CommunityView>> {
    let Some(row) = store.peer(peer)? else {
        return Ok(None);
    };
    let info = describe::peer_info(&row);
    let Some(collapsed) = info.community else {
        return Ok(None);
    };
    let ctx = Context::load(store);
    let full = describe::community_info(&store.peer_full(peer)?);
    let mut known: HashMap<PeerKey, DialogView> = HashMap::new();
    for folder in [0, tdr_data::ARCHIVE_FOLDER] {
        for d in store.dialogs(folder, ALL_DIALOGS)? {
            let linked = d
                .peer
                .as_ref()
                .and_then(|p| describe::peer_info(p).linked_community);
            let listed = full
                .as_ref()
                .is_some_and(|f| f.peers.iter().any(|p| p.peer == d.dialog.peer));
            if listed || linked == Some(peer.id) {
                known.insert(d.dialog.peer, d);
            }
        }
    }
    let mut joined_chats: Vec<DialogView> = Vec::new();
    let mut viewable = Vec::new();
    let mut requestable = Vec::new();
    // Without its full info: the chats we know belong to it.
    let peers = full.map_or_else(
        || {
            known
                .keys()
                .map(|p| describe::CommunityPeer {
                    peer: *p,
                    hidden: false,
                    viewable: false,
                })
                .collect()
        },
        |f| f.peers,
    );
    let chats = peers.len() as i32;
    for p in &peers {
        let d = match known.remove(&p.peer) {
            Some(d) => d,
            None => match store.peer(p.peer)? {
                Some(row) => empty_view(p.peer, row),
                None => continue,
            },
        };
        let peer_info = d.peer.as_ref().map(describe::peer_info).unwrap_or_default();
        if joined(&d, &peer_info) {
            joined_chats.push(d);
        } else if p.viewable && p.peer.kind != PeerKind::User {
            let mut item = dialog_item(store, &d, &ctx);
            if d.top.is_none() {
                item.last.accent = Some("Loading...".into());
            }
            viewable.push(item);
        } else {
            requestable.push(Requestable {
                hidden: p.hidden && !peer_info.creator,
                item: dialog_item(store, &d, &ctx),
            });
        }
    }
    joined_chats.sort_by_key(|d| -list_time(d));
    Ok(Some(CommunityView {
        item: dialog_item(store, &empty_view(peer, row), &ctx),
        collapsed,
        chats,
        joined: joined_chats
            .iter()
            .map(|d| dialog_item(store, d, &ctx))
            .collect(),
        viewable,
        requestable,
    }))
}

/// Sends the view of every community the window shows.
pub(super) fn send(
    store: &Storage,
    shown: &[PeerKey],
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<()> {
    for peer in shown {
        if let Some(view) = view(store, *peer)? {
            let _ = tx.send(Update::Community(Box::new(view)));
        }
    }
    Ok(())
}

/// Its full info, and the last messages of the chats that can be read without
/// joining (`requestChatListMessage`).
pub(super) async fn load(sync: &mut Sync, peer: PeerKey) -> anyhow::Result<()> {
    sync.load_full(peer).await?;
    let Some(info) = describe::community_info(&sync.store().peer_full(peer)?) else {
        return Ok(());
    };
    let mut missing = Vec::new();
    for p in info.peers.iter().filter(|p| p.viewable) {
        if p.peer.kind != PeerKind::User && !sync.store().has_dialog(p.peer)? {
            missing.push(p.peer);
        }
    }
    sync.load_dialog_entries(&missing).await?;
    Ok(())
}

/// Whether a demo chat belongs to the demo's community.
fn demo_joined(d: &DialogItem) -> bool {
    d.extra.linked == Some(PeerKey::channel(DEMO_COMMUNITY))
}

fn demo_item(dialogs: &[DialogItem], name: &str, peer: PeerKey, kind: ChatKind) -> DialogItem {
    let mut item = dialogs
        .iter()
        .find(|d| demo_joined(d))
        .or(dialogs.first())
        .cloned()
        .expect("the demo has chats");
    item.peer = peer;
    item.name = name.into();
    item.initials = initials(name);
    item.color = color_index(peer.id);
    item.kind = kind;
    item.badge = PeerBadge::None;
    item.extra = RowExtra::default();
    item.pinned = false;
    item.unread = 0;
    item.rights.left = true;
    item
}

fn demo_row(dialogs: &[DialogItem]) -> DialogItem {
    let peer = PeerKey::channel(DEMO_COMMUNITY);
    let joined: Vec<&DialogItem> = dialogs.iter().filter(|d| demo_joined(d)).collect();
    let mut item = demo_item(dialogs, "Naomi Fans", peer, ChatKind::Channel);
    item.time.clear();
    item.unread = joined.iter().filter(|d| d.unread > 0).count() as i32;
    item.extra.community = Some(CommunityRow {
        muted: false,
        names: joined
            .iter()
            .map(|d| (d.name.clone(), d.unread > 0))
            .collect(),
        more: 3,
    });
    item
}

/// The demo's community and its chats.
pub(super) fn demo(dialogs: &[DialogItem], collapsed: bool) -> CommunityView {
    let other = |id: i64, name: &str, kind: ChatKind| {
        demo_item(dialogs, name, PeerKey::channel(DEMO_COMMUNITY + id), kind)
    };
    CommunityView {
        item: demo_row(dialogs),
        collapsed,
        chats: 5,
        joined: (dialogs.iter())
            .filter(|d| demo_joined(d))
            .cloned()
            .map(|mut d| {
                d.extra.grouped = collapsed;
                d
            })
            .collect(),
        viewable: vec![other(1, "Announcements", ChatKind::Channel)],
        requestable: vec![
            Requestable {
                item: other(2, "Newcomers", ChatKind::Group),
                hidden: false,
            },
            Requestable {
                item: other(3, "Moderators", ChatKind::Group),
                hidden: true,
            },
        ],
    }
}

/// The demo's chat list with its community as one row.
pub(super) fn demo_list(dialogs: &[DialogItem], collapsed: bool) -> Vec<DialogItem> {
    let mut list = dialogs.to_vec();
    if collapsed && let Some(at) = list.iter().position(demo_joined) {
        let row = demo_row(dialogs);
        list.retain(|d| !demo_joined(d));
        list.insert(at, row);
    }
    list
}

/// The demo's "added to the community" card.
pub(super) fn demo_card(dialogs: &[DialogItem], from: &str) -> Arc<CommunityCard> {
    Arc::new(CommunityCard::new(demo_row(dialogs), Some(from), false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tdr_data::tdr_storage::{DialogRow, PeerRow};

    /// `channel` (a member of `linked`) or `community` as the server sends it.
    fn chat(id: i64, linked: Option<i64>, community: Option<bool>) -> PeerRow {
        let bit = |on: bool, n: u32| u32::from(on) << n;
        let mut raw: Vec<u8> = Vec::new();
        let mut int = |v: u32| raw.extend(v.to_le_bytes());
        match community {
            Some(collapsed) => {
                int(0x65ef_e954);
                int(0);
                int(bit(collapsed, 20));
            }
            None => {
                int(0x7ad1_5240);
                int(1 << 8);
                int(bit(linked.is_some(), 20));
            }
        }
        raw.extend(id.to_le_bytes());
        // An empty title, `chatPhotoEmpty`, the date.
        raw.extend([0; 4]);
        raw.extend(0x37c1_011c_u32.to_le_bytes());
        raw.extend([0; 4]);
        raw.extend(linked.iter().flat_map(|id| id.to_le_bytes()));
        PeerRow {
            key: PeerKey::channel(id),
            access_hash: Some(1),
            is_min: false,
            name: format!("chat {id}"),
            username: None,
            is_megagroup: true,
            members: None,
            raw: Some((tdr_data::tdr_tl::LAYER, raw)),
        }
    }

    fn dialog(id: i64, date: i32, folder_id: i32, pinned: bool, unread: i32) -> DialogRow {
        DialogRow {
            peer: PeerKey::channel(id),
            top_message: 1,
            top_date: date,
            pinned,
            folder_id,
            unread_count: unread,
            pts: None,
            read_inbox_max_id: 0,
            read_outbox_max_id: 0,
            mute_until: None,
            unread_mentions: 0,
            unread_mark: false,
            unread_reactions: 0,
        }
    }

    /// Community 100 has chats 1 (main list) and 2, 3 (archived); 4 is pinned, 5 is
    /// an ordinary chat, 6 is archived.
    fn store(collapsed: bool) -> Storage {
        let mut store = Storage::open_in_memory().unwrap();
        store
            .write(|w| {
                w.put_peer(&chat(100, None, Some(collapsed)))?;
                for id in 1..=6 {
                    w.put_peer(&chat(id, (id <= 3).then_some(100), None))?;
                }
                w.put_dialog(&dialog(1, 50, 0, false, 0))?;
                w.put_dialog(&dialog(2, 90, 1, false, 4))?;
                w.put_dialog(&dialog(3, 20, 1, false, 0))?;
                w.put_dialog(&dialog(4, 10, 0, true, 0))?;
                w.put_dialog(&dialog(5, 70, 0, false, 0))?;
                w.put_dialog(&dialog(6, 60, 1, false, 0))
            })
            .unwrap();
        store
    }

    fn groups(store: &Storage) -> Groups {
        let mut all = store.dialogs(0, 100).unwrap();
        all.extend(store.dialogs(tdr_data::ARCHIVE_FOLDER, 100).unwrap());
        Groups::new(store, all).unwrap()
    }

    fn ids(list: &[DialogItem]) -> Vec<i64> {
        list.iter().map(|d| d.peer.id).collect()
    }

    #[test]
    fn a_collapsed_community_takes_its_chats_from_both_lists() {
        let store = store(true);
        let groups = groups(&store);
        let list = groups.main_list(&store, &Context::load(&store), 100);
        // By its latest chat, an archived one.
        assert_eq!(ids(&list), [4, 100, 5]);
        let row = &list[1];
        assert_eq!((row.unread, row.time.as_str()), (1, ""));
        let names = &row.extra.community.as_ref().unwrap().names;
        let names: Vec<_> = names.iter().map(|(n, u)| (n.as_str(), *u)).collect();
        assert_eq!(
            names,
            [("chat 2", true), ("chat 1", false), ("chat 3", false)]
        );
        let archived: Vec<_> = groups.archived().map(|d| d.dialog.peer.id).collect();
        assert_eq!((archived, groups.archived_inside()), (vec![6], 2));
        // The list is cut after the community took its place.
        let cut = groups.main_list(&store, &Context::load(&store), 2);
        assert_eq!(ids(&cut), [4, 100]);
    }

    #[test]
    fn ungrouped_chats_are_where_they_were() {
        let store = store(false);
        let groups = groups(&store);
        let list = groups.main_list(&store, &Context::load(&store), 100);
        assert_eq!(ids(&list), [4, 5, 1]);
        let archived: Vec<_> = groups.archived().map(|d| d.dialog.peer.id).collect();
        assert_eq!(archived, [2, 6, 3]);
    }

    #[test]
    fn a_chat_without_its_own_setting_is_muted_as_its_community() {
        let mut store = store(true);
        let muted = |store: &Storage, id| {
            let all = store.dialogs(tdr_data::ARCHIVE_FOLDER, 100).unwrap();
            let d = all.iter().find(|d| d.dialog.peer.id == id).unwrap();
            dialog_item(store, d, &Context::load(store)).muted
        };
        assert!(!muted(&store, 2));
        store
            .write(|w| {
                w.put_dialog(&dialog(100, 0, 0, false, 0))?;
                w.set_mute_until(PeerKey::channel(100), Some(i32::MAX))?;
                // Its own setting wins.
                w.set_mute_until(PeerKey::channel(3), Some(0))
            })
            .unwrap();
        assert!(muted(&store, 2));
        assert!(!muted(&store, 3));
        assert!(!muted(&store, 6));
    }

    #[test]
    fn card_text_has_its_names_bold() {
        let text = present::community_changed(Some("A"), Some("B"), false);
        assert_eq!(text, "*A* added this group to the *B* community.");
        let text = present::community_changed(None, None, true);
        assert_eq!(text, "This channel was removed from the community.");
    }
}
