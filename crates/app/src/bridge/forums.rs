//! Forums: topics and their counters.

use super::*;

/// A forum topic in its list (`Dialogs::Row` of a `ForumTopic`).
#[derive(Debug, Clone, PartialEq)]
pub struct TopicItem {
    pub id: i32,
    pub title: String,
    /// `icon_color`; the "General" topic (id 1) has its "#" icon; a custom
    /// emoji instead (`icon_emoji_id`).
    pub icon_color: i32,
    pub icon_emoji: Option<i64>,
    pub general: bool,
    pub last: LastLine,
    pub time: String,
    pub unread: i32,
    /// Never opened, with messages newer than what was read in the forum: a dot in
    /// place of the counter (`ForumTopic::chatListBadgesState`).
    pub dot: bool,
    /// By its own setting, else as its forum is.
    pub muted: bool,
    pub pinned: bool,
    pub closed: bool,
    /// Not closed, or closed but ours to reopen.
    pub can_write: bool,
}

/// Topics asked for at once.
pub(super) const TOPICS_PAGE: i32 = 100;

/// A forum's topics as its list shows them (`Dialogs::Ui::PaintRow` of a topic):
/// the last message's sender and text, its time, the unread count.
/// A forum's unread state: its topics' (`History::chatListUnreadState`), never the
/// dialog's own count.
#[derive(Clone, Copy, Default)]
pub(super) struct ForumUnread {
    /// Unread topics, and those of them not muted.
    pub(super) topics: i32,
    pub(super) unmuted: i32,
    pub(super) messages: u32,
    pub(super) messages_muted: u32,
}

impl ForumUnread {
    pub(super) fn of(topics: &[tdr_data::Topic], forum_muted: bool) -> Self {
        let mut state = Self::default();
        for t in topics.iter().filter(|t| t.unread > 0) {
            let muted = if t.own_mute { t.muted } else { forum_muted };
            state.topics += 1;
            state.messages += t.unread as u32;
            if muted {
                state.messages_muted += t.unread as u32;
            } else {
                state.unmuted += 1;
            }
        }
        state
    }

    /// The badge in the chat list (`History::chatListBadgesState`): the unmuted
    /// unread topics if any (`IncludeInBadge::UnmutedOrAll`), else all of them,
    /// with whether they are muted.
    pub(super) fn badge(self) -> (i32, bool) {
        if self.unmuted > 0 {
            (self.unmuted, false)
        } else {
            (self.topics, self.topics > 0)
        }
    }
}

/// A forum's topics as last seen, the dialog's unread count then, and when they
/// were asked for (`None`: the cached ones of an earlier run).
pub(super) struct SeenForum {
    pub(super) topics: Vec<tdr_data::Topic>,
    pub(super) dialog_unread: i32,
    pub(super) asked: Option<std::time::Instant>,
}

/// By account and forum: accounts may be in the same one.
pub(super) static FORUMS_SEEN: std::sync::LazyLock<
    std::sync::Mutex<HashMap<(i64, PeerKey), SeenForum>>,
> = std::sync::LazyLock::new(Default::default);

/// Forums whose topics are wanted (asked at the top of the data loop).
pub(super) static FORUMS_WANTED: std::sync::Mutex<Vec<(i64, PeerKey)>> =
    std::sync::Mutex::new(Vec::new());

/// Asked again at most this often while its unread count keeps changing.
pub(super) const FORUM_UNREAD_REFRESH: std::time::Duration = std::time::Duration::from_secs(60);

/// Forums asked for in one turn of the data loop.
pub(super) const FORUMS_AT_ONCE: usize = 2;

/// The forum's unread state from its known topics (`Data::Forum::preloadTopics`);
/// when there are none yet, or its unread count changed long enough ago, they are
/// asked for.
pub(super) fn forum_unread(
    store: &Storage,
    ctx: &Context,
    peer: PeerKey,
    dialog_unread: i32,
    muted: bool,
) -> ForumUnread {
    let key = (ctx.self_id, peer);
    let mut seen = FORUMS_SEEN.lock().unwrap();
    let known = seen.entry(key).or_insert_with(|| SeenForum {
        topics: tdr_data::cached_topics(store, peer).unwrap_or_default(),
        dialog_unread: 0,
        asked: None,
    });
    let stale = known.asked.is_none_or(|when| {
        known.dialog_unread != dialog_unread && when.elapsed() > FORUM_UNREAD_REFRESH
    });
    if stale {
        let mut wanted = FORUMS_WANTED.lock().unwrap();
        if !wanted.contains(&key) {
            wanted.push(key);
        }
    }
    ForumUnread::of(&known.topics, muted)
}

/// The forum's topics as last seen (`forum_unread` asked for them).
pub(super) fn known_topics(store: &Storage, ctx: &Context, peer: PeerKey) -> Vec<tdr_data::Topic> {
    match FORUMS_SEEN.lock().unwrap().get(&(ctx.self_id, peer)) {
        Some(seen) => seen.topics.clone(),
        None => tdr_data::cached_topics(store, peer).unwrap_or_default(),
    }
}

