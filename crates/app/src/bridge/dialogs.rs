//! Rows of the chat list: how a cached chat becomes one, the archive's row, the lists sent
//! to the window.

use super::*;

/// The list id of the archive in `Update::Dialogs` (folders have positive ids).
pub const ARCHIVE_LIST: i32 = -1;

/// The archive's row (`Data::Folder` with `kId`): the chats it shows on its
/// second line, how many more it has, and where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchiveInfo {
    /// `SessionSettings::archiveInMainMenu`: in the main menu, not over the list.
    pub in_menu: bool,
    /// `ComposeFolderListEntryText`: the latest chats' names, unread ones marked.
    pub names: Vec<(String, bool)>,
    /// "… and N more chats".
    pub more: usize,
    /// Chats with unread messages (a grey badge: the archive is muted).
    pub unread: u32,
    /// A chat in it has reactions we have not seen (`BadgesState::reaction`).
    pub reactions: bool,
}

#[derive(Debug, Clone)]
pub struct DialogItem {
    pub peer: PeerKey,
    /// Our messages with reactions not seen yet (the heart badge).
    pub unread_reactions: i32,
    pub name: String,
    pub initials: String,
    /// tdesktop's color index (`PeerData::colorIndex`).
    pub color: u8,
    /// Small userpic: photo id and DC.
    pub photo: Option<(i64, i32)>,
    pub kind: ChatKind,
    /// The chat with yourself: "Saved Messages" with the bookmark userpic.
    pub is_saved: bool,
    /// The "Replies" chat (`PeerData::isRepliesChat`): replies to us in
    /// groups, each under its sender with "View in chat".
    pub is_replies: bool,
    /// After the name (`Ui::PeerBadge`).
    pub badge: PeerBadge,
    /// Before the name, in place of the chat type's icon: an organization's
    /// own verification (`botVerifyDetails`, a custom emoji).
    pub verification: Option<i64>,
    pub last: LastLine,
    /// Our last message: `Some(false)` sent (✓), `Some(true)` read (✓✓).
    pub last_read: Option<bool>,
    pub time: String,
    pub unread: i32,
    /// Notifications off: the badge is grey.
    pub muted: bool,
    pub pinned: bool,
    /// The saved draft ("Draft: …" in the list).
    pub draft: Option<String>,
    /// Incoming messages up to this id are read (where the "Unread messages" bar goes).
    pub read_inbox_max_id: i32,
    /// Under the name in the chat header: "online", "906 members", "bot", ...
    pub status: String,
    /// A private chat's last-seen state: the header formats it when drawn, so "5
    /// minutes ago" stays true.
    pub lastseen: Option<describe::Lastseen>,
    /// What the bottom of the chat shows instead of the message field, if anything.
    pub compose: Compose,
    /// Muted until this time (`None`: not muted by its own setting).
    pub mute_until: Option<i32>,
    /// What the chat's "⋮" menu needs to know.
    pub rights: ChatRights,
    /// The reactions it allows (`PeerAllowedReactions`): everything in private
    /// chats, a group's or channel's from its full info (none until it came).
    pub reactions: Option<describe::AllowedReactions>,
    pub extra: RowExtra,
}

/// What only some chats' rows have.
#[derive(Debug, Clone, Default)]
pub struct RowExtra {
    /// A bot with a main mini app: "Open" in its row.
    pub main_app: bool,
    /// A person's first name (`PeerData::shortName`).
    pub first_name: Option<String>,
    /// A bot's menu button by the message field.
    pub bot_menu: Option<describe::BotMenu>,
    /// A forum's recent topics, the last message's one first (`TopicsView`).
    pub topics: Option<Vec<TopicItem>>,
    /// The first of them is unread and has the last message: a click on the two
    /// lines opens it (`jumpToTopicWidth`).
    pub jump: bool,
    /// The community the chat belongs to.
    pub linked: Option<PeerKey>,
    /// The row of a whole community.
    pub community: Option<CommunityRow>,
    /// Its community is one row of the list: the chat is inside
    /// (`InsideCollapsedCommunity`).
    pub grouped: bool,
    pub archived: bool,
    /// A person in the contacts.
    pub contact: bool,
    /// Marked as unread by hand.
    pub marked: bool,
    /// "My Notes": what we wrote to Saved Messages ourselves.
    pub notes: bool,
}

