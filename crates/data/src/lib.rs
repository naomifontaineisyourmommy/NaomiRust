//! Data layer: keeps the local cache in sync with the server.
//!
//! [`Sync`] owns the update [`Engine`](tdr_updates::Engine) and the [`Storage`]. On start
//! it either loads the chat list from scratch (`updates.getState` + `messages.getDialogs`)
//! or catches up from the saved state with `updates.getDifference`. Afterwards it applies
//! live updates. Every batch is written in one transaction together with the update
//! state it leads to, so after a crash the cache and the state always agree.

pub mod about;
pub mod ai_compose;
mod apply;
pub mod auto_download;
pub mod chat_actions;
mod cloud_drafts;
pub mod community;
pub mod convert;
pub mod countries;
mod countries_fallback;
pub mod describe;
mod dialogs;
pub mod drafts;
pub mod emoji_keywords;
pub mod emoji_sets;
pub mod extras;
pub mod filters;
pub mod gift_message;
pub mod gifts;
mod history;
pub mod login;
pub mod media;
pub mod media_view;
pub mod message_actions;
mod peers;
pub mod polls;
pub mod premium;
pub mod profile;
pub mod reactions;
pub mod rich;
pub mod saved;
pub mod search;
mod send;
pub mod send_files;
pub mod service_action;
pub mod speech_models;
pub mod star_ref;
pub mod stars;
pub mod stickers;
pub mod stories;
mod transcripts;
mod web_pages;

use apply::*;
pub use dialogs::*;
pub use history::*;
pub use peers::*;
pub use send::*;
pub use transcripts::*;

use std::time::{Duration, Instant};

use drafts::Drafts;
use tdr_api::{Client, Error as ApiError, Event};
use tdr_storage::{DialogRow, MessageRow, PeerKey, PeerKind, Storage, UpdateState};
use tdr_tl::{Deserializable, enums, functions, types};
use tdr_updates::{Action, Engine, Item, Output, State};
use tracing::{debug, info, warn};

pub use tdr_storage;
pub use tdr_tl;
pub use tdr_tl::enums::messages::ChatFull;

