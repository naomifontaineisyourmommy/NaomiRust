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

/// The list with the chats of every collapsed community put into one row
/// (`History::shouldBeInChatList`, `chatsListFor`), at the place of its newest chat.
pub(super) fn grouped(
    store: &Storage,
    ctx: &Context,
    shown: usize,
) -> anyhow::Result<Vec<DialogItem>> {
    let info_of = |d: &DialogView| d.peer.as_ref().map(describe::peer_info).unwrap_or_default();
    let list: Vec<DialogView> = store
        .dialogs(0, shown)?
        .into_iter()
        .filter(in_chat_list)
        .collect();
    let infos: Vec<describe::PeerInfo> = list.iter().map(info_of).collect();
    // The communities in the list whose chats are one item.
    let mut collapsed: Vec<(PeerKey, tdr_data::tdr_storage::PeerRow)> = Vec::new();
    let mut checked: Vec<i64> = Vec::new();
    for (d, info) in list.iter().zip(&infos) {
        let id = match info.community {
            Some(_) => d.dialog.peer.id,
            None => match info.linked_community {
                Some(id) => id,
                None => continue,
            },
        };
        if checked.contains(&id) {
            continue;
        }
        checked.push(id);
        let key = PeerKey::channel(id);
        if let Some(row) = store.peer(key)? {
            let community = describe::peer_info(&row);
            if community.community == Some(true) && !community.left {
                collapsed.push((key, row));
            }
        }
    }
    if collapsed.is_empty() {
        return Ok(list
            .iter()
            .zip(&infos)
            .filter(|(_, info)| info.community.is_none())
            .map(|(d, _)| dialog_item(store, d, ctx))
            .collect());
    }
    // Every chat of theirs, the archived ones too.
    let mut members: HashMap<PeerKey, Vec<DialogView>> = HashMap::new();
    for folder in [0, tdr_data::ARCHIVE_FOLDER] {
        for d in store.dialogs(folder, ALL_DIALOGS)? {
            let info = info_of(&d);
            if let Some(id) = info.linked_community
                && collapsed.iter().any(|(k, _)| k.id == id)
                && joined(&d, &info)
            {
                members.entry(PeerKey::channel(id)).or_default().push(d);
            }
        }
    }
    let mut out: Vec<(bool, i32, DialogItem)> = Vec::new();
    let mut rows: HashSet<PeerKey> = HashSet::new();
    let mut push = |d: &DialogView, out: &mut Vec<(bool, i32, DialogItem)>| {
        let peer = d.dialog.peer;
        if !rows.insert(peer) {
            return;
        }
        let chats = members.remove(&peer).unwrap_or_default();
        let (time, item) = community_row(store, d, chats, ctx);
        out.push((d.dialog.pinned, time, item));
    };
    for (d, info) in list.iter().zip(&infos) {
        let peer = d.dialog.peer;
        if info.community.is_some() {
            if collapsed.iter().any(|(k, _)| *k == peer) {
                push(d, &mut out);
            }
        } else if info
            .linked_community
            .is_none_or(|id| !collapsed.iter().any(|(k, _)| k.id == id))
        {
            out.push((d.dialog.pinned, list_time(d), dialog_item(store, d, ctx)));
        }
    }
    // One the server's list didn't name (`ensureRowInChatList`).
    for (key, row) in collapsed {
        push(&empty_view(key, row), &mut out);
    }
    // Pinned in their order, the rest by time.
    out.sort_by_key(|(pinned, time, _)| {
        if *pinned {
            (false, 0)
        } else {
            (true, -i64::from(*time))
        }
    });
    Ok(out.into_iter().map(|(_, _, item)| item).collect())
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
    mut chats: Vec<DialogView>,
    ctx: &Context,
) -> (i32, DialogItem) {
    chats.sort_by_key(|c| -list_time(c));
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
    let time = chats.first().map_or(0, list_time);
    let mut item = dialog_item(store, d, ctx);
    item.unread = unread;
    item.muted = unread > 0 && !unmuted;
    item.extra.community = Some(CommunityRow { names, more });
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
    item.unread = joined.iter().filter(|d| d.unread > 0).count() as i32;
    item.extra.community = Some(CommunityRow {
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

    #[test]
    fn card_text_has_its_names_bold() {
        let text = present::community_changed(Some("A"), Some("B"), false);
        assert_eq!(text, "*A* added this group to the *B* community.");
        let text = present::community_changed(None, None, true);
        assert_eq!(text, "This channel was removed from the community.");
    }
}