/// The second line of a community's row (`ComposeCommunityListEntryText`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommunityRow {
    /// Its chats' names, the unread ones marked.
    pub names: Vec<(String, bool)>,
    /// How many chats we are not in.
    pub more: i32,
    /// Its own notifications are off (`muted` of the row is about its badge).
    pub muted: bool,
}

/// Our place in a chat, for its menu (`Window::Filler`'s checks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChatRights {
    /// A group or channel we are not in (`!amIn`).
    pub left: bool,
    pub creator: bool,
    pub admin: bool,
    /// `canDeleteMessages`.
    pub delete_messages: bool,
    /// `canEditMessages`.
    pub edit_messages: bool,
    /// It has a username.
    pub public: bool,
    /// `!allowsForwarding`.
    pub noforwards: bool,
    /// A channel with a discussion group (its full info): "View discussion".
    pub discussion: bool,
    /// A channel we may post to: "Create poll".
    pub can_post: bool,
    /// A group with topics: it opens its topics list.
    pub forum: bool,
    /// The top bar's video chat button (`TopBarWidget::groupCallsEnabled`).
    pub group_call: bool,
    /// What it doesn't let us send (`RestrictionError`).
    pub send: describe::SendBans,
}

/// The bottom of a chat (`HistoryWidget::updateControlsVisibility`): the message
/// field, "Join Channel" / "Join Group" (`isJoinChannel`: a channel or supergroup we
/// are not in) or "Mute" / "Unmute" (`isMuteUnmute`: a channel we can't post to).
/// `direct`: the "Direct Messages" button at the left (`_directMessage`, a channel
/// taking them); channels get the gift button at the right (`_giftToChannel`).
/// `gift`: the gift button at the right (`_giftToChannel`: a channel whose full
/// info says `stargifts_available`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Compose {
    #[default]
    Field,
    Join {
        channel: bool,
        direct: bool,
        gift: bool,
        /// A group asking an admin's approval: "Apply to Join Group".
        request: bool,
    },
    MuteUnmute {
        direct: bool,
        gift: bool,
    },
    /// A deleted account can't be written to: its name instead of the field.
    Deleted,
    /// Somebody we blocked (`isBlocked`): "Unblock", of a bot "Restart".
    Blocked {
        bot: bool,
    },
}

/// The Replies chat's userpic (`EmptyUserpic::PaintRepliesMessages`).
pub const REPLIES_USERPIC: &str = "\u{0}replies";

/// `PeerData::isRepliesChat`: the Replies bot.
pub const REPLIES_ID: i64 = 1_271_266_957;

pub(super) fn initials_of(name: &str, info: &describe::PeerInfo) -> String {
    if info.deleted {
        INACCESSIBLE.to_string()
    } else {
        initials(name)
    }
}

impl Compose {
    pub fn of(peer: PeerKey, info: &describe::PeerInfo, full: Option<&describe::FullInfo>) -> Self {
        let channel = info.kind == ChatKind::Channel;
        let direct = info.direct_messages;
        let gift = channel && full.is_some_and(|f| f.stargifts);
        if info.deleted {
            Compose::Deleted
        } else if about::blocked(peer) {
            Compose::Blocked {
                bot: info.kind == ChatKind::Bot,
            }
        } else if peer.kind == PeerKind::Channel && info.left {
            Compose::Join {
                channel,
                direct,
                gift,
                request: !channel && info.join_request && !info.creator,
            }
        } else if channel && !info.can_post {
            Compose::MuteUnmute { direct, gift }
        } else {
            Compose::Field
        }
    }
}

impl DialogItem {
    pub fn is_group(&self) -> bool {
        self.kind == ChatKind::Group
    }
}

/// What `Ui::PeerBadge` draws after a name: the verified check, then the emoji
/// status (a custom emoji), or the Premium star of a user without one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PeerBadge {
    #[default]
    None,
    Verified,
    Premium,
    /// An emoji status, after the verified check when `verified`.
    Status {
        id: i64,
        verified: bool,
    },
}