/// `None`: they could not be loaded, not asked again until something changes.
pub(super) fn remember_forum(store: &Storage, peer: PeerKey, topics: Option<&[tdr_data::Topic]>) {
    let dialog_unread = store.read_marks(peer).ok().flatten().map_or(0, |m| m.0);
    let mut seen = FORUMS_SEEN.lock().unwrap();
    let known = seen
        .entry((Context::load(store).self_id, peer))
        .or_insert_with(|| SeenForum {
            topics: Vec::new(),
            dialog_unread: 0,
            asked: None,
        });
    if let Some(topics) = topics {
        known.topics = topics.to_vec();
    }
    known.dialog_unread = dialog_unread;
    known.asked = Some(std::time::Instant::now());
}

/// Asks for the first topics of the forums the list showed, then sends the
/// list again with their badges.
pub(super) async fn preload_forums(
    sync: &mut Sync,
    self_tx: &mpsc::UnboundedSender<Command>,
    shown_dialogs: usize,
    folders: &mut Folders,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<()> {
    let self_id = Context::load(sync.store()).self_id;
    let (wanted, more) = {
        let mut all = FORUMS_WANTED.lock().unwrap();
        let mut mine: Vec<PeerKey> = Vec::new();
        all.retain(|(account, peer)| {
            let take = *account == self_id && mine.len() < FORUMS_AT_ONCE;
            if take {
                mine.push(*peer);
            }
            !take
        });
        (mine, all.iter().any(|(account, _)| *account == self_id))
    };
    if wanted.is_empty() {
        return Ok(());
    }
    if more {
        // Another turn soon.
        let _ = self_tx.send(Command::Nothing);
    }
    for peer in wanted {
        match sync.forum_topics(peer, TOPICS_PAGE).await {
            Ok(topics) => remember_forum(sync.store(), peer, Some(&topics)),
            Err(e) => {
                error!("forum topics: {e}");
                remember_forum(sync.store(), peer, None);
            }
        }
    }
    send_dialogs(sync.store(), shown_dialogs, folders, tx)
}

pub(super) fn topic_items(
    store: &Storage,
    peer: PeerKey,
    topics: &[tdr_data::Topic],
    ctx: &Context,
) -> Vec<TopicItem> {
    let now = Local::now();
    let forum = ForumState::load(store, peer, ctx);
    topics
        .iter()
        .filter(|t| !t.hidden || t.id == 1)
        .map(|t| {
            let top = store.message(peer, t.top_message).ok().flatten();
            let last = top.as_ref().map_or_else(LastLine::default, |m| {
                let mut line = last_line_of(store, m, false);
                line.prefix = describe::message_info(m)
                    .service
                    .is_none()
                    .then(|| {
                        if m.out {
                            Some("You".to_string())
                        } else {
                            Some(short_name(store, m.from.unwrap_or(peer), ctx.self_id))
                        }
                    })
                    .flatten();
                line
            });
            let time = top
                .as_ref()
                .map(|m| present::dialogs_date(m.date, now))
                .unwrap_or_default();
            topic_item(t, forum, last, time)
        })
        .collect()
}

/// What a forum's topics take from it.
#[derive(Clone, Copy, Default)]
pub(super) struct ForumState {
    /// We may close and reopen topics.
    pub(super) manage: bool,
    pub(super) muted: bool,
    pub(super) member: bool,
    pub(super) read_inbox: i32,
}

impl ForumState {
    pub(super) fn load(store: &Storage, peer: PeerKey, ctx: &Context) -> Self {
        let Some(row) = store.peer(peer).ok().flatten() else {
            return Self::default();
        };
        let info = describe::peer_info(&row);
        let mute = (store.own_mute(peer).ok().flatten())
            .or_else(|| community_mute(store, info.linked_community));
        let marks = store.read_marks(peer).ok().flatten();
        Self {
            manage: info.manage_topics,
            muted: mute.map_or(ctx.mute_chats, i64::from) > ctx.now,
            member: !info.left,
            read_inbox: marks.map_or(0, |(_, inbox, _)| inbox),
        }
    }
}

pub(super) fn topic_item(
    t: &tdr_data::Topic,
    forum: ForumState,
    last: LastLine,
    time: String,
) -> TopicItem {
    TopicItem {
        id: t.id,
        title: t.title.clone(),
        icon_color: t.icon_color,
        icon_emoji: t.icon_emoji,
        general: t.id == 1,
        last,
        time,
        unread: t.unread,
        dot: t.unread == 0 && t.read_inbox < 2 && forum.member && t.top_message > forum.read_inbox,
        muted: if t.own_mute { t.muted } else { forum.muted },
        pinned: t.pinned,
        closed: t.closed,
        // `ForumTopic::canToggleClosed`.
        can_write: !t.closed || forum.manage || t.my,
    }
}
