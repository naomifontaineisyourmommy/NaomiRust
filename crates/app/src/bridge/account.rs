//! The account itself: who we are, what its row in the menu shows, its files.

use super::*;

/// The account's own user.
#[derive(Debug, Clone, PartialEq)]
pub struct MeInfo {
    pub peer: PeerKey,
    pub name: String,
    pub initials: String,
    pub color: u8,
    pub photo: Option<(i64, i32)>,
    pub premium: bool,
    /// What stands after the name: an emoji status, the Premium star.
    pub badge: PeerBadge,
    /// "+7 900 123 45 67" (`Ui::FormatPhone`), and the username without "@".
    pub phone: Option<String>,
    pub username: Option<String>,
    /// The number is shown under a spoiler (the account's `phoneNumberHidden`).
    pub phone_hidden: bool,
}

/// Unread messages of an account (`Data::Session::unreadWithMentionsBadge`): the
/// main list's with the archive's, which is an entry of it, plus the chats marked
/// unread. A forum has its topics' messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AccountState {
    /// Muted chats counted.
    pub unread: u32,
    /// Muted chats left out.
    pub unmuted: u32,
    /// All of them are in muted chats (a grey badge, no dot).
    pub unread_muted: bool,
    /// The archive's part of `unread`; all of it is muted.
    pub archive: u32,
}

impl AccountState {
    /// The number in the main menu ("Skip muted chats in menu counters" is ours).
    pub fn menu_count(&self) -> u32 {
        if crate::app_settings::menu_skips_muted() {
            self.unmuted
        } else {
            self.unread
        }
    }
}

/// The counters from the cache.
pub(super) fn account_state(store: &Storage, ctx: &Context) -> AccountState {
    let mut state = AccountState::default();
    let mut mentions = 0u32;
    for row in store.unread_counts().unwrap_or_default() {
        let mut unread = row.unread.max(0) as u32;
        let default_mute = match row.peer.kind {
            PeerKind::User => ctx.mute_users,
            PeerKind::Channel if row.broadcast => ctx.mute_broadcasts,
            _ => ctx.mute_chats,
        };
        // A community's say; a collapsed one has its chats in a list of its own, not
        // in the main one (`chatsListFor`).
        let linked = (unread > 0 || row.mark)
            .then(|| store.peer(row.peer).ok().flatten())
            .flatten()
            .and_then(|p| describe::peer_info(&p).linked_community);
        if linked.is_some_and(|id| community::is_collapsed(store, id)) {
            continue;
        }
        let archived = row.folder_id == 1;
        let mute = row.mute_until.or_else(|| community_mute(store, linked));
        let muted = mute.map_or(default_mute, i64::from) > ctx.now;
        let mut muted_part = if muted { unread } else { 0 };
        let megagroup = row.peer.kind == PeerKind::Channel && !row.broadcast;
        if unread > 0
            && megagroup
            && (store.peer(row.peer).ok().flatten()).is_some_and(|p| describe::peer_info(&p).forum)
        {
            let topics = forum_unread(store, ctx, row.peer, row.unread, muted);
            (unread, muted_part) = (topics.messages, topics.messages_muted);
        }
        // A mark counts for a chat without unread messages (`UnreadState::marks`).
        if row.mark && unread == 0 {
            unread = 1;
            muted_part = u32::from(muted);
        }
        if archived {
            state.archive += unread;
            muted_part = unread;
        }
        mentions += u32::from(row.mentions > 0);
        state.unread += unread;
        state.unmuted += unread - muted_part.min(unread);
    }
    state.unread_muted = state.unread > 0 && mentions == 0 && state.unmuted == 0;
    state
}

/// The account's own user from the cache.
pub(super) fn me_info(store: &Storage) -> Option<MeInfo> {
    let self_id = store.meta_i64("self_id").ok().flatten()?;
    let peer = PeerKey::user(self_id);
    let row = store.peer(peer).ok().flatten()?;
    let info = describe::peer_info(&row);
    let username = describe::username(&row);
    let countries = COUNTRIES.get().map(Vec::as_slice).unwrap_or_default();
    Some(MeInfo {
        peer,
        initials: initials(&row.name),
        color: info.color.unwrap_or_else(|| color_index(self_id)),
        name: row.name,
        photo: info.photo,
        premium: info.premium,
        badge: PeerBadge::of(&info),
        phone: info
            .phone
            .filter(|p| !p.is_empty())
            .map(|p| tdr_data::login::format_phone(&p, countries)),
        username,
        phone_hidden: store
            .meta_i64(tdr_data::PHONE_HIDDEN_KEY)
            .ok()
            .flatten()
            .is_some_and(|v| v != 0),
    })
}

/// A country's name by its two letters.
pub fn country_name(iso: &str) -> Option<String> {
    let list = COUNTRIES.get()?;
    let found = list.iter().find(|c| c.iso2.eq_ignore_ascii_case(iso))?;
    Some(found.name.clone())
}

/// The countries' phone patterns, once loaded (for the own number in Settings).
pub(super) static COUNTRIES: std::sync::OnceLock<Vec<tdr_data::login::Country>> =
    std::sync::OnceLock::new();

/// Removes what an account keeps on disk: its session, cache and files.
pub fn remove_account_files(paths: &Paths) {
    let _ = std::fs::remove_file(&paths.session);
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut name = paths.cache.clone().into_os_string();
        name.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(name));
    }
    // The list goes, the user's files stay.
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut name = paths.downloads.clone().into_os_string();
        name.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(name));
    }
    let _ = std::fs::remove_dir_all(&paths.files);
}

/// What the window knows about each account's own user.
pub(super) static ME_SENT: std::sync::LazyLock<std::sync::Mutex<HashMap<PeerKey, MeInfo>>> =
    std::sync::LazyLock::new(Default::default);

/// Tells the window about our own user when it has changed: a name, a photo or an
/// emoji status set on another device.
pub(super) fn send_changed_me(store: &Storage, tx: &mpsc::UnboundedSender<Update>) {
    let Some(me) = me_info(store) else {
        return;
    };
    let mut sent = ME_SENT.lock().unwrap();
    if sent.get(&me.peer) != Some(&me) {
        sent.insert(me.peer, me.clone());
        let _ = tx.send(Update::Me(me));
    }
}

pub(super) fn send_me(store: &Storage, tx: &mpsc::UnboundedSender<Update>) {
    if let Some(me) = me_info(store) {
        ME_SENT.lock().unwrap().insert(me.peer, me.clone());
        let _ = tx.send(Update::Me(me));
    }
    // The transcription lock known from before (it outlives restarts).
    if let Some(until) = store
        .meta_i64(tdr_data::TRANSCRIBE_TRIALS_OVER_KEY)
        .ok()
        .flatten()
        .filter(|&u| u > chrono::Utc::now().timestamp())
    {
        let _ = tx.send(Update::TranscribeTrials {
            left: Some(0),
            until,
        });
    }
}

/// Our account has Telegram Premium.
pub(super) fn self_premium(store: &Storage) -> bool {
    store
        .meta_i64("self_id")
        .ok()
        .flatten()
        .and_then(|id| store.peer(PeerKey::user(id)).ok().flatten())
        .is_some_and(|p| describe::peer_info(&p).premium)
}

pub struct Paths {
    /// The account's number (`accounts.rs`).
    pub account: u32,
    pub session: PathBuf,
    pub cache: PathBuf,
    /// The file cache (userpics, media).
    pub files: PathBuf,
    /// The Downloads list.
    pub downloads: PathBuf,
    /// Where the saved files are, for all accounts.
    pub saved: PathBuf,
}