impl PeerBadge {
    pub fn of(info: &describe::PeerInfo) -> Self {
        match info.emoji_status {
            Some(id) => PeerBadge::Status {
                id,
                verified: info.verified,
            },
            None if info.verified => PeerBadge::Verified,
            None if info.premium => PeerBadge::Premium,
            None => PeerBadge::None,
        }
    }
}

/// Notifications of the chat are off (its own setting, else its community's, else
/// the default of its kind: `NotifySettings::isMuted`).
pub(super) fn muted(
    store: &Storage,
    d: &DialogView,
    info: &describe::PeerInfo,
    kind: ChatKind,
    ctx: &Context,
) -> bool {
    let default_mute = match kind {
        ChatKind::User | ChatKind::Bot => ctx.mute_users,
        ChatKind::Group => ctx.mute_chats,
        ChatKind::Channel => ctx.mute_broadcasts,
    };
    d.dialog
        .mute_until
        .or_else(|| community_mute(store, info.linked_community))
        .map_or(default_mute, i64::from)
        > ctx.now
}

/// `CommunityFallback`: what the chat's community says about notifications.
pub(super) fn community_mute(store: &Storage, community: Option<i64>) -> Option<i32> {
    store.own_mute(PeerKey::channel(community?)).ok().flatten()
}

/// The time a chat is sorted by (`adjustedChatListTimeId`: a draft lifts it).
pub(super) fn list_time(d: &DialogView) -> i32 {
    d.dialog
        .top_date
        .max(d.draft.as_ref().map_or(0, |(_, date)| *date))
}

/// tdesktop's peer color for an id (`Data::DecideColorIndex`: `id % 7`).
pub fn color_index(id: i64) -> u8 {
    (id.rem_euclid(7)) as u8
}

pub(super) fn initials(name: &str) -> String {
    let mut words = name
        .split_whitespace()
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()));
    let first = words.next();
    let second = words.next();
    match (first, second) {
        (Some(a), Some(b)) => format!("{}{}", a.to_uppercase(), b.to_uppercase()),
        (Some(a), None) => a.to_uppercase().to_string(),
        _ => String::new(),
    }
}

/// What the bridge knows about the account and the defaults.
pub(super) struct Context {
    pub(super) self_id: i64,
    pub(super) now: i64,
    pub(super) mute_users: i64,
    pub(super) mute_chats: i64,
    pub(super) mute_broadcasts: i64,
}

impl Context {
    pub(super) fn load(store: &Storage) -> Self {
        let meta = |k: &str| store.meta_i64(k).ok().flatten().unwrap_or(0);
        Self {
            self_id: meta("self_id"),
            now: chrono::Utc::now().timestamp(),
            mute_users: meta(tdr_data::MUTE_USERS),
            mute_chats: meta(tdr_data::MUTE_CHATS),
            mute_broadcasts: meta(tdr_data::MUTE_BROADCASTS),
        }
    }
}