#[derive(Debug)]
pub enum Error {
    Api(ApiError),
    Storage(tdr_storage::Error),
    /// Something the client does not handle yet.
    Unsupported(&'static str),
    /// A file could not be written or read.
    Io(std::io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Api(e) => write!(f, "{e}"),
            Self::Storage(e) => write!(f, "cache: {e}"),
            Self::Unsupported(what) => write!(f, "not supported yet: {what}"),
            Self::Io(e) => write!(f, "file: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<ApiError> for Error {
    fn from(e: ApiError) -> Self {
        Self::Api(e)
    }
}
impl From<tdr_storage::Error> for Error {
    fn from(e: tdr_storage::Error) -> Self {
        Self::Storage(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// `updateMessagePoll`: the poll may be in several messages.
#[derive(Debug, Clone)]
pub struct PollUpdate {
    pub id: i64,
    poll: Option<enums::Poll>,
    results: enums::PollResults,
}

/// What a sync step changed.
#[derive(Debug, Default)]
pub struct Applied {
    /// New messages, in arrival order.
    pub new_messages: Vec<MessageRow>,
    pub edited: usize,
    pub deleted: usize,
    /// Messages of channels and supergroups deleted by the server
    /// (`updateDeleteChannelMessages`): an open thread drops them, while a
    /// row missing from the cache after a reset stays.
    pub deleted_channel_messages: Vec<(PeerKey, i32)>,
    /// Messages of private chats and basic groups deleted by the server.
    pub deleted_common_messages: Vec<i32>,
    /// The chat list was reloaded from scratch.
    pub reloaded: bool,
    /// Read marks or mute settings changed (check marks, badges).
    pub marks_changed: bool,
    /// Chats were pinned, unpinned or reordered.
    pub pinned_changed: bool,
    /// The folders changed (`updateDialogFilter*`): ask for them again.
    pub filters_changed: bool,
    /// The sticker sets, the favorite or recent stickers, the saved GIFs changed on
    /// another device.
    pub stickers_changed: bool,
    pub gifs_changed: bool,
    /// Users went online or offline.
    pub statuses_changed: bool,
    /// A service notification was added (`updateServiceNotification`).
    pub service_notification: bool,
    /// Local drafts changed by the server (another device): the input field of an
    /// open chat should show the new text (`None`: cleared).
    pub draft_changes: Vec<drafts::Change>,
    /// Chats whose pinned messages changed (`updatePinnedMessages`).
    pub pinned_messages: Vec<PeerKey>,
    /// Our own account went offline on another device (`updateUserStatus`):
    /// an online client says so again (`Updates::updateOnline`).
    pub other_offline: bool,
    /// Chats whose entries are asked for again (`requestDialogEntry`): the
    /// top message was deleted with no cached one before it, or a message
    /// we don't have got an unread reaction.
    pub lost_tops: Vec<PeerKey>,
    /// Server transcriptions that changed (`updateTranscribedAudio`): its
    /// id, still pending, the text so far.
    pub transcriptions: Vec<(i64, bool, String)>,
    /// Polls that changed ([`Sync::apply_poll`] for all their messages).
    pub polls: Vec<PollUpdate>,
    /// How many Stars we have now.
    pub stars_balance: Option<stars::Amount>,
    /// Cloud drafts seen while applying; turned into `draft_changes` by `Sync`.
    cloud_drafts: Vec<(PeerKey, drafts::CloudDraft, bool)>,
    /// What users do in chats now (`updateUserTyping` and the like).
    pub send_actions: Vec<UserAction>,
    /// `updateStory`, `updateReadStories`: applied to `Sync::stories`.
    stories: Vec<enums::Update>,
}

impl Applied {
    fn merge(&mut self, other: Applied) {
        self.new_messages.extend(other.new_messages);
        self.edited += other.edited;
        self.lost_tops.extend(other.lost_tops);
        self.transcriptions.extend(other.transcriptions);
        self.polls.extend(other.polls);
        self.stars_balance = other.stars_balance.or(self.stars_balance);
        self.deleted += other.deleted;
        self.deleted_channel_messages
            .extend(other.deleted_channel_messages);
        self.deleted_common_messages
            .extend(other.deleted_common_messages);
        self.reloaded |= other.reloaded;
        self.marks_changed |= other.marks_changed;
        self.stickers_changed |= other.stickers_changed;
        self.gifs_changed |= other.gifs_changed;
        self.pinned_changed |= other.pinned_changed;
        self.statuses_changed |= other.statuses_changed;
        self.service_notification |= other.service_notification;
        self.draft_changes.extend(other.draft_changes);
        self.cloud_drafts.extend(other.cloud_drafts);
        self.stories.extend(other.stories);
        self.send_actions.extend(other.send_actions);
        for peer in other.pinned_messages {
            if !self.pinned_messages.contains(&peer) {
                self.pinned_messages.push(peer);
            }
        }
        self.other_offline |= other.other_offline;
    }
}

/// How many chats to load when the cache is empty.
pub const INITIAL_DIALOGS: usize = 200;
const DIALOGS_PAGE: i32 = 100;

/// The archive's folder id (`Data::Folder::kId`).
pub const ARCHIVE_FOLDER: i32 = 1;
/// `meta` keys: the archive's size on the server; the account's
/// `SessionSettings::archiveInMainMenu`.
pub const ARCHIVE_COUNT_KEY: &str = "archive_count";
pub const ARCHIVE_IN_MENU_KEY: &str = "archive_in_main_menu";
/// `SessionSettings::phoneNumberHidden`: the own number under a spoiler in Settings.
pub const PHONE_HIDDEN_KEY: &str = "phone_number_hidden";
const CHANNEL_DIFFERENCE_LIMIT: i32 = 100;

pub struct Sync {
    client: Client,
    store: Storage,
    engine: Engine,
    self_id: i64,
    /// The last channel difference's `timeout`: when to poll the open
    /// channel again (`ptsSetWaitingForShortPoll`).
    channel_timeout: Option<i32>,
    drafts: Drafts,
    /// Drafts that came with the chat list, applied with the next `Applied`.
    dialog_drafts: Vec<(PeerKey, drafts::CloudDraft, bool)>,
    /// Where the next page of the server's chat list starts (`None`: at the top).
    dialogs_cursor: Option<DialogsCursor>,
    /// The server's chat list was loaded to its end in this session.
    dialogs_complete: bool,
    /// The same for the archive (folder 1).
    archive_cursor: Option<DialogsCursor>,
    archive_complete: bool,
    /// Chats loaded from the top of the server's list in this session.
    dialogs_loaded: usize,
    /// Chats the server's chat list had in this session.
    listed: std::collections::HashSet<PeerKey>,
    /// Pinned entries of the main list that are not chats we keep (the archive folder,
    /// communities), with their place among the pinned: a reorder must keep them.
    pinned_extra: Vec<(usize, enums::InputDialogPeer)>,
    /// Whom we post as in a chat (`SendAsPeers::chosen`), when not ourselves.
    send_as: std::collections::HashMap<PeerKey, PeerKey>,
    stories: stories::Stories,
    /// The stories' lists changed: the bridge sends them again.
    stories_changed: bool,
    /// Missed updates (or none loaded yet): ask for all of them again.
    stories_stale: bool,
    stories_to_ask: std::collections::HashSet<PeerKey>,
}

fn to_engine(s: UpdateState) -> State {
    State {
        pts: s.pts,
        qts: s.qts,
        date: s.date,
        seq: s.seq,
    }
}

fn to_storage(s: State) -> UpdateState {
    UpdateState {
        pts: s.pts,
        qts: s.qts,
        date: s.date,
        seq: s.seq,
    }
}

/// Our fix for drafts (`Drafts::keep_local_on_empty_cloud`), switched in
/// NaomiRust Settings ("Ignore empty drafts from server"); off by default.
pub static KEEP_LOCAL_DRAFTS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

impl Sync {
    pub fn new(client: Client, store: Storage) -> Result<Self> {
        let state = store.update_state()?.map(to_engine);
        let engine = Engine::new(state, store.channel_pts()?);
        let self_id = store.meta_i64("self_id")?.unwrap_or(0);
        let mut drafts = Drafts::new(true);
        for (peer, text, date) in store.drafts()? {
            drafts.restore_local(peer, text, date);
        }
        Ok(Self {
            client,
            store,
            engine,
            self_id,
            channel_timeout: None,
            drafts,
            dialog_drafts: Vec::new(),
            dialogs_cursor: None,
            dialogs_complete: false,
            archive_cursor: None,
            archive_complete: false,
            dialogs_loaded: 0,
            listed: Default::default(),
            pinned_extra: Vec::new(),
            send_as: std::collections::HashMap::new(),
            stories: stories::Stories::default(),
            stories_changed: false,
            stories_stale: true,
            stories_to_ask: Default::default(),
        })
    }

    pub fn store(&self) -> &Storage {
        &self.store
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    /// Brings the cache up to date: a full load if it is empty, otherwise the difference
    /// since the saved state.
    pub async fn start(&mut self) -> Result<Applied> {
        if self.self_id == 0 {
            let users = self
                .client
                .invoke(&functions::users::GetUsers {
                    id: vec![enums::InputUser::InputUserSelf],
                })
                .await?;
            if let Some(enums::User::User(u)) = users.first() {
                self.self_id = u.id;
                let row = convert::user_row(&users[0]);
                self.store.write(|w| {
                    w.set_meta_i64("self_id", u.id)?;
                    if let Some(r) = &row {
                        w.put_peer(r)?;
                    }
                    Ok(())
                })?;
            }
        }
        self.prune_kept_left()?;
        if self.store.meta_i64(MUTE_USERS)?.is_none() {
            self.load_notify_defaults().await?;
        }
        if !self.engine.has_state() || self.store.dialog_count()? == 0 {
            return self.full_load().await;
        }
        let out = self.engine.connection_restored();
        let mut applied = self.run(out).await?;
        // Channels are not part of the common difference: refresh the top of the chat
        // list so that channels with new posts move up (tdesktop reloads the whole list).
        let t = Instant::now();
        self.load_dialogs(DIALOGS_PAGE as usize).await?;
        debug!(elapsed = ?t.elapsed(), "chat list refreshed");
        self.apply_drafts(&mut applied)?;
        Ok(applied)
    }

    /// Loads the state and the chat list from scratch.
    async fn full_load(&mut self) -> Result<Applied> {
        let started = Instant::now();
        // State first: updates that happen while the list loads come through the
        // difference later (applying them twice is harmless).
        let enums::updates::State::State(state) =
            self.client.invoke(&functions::updates::GetState {}).await?;
        let state = State::from(&*state);
        self.store.write(|w| w.clear_dialogs())?;
        let loaded = self.load_dialogs(INITIAL_DIALOGS).await?;
        // The archive's first page: its row in the list (names, unread chats).
        self.archive_cursor = None;
        self.archive_complete = false;
        if let Err(e) = self.load_dialogs_page(ARCHIVE_FOLDER).await {
            debug!("archive: {e}");
        }
        let out = self.engine.set_state(state);
        let mut applied = self.commit(out)?;
        applied.reloaded = true;
        self.apply_drafts(&mut applied)?;
        info!(loaded, elapsed = ?started.elapsed(), "chat list loaded");
        Ok(applied)
    }

    /// The `InputPeer` of a cached chat (needs its access hash).
    pub fn input_peer(&self, peer: PeerKey) -> Option<enums::InputPeer> {
        profile::input_peer(&self.store, peer)
    }
}

impl Sync {}

/// Default `mute_until` per chat type (`account.getNotifySettings`), in `meta`.
pub const MUTE_USERS: &str = "mute_users";
pub const MUTE_CHATS: &str = "mute_chats";
pub const MUTE_BROADCASTS: &str = "mute_broadcasts";

/// The "Telegram" account that posts service notifications (`kServiceNotificationsId`).
pub const SERVICE_NOTIFICATIONS_ID: i64 = 777000;

fn unix_now() -> i32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i32)
}

impl Sync {}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(popup: bool, kind: &str, date: i32) -> enums::Update {
        enums::Update::ServiceNotification(Box::new(types::UpdateServiceNotification {
            popup,
            invert_media: false,
            inbox_date: Some(date),
            r#type: kind.into(),
            message: "New login.".into(),
            media: enums::MessageMedia::Empty,
            entities: vec![enums::MessageEntity::Bold(types::MessageEntityBold {
                offset: 0,
                length: 10,
            })],
        }))
    }

    /// `updateReadMessagesContents` and `updatePinnedMessages` change the
    /// cached message (its dot, its menu's "Unpin").
    #[test]
    fn read_contents_and_pins_patch_cached_messages() {
        let mut store = Storage::open_in_memory().unwrap();
        let user: enums::Peer = types::PeerUser { user_id: 5 }.into();
        let message = convert::short_to_message(
            (false, false, true, false),
            10,
            user.clone(),
            user.clone(),
            100,
            "voice",
            (None, None, None, None, None),
        );
        let row = convert::message_row(&message).unwrap();
        let mut applied = Applied::default();
        store
            .write(|w| {
                w.put_message(&row)?;
                let read: enums::Update = types::UpdateReadMessagesContents {
                    messages: vec![10],
                    pts: 1,
                    pts_count: 1,
                    date: None,
                }
                .into();
                apply_update(w, &read, 0, &mut applied)?;
                let pinned: enums::Update = types::UpdatePinnedMessages {
                    pinned: true,
                    peer: user.clone(),
                    messages: vec![10],
                    pts: 2,
                    pts_count: 1,
                }
                .into();
                apply_update(w, &pinned, 0, &mut applied)
            })
            .unwrap();
        let info = describe::message_info(&store.message(PeerKey::user(5), 10).unwrap().unwrap());
        assert!(!info.media_unread);
        assert!(info.pinned);
        assert_eq!(applied.pinned_messages, vec![PeerKey::user(5)]);
    }

    #[test]
    fn service_notifications_become_telegram_messages() {
        let mut store = Storage::open_in_memory().unwrap();
        let mut applied = Applied::default();
        let tg = PeerKey::user(SERVICE_NOTIFICATIONS_ID);
        store
            .write(|w| {
                // A nameless row of the account (seen before without its object) is
                // not "loaded": the made-up account replaces it.
                w.put_peer(&tdr_storage::PeerRow {
                    key: tg,
                    access_hash: None,
                    is_min: true,
                    is_megagroup: false,
                    members: None,
                    name: String::new(),
                    username: None,
                    raw: None,
                })?;
                apply_update(w, &notification(false, "auth123_1", 5000), 0, &mut applied)?;
                // The same one again (difference and live): no duplicate.
                apply_update(w, &notification(false, "auth123_1", 5000), 0, &mut applied)?;
                // Popups and forced log-outs are not messages.
                apply_update(w, &notification(true, "x", 5001), 0, &mut applied)?;
                apply_update(
                    w,
                    &notification(false, "AUTH_KEY_DROP_DUPLICATE", 5002),
                    0,
                    &mut applied,
                )
            })
            .unwrap();
        assert_eq!(applied.new_messages.len(), 1);
        assert!(applied.service_notification);
        let history = store.history(tg, 10).unwrap();
        assert_eq!(history.messages.len(), 1);
        assert_eq!(history.messages[0].text, "New login.");
        assert!(history.messages[0].id > tdr_storage::SERVER_MAX_MESSAGE_ID);
        let list = store.dialogs(0, 10).unwrap();
        assert_eq!(list[0].dialog.peer, tg);
        assert_eq!(list[0].dialog.unread_count, 1);
        assert_eq!(list[0].peer.as_ref().unwrap().name, "Telegram");
        // As `Session::serviceNotification` makes them: the account verified with
        // its number, the message with its entities.
        let info = describe::peer_info(list[0].peer.as_ref().unwrap());
        assert!(info.verified);
        assert_eq!(info.phone.as_deref(), Some("42777"));
        match &history.messages[0].raw {
            Some((_, bytes)) => {
                use tdr_tl::Deserializable;
                let m = enums::Message::from_bytes(&tdr_tl::Bytes::copy_from_slice(bytes)).unwrap();
                let enums::Message::Message(m) = m else {
                    panic!("not a message")
                };
                assert_eq!(m.entities.map(|e| e.len()), Some(1));
            }
            None => panic!("no object"),
        }
    }
}