pub(super) fn dialog_item(store: &Storage, d: &DialogView, ctx: &Context) -> DialogItem {
    let peer = d.dialog.peer;
    let info = d.peer.as_ref().map(describe::peer_info).unwrap_or_default();
    let is_saved = peer == PeerKey::user(ctx.self_id);
    let is_replies = peer == PeerKey::user(REPLIES_ID);
    let name = if is_saved {
        "Saved Messages".to_string()
    } else {
        d.peer
            .as_ref()
            .map_or_else(|| "…".to_string(), |p| p.name.clone())
    };
    let kind = match peer.kind {
        PeerKind::Chat => ChatKind::Group,
        _ => info.kind,
    };
    let is_channel = kind == ChatKind::Channel;
    // A forum counts its unread topics, nothing until they came.
    let forum_unread = info.forum.then(|| {
        let muted = muted(store, d, &info, kind, ctx);
        forum_unread(store, ctx, peer, d.dialog.unread_count, muted).badge()
    });
    let last = d.top.as_ref().map(|m| {
        let info = describe::message_info(m);
        let mut line = last_line_of(store, m, is_channel);
        // `showForwardsFromSender`: Saved Messages show whom it came from, the
        // arrow only for a forward of a forward.
        if is_saved || is_replies {
            line.forwarded = info.forward.as_ref().is_some_and(|f| f.forward_of_forward);
        }
        // `HistoryItem::toPreview` with `spoilerLoginCode`: a login code from
        // "Telegram" is hidden, unless an entity runs into it.
        let full = row_text(m, &info);
        if peer == PeerKey::user(tdr_data::SERVICE_NOTIFICATIONS_ID)
            && !m.out
            && line.accent.is_none()
            && let Some(code) = describe::login_code(&line.text, LOGIN_CODE_MIN)
            && !info
                .entities
                .iter()
                .filter_map(|e| e.byte_range(&full))
                .any(|r| r.start < code.start && r.end > code.start)
        {
            line.spoilers.push(code);
            line.spoilers.sort_by_key(|r| r.start);
        }
        line.prefix = (kind == ChatKind::Group && info.service.is_none())
            .then(|| {
                if m.out {
                    Some("You".to_string())
                } else {
                    m.from.map(|f| short_name(store, f, ctx.self_id))
                }
            })
            .flatten();
        line
    });
    let last_read = d
        .top
        .as_ref()
        .filter(|m| m.out && !is_saved && !is_channel)
        .map(|m| m.id <= d.dialog.read_outbox_max_id);
    let muted = muted(store, d, &info, kind, ctx);
    // The full info of a group or channel, when loaded (gifts, discussion,
    // reactions).
    let full = matches!(peer.kind, PeerKind::Channel | PeerKind::Chat)
        .then(|| store.peer_full(peer).ok().flatten())
        .flatten()
        .and_then(|raw| describe::full_info(&Some(raw)));
    // `ChannelData::membersCount`: chats often come without it.
    let members = info
        .members
        .or_else(|| full.as_ref().and_then(|f| f.members));
    let now = Local::now();
    // `TopBarWidget::paintTopBar`: Saved Messages and Replies have no status.
    let status = if is_saved || is_replies {
        String::new()
    } else if peer == PeerKey::user(tdr_data::SERVICE_NOTIFICATIONS_ID) {
        "service notifications".into()
    } else {
        match kind {
            // `lng_bot_status_users`.
            ChatKind::Bot => match info.active_users {
                Some(n) if n > 0 => present::count_text(n, "monthly user", "monthly users"),
                _ => "bot".into(),
            },
            ChatKind::User => info
                .lastseen
                .map(|l| present::lastseen_text(l, now))
                .unwrap_or_else(|| "last seen a long time ago".into()),
            ChatKind::Group => members
                .map(|n| present::count_text(n.max(1), "member", "members"))
                .unwrap_or_default(),
            ChatKind::Channel => members
                .map(|n| present::count_text(n.max(1), "subscriber", "subscribers"))
                .unwrap_or_default(),
        }
    };
    DialogItem {
        peer,
        unread_reactions: d.dialog.unread_reactions,
        initials: if is_replies {
            REPLIES_USERPIC.to_string()
        } else {
            initials_of(&name, &info)
        },
        color: info.color.unwrap_or_else(|| color_index(peer.id)),
        photo: info.photo,
        kind,
        is_saved,
        is_replies,
        badge: if is_saved {
            PeerBadge::None
        } else {
            PeerBadge::of(&info)
        },
        verification: info.bot_verification.filter(|_| !is_saved && !is_replies),
        name,
        last: last.unwrap_or_default(),
        last_read,
        // A newer draft shows its own time, as in tdesktop.
        time: d
            .top
            .as_ref()
            .map(|m| m.date)
            .max(d.draft.as_ref().map(|(_, date)| *date))
            .map(|date| present::dialogs_date(date, now))
            .unwrap_or_default(),
        draft: d.draft.as_ref().map(|(text, _)| text.clone()),
        unread: forum_unread.map_or(d.dialog.unread_count, |(n, _)| n),
        muted: muted || forum_unread.is_some_and(|(_, all_muted)| all_muted),
        pinned: d.dialog.pinned,
        read_inbox_max_id: d.dialog.read_inbox_max_id,
        status,
        lastseen: info.lastseen.filter(|_| {
            kind == ChatKind::User
                && !is_saved
                && !is_replies
                && peer != PeerKey::user(tdr_data::SERVICE_NOTIFICATIONS_ID)
        }),
        compose: if is_saved {
            Compose::Field
        } else if is_replies {
            // `HistoryWidget::isMuteUnmute`: nothing is written to Replies.
            Compose::MuteUnmute {
                direct: false,
                gift: false,
            }
        } else {
            Compose::of(peer, &info, full.as_ref())
        },
        mute_until: d.dialog.mute_until.filter(|_| muted),
        rights: ChatRights {
            left: peer.kind != PeerKind::User && info.left,
            creator: info.creator,
            admin: info.admin,
            delete_messages: info.delete_messages,
            edit_messages: info.edit_messages,
            public: info.public,
            noforwards: info.noforwards,
            discussion: full.as_ref().is_some_and(|f| f.linked_chat.is_some()),
            can_post: info.can_post,
            forum: info.forum,
            group_call: peer.kind != PeerKind::User && (info.manage_call || info.call_empty),
            send: info.send,
        },
        reactions: if peer.kind == PeerKind::User {
            Some(describe::AllowedReactions::all())
        } else {
            full.as_ref().map(|f| f.reactions.clone())
        },
        extra: row_extra(store, d, &info, is_saved || is_replies, muted, ctx),
    }
}

/// `Forum::reorderLastTopics`' `kShowTopicNamesCount`.
pub(super) const SHOW_TOPICS: usize = 8;

pub(super) fn row_extra(
    store: &Storage,
    d: &DialogView,
    info: &describe::PeerInfo,
    own: bool,
    muted: bool,
    ctx: &Context,
) -> RowExtra {
    let peer = d.dialog.peer;
    let topics = info.forum.then(|| {
        let mut known = known_topics(store, ctx, peer);
        known.retain(|t| !t.hidden || t.id == 1);
        // The newest message has the highest id.
        known.sort_by_key(|t| -t.top_message);
        known.truncate(SHOW_TOPICS);
        known
    });
    let front = topics.as_ref().zip(d.top.as_ref()).and_then(|(topics, m)| {
        let root = describe::message_info(m)
            .reply
            .filter(|r| r.forum_topic)
            .and_then(|r| r.top_id.or(r.msg_id))
            .unwrap_or(1);
        topics
            .iter()
            .position(|t| t.id == root || t.top_message == m.id)
    });
    let mut topics = topics;
    if let (Some(at), Some(topics)) = (front, &mut topics) {
        topics[..=at].rotate_right(1);
    }
    let forum = ForumState {
        manage: info.manage_topics,
        muted,
        member: !info.left,
        read_inbox: d.dialog.read_inbox_max_id,
    };
    RowExtra {
        main_app: info.main_app && !own,
        first_name: info.first_name.clone().filter(|n| !n.is_empty()),
        bot_menu: (info.kind == ChatKind::Bot && !own)
            .then(|| store.peer_full(peer).ok().flatten())
            .flatten()
            .and_then(|raw| describe::bot_menu(&Some(raw))),
        jump: front.is_some()
            && topics
                .as_ref()
                .and_then(|t| t.first())
                .is_some_and(|t| t.unread > 0),
        topics: topics.map(|topics| {
            topics
                .iter()
                .map(|t| topic_item(t, forum, LastLine::default(), String::new()))
                .collect()
        }),
        linked: info.linked_community.map(PeerKey::channel),
        community: None,
        grouped: (info.linked_community).is_some_and(|id| community::is_collapsed(store, id)),
        archived: d.dialog.folder_id == tdr_data::ARCHIVE_FOLDER,
        contact: info.contact,
        marked: d.dialog.unread_mark,
        notes: false,
    }
}

/// The demo archive's row, as `archive_info` makes it.
pub(super) fn demo_archive_row(archived: &[DialogItem], in_menu: bool) -> ArchiveInfo {
    let shown = ARCHIVE_NAMES.min(archived.len());
    let throw_away = shown > 1 && archived.len() == shown + 1;
    let shown = shown - usize::from(throw_away);
    ArchiveInfo {
        in_menu,
        names: archived[..shown]
            .iter()
            .map(|d| (d.name.clone(), d.unread > 0))
            .collect(),
        more: archived.len() - shown,
        unread: archived.iter().filter(|d| d.unread > 0).count() as u32,
        reactions: archived.iter().any(|d| d.unread_reactions > 0),
    }
}

/// Chats shown at first; every `LoadMoreDialogs` adds a page.
pub(super) const DIALOGS: usize = 200;

pub(super) const DIALOGS_STEP: usize = 100;

pub(super) fn members_text(store: &Storage, peer: PeerKey, count: i32) -> String {
    let channel = store
        .peer(peer)
        .ok()
        .flatten()
        .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Channel);
    // `ChannelData::membersCount`: one at least.
    let count = count.max(1);
    if channel {
        present::count_text(count, "subscriber", "subscribers")
    } else {
        present::count_text(count, "member", "members")
    }
}

/// Every cached chat, the main list and the archive (what folders pick from).
pub(super) const ALL_DIALOGS: usize = 100_000;

/// `History::shouldBeInChatList`: not a basic group upgraded to a supergroup, and
/// not a group or channel we are not in (one opened by a link has its row, for its
/// history, but no place in the list), and not a chat without messages.
pub(super) fn in_chat_list(d: &DialogView) -> bool {
    let empty = d.dialog.top_message == 0 && d.dialog.peer.kind != PeerKind::Chat;
    if empty && !d.dialog.pinned {
        return false;
    }
    d.peer.as_ref().is_none_or(|p| {
        let info = describe::peer_info(p);
        !info.migrated && (p.key.kind == PeerKind::User || !info.left)
    })
}

pub(super) fn send_dialogs(
    store: &Storage,
    shown: usize,
    folders: &mut Folders,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<()> {
    let ctx = Context::load(store);
    // Folders pick from every chat, and a community's chats may be archived.
    let mut all = store.dialogs(0, ALL_DIALOGS)?;
    all.extend(store.dialogs(tdr_data::ARCHIVE_FOLDER, ALL_DIALOGS)?);
    all.retain(in_chat_list);
    let groups = community::Groups::new(store, all)?;
    let everything = &groups.chats;
    let traits: Vec<ChatTraits> = if folders.any() {
        (everything.iter())
            .map(|d| chat_traits(store, d, &ctx))
            .collect()
    } else {
        Vec::new()
    };
    let items: Vec<DialogItem> = match folders.filter(folders.active) {
        None => groups.main_list(store, &ctx, shown),
        Some(filter) => {
            // The folder's pinned chats first, in its order, then by time
            // (`Dialogs::MainList` of the filter).
            let pin_of = |peer| {
                (filter.pinned.iter())
                    .position(|p| *p == peer)
                    .unwrap_or(usize::MAX)
            };
            let mut picked: Vec<(usize, i32, DialogItem)> = everything
                .iter()
                .zip(&traits)
                .filter(|(_, t)| filter.contains(t))
                .map(|(d, _)| {
                    let item = dialog_item(store, d, &ctx);
                    (pin_of(d.dialog.peer), list_time(d), item)
                })
                .collect();
            // A community is in a folder only when chosen for it.
            for (peer, time, item) in groups.rows(store, &ctx) {
                if filter.has(peer) {
                    picked.push((pin_of(peer), time, item));
                }
            }
            picked.sort_by_key(|(pin, time, _)| (*pin, std::cmp::Reverse(*time)));
            picked
                .into_iter()
                .map(|(pin, _, item)| DialogItem {
                    pinned: pin != usize::MAX,
                    ..item
                })
                .collect()
        }
    };
    let _ = tx.send(Update::Dialogs {
        folder: folders.active,
        list: items,
    });
    // The chats of a collapsed community are in its own list (`chatsListFor`), and
    // its row adds nothing to the main one's counter.
    let main = || {
        (everything.iter().zip(&traits))
            .filter(|(d, _)| !groups.inside(d.dialog.peer))
            .map(|(_, t)| t)
    };
    // The column: "All chats" and the folders, with their unread chats.
    let column: Vec<FolderItem> = if folders.any() {
        folders
            .entries
            .iter()
            .map(|e| match e {
                FilterEntry::All => FolderItem {
                    id: 0,
                    title: "All chats".into(),
                    icon: FilterIcon::All,
                    badge: filters::unread_badge(main(), None),
                },
                FilterEntry::Folder(f) => FolderItem {
                    id: f.id,
                    title: f.title.clone(),
                    icon: f.icon(),
                    badge: filters::unread_badge(traits.iter(), Some(f)),
                },
            })
            .collect()
    } else {
        Vec::new()
    };
    if folders.sent.as_ref() != Some(&column) {
        folders.sent = Some(column.clone());
        let _ = tx.send(Update::Folders(column));
    }
    community::send(store, &folders.communities, tx)?;
    profile::send(store, &folders.profiles, tx);
    let archive = archive_info(store, &groups)?;
    if folders.archive_sent.as_ref() != Some(&archive) {
        folders.archive_sent = Some(archive.clone());
        let _ = tx.send(Update::Archive(archive));
    }
    if folders.archive_open {
        let list = groups
            .archived()
            .take(folders.archive_shown)
            .map(|d| dialog_item(store, d, &ctx))
            .collect();
        let _ = tx.send(Update::Dialogs {
            folder: ARCHIVE_LIST,
            list,
        });
    }
    let state = account_state(store, &ctx);
    if folders.state_sent != Some(state) {
        folders.state_sent = Some(state);
        let _ = tx.send(Update::AccountState(state));
    }
    Ok(())
}

/// `Folder::kShowChatNamesCount`: the archive's row names this many chats.
pub(super) const ARCHIVE_NAMES: usize = 8;

/// Archived chats looked at for the row (their unread count, the latest ones).
pub(super) const ARCHIVE_SCAN: usize = 1000;

/// The archive's row from the cache (`Folder::lastHistories`,
/// `ComposeFolderListEntryText`): the 8 latest chats by their last message, the
/// last of them left out when only one more would follow ("and 2 more chats").
pub(super) fn archive_info(
    store: &Storage,
    groups: &community::Groups,
) -> anyhow::Result<Option<ArchiveInfo>> {
    let mut list: Vec<&DialogView> = groups.archived().take(ARCHIVE_SCAN).collect();
    if list.is_empty() {
        return Ok(None);
    }
    let in_menu = store
        .meta_i64(tdr_data::ARCHIVE_IN_MENU_KEY)?
        .is_some_and(|v| v != 0);
    let count = (store
        .meta_i64(tdr_data::ARCHIVE_COUNT_KEY)?
        .unwrap_or(0)
        .max(0) as usize)
        .saturating_sub(groups.archived_inside())
        .max(list.len());
    let unread_of = |d: &DialogView| d.dialog.unread_count > 0 || d.dialog.unread_mark;
    let unread = list.iter().filter(|d| unread_of(d)).count() as u32;
    let list_all_reactions = list.iter().any(|d| d.dialog.unread_reactions > 0);
    // `Folder::reorderLastHistories`: the list's first chats (its pinned ones,
    // then by time with drafts) until eight unpinned were seen, ordered by
    // their last message's date.
    list.sort_by_key(|d| (!d.dialog.pinned, std::cmp::Reverse(list_time(d))));
    let mut unpinned = 0;
    let mut checked = 0;
    for d in &list {
        checked += 1;
        if !d.dialog.pinned {
            unpinned += 1;
            if unpinned >= ARCHIVE_NAMES {
                break;
            }
        }
    }
    list.truncate(checked);
    list.sort_by_key(|d| std::cmp::Reverse(d.top.as_ref().map_or(0, |m| m.date)));
    let last = &list[..list.len().min(ARCHIVE_NAMES)];
    let throw_away = last.len() > 1 && count == last.len() + 1;
    let shown = &last[..last.len() - usize::from(throw_away)];
    Ok(Some(ArchiveInfo {
        in_menu,
        names: shown
            .iter()
            .map(|d| {
                let name = d.peer.as_ref().map_or_else(String::new, |p| p.name.clone());
                (name, unread_of(d))
            })
            .collect(),
        more: count - shown.len(),
        unread,
        reactions: list_all_reactions,
    }))
}

/// The header data of a chat that may not be in the loaded list (a chat opened
/// from a forward): from its cached dialog, or just its peer.
pub(super) fn chat_info(store: &Storage, peer: PeerKey) -> Option<DialogItem> {
    let row = store.peer(peer).ok().flatten()?;
    let view = DialogView {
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
    };
    Some(dialog_item(store, &view, &Context::load(store)))
}

/// A row of Saved Messages' chats: whom from, under it the last saved message
/// (`Dialogs::InnerWidget::showSavedSublists`).
pub(super) fn sublist_item(
    store: &Storage,
    ctx: &Context,
    row: &tdr_data::tdr_storage::PeerRow,
    top: &MessageRow,
) -> DialogItem {
    let me = PeerKey::user(ctx.self_id);
    let mut item = dialog_item(store, &community::empty_view(row.key, row.clone()), ctx);
    let info = describe::message_info(top);
    let forward = info.forward.as_ref();
    let mut line = last_line_of(store, top, false);
    line.forwarded = forward.is_some_and(|f| f.forward_of_forward);
    let own = row.key == me;
    line.prefix = forward.filter(|_| !own).map(|f| {
        if f.outgoing_in_saved(me) {
            return "You".to_string();
        }
        let (from, name) = if f.forward_of_forward {
            (f.saved_from, &f.saved_from_name)
        } else {
            (f.from, &f.from_name)
        };
        match from {
            Some(from) => short_name(store, from, ctx.self_id),
            None => name.clone().unwrap_or_default(),
        }
    });
    line.prefix.take_if(|name| name.is_empty());
    item.last = line;
    item.last_read = None;
    item.time = present::dialogs_date(top.date, chrono::Local::now());
    item.draft = None;
    item.unread = 0;
    item.pinned = false;
    item.lastseen = None;
    item.unread_reactions = 0;
    item.extra = RowExtra::default();
    if own {
        item.name = "My Notes".into();
        item.extra.notes = true;
    } else if row.key == PeerKey::user(tdr_data::saved::HIDDEN_AUTHOR_ID) {
        item.name = "Author Hidden".into();
        item.badge = PeerBadge::None;
    }
    item
}

/// `ShareLinkText`: the comment on the lines after the link.
pub(super) fn under_link(
    link: &str,
    comment: Option<&(String, Vec<tdr_data::OutEntity>)>,
) -> (String, Vec<tdr_data::OutEntity>) {
    let Some((text, entities)) = comment else {
        return (link.to_string(), Vec::new());
    };
    let shift = link.encode_utf16().count() as i32 + 1;
    let moved = entities.iter().cloned().map(|mut e| {
        e.offset += shift;
        e
    });
    (format!("{link}\n{text}"), moved.collect())
}

/// `ChooseRecipientBoxController`'s list: every chat we can write to, Saved
/// Messages first.
pub(super) fn forward_targets(
    store: &Storage,
    folders: &Folders,
) -> anyhow::Result<ForwardTargets> {
    let ctx = Context::load(store);
    let me = PeerKey::user(ctx.self_id);
    let mut all = store.dialogs(0, ALL_DIALOGS)?;
    all.extend(store.dialogs(1, ALL_DIALOGS)?);
    all.retain(in_chat_list);
    let mut in_folders: HashMap<i32, Vec<PeerKey>> = HashMap::new();
    if folders.any() {
        for d in &all {
            let traits = chat_traits(store, d, &ctx);
            for entry in &folders.entries {
                if let FilterEntry::Folder(f) = entry
                    && f.contains(&traits)
                {
                    in_folders.entry(f.id).or_default().push(d.dialog.peer);
                }
            }
        }
    }
    let mut list: Vec<DialogItem> = all
        .iter()
        .map(|d| dialog_item(store, d, &ctx))
        .filter(|d| d.compose == Compose::Field && !d.is_replies)
        .collect();
    match list.iter().position(|d| d.peer == me) {
        Some(at) => list[..=at].rotate_right(1),
        None => list.splice(0..0, chat_info(store, me)).for_each(drop),
    }
    Ok((list, in_folders))
}

/// The chats and which of them are in which folder.
pub(super) type ForwardTargets = (Vec<DialogItem>, HashMap<i32, Vec<PeerKey>>);

/// Loads pages of the server's chat list until the `shown` first chats are confirmed
/// (or the list ends). Returns whether anything was loaded.
pub(super) async fn confirm_dialogs(sync: &mut Sync, shown: usize) -> bool {
    let mut any = false;
    while sync.dialogs_loaded() < shown && !sync.dialogs_complete() {
        match sync.load_more_dialogs().await {
            Ok(n) => any |= n > 0,
            Err(e) => {
                error!("chat list: {e}");
                break;
            }
        }
    }
    any
}
