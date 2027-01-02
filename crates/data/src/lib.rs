//! Data layer: keeps the local cache in sync with the server.
//!
//! [`Sync`] owns the update [`Engine`](tdr_updates::Engine) and the [`Storage`]. On start
//! it either loads the chat list from scratch (`updates.getState` + `messages.getDialogs`)
//! or catches up from the saved state with `updates.getDifference`. Afterwards it applies
//! live updates. Every batch is written in one transaction together with the update
//! state it leads to, so after a crash the cache and the state always agree.

pub mod about;
pub mod ai_compose;
pub mod auto_download;
pub mod chat_actions;
pub mod community;
pub mod convert;
pub mod countries;
mod countries_fallback;
pub mod describe;
pub mod drafts;
pub mod emoji_keywords;
pub mod emoji_sets;
pub mod extras;
pub mod filters;
pub mod gift_message;
pub mod gifts;
pub mod login;
pub mod media;
pub mod message_actions;
pub mod polls;
pub mod premium;
pub mod profile;
pub mod reactions;
pub mod rich;
pub mod saved;
pub mod search;
pub mod service_action;
pub mod speech_models;
pub mod star_ref;
pub mod stars;
pub mod stickers;
pub mod stories;
mod web_pages;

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

/// Formatting of a message being sent, in UTF-16 offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutEntity {
    pub offset: i32,
    pub length: i32,
    pub kind: OutKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutKind {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
    Pre(String),
    Blockquote,
    Spoiler,
    TextUrl(String),
    CustomEmoji(i64),
}

fn out_entity(e: &OutEntity) -> enums::MessageEntity {
    let (offset, length) = (e.offset, e.length);
    match &e.kind {
        OutKind::Bold => types::MessageEntityBold { offset, length }.into(),
        OutKind::Italic => types::MessageEntityItalic { offset, length }.into(),
        OutKind::Underline => types::MessageEntityUnderline { offset, length }.into(),
        OutKind::Strike => types::MessageEntityStrike { offset, length }.into(),
        OutKind::Code => types::MessageEntityCode { offset, length }.into(),
        OutKind::Pre(language) => types::MessageEntityPre {
            offset,
            length,
            language: language.clone(),
        }
        .into(),
        OutKind::Blockquote => types::MessageEntityBlockquote {
            collapsed: false,
            offset,
            length,
        }
        .into(),
        OutKind::Spoiler => types::MessageEntitySpoiler { offset, length }.into(),
        OutKind::TextUrl(url) => types::MessageEntityTextUrl {
            offset,
            length,
            url: url.clone(),
        }
        .into(),
        OutKind::CustomEmoji(document_id) => types::MessageEntityCustomEmoji {
            offset,
            length,
            document_id: *document_id,
        }
        .into(),
    }
}

/// A bank card's data (`payments.bankCardData`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankCard {
    pub title: String,
    /// (name, url) of places that open the card.
    pub links: Vec<(String, String)>,
}

/// Random bytes for `random_id` (the server deduplicates sends by it).
fn tdr_crypto_random() -> [u8; 8] {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("OS random number generator failed");
    b
}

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

/// `messages.getMessagesViews` (`ViewsManager`): posts seen, their counters back.
pub async fn fetch_message_views(
    client: &Client,
    peer: enums::InputPeer,
    ids: Vec<i32>,
) -> Result<enums::messages::MessageViews> {
    Ok(client
        .invoke(&functions::messages::GetMessagesViews {
            peer,
            id: ids,
            increment: true,
        })
        .await?)
}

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
/// A forum's topic (`forumTopic`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Topic {
    pub id: i32,
    pub title: String,
    /// `icon_color` (`ForumTopicIcons`), and its custom emoji instead.
    pub icon_color: i32,
    pub icon_emoji: Option<i64>,
    pub top_message: i32,
    pub unread: i32,
    pub pinned: bool,
    pub closed: bool,
    pub hidden: bool,
    pub muted: bool,
    /// Muted or not by its own setting; else as its forum is.
    pub own_mute: bool,
    /// Read up to this message; 0 or 1: never opened.
    pub read_inbox: i32,
    /// We created it.
    pub my: bool,
}

/// What a sent message replies to (`FullReplyTo`): the message and, in a thread
/// (a topic, a post's comments), its root.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutReply {
    pub msg_id: i32,
    pub top_id: Option<i32>,
    /// A part of the message is replied to ("Quote & Reply").
    pub quote: Option<OutQuote>,
}

/// The quoted part of a message: its text, formatting and place in the
/// message's text (UTF-16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutQuote {
    pub text: String,
    pub entities: Vec<OutEntity>,
    pub offset: i32,
}

/// `ReplyToForMTP`.
fn input_reply(r: OutReply) -> enums::InputReplyTo {
    let (text, entities, offset) = match r.quote {
        Some(q) => (
            Some(q.text),
            (!q.entities.is_empty()).then(|| q.entities.iter().map(out_entity).collect()),
            Some(q.offset),
        ),
        None => (None, None, None),
    };
    types::InputReplyToMessage {
        reply_to_msg_id: r.msg_id,
        top_msg_id: r.top_id,
        reply_to_peer_id: None,
        quote_text: text,
        quote_entities: entities,
        quote_offset: offset,
        monoforum_peer_id: None,
        todo_item_id: None,
        poll_option: None,
        quote_rich: None,
    }
    .into()
}

/// `kTimeOnce`: a view-once message's `ttl_seconds`.
pub const VIEW_ONCE: i32 = 0x7FFF_FFFF;

/// A recorded message to send.
#[derive(Debug, Clone)]
pub enum OutRecorded {
    /// Ogg Opus; `waveform` packed 5-bit (`documentWaveformEncode5bit`).
    Voice {
        ogg: Vec<u8>,
        duration_ms: u64,
        waveform: Vec<u8>,
        view_once: bool,
    },
    /// A square MP4.
    Round {
        mp4: Vec<u8>,
        duration_ms: u64,
        side: u32,
        view_once: bool,
    },
}

impl OutRecorded {
    /// The file's bytes and name.
    pub fn file(&self) -> (&[u8], &'static str) {
        match self {
            OutRecorded::Voice { ogg, .. } => (ogg, "audio.ogg"),
            OutRecorded::Round { mp4, .. } => (mp4, "video.mp4"),
        }
    }
}

/// An uploaded file, ready to be sent (`InputFile`).
#[derive(Debug, Clone)]
pub struct Uploaded(enums::InputFile);

impl Uploaded {
    /// A file that was never uploaded (the demo's sends).
    pub fn demo() -> Self {
        Self(
            types::InputFile {
                id: 0,
                parts: 0,
                name: String::new(),
                md5_checksum: String::new(),
            }
            .into(),
        )
    }
}

/// `upload.saveFilePart` parts in flight at once (`FileUploader`'s
/// parallel requests).
const UPLOAD_PARALLEL: usize = 4;

/// Uploads a file in 128 KB parts (`upload.saveFilePart`, or
/// `saveBigFilePart` past 10 MB, as `FileLoader`'s limits), several at a
/// time; `progress(bytes sent)` after each part.
pub async fn upload_file(
    client: &Client,
    bytes: &[u8],
    name: &str,
    progress: &(dyn Fn(usize) + Send + std::marker::Sync),
) -> Result<Uploaded> {
    const PART: usize = 128 * 1024;
    const BIG: usize = 10 * 1024 * 1024;
    let file_id = i64::from_le_bytes(tdr_crypto_random());
    let parts: Vec<Vec<u8>> = bytes.chunks(PART).map(<[u8]>::to_vec).collect();
    let total = parts.len().max(1) as i32;
    let big = bytes.len() > BIG;
    let mut pending = parts.into_iter().enumerate();
    let mut running = tokio::task::JoinSet::new();
    let mut sent = 0usize;
    loop {
        while running.len() < UPLOAD_PARALLEL
            && let Some((i, part)) = pending.next()
        {
            let client = client.clone();
            running.spawn(async move {
                let size = part.len();
                let result = if big {
                    client
                        .invoke(&functions::upload::SaveBigFilePart {
                            file_id,
                            file_part: i as i32,
                            file_total_parts: total,
                            bytes: part.into(),
                        })
                        .await
                } else {
                    client
                        .invoke(&functions::upload::SaveFilePart {
                            file_id,
                            file_part: i as i32,
                            bytes: part.into(),
                        })
                        .await
                };
                result.map(|_| size)
            });
        }
        let Some(done) = running.join_next().await else {
            break;
        };
        let size =
            done.map_err(|e| Error::Io(std::io::Error::other(format!("upload task: {e}"))))??;
        sent += size;
        progress(sent);
    }
    Ok(Uploaded(if big {
        types::InputFileBig {
            id: file_id,
            parts: total,
            name: name.to_string(),
        }
        .into()
    } else {
        types::InputFile {
            id: file_id,
            parts: total,
            name: name.to_string(),
            md5_checksum: String::new(),
        }
        .into()
    }))
}

/// What someone is doing in a chat (`Api::SendProgressType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendAction {
    Typing,
    RecordVideo,
    UploadVideo,
    RecordVoice,
    UploadVoice,
    RecordRound,
    UploadRound,
    UploadPhoto,
    UploadFile,
    ChooseLocation,
    ChooseContact,
    ChooseSticker,
    PlayGame,
}

/// `updateUserTyping`, `updateChatUserTyping`, `updateChannelUserTyping`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserAction {
    pub peer: PeerKey,
    /// The thread's first message, 0 outside of threads.
    pub root: i32,
    pub user: PeerKey,
    /// `None`: stopped.
    pub action: Option<SendAction>,
}

/// `Updates::handleSendActionUpdate`: `None` for what shows nothing here (a
/// group call's speakers, emoji interactions, bots' streamed drafts).
fn user_action(
    peer: PeerKey,
    root: Option<i32>,
    user: PeerKey,
    action: &enums::SendMessageAction,
    self_id: i64,
) -> Option<UserAction> {
    use enums::SendMessageAction as A;
    let action = match action {
        A::SendMessageCancelAction => None,
        A::SendMessageTypingAction => Some(SendAction::Typing),
        A::SendMessageRecordVideoAction => Some(SendAction::RecordVideo),
        A::SendMessageUploadVideoAction(_) => Some(SendAction::UploadVideo),
        A::SendMessageRecordAudioAction => Some(SendAction::RecordVoice),
        A::SendMessageUploadAudioAction(_) => Some(SendAction::UploadVoice),
        A::SendMessageRecordRoundAction => Some(SendAction::RecordRound),
        A::SendMessageUploadRoundAction(_) => Some(SendAction::UploadRound),
        A::SendMessageUploadPhotoAction(_) => Some(SendAction::UploadPhoto),
        A::SendMessageUploadDocumentAction(_) => Some(SendAction::UploadFile),
        A::SendMessageGeoLocationAction => Some(SendAction::ChooseLocation),
        A::SendMessageChooseContactAction => Some(SendAction::ChooseContact),
        A::SendMessageChooseStickerAction => Some(SendAction::ChooseSticker),
        A::SendMessageGamePlayAction => Some(SendAction::PlayGame),
        _ => return None,
    };
    let itself = PeerKey::user(self_id);
    if user.kind != PeerKind::User || user == itself || peer == itself {
        return None;
    }
    Some(UserAction {
        peer,
        root: root.unwrap_or(0),
        user,
        action,
    })
}

/// What the user is doing in a chat (`messages.setTyping`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutAction {
    RecordVoice,
    RecordRound,
    Cancel,
}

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

/// `messages.getDialogs` offsets: the last chat of the previous page.
#[derive(Clone)]
struct DialogsCursor {
    date: i32,
    id: i32,
    peer: enums::InputPeer,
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

    /// `Histories::requestDialogEntry`: a chat opened that the server's chat list has
    /// not shown in this session gets its dialog (`messages.getPeerDialogs`) and is
    /// listed by its last message. Unlike tdesktop, which forgets it on restart, it
    /// is kept in the cache: the chat exists, the list just leaves it out. Returns
    /// whether one came.
    /// `contacts.resolveUsername` (`SessionNavigation::resolveUsername`): the peer
    /// with this username, stored in the cache; `None` when nobody has it.
    pub async fn resolve_username(&mut self, username: &str) -> Result<Option<PeerKey>> {
        let request = functions::contacts::ResolveUsername {
            username: username.to_string(),
            referer: None,
        };
        let enums::contacts::ResolvedPeer::ResolvedPeer(answer) =
            match self.client.invoke(&request).await {
                Ok(answer) => answer,
                // USERNAME_NOT_OCCUPIED, USERNAME_INVALID.
                Err(ApiError::Rpc(e)) if e.code == 400 => return Ok(None),
                Err(e) => return Err(e.into()),
            };
        let rows: Vec<_> = answer
            .users
            .iter()
            .filter_map(convert::user_row)
            .chain(answer.chats.iter().filter_map(convert::chat_row))
            .collect();
        self.store.write(|w| {
            for p in &rows {
                w.put_peer(p)?;
            }
            Ok(())
        })?;
        Ok(Some(convert::peer_key(&answer.peer)))
    }

    /// `contacts.resolvePhone` (a phone number's menu): the user with this number,
    /// stored in the cache; `None` when it is not on Telegram (or hidden).
    pub async fn resolve_phone(&mut self, phone: &str) -> Result<Option<PeerKey>> {
        let request = functions::contacts::ResolvePhone {
            phone: phone.to_string(),
        };
        let enums::contacts::ResolvedPeer::ResolvedPeer(answer) =
            match self.client.invoke(&request).await {
                Ok(answer) => answer,
                Err(ApiError::Rpc(e)) if e.code == 400 => return Ok(None),
                Err(e) => return Err(e.into()),
            };
        let rows: Vec<_> = answer
            .users
            .iter()
            .filter_map(convert::user_row)
            .chain(answer.chats.iter().filter_map(convert::chat_row))
            .collect();
        self.store.write(|w| {
            for p in &rows {
                w.put_peer(p)?;
            }
            Ok(())
        })?;
        Ok(Some(convert::peer_key(&answer.peer)))
    }

    /// `payments.getBankCardData` (a card number's menu): the bank's name and
    /// links to open the card in, `None` when the server does not know it.
    pub async fn bank_card(&mut self, number: &str) -> Result<Option<BankCard>> {
        let request = functions::payments::GetBankCardData {
            number: number.to_string(),
        };
        let enums::payments::BankCardData::BankCardData(data) =
            match self.client.invoke(&request).await {
                Ok(answer) => answer,
                Err(ApiError::Rpc(e)) if e.code == 400 => return Ok(None),
                Err(e) => return Err(e.into()),
            };
        Ok(Some(BankCard {
            title: data.title,
            links: data
                .open_urls
                .into_iter()
                .map(|u| {
                    let enums::BankCardOpenUrl::BankCardOpenUrl(u) = u;
                    (u.name, u.url)
                })
                .collect(),
        }))
    }

    /// Kept chats we are not in (kept before this rule, or left since) leave the list.
    fn prune_kept_left(&mut self) -> Result<()> {
        let left: Vec<PeerKey> = self
            .store
            .kept_dialogs()?
            .into_iter()
            .filter(|&key| key.kind != PeerKind::User)
            .filter(|&key| {
                self.store
                    .peer(key)
                    .ok()
                    .flatten()
                    .is_some_and(|p| describe::peer_info(&p).left)
            })
            .collect();
        if !left.is_empty() {
            self.store.write(|w| {
                for key in &left {
                    w.delete_dialog(*key)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    pub async fn request_dialog_entry(&mut self, peer: PeerKey) -> Result<bool> {
        if self.listed.contains(&peer) {
            return Ok(false);
        }
        self.load_dialog_entry(peer).await
    }

    /// The chat's entry from the server (`messages.getPeerDialogs`), stored;
    /// false when there is no such chat any more.
    pub async fn load_dialog_entry(&mut self, peer: PeerKey) -> Result<bool> {
        self.load_dialog_entries(&[peer]).await
    }

    /// The same for several chats at once; false when none came.
    pub async fn load_dialog_entries(&mut self, peers: &[PeerKey]) -> Result<bool> {
        let input: Vec<enums::InputDialogPeer> = peers
            .iter()
            .filter_map(|p| self.input_dialog_peer(*p))
            .collect();
        if input.is_empty() {
            return Ok(false);
        }
        let enums::messages::PeerDialogs::PeerDialogs(answer) = self
            .client
            .invoke(&functions::messages::GetPeerDialogs { peers: input })
            .await?;
        let message_rows: Vec<MessageRow> = answer
            .messages
            .iter()
            .filter_map(convert::message_row)
            .collect();
        let peer_rows: Vec<_> = answer
            .users
            .iter()
            .filter_map(convert::user_row)
            .chain(answer.chats.iter().filter_map(convert::chat_row))
            .collect();
        let rows: Vec<DialogRow> = answer
            .dialogs
            .iter()
            .filter_map(|d| match d {
                enums::Dialog::Dialog(d) => Some(d),
                _ => None,
            })
            .map(|d| {
                let key = convert::peer_key(&d.peer);
                DialogRow {
                    peer: key,
                    top_message: d.top_message,
                    top_date: message_rows
                        .iter()
                        .find(|m| m.peer == key && m.id == d.top_message)
                        .map_or(0, |m| m.date),
                    pinned: d.pinned,
                    folder_id: d.folder_id.unwrap_or(0),
                    unread_count: d.unread_count,
                    pts: d.pts,
                    read_inbox_max_id: d.read_inbox_max_id,
                    read_outbox_max_id: d.read_outbox_max_id,
                    mute_until: convert::mute_until(&d.notify_settings),
                    unread_mentions: d.unread_mentions_count,
                    unread_mark: d.unread_mark,
                    unread_reactions: d.unread_reactions_count,
                }
            })
            .collect();
        if rows.is_empty() {
            // No such chat any more.
            if let [peer] = peers {
                self.store.write(|w| w.delete_dialog(*peer))?;
            }
            return Ok(false);
        }
        // A group or channel we are not in is stored too (its history is read
        // through its row) but stays out of the list (`shouldBeInChatList`, see
        // `bridge::in_chat_list`).
        self.store.write(|w| {
            for p in &peer_rows {
                w.put_peer(p)?;
            }
            for m in &message_rows {
                w.put_message(m)?;
            }
            for d in &rows {
                w.put_dialog(d)?;
                w.set_kept(d.peer, true)?;
            }
            Ok(())
        })?;
        Ok(!rows.is_empty())
    }

    /// The whole chat list has been loaded from the server in this session.
    pub fn dialogs_complete(&self) -> bool {
        self.dialogs_complete
    }

    /// How many chats from the top of the list are confirmed by the server in this
    /// session (the cache below them may be stale).
    pub fn dialogs_loaded(&self) -> usize {
        self.dialogs_loaded
    }

    /// The next page of the chat list (tdesktop loads it as the list is scrolled down).
    /// Returns how many chats came.
    pub async fn load_more_dialogs(&mut self) -> Result<usize> {
        if self.dialogs_complete {
            return Ok(0);
        }
        self.load_dialogs_page(0).await
    }

    /// "Move to main menu" / "Move to chat list" of the archive's menu: the
    /// account's `archiveInMainMenu`, kept with its cache.
    pub fn set_archive_in_menu(&mut self, in_menu: bool) -> Result<()> {
        self.store
            .write(|w| w.set_meta_i64(ARCHIVE_IN_MENU_KEY, in_menu.into()))?;
        Ok(())
    }

    /// "Hide with Spoiler" of the own phone number (`setPhoneNumberHidden`).
    pub fn set_phone_hidden(&mut self, hidden: bool) -> Result<()> {
        self.store
            .write(|w| w.set_meta_i64(PHONE_HIDDEN_KEY, hidden.into()))?;
        Ok(())
    }

    /// Loads messages by id (`ApiWrap::requestMessageData`: `channels.getMessages`
    /// or `messages.getMessages`), e.g. the replied ones, into the cache without
    /// touching its history segments. Returns the ids that exist.
    pub async fn fetch_messages(&mut self, peer: PeerKey, ids: &[i32]) -> Result<Vec<i32>> {
        let id: Vec<enums::InputMessage> = ids
            .iter()
            .map(|&id| enums::InputMessage::ID(types::InputMessageID { id }))
            .collect();
        let answer = if peer.kind == PeerKind::Channel {
            let Some(access_hash) = self.store.access_hash(peer)? else {
                return Ok(Vec::new());
            };
            self.client
                .invoke(&functions::channels::GetMessages {
                    channel: types::InputChannel {
                        channel_id: peer.id,
                        access_hash,
                    }
                    .into(),
                    id,
                })
                .await?
        } else {
            self.client
                .invoke(&functions::messages::GetMessages { id })
                .await?
        };
        let (messages, chats, users) = match answer {
            enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::ChannelMessages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::NotModified(_) => return Ok(Vec::new()),
        };
        let rows: Vec<MessageRow> = messages.iter().filter_map(convert::message_row).collect();
        let peers: Vec<_> = users
            .iter()
            .filter_map(convert::user_row)
            .chain(chats.iter().filter_map(convert::chat_row))
            .collect();
        self.store.write(|w| {
            for p in &peers {
                w.put_peer(p)?;
            }
            for m in &rows {
                w.put_message(m)?;
            }
            Ok(())
        })?;
        Ok(rows
            .iter()
            .filter(|m| m.peer == peer)
            .map(|m| m.id)
            .collect())
    }

    /// Joins a channel or supergroup (`ApiWrap::joinChannel`: `channels.joinChannel`).
    /// `Err` carries the server's error type for the window's message
    /// (`INVITE_REQUEST_SENT`, `CHANNELS_TOO_MUCH`, ...).
    pub async fn join(&mut self, peer: PeerKey) -> Result<std::result::Result<Applied, String>> {
        let Some(access_hash) = self.store.access_hash(peer)? else {
            return Ok(Err("CHANNEL_PRIVATE".into()));
        };
        let answer = self
            .client
            .invoke(&functions::channels::JoinChannel {
                for_news: false,
                channel: types::InputChannel {
                    channel_id: peer.id,
                    access_hash,
                }
                .into(),
            })
            .await;
        match answer {
            Ok(enums::messages::ChatInviteJoinResult::Ok(ok)) => {
                let mut applied = self.feed(ok.updates).await?;
                applied.pinned_changed = true;
                Ok(Ok(applied))
            }
            // A bot's web view before joining: not supported yet.
            Ok(_) => Ok(Err("WEBVIEW".into())),
            Err(ApiError::Rpc(e)) => Ok(Err(e.message.clone())),
            Err(e) => Err(e.into()),
        }
    }

    /// Leaves a group or channel ("Leave group", "Leave channel", "Delete and
    /// leave" of a basic group; `ApiWrap::deleteConversation`): `channels.leaveChannel`,
    /// or `messages.deleteChatUser` for ourselves and the history deleted.
    pub async fn leave(&mut self, peer: PeerKey) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let updates = match peer.kind {
            PeerKind::Channel => {
                let Some(access_hash) = access_hash else {
                    return Ok(Applied::default());
                };
                self.client
                    .invoke(&functions::channels::LeaveChannel {
                        channel: types::InputChannel {
                            channel_id: peer.id,
                            access_hash,
                        }
                        .into(),
                    })
                    .await?
            }
            PeerKind::Chat => {
                let updates = self
                    .client
                    .invoke(&functions::messages::DeleteChatUser {
                        revoke_history: false,
                        chat_id: peer.id,
                        user_id: enums::InputUser::InputUserSelf,
                    })
                    .await?;
                let mut applied = self.feed(updates).await?;
                if let Some(input) = convert::input_peer(peer, None) {
                    let _ = self
                        .client
                        .invoke(&functions::messages::DeleteHistory {
                            just_clear: false,
                            revoke: false,
                            peer: input,
                            max_id: 0,
                            min_date: None,
                            max_date: None,
                        })
                        .await?;
                }
                self.store.write(|w| w.delete_dialog(peer))?;
                applied.pinned_changed = true;
                return Ok(applied);
            }
            PeerKind::User => return Ok(Applied::default()),
        };
        let mut applied = self.feed(updates).await?;
        applied.pinned_changed = true;
        Ok(applied)
    }

    /// The archive was loaded to its end in this session.
    pub fn archive_complete(&self) -> bool {
        self.archive_complete
    }

    /// The next page of the archive (folder 1; `messages.getDialogs` with its
    /// `folder_id`, as tdesktop's `requestDialogs(folder)`), from its top the first
    /// time. Returns how many chats came.
    pub async fn load_more_archive(&mut self) -> Result<usize> {
        if self.archive_complete {
            return Ok(0);
        }
        self.load_dialogs_page(ARCHIVE_FOLDER).await
    }

    /// The user dragged the pinned chats of the main list into `order`: stored, then
    /// sent as tdesktop's `ApiWrap::savePinnedOrder` does.
    pub async fn reorder_pinned(&mut self, order: Vec<PeerKey>) -> Result<()> {
        self.store.write(|w| w.set_pinned_order(0, &order))?;
        let mut input: Vec<enums::InputDialogPeer> = order
            .iter()
            .filter_map(|&peer| self.input_dialog_peer(peer))
            .collect();
        // `force` unpins whatever the order leaves out: only send it when nothing is
        // missing.
        let complete = input.len() == order.len();
        for (index, extra) in &self.pinned_extra {
            input.insert((*index).min(input.len()), extra.clone());
        }
        self.client
            .invoke(&functions::messages::ReorderPinnedDialogs {
                force: complete,
                folder_id: 0,
                order: input,
            })
            .await?;
        Ok(())
    }

    /// A chat list entry for the requests: a community has its own kind.
    fn input_dialog_peer(&self, peer: PeerKey) -> Option<enums::InputDialogPeer> {
        let input = self.input_peer(peer)?;
        let community = self
            .store
            .peer(peer)
            .ok()
            .flatten()
            .is_some_and(|p| describe::peer_info(&p).community.is_some());
        Some(match input {
            enums::InputPeer::Channel(c) if community => {
                enums::InputDialogPeer::Community(Box::new(types::InputDialogPeerCommunity {
                    community: enums::InputChannel::InputChannel(types::InputChannel {
                        channel_id: c.channel_id,
                        access_hash: c.access_hash,
                    }),
                }))
            }
            peer => {
                enums::InputDialogPeer::InputDialogPeer(Box::new(types::InputDialogPeer { peer }))
            }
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

    /// Default mute settings of private chats, groups and channels (chats without their
    /// own setting follow them). Later changes come as `updateNotifySettings`.
    async fn load_notify_defaults(&mut self) -> Result<()> {
        let get = |peer| functions::account::GetNotifySettings { peer };
        let (users, chats, broadcasts) = (
            get(enums::InputNotifyPeer::InputNotifyUsers),
            get(enums::InputNotifyPeer::InputNotifyChats),
            get(enums::InputNotifyPeer::InputNotifyBroadcasts),
        );
        let (users, chats, broadcasts) = tokio::join!(
            self.client.invoke(&users),
            self.client.invoke(&chats),
            self.client.invoke(&broadcasts),
        );
        let (users, chats, broadcasts) = (users?, chats?, broadcasts?);
        self.store.write(|w| {
            for (key, settings) in [
                (MUTE_USERS, &users),
                (MUTE_CHATS, &chats),
                (MUTE_BROADCASTS, &broadcasts),
            ] {
                w.set_meta_i64(key, convert::mute_until(settings).unwrap_or(0).into())?;
            }
            Ok(())
        })?;
        Ok(())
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

    /// Loads the chat list from the top until `limit` chats came (or its end).
    async fn load_dialogs(&mut self, limit: usize) -> Result<usize> {
        self.dialogs_cursor = None;
        self.dialogs_complete = false;
        self.dialogs_loaded = 0;
        let mut loaded = 0;
        while loaded < limit && !self.dialogs_complete {
            loaded += self.load_dialogs_page(0).await?;
        }
        Ok(loaded)
    }

    /// One page of the chat list after `dialogs_cursor`. The cache may hold chats from
    /// earlier sessions that are no longer in the list or have moved: every page
    /// replaces the cached chats in the range of dates it covers, so the part of the
    /// list loaded in this session is exact.
    async fn load_dialogs_page(&mut self, folder: i32) -> Result<usize> {
        let request = self.dialogs_page_request(folder);
        let page = self.client.invoke(&request).await?;
        self.apply_dialogs_page(folder, page)
    }

    /// The next page of the whole list, the archive after the chats: a task
    /// asks for it, [`Self::apply_page`] takes the answer.
    pub fn next_page_request(&self) -> Option<(i32, functions::messages::GetDialogs)> {
        let folder = match (self.dialogs_complete, self.archive_complete) {
            (false, _) => 0,
            (true, false) => ARCHIVE_FOLDER,
            (true, true) => return None,
        };
        Some((folder, self.dialogs_page_request(folder)))
    }

    /// The answer to [`Self::next_page_request`]; dropped when the list went
    /// on without it.
    pub fn apply_page(
        &mut self,
        folder: i32,
        request: &functions::messages::GetDialogs,
        page: enums::messages::Dialogs,
    ) -> Result<()> {
        let now = self.dialogs_page_request(folder);
        let complete = if folder == ARCHIVE_FOLDER {
            self.archive_complete
        } else {
            self.dialogs_complete
        };
        let same = (now.offset_date, now.offset_id) == (request.offset_date, request.offset_id);
        if same && !complete {
            self.apply_dialogs_page(folder, page)?;
        }
        Ok(())
    }

    fn dialogs_page_request(&self, folder: i32) -> functions::messages::GetDialogs {
        let archive = folder == ARCHIVE_FOLDER;
        let cursor = if archive {
            &self.archive_cursor
        } else {
            &self.dialogs_cursor
        };
        let (offset_date, offset_id, offset_peer) = match cursor {
            Some(c) => (c.date, c.id, c.peer.clone()),
            None => (0, 0, enums::InputPeer::Empty),
        };
        functions::messages::GetDialogs {
            exclude_pinned: false,
            folder_id: archive.then_some(folder),
            offset_date,
            offset_id,
            offset_peer,
            limit: DIALOGS_PAGE,
            hash: 0,
        }
    }

    fn apply_dialogs_page(&mut self, folder: i32, page: enums::messages::Dialogs) -> Result<usize> {
        let archive = folder == ARCHIVE_FOLDER;
        let cursor = if archive {
            &self.archive_cursor
        } else {
            &self.dialogs_cursor
        };
        let first = cursor.is_none();
        let offset_date = cursor.as_ref().map_or(0, |c| c.date);
        let (dialogs, messages, chats, users, slice, total) = match page {
            enums::messages::Dialogs::Dialogs(d) => {
                let total = d.dialogs.len() as i64;
                (d.dialogs, d.messages, d.chats, d.users, false, total)
            }
            enums::messages::Dialogs::Slice(d) => {
                let total = i64::from(d.count);
                (d.dialogs, d.messages, d.chats, d.users, true, total)
            }
            enums::messages::Dialogs::NotModified(_) => {
                if archive {
                    self.archive_complete = true;
                } else {
                    self.dialogs_complete = true;
                }
                return Ok(0);
            }
        };
        let message_rows: Vec<MessageRow> =
            messages.iter().filter_map(convert::message_row).collect();
        let peer_rows: Vec<_> = users
            .iter()
            .filter_map(convert::user_row)
            .chain(chats.iter().filter_map(convert::chat_row))
            .collect();
        let hash_of = |key: PeerKey| {
            peer_rows
                .iter()
                .find(|p| p.key == key)
                .and_then(|p| p.access_hash)
        };
        let mut rows = Vec::new();
        let mut communities: Vec<DialogRow> = Vec::new();
        // The first page starts with every pinned entry, in order.
        let mut pinned_order = Vec::new();
        let mut pinned_extra = Vec::new();
        for d in &dialogs {
            let d = match d {
                enums::Dialog::Dialog(d) => d,
                enums::Dialog::Folder(f) => {
                    if f.pinned {
                        let enums::Folder::Folder(folder) = &f.folder;
                        pinned_extra.push((
                            pinned_order.len() + pinned_extra.len(),
                            enums::InputDialogPeer::Folder(types::InputDialogPeerFolder {
                                folder_id: folder.id,
                            }),
                        ));
                    }
                    continue;
                }
                enums::Dialog::Community(c) => {
                    // Its place comes from its chats (`Data::CommunityInfo`), the
                    // server knows whether it is pinned or muted.
                    let peer = PeerKey::channel(c.community_id);
                    if c.pinned {
                        pinned_order.push(peer);
                    }
                    communities.push(DialogRow {
                        peer,
                        top_message: 0,
                        top_date: 0,
                        pinned: c.pinned,
                        folder_id: 0,
                        unread_count: 0,
                        pts: None,
                        read_inbox_max_id: 0,
                        read_outbox_max_id: 0,
                        mute_until: convert::mute_until(&c.notify_settings),
                        unread_mentions: 0,
                        unread_mark: false,
                        unread_reactions: 0,
                    });
                    continue;
                }
            };
            let peer = convert::peer_key(&d.peer);
            let top_date = message_rows
                .iter()
                .find(|m| m.peer == peer && m.id == d.top_message)
                .map_or(0, |m| m.date);
            if peer.kind == PeerKind::Channel
                && let Some(pts) = d.pts
            {
                self.engine.set_channel_pts(peer.id, pts);
            }
            if let Some(draft) = &d.draft {
                self.dialog_drafts
                    .push((peer, convert::cloud_draft(draft), true));
            }
            if d.pinned {
                pinned_order.push(peer);
            }
            rows.push(DialogRow {
                peer,
                top_message: d.top_message,
                top_date,
                pinned: d.pinned,
                folder_id: d.folder_id.unwrap_or(0),
                unread_count: d.unread_count,
                pts: d.pts,
                read_inbox_max_id: d.read_inbox_max_id,
                read_outbox_max_id: d.read_outbox_max_id,
                mute_until: convert::mute_until(&d.notify_settings),
                unread_mentions: d.unread_mentions_count,
                unread_mark: d.unread_mark,
                unread_reactions: d.unread_reactions_count,
            });
        }
        let complete = !slice || dialogs.len() < DIALOGS_PAGE as usize || rows.is_empty();
        // The page's range of dates among unpinned chats: (its oldest, the cursor).
        let oldest = rows.iter().filter(|r| !r.pinned).map(|r| r.top_date).min();
        let after = if complete { None } else { oldest };
        let before = (!first).then_some(offset_date);
        let prune = complete || oldest.is_some();
        let keep: Vec<PeerKey> = rows.iter().chain(&communities).map(|r| r.peer).collect();
        self.listed.extend(keep.iter().copied());
        let dirty = self.engine.take_dirty_channels();
        let removed = self.store.write(|w| {
            for p in &peer_rows {
                w.put_peer(p)?;
            }
            for m in &message_rows {
                w.put_message(m)?;
            }
            for d in rows.iter().chain(&communities) {
                w.put_dialog(d)?;
                // Listed after all: an ordinary chat again.
                w.set_kept(d.peer, false)?;
            }
            for (id, pts) in &dirty {
                w.set_channel_pts(*id, *pts)?;
            }
            if first {
                w.set_pinned_order(folder, &pinned_order)?;
            }
            // How many chats the archive has (`chatsList()->fullSize()`): "and N
            // more chats" on its row.
            if archive {
                w.set_meta_i64(ARCHIVE_COUNT_KEY, total)?;
            }
            if prune {
                w.prune_dialogs(folder, after, before, &keep)
            } else {
                Ok(0)
            }
        })?;
        if first && !archive {
            self.pinned_extra = pinned_extra;
        }
        if removed > 0 {
            debug!(removed, "stale chats dropped from the cached list");
        }
        // Continue after the last chat of this page.
        let next = rows.last().and_then(|last| {
            let peer = convert::input_peer(last.peer, hash_of(last.peer))?;
            Some(DialogsCursor {
                date: last.top_date,
                id: last.top_message,
                peer,
            })
        });
        let complete = complete || next.is_none();
        if archive {
            self.archive_complete = complete;
            self.archive_cursor = next;
        } else {
            self.dialogs_complete = complete;
            self.dialogs_loaded += rows.len();
            self.dialogs_cursor = next;
        }
        Ok(rows.len())
    }

    /// Waits up to `timeout` for updates and applies them.
    pub async fn next(&mut self, timeout: Duration) -> Result<Applied> {
        let event = self.wait_event(timeout).await;
        self.process(event).await
    }

    /// Waits for the next event (or the next gap deadline). Cancel-safe: use it inside
    /// `select!` and pass the result to [`Sync::process`], which must not be cancelled.
    pub async fn wait_event(&self, timeout: Duration) -> Option<Event> {
        let wait = match self.engine.next_deadline() {
            Some(d) => d.saturating_duration_since(Instant::now()).min(timeout),
            None => timeout,
        };
        self.client.next_event(wait).await
    }

    /// Applies an event from [`Sync::wait_event`] (`None`: a timeout).
    pub async fn process(&mut self, event: Option<Event>) -> Result<Applied> {
        let out = match event {
            Some(Event::Update(bytes)) => match enums::Updates::from_bytes(&bytes) {
                Ok(u) => self.engine.feed(u, Instant::now()),
                Err(e) => {
                    debug!("not an Updates object: {e}");
                    Output::default()
                }
            },
            Some(Event::NewSession | Event::Reconnected) => self.engine.connection_restored(),
            Some(Event::ConnectionLost) | None => self.engine.poll(Instant::now()),
        };
        self.run(out).await
    }

    /// Feeds `Updates` returned by a request (e.g. `messages.sendMessage`).
    pub async fn feed(&mut self, updates: enums::Updates) -> Result<Applied> {
        let out = self.engine.feed(updates, Instant::now());
        self.run(out).await
    }

    /// The field of `peer` holds `text` (typed, or the chat was left): keep it as the
    /// local draft. Returns whether it changed; [`Sync::save_drafts_to_cloud`] uploads.
    pub fn set_draft(&mut self, peer: PeerKey, text: &str) -> Result<bool> {
        let now = self.client.server_time();
        if !self.drafts.set_local(peer, text, now) {
            return Ok(false);
        }
        let draft = self.drafts.local(peer).map(|d| (d.text.clone(), d.date));
        self.store
            .write(|w| w.set_draft(peer, draft.as_ref().map(|(t, d)| (t.as_str(), *d))))?;
        Ok(true)
    }

    /// Local drafts not yet saved to the cloud.
    pub fn has_unsaved_drafts(&self) -> bool {
        !self.drafts.pending_cloud_saves().is_empty()
    }

    /// `ApiWrap::saveDraftsToCloud`: `messages.saveDraft` for every changed draft.
    pub async fn save_drafts_to_cloud(&mut self) -> Result<()> {
        for peer in self.drafts.pending_cloud_saves() {
            let access_hash = self.store.access_hash(peer)?;
            let Some(input) = convert::input_peer(peer, access_hash) else {
                self.drafts.start_save(peer, 0);
                self.drafts.finish_save(peer, 0);
                continue;
            };
            let message = self.drafts.start_save(peer, self.client.server_time());
            let result = self
                .client
                .invoke(&functions::messages::SaveDraft {
                    no_webpage: false,
                    invert_media: false,
                    reply_to: None,
                    peer: input,
                    message,
                    entities: None,
                    media: None,
                    effect: None,
                    suggested_post: None,
                    rich_message: None,
                })
                .await;
            self.drafts.finish_save(peer, self.client.server_time());
            if let Err(e) = result {
                debug!(?peer, "saveDraft failed: {e}");
            }
        }
        Ok(())
    }

    /// Turns the cloud drafts collected while applying into local draft changes, and
    /// clears drafts that were sent from another device.
    fn apply_drafts(&mut self, applied: &mut Applied) -> Result<()> {
        self.stories_stale |= applied.reloaded;
        if !applied.stories.is_empty() {
            let updates = std::mem::take(&mut applied.stories);
            self.apply_stories(updates, self.client.server_time());
        }
        self.drafts.keep_local_on_empty_cloud =
            KEEP_LOCAL_DRAFTS.load(std::sync::atomic::Ordering::Relaxed);
        let mut changes = Vec::new();
        let mut cloud = std::mem::take(&mut self.dialog_drafts);
        cloud.append(&mut applied.cloud_drafts);
        for (peer, draft, from_dialog) in cloud {
            changes.extend(self.drafts.cloud_update(peer, draft, from_dialog));
        }
        for m in applied.new_messages.iter().filter(|m| m.out) {
            changes.extend(self.drafts.outgoing_message(m.peer, &m.text));
        }
        if changes.is_empty() {
            return Ok(());
        }
        let drafts = &self.drafts;
        self.store.write(|w| {
            for (peer, _) in &changes {
                let local = drafts.local(*peer);
                w.set_draft(*peer, local.map(|d| (d.text.as_str(), d.date)))?;
            }
            Ok(())
        })?;
        applied.draft_changes.extend(changes);
        Ok(())
    }

    /// The `InputPeer` of a cached chat (needs its access hash).
    pub fn input_peer(&self, peer: PeerKey) -> Option<enums::InputPeer> {
        profile::input_peer(&self.store, peer)
    }

    /// Marks incoming messages up to `max_id` as read (the user saw them), as tdesktop's
    /// `Histories::readInboxTill`: `messages.readHistory` (its pts goes through the
    /// update engine like any `updateReadHistoryInbox`) or `channels.readHistory`.
    pub async fn read_history(&mut self, peer: PeerKey, max_id: i32) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        if peer.kind == PeerKind::Channel {
            let Some(access_hash) = access_hash else {
                return Ok(Applied::default());
            };
            self.client
                .invoke(&functions::channels::ReadHistory {
                    channel: types::InputChannel {
                        channel_id: peer.id,
                        access_hash,
                    }
                    .into(),
                    max_id,
                })
                .await?;
            self.store.write(|w| w.set_read_inbox(peer, max_id, 0))?;
            return Ok(Applied {
                marks_changed: true,
                ..Default::default()
            });
        }
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Applied::default());
        };
        let enums::messages::AffectedMessages::AffectedMessages(affected) = self
            .client
            .invoke(&functions::messages::ReadHistory {
                peer: input,
                max_id,
            })
            .await?;
        let update = types::UpdateReadHistoryInbox {
            folder_id: None,
            peer: convert::peer_to_tl(peer),
            top_msg_id: None,
            max_id,
            still_unread_count: 0,
            pts: affected.pts,
            pts_count: affected.pts_count,
        };
        self.feed(
            types::UpdateShort {
                update: update.into(),
                date: self.client.server_time(),
            }
            .into(),
        )
        .await
    }

    /// Mutes a chat forever or unmutes it (the channel's "Mute" / "Unmute" button,
    /// `Data::NotifySettings::update` with `MuteValue{ .forever }` / `.unmute`). The
    /// chat's other settings (previews, sound) are sent back as they are, as tdesktop
    /// sends its whole `NotifyPeerSettingsValue`.
    pub async fn set_muted(&mut self, peer: PeerKey, mute: bool) -> Result<()> {
        let Some(input) = self.input_peer(peer) else {
            return Ok(());
        };
        let community = self
            .is_community(peer)
            .then(|| self.input_community(peer))
            .flatten();
        let notify: enums::InputNotifyPeer = match community {
            Some(community) => types::InputNotifyCommunity { community }.into(),
            None => types::InputNotifyPeer { peer: input }.into(),
        };
        let mute_until = self.change_mute(notify, mute).await?;
        self.store
            .write(|w| w.set_mute_until(peer, Some(mute_until)))?;
        Ok(())
    }

    /// The same for a forum's topic; its list is to be loaded again.
    /// Our own emoji status, `seconds` long or until it is changed.
    pub async fn set_emoji_status(
        &mut self,
        choice: Option<&emoji_sets::StatusChoice>,
        until: Option<i32>,
    ) -> Result<()> {
        let status = emoji_sets::set_emoji_status(&self.client, choice, until).await?;
        let own = self.self_id;
        self.store
            .write(|w| set_status_emoji(w, own, &status).map(|_| ()))?;
        Ok(())
    }

    pub async fn set_topic_muted(&mut self, peer: PeerKey, topic: i32, mute: bool) -> Result<()> {
        let Some(input) = self.input_peer(peer) else {
            return Ok(());
        };
        let notify = types::InputNotifyForumTopic {
            peer: input,
            top_msg_id: topic,
        };
        self.change_mute(notify.into(), mute).await?;
        Ok(())
    }

    /// Changes only the sound of the settings there are.
    async fn change_mute(&mut self, notify: enums::InputNotifyPeer, mute: bool) -> Result<i32> {
        let enums::PeerNotifySettings::PeerNotifySettings(now) = self
            .client
            .invoke(&functions::account::GetNotifySettings {
                peer: notify.clone(),
            })
            .await?;
        let mute_until = if mute { i32::MAX } else { 0 };
        let settings = types::InputPeerNotifySettings {
            show_previews: now.show_previews,
            silent: now.silent,
            mute_until: Some(mute_until),
            sound: now.other_sound,
            stories_muted: now.stories_muted,
            stories_hide_sender: now.stories_hide_sender,
            stories_sound: now.stories_other_sound,
        };
        self.client
            .invoke(&functions::account::UpdateNotifySettings {
                peer: notify,
                settings: settings.into(),
            })
            .await?;
        Ok(mute_until)
    }

    /// Members of a group or subscribers of a channel (`*.getFullChannel`; basic groups
    /// carry the number in their object).
    /// Fresh user info (status, photo) for an opened private chat, as tdesktop asks for
    /// it when a profile is shown.
    pub async fn refresh_user(&mut self, peer: PeerKey) -> Result<bool> {
        if peer.kind != PeerKind::User {
            return Ok(false);
        }
        let Some(enums::InputPeer::User(u)) = self.input_peer(peer) else {
            return Ok(false);
        };
        let users = self
            .client
            .invoke(&functions::users::GetUsers {
                id: vec![enums::InputUser::InputUser(types::InputUser {
                    user_id: u.user_id,
                    access_hash: u.access_hash,
                })],
            })
            .await?;
        let rows: Vec<_> = users.iter().filter_map(convert::user_row).collect();
        self.store.write(|w| {
            for r in &rows {
                w.put_peer(r)?;
            }
            Ok(())
        })?;
        Ok(!rows.is_empty())
    }

    /// Members of a group and how many of them are online now
    /// (`TopBarWidget::updateOnlineDisplay`): a basic group's participants
    /// (`messages.getFullChat`), a supergroup's last participants
    /// (`channels.getParticipants`, recent) while it has no more than
    /// `chatSizeMax` members. `(members, online, only we are online)`.
    pub async fn online_members(
        &mut self,
        peer: PeerKey,
        members: i32,
    ) -> Result<Option<(i32, i32, bool)>> {
        const CHAT_SIZE_MAX: i32 = 200;
        let users: Vec<enums::User> = match peer.kind {
            PeerKind::Chat => {
                let enums::messages::ChatFull::ChatFull(full) = self
                    .client
                    .invoke(&functions::messages::GetFullChat { chat_id: peer.id })
                    .await?;
                let count = match &full.full_chat {
                    enums::ChatFull::ChatFull(c) => match &c.participants {
                        enums::ChatParticipants::ChatParticipants(p) => p.participants.len() as i32,
                        _ => 0,
                    },
                    _ => 0,
                };
                if count == 0 {
                    return Ok(None);
                }
                return Ok(Some(self.count_online(count, full.users)?));
            }
            PeerKind::Channel if members > 0 && members <= CHAT_SIZE_MAX => {
                let Some(access_hash) = self.store.access_hash(peer)? else {
                    return Ok(None);
                };
                let answer = self
                    .client
                    .invoke(&functions::channels::GetParticipants {
                        channel: types::InputChannel {
                            channel_id: peer.id,
                            access_hash,
                        }
                        .into(),
                        filter: enums::ChannelParticipantsFilter::ChannelParticipantsRecent,
                        offset: 0,
                        limit: CHAT_SIZE_MAX,
                        hash: 0,
                    })
                    .await?;
                match answer {
                    enums::channels::ChannelParticipants::ChannelParticipants(p) => p.users,
                    _ => return Ok(None),
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(self.count_online(members, users)?))
    }

    /// Our own profile photo's video, if it has one (`users.getFullUser`).
    pub async fn self_video_userpic(&mut self) -> Result<Option<(media::FileLoc, usize)>> {
        let enums::users::UserFull::UserFull(full) = self
            .client
            .invoke(&functions::users::GetFullUser {
                id: enums::InputUser::InputUserSelf,
            })
            .await?;
        let enums::UserFull::UserFull(user) = &full.full_user;
        Ok(user.profile_photo.as_ref().and_then(media::photo_video))
    }

    /// A supergroup's admins (`channelParticipantsAdmins`): user id, whether
    /// they own it and their custom title (`rank`), for the badges by their
    /// names (`Message::refreshRightBadge`).
    pub async fn load_admins(&mut self, peer: PeerKey) -> Result<Vec<(i64, bool, Option<String>)>> {
        let Some(access_hash) = self.store.access_hash(peer)? else {
            return Ok(Vec::new());
        };
        let answer = self
            .client
            .invoke(&functions::channels::GetParticipants {
                channel: types::InputChannel {
                    channel_id: peer.id,
                    access_hash,
                }
                .into(),
                filter: enums::ChannelParticipantsFilter::ChannelParticipantsAdmins,
                offset: 0,
                limit: 200,
                hash: 0,
            })
            .await?;
        let enums::channels::ChannelParticipants::ChannelParticipants(p) = answer else {
            return Ok(Vec::new());
        };
        Ok(p.participants
            .iter()
            .filter_map(|p| match p {
                enums::ChannelParticipant::Creator(c) => Some((c.user_id, true, c.rank.clone())),
                enums::ChannelParticipant::Admin(a) => Some((a.user_id, false, a.rank.clone())),
                _ => None,
            })
            .collect())
    }

    fn count_online(&mut self, members: i32, users: Vec<enums::User>) -> Result<(i32, i32, bool)> {
        let now = self.client.server_time();
        let rows: Vec<_> = users.iter().filter_map(convert::user_row).collect();
        self.store.write(|w| {
            for r in &rows {
                w.put_peer(r)?;
            }
            Ok(())
        })?;
        let mut online = 0;
        let mut only_me = true;
        for u in &users {
            if let enums::User::User(u) = u
                && let Some(enums::UserStatus::Online(s)) = &u.status
                && s.expires > now
            {
                online += 1;
                if u.id != self.self_id {
                    only_me = false;
                }
            }
        }
        Ok((members, online, only_me))
    }

    /// The full info of a supergroup or channel (`ApiWrap::requestFullPeer` when it
    /// is opened: `channels.getFullChannel`): stored with the peers that came with
    /// it (the channel itself, its discussion group). Returns it.
    pub async fn load_full(&mut self, peer: PeerKey) -> Result<Option<describe::FullInfo>> {
        let full = match peer.kind {
            PeerKind::Channel => {
                let Some(request) = self.full_channel_request(peer) else {
                    return Ok(None);
                };
                self.client.invoke(&request).await?
            }
            // A basic group (`messages.getFullChat`): its reactions.
            PeerKind::Chat => {
                self.client
                    .invoke(&functions::messages::GetFullChat { chat_id: peer.id })
                    .await?
            }
            _ => return Ok(None),
        };
        self.keep_full(peer, &full)
    }

    /// The request for a channel's full info, to be sent in a task.
    pub fn full_channel_request(
        &self,
        peer: PeerKey,
    ) -> Option<functions::channels::GetFullChannel> {
        let access_hash = self.store.access_hash(peer).ok().flatten()?;
        Some(functions::channels::GetFullChannel {
            channel: types::InputChannel {
                channel_id: peer.id,
                access_hash,
            }
            .into(),
        })
    }

    /// Stores a chat's full info and returns it.
    pub fn keep_full(
        &mut self,
        peer: PeerKey,
        full: &ChatFull,
    ) -> Result<Option<describe::FullInfo>> {
        let ChatFull::ChatFull(full) = full;
        let raw = convert::raw(&full.full_chat);
        let info = describe::full_info(&raw);
        let mut peer_rows: Vec<_> = full
            .users
            .iter()
            .filter_map(convert::user_row)
            .chain(full.chats.iter().filter_map(convert::chat_row))
            .collect();
        for p in peer_rows.iter_mut().filter(|p| p.key == peer) {
            p.members = p.members.or(info.as_ref().and_then(|i| i.members));
        }
        self.store.write(|w| {
            for p in &peer_rows {
                w.put_peer(p)?;
            }
            if let Some(raw) = &raw {
                w.put_peer_full(peer, raw)?;
            }
            Ok(())
        })?;
        Ok(info)
    }

    /// Sends a text message and records it in the cache.
    /// `HistoryItem::toggleReaction`: our reaction `key` to a message is chosen
    /// (in place of ours without Premium, beside them with it, up to three) or
    /// taken back. The message shows it at once (`reactionsWithLocal`), then
    /// `messages.sendReaction` sends all ours.
    /// Returns what [`Sync::send_reaction`] sends then (`None`: nothing).
    pub async fn toggle_reaction(
        &mut self,
        peer: PeerKey,
        msg_id: i32,
        key: &describe::ReactionKey,
    ) -> Result<Option<(Vec<describe::ReactionKey>, bool)>> {
        let premium = self
            .store
            .peer(PeerKey::user(self.self_id))?
            .map(|p| describe::peer_info(&p).premium)
            .unwrap_or(false);
        let mut row = self.store.message(peer, msg_id)?;
        // Cached without its blob (a compact update before the fix) or with
        // one this layer can't read: asked for again first, else nothing is sent.
        let readable = |r: &tdr_storage::MessageRow| {
            r.raw.as_ref().is_some_and(|(layer, bytes)| {
                tdr_tl::from_stored::<enums::Message>(*layer, bytes).is_some()
            })
        };
        if row.as_ref().is_some_and(|r| !readable(r)) {
            self.fetch_messages(peer, &[msg_id]).await?;
            row = self.store.message(peer, msg_id)?;
        }
        // Not in the cache yet (found by a search in a profile).
        if row.is_none() {
            self.fetch_messages(peer, &[msg_id]).await?;
            row = self.store.message(peer, msg_id)?;
        }
        let Some(row) = row else {
            return Ok(None);
        };
        let Some((layer, bytes)) = &row.raw else {
            return Ok(None);
        };
        let Some(mut message) = tdr_tl::from_stored::<enums::Message>(*layer, bytes) else {
            return Ok(None);
        };
        let slot = match &mut message {
            enums::Message::Message(m) => &mut m.reactions,
            enums::Message::Service(m) => &mut m.reactions,
            enums::Message::Empty(_) => return Ok(None),
        };
        let mut r = match slot.take() {
            Some(enums::MessageReactions::MessageReactions(r)) => *r,
            None => types::MessageReactions {
                min: false,
                can_see_list: false,
                reactions_as_tags: false,
                results: Vec::new(),
                recent_reactions: None,
                top_reactors: None,
            },
        };
        let tl = key.tl();
        // Ours, in the order we chose them.
        let mut chosen: Vec<(i32, enums::Reaction)> = r
            .results
            .iter()
            .filter_map(|c| {
                let enums::ReactionCount::ReactionCount(c) = c;
                c.chosen_order.map(|o| (o, c.reaction.clone()))
            })
            .collect();
        chosen.sort_by_key(|(o, _)| *o);
        let mut chosen: Vec<enums::Reaction> = chosen.into_iter().map(|(_, r)| r).collect();
        let adding = !chosen.contains(&tl);
        if adding {
            let limit = if premium { 3 } else { 1 };
            chosen.push(tl.clone());
            while chosen.len() > limit {
                chosen.remove(0);
            }
        } else {
            chosen.retain(|c| *c != tl);
        }
        // The local copy: counts, our order and our recent entry.
        let me: enums::Peer = types::PeerUser {
            user_id: self.self_id,
        }
        .into();
        for c in &mut r.results {
            let enums::ReactionCount::ReactionCount(c) = c;
            let now_mine = chosen.contains(&c.reaction);
            if c.chosen_order.is_some() && !now_mine {
                c.count -= 1;
                c.chosen_order = None;
            }
        }
        for (order, reaction) in chosen.iter().enumerate() {
            let order = order as i32 + 1;
            match r.results.iter_mut().find_map(|c| {
                let enums::ReactionCount::ReactionCount(c) = c;
                (c.reaction == *reaction).then_some(c)
            }) {
                Some(c) => {
                    if c.chosen_order.is_none() {
                        c.count += 1;
                    }
                    c.chosen_order = Some(order);
                }
                None => r.results.push(
                    types::ReactionCount {
                        chosen_order: Some(order),
                        reaction: reaction.clone(),
                        count: 1,
                    }
                    .into(),
                ),
            }
        }
        r.results.retain(|c| {
            let enums::ReactionCount::ReactionCount(c) = c;
            c.count > 0
        });
        if let Some(recent) = &mut r.recent_reactions {
            recent.retain(|p| {
                let enums::MessagePeerReaction::MessagePeerReaction(p) = p;
                !(p.peer_id == me && !chosen.contains(&p.reaction))
            });
            if adding {
                recent.insert(
                    0,
                    types::MessagePeerReaction {
                        big: false,
                        unread: false,
                        my: true,
                        peer_id: me.clone(),
                        date: row.date,
                        reaction: tl.clone(),
                    }
                    .into(),
                );
            }
        }
        *slot = (!r.results.is_empty()).then(|| r.into());
        if let Some(local) = convert::message_row(&message) {
            self.store.write(|w| w.put_message(&local))?;
        }
        let keys: Vec<describe::ReactionKey> = chosen
            .iter()
            .filter_map(describe::ReactionKey::of)
            .collect();
        Ok(Some((keys, adding)))
    }

    /// Our reactions to a message, already in the cache, go to the server.
    pub async fn send_reaction(
        &mut self,
        peer: PeerKey,
        msg_id: i32,
        keys: &[describe::ReactionKey],
        adding: bool,
    ) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Applied::default());
        };
        let updates = reactions::send(&self.client, input, msg_id, keys, adding).await?;
        self.feed(updates).await
    }

    pub async fn send_text(
        &mut self,
        peer: PeerKey,
        text: &str,
        entities: &[OutEntity],
        reply_to: Option<OutReply>,
    ) -> Result<Applied> {
        // Sent with `clear_draft`: the server drops the cloud draft, we drop ours. The
        // stored one waits for the server's answer: quitting meanwhile keeps the text.
        self.drafts.message_sent(peer);
        self.send_text_with(peer, text, entities, reply_to, true)
            .await
    }

    /// A text sent from elsewhere (`SendAction::FromOutsideChat`): what is written in
    /// the chat's field stays.
    pub async fn share_text(
        &mut self,
        peer: PeerKey,
        text: &str,
        entities: &[OutEntity],
        reply_to: Option<OutReply>,
    ) -> Result<Applied> {
        self.send_text_with(peer, text, entities, reply_to, false)
            .await
    }

    async fn send_text_with(
        &mut self,
        peer: PeerKey,
        text: &str,
        entities: &[OutEntity],
        reply_to: Option<OutReply>,
        clear_draft: bool,
    ) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Applied::default());
        };
        let random_id = i64::from_le_bytes(tdr_crypto_random());
        let replies = reply_to.is_some();
        let updates = self
            .client
            .invoke(&functions::messages::SendMessage {
                no_webpage: false,
                silent: false,
                background: false,
                clear_draft,
                noforwards: false,
                update_stickersets_order: false,
                invert_media: false,
                allow_paid_floodskip: false,
                peer: input,
                reply_to: reply_to.map(input_reply),
                message: text.to_string(),
                random_id,
                reply_markup: None,
                entities: (!entities.is_empty()).then(|| entities.iter().map(out_entity).collect()),
                schedule_date: None,
                schedule_repeat_period: None,
                send_as: self.send_as_input(peer)?,
                quick_reply_shortcut: None,
                effect: None,
                allow_paid_stars: None,
                suggested_post: None,
                rich_message: None,
            })
            .await?;
        if clear_draft {
            self.store.write(|w| w.set_draft(peer, None))?;
        }
        // In private chats the server answers with a compact form that has no text:
        // build the message row ourselves.
        if let enums::Updates::UpdateShortSentMessage(sent) = &updates {
            let row = MessageRow {
                peer,
                id: sent.id,
                date: sent.date,
                from: Some(
                    self.send_as
                        .get(&peer)
                        .copied()
                        .unwrap_or(PeerKey::user(self.self_id)),
                ),
                out: true,
                text: text.to_string(),
                raw: None,
            };
            let mut applied = self.feed(updates.clone()).await?;
            self.store.write(|w| {
                w.put_message(&row)?;
                w.message_arrived(&row)
            })?;
            // The short answer has no message object: a formatted one is fetched, so
            // it shows its formatting and its reply (the row keeps the TL object).
            let mut row = row;
            if (replies
                || sent.media.is_some()
                || sent.entities.as_ref().is_some_and(|e| !e.is_empty()))
                && let Ok(Some(full)) = self.fetch_message(peer, sent.id).await
            {
                row = full;
            }
            applied.new_messages.push(row);
            return Ok(applied);
        }
        self.feed(updates).await
    }

    /// Sends a recorded voice message or round video (`SendMediaType::Audio`
    /// / `Round`): uploaded, then `messages.sendMedia`.
    pub async fn send_recorded(
        &mut self,
        peer: PeerKey,
        media: OutRecorded,
        reply_to: Option<OutReply>,
    ) -> Result<Applied> {
        let (bytes, name) = media.file();
        let file = upload_file(&self.client, bytes, name, &|_| {}).await?;
        self.send_uploaded(peer, &media, file, reply_to).await
    }

    /// An uploaded picture as a photo with a caption (`FastShareImage`).
    pub async fn send_photo(
        &mut self,
        peer: PeerKey,
        file: Uploaded,
        caption: &str,
        reply_to: Option<OutReply>,
    ) -> Result<Applied> {
        let media = types::InputMediaUploadedPhoto {
            spoiler: false,
            live_photo: false,
            file: file.0,
            stickers: None,
            ttl_seconds: None,
            video: None,
        };
        self.send_media_with(peer, media.into(), caption, reply_to)
            .await
    }

    /// `messages.sendMedia` with an uploaded recording; `view_once` is
    /// `ttl_seconds = kTimeOnce`.
    pub async fn send_uploaded(
        &mut self,
        peer: PeerKey,
        media: &OutRecorded,
        file: Uploaded,
        reply_to: Option<OutReply>,
    ) -> Result<Applied> {
        let (mime, attribute, view_once) = match *media {
            OutRecorded::Voice {
                duration_ms,
                ref waveform,
                view_once,
                ..
            } => (
                "audio/ogg",
                enums::DocumentAttribute::from(types::DocumentAttributeAudio {
                    voice: true,
                    duration: (duration_ms / 1000) as i32,
                    title: None,
                    performer: None,
                    waveform: (!waveform.is_empty()).then(|| waveform.clone().into()),
                }),
                view_once,
            ),
            OutRecorded::Round {
                duration_ms,
                side,
                view_once,
                ..
            } => (
                "video/mp4",
                types::DocumentAttributeVideo {
                    round_message: true,
                    supports_streaming: true,
                    nosound: false,
                    duration: duration_ms as f64 / 1000.,
                    w: side as i32,
                    h: side as i32,
                    preload_prefix_size: None,
                    video_start_ts: None,
                    video_codec: None,
                    display_metadata: None,
                }
                .into(),
                view_once,
            ),
        };
        let media = types::InputMediaUploadedDocument {
            nosound_video: false,
            force_file: false,
            spoiler: false,
            file: file.0,
            thumb: None,
            mime_type: mime.to_string(),
            attributes: vec![attribute],
            stickers: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: view_once.then_some(VIEW_ONCE),
        };
        self.send_media_with(peer, media.into(), "", reply_to).await
    }

    async fn send_media_with(
        &mut self,
        peer: PeerKey,
        media: enums::InputMedia,
        caption: &str,
        reply_to: Option<OutReply>,
    ) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Applied::default());
        };
        let random_id = i64::from_le_bytes(tdr_crypto_random());
        let updates = self
            .client
            .invoke(&functions::messages::SendMedia {
                transcribed: false,
                transcription_timestamps: None,
                silent: false,
                background: false,
                clear_draft: false,
                noforwards: false,
                update_stickersets_order: false,
                invert_media: false,
                allow_paid_floodskip: false,
                peer: input,
                reply_to: reply_to.map(input_reply),
                media,
                message: caption.to_string(),
                random_id,
                reply_markup: None,
                entities: None,
                schedule_date: None,
                schedule_repeat_period: None,
                send_as: self.send_as_input(peer)?,
                quick_reply_shortcut: None,
                effect: None,
                allow_paid_stars: None,
                suggested_post: None,
            })
            .await?;
        self.feed(updates).await
    }

    /// `messages.setTyping` with a recording action (`SendProgressType`), or
    /// its cancel.
    pub async fn send_action(&self, peer: PeerKey, action: OutAction) -> Result<()> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(());
        };
        let action: enums::SendMessageAction = match action {
            OutAction::RecordVoice => types::SendMessageRecordAudioAction {}.into(),
            OutAction::RecordRound => types::SendMessageRecordRoundAction {}.into(),
            OutAction::Cancel => types::SendMessageCancelAction {}.into(),
        };
        self.client
            .invoke(&functions::messages::SetTyping {
                peer: input,
                top_msg_id: None,
                action,
            })
            .await?;
        Ok(())
    }

    /// The folders (`messages.getDialogFilters`), "All chats" where it stands; kept
    /// in the cache (the TL object with its layer) for the next start.
    pub async fn dialog_filters(&mut self) -> Result<Vec<filters::FilterEntry>> {
        let answer = self
            .client
            .invoke(&functions::messages::GetDialogFilters {})
            .await?;
        let mut blob = tdr_tl::LAYER.to_le_bytes().to_vec();
        blob.extend_from_slice(&tdr_tl::Serializable::to_bytes(&answer));
        self.store.write(|w| w.set_meta(FILTERS_META, &blob))?;
        Ok(filter_entries(&answer))
    }
}

const FILTERS_META: &str = "dialog_filters";

/// The folders kept in the cache by [`Sync::dialog_filters`] (`None`: never loaded, or
/// cached by another layer).
pub fn cached_dialog_filters(store: &Storage) -> Option<Vec<filters::FilterEntry>> {
    let blob = store.meta(FILTERS_META).ok().flatten()?;
    let layer = i32::from_le_bytes(blob.get(..4)?.try_into().ok()?);
    let answer = tdr_tl::from_stored::<enums::messages::DialogFilters>(layer, &blob[4..])?;
    Some(filter_entries(&answer))
}

fn filter_entries(answer: &enums::messages::DialogFilters) -> Vec<filters::FilterEntry> {
    let enums::messages::DialogFilters::DialogFilters(answer) = answer;
    {
        let mut list: Vec<filters::FilterEntry> = answer
            .filters
            .iter()
            .map(|f| match filters::ChatFilter::from_tl(f) {
                Some(f) => filters::FilterEntry::Folder(f),
                None => filters::FilterEntry::All,
            })
            .collect();
        if !list.contains(&filters::FilterEntry::All) {
            list.insert(0, filters::FilterEntry::All);
        }
        list
    }
}

impl Sync {
    /// One message of a private chat or a basic group (`messages.getMessages`),
    /// stored in the cache.
    async fn fetch_message(&mut self, peer: PeerKey, id: i32) -> Result<Option<MessageRow>> {
        if peer.kind == PeerKind::Channel {
            return Ok(None);
        }
        let answer = self
            .client
            .invoke(&functions::messages::GetMessages {
                id: vec![enums::InputMessage::ID(types::InputMessageID { id })],
            })
            .await?;
        let messages = match answer {
            enums::messages::Messages::Messages(m) => m.messages,
            enums::messages::Messages::Slice(m) => m.messages,
            enums::messages::Messages::ChannelMessages(m) => m.messages,
            enums::messages::Messages::NotModified(_) => Vec::new(),
        };
        let Some(row) = messages.iter().filter_map(convert::message_row).next() else {
            return Ok(None);
        };
        self.store.write(|w| w.put_message(&row))?;
        Ok(Some(row))
    }

    /// Commits `out`, then performs its actions (and the ones they lead to).
    async fn run(&mut self, out: Output) -> Result<Applied> {
        let mut actions = out.actions.clone();
        let mut applied = self.commit(out)?;
        while let Some(action) = (!actions.is_empty()).then(|| actions.remove(0)) {
            let next = match action {
                Action::GetDifference => self.get_difference().await,
                Action::GetChannelDifference { channel_id, pts } => {
                    self.get_channel_difference(channel_id, pts).await
                }
            };
            // A server error (-500 "No workers running"), a flood wait or a lost
            // connection is asked again after the gap timeout, as tdesktop's
            // `differenceFail`/`channelDifferenceFail`: it used to end the data
            // loop (the open chat then never loaded again). Only a dead session
            // goes up.
            let next = match next {
                Ok(next) => next,
                Err(Error::Api(ApiError::Rpc(e))) if e.code == 401 => {
                    return Err(Error::Api(ApiError::Rpc(e)));
                }
                Err(e) => {
                    warn!("{action:?}: {e}; asked again later");
                    continue;
                }
            };
            for a in &next.actions {
                if !actions.contains(a) {
                    actions.push(a.clone());
                }
            }
            applied.merge(self.commit(next)?);
        }
        // `Session::serviceNotification`: a chat not in the list yet is asked for
        // (`requestDialogEntry`), which brings the real "Telegram" account.
        let service = PeerKey::user(SERVICE_NOTIFICATIONS_ID);
        if applied.service_notification
            && !self.store.has_dialog(service)?
            && let Err(e) = self.request_dialog_entry(service).await
        {
            debug!("service notifications chat: {e}");
        }
        // After `differenceTooLong` the cached chat list is stale: reload it.
        match self.reload_if_stale().await {
            Ok(reloaded) => applied.reloaded |= reloaded,
            Err(Error::Api(ApiError::Rpc(e))) if e.code == 401 => {
                return Err(Error::Api(ApiError::Rpc(e)));
            }
            // Still stale: tried again after the next difference.
            Err(e) => warn!("chat list reload: {e}"),
        }
        self.apply_drafts(&mut applied)?;
        Ok(applied)
    }

    async fn get_difference(&mut self) -> Result<Output> {
        let s = self.engine.state();
        let request = functions::updates::GetDifference {
            pts: s.pts,
            pts_limit: None,
            pts_total_limit: None,
            date: s.date,
            qts: s.qts,
            qts_limit: None,
        };
        match self.client.invoke(&request).await {
            Ok(diff) => Ok(self.engine.apply_difference(diff, Instant::now())),
            Err(e) => {
                self.engine.difference_failed(Instant::now());
                Err(e.into())
            }
        }
    }

    async fn get_channel_difference(&mut self, channel_id: i64, pts: i32) -> Result<Output> {
        let Some(access_hash) = self.store.access_hash(PeerKey::channel(channel_id))? else {
            debug!(channel_id, "no access hash, not tracking this channel");
            self.engine.forget_channel(channel_id);
            return Ok(Output::default());
        };
        let request = functions::updates::GetChannelDifference {
            force: false,
            channel: types::InputChannel {
                channel_id,
                access_hash,
            }
            .into(),
            filter: enums::ChannelMessagesFilter::Empty,
            pts,
            limit: CHANNEL_DIFFERENCE_LIMIT,
        };
        match self.client.invoke(&request).await {
            Ok(diff) => {
                use enums::updates::ChannelDifference as D;
                self.channel_timeout = match &diff {
                    D::Empty(d) => d.timeout,
                    D::TooLong(d) => d.timeout,
                    D::ChannelDifference(d) => d.timeout,
                };
                Ok(self
                    .engine
                    .apply_channel_difference(channel_id, diff, Instant::now()))
            }
            Err(ApiError::Rpc(e)) if e.code == 400 || e.code == 403 || e.code == 406 => {
                // CHANNEL_PRIVATE, CHANNEL_INVALID, ...: we cannot follow it any more.
                warn!(channel_id, "{e}; not tracking this channel");
                self.engine.forget_channel(channel_id);
                Ok(Output::default())
            }
            Err(e) => {
                self.engine
                    .channel_difference_failed(channel_id, Instant::now());
                Err(e.into())
            }
        }
    }

    /// Writes `out.items` and the resulting state in one transaction.
    fn commit(&mut self, out: Output) -> Result<Applied> {
        let state = to_storage(self.engine.state());
        let dirty = self.engine.take_dirty_channels();
        let self_id = self.self_id;
        let mut applied = Applied::default();
        let mut reset_common = false;
        self.store.write(|w| {
            for item in &out.items {
                apply_item(w, item, self_id, &mut applied, &mut reset_common)?;
            }
            w.set_update_state(state)?;
            for (id, pts) in &dirty {
                w.set_channel_pts(*id, *pts)?;
            }
            Ok(())
        })?;
        if reset_common {
            // Persisted, so an interrupted reload is retried on the next start.
            self.store.write(|w| w.set_meta_i64("dialogs_stale", 1))?;
        }
        Ok(applied)
    }
}

/// Downloads a peer's small userpic (`inputPeerPhotoFileLocation`, from the DC that
/// stores it). Independent of `Sync`, so several can run at once.
pub async fn download_userpic(
    client: &Client,
    peer: enums::InputPeer,
    photo_id: i64,
    dc_id: i32,
) -> Result<Vec<u8>> {
    // upload.getFile: the limit must divide 1 MiB and offsets must be multiples of it.
    const PART: i32 = 512 * 1024;
    let location: enums::InputFileLocation = types::InputPeerPhotoFileLocation {
        big: false,
        peer,
        photo_id,
    }
    .into();
    let mut data = Vec::new();
    loop {
        let request = functions::upload::GetFile {
            precise: false,
            cdn_supported: false,
            location: location.clone(),
            offset: data.len() as i64,
            limit: PART,
        };
        let enums::upload::File::File(part) = client.invoke_in(dc_id, &request).await? else {
            return Err(Error::Unsupported("CDN file"));
        };
        let done = part.bytes.len() < PART as usize;
        data.extend_from_slice(&part.bytes);
        if done {
            return Ok(data);
        }
    }
}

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

fn new_message(
    w: &tdr_storage::Writer<'_>,
    row: MessageRow,
    applied: &mut Applied,
) -> tdr_storage::Result<()> {
    w.put_message(&row)?;
    w.message_arrived(&row)?;
    if convert::unread_mention(&row) {
        w.mention_arrived(row.peer)?;
    }
    applied.new_messages.push(row);
    Ok(())
}

fn apply_item(
    w: &tdr_storage::Writer<'_>,
    item: &Item,
    self_id: i64,
    applied: &mut Applied,
    reset_common: &mut bool,
) -> tdr_storage::Result<()> {
    match item {
        Item::Users(users) => {
            for row in users.iter().filter_map(convert::user_row) {
                w.put_peer(&row)?;
            }
        }
        Item::Chats(chats) => {
            for row in chats.iter().filter_map(convert::chat_row) {
                w.put_peer(&row)?;
            }
        }
        Item::NewMessages(messages) => {
            for row in messages.iter().filter_map(convert::message_row) {
                new_message(w, row, applied)?;
            }
        }
        Item::ShortMessage(m) => new_message(w, convert::short_message_row(m, self_id), applied)?,
        Item::ShortChatMessage(m) => new_message(w, convert::short_chat_message_row(m), applied)?,
        Item::ResetCommon => *reset_common = true,
        Item::ResetChannel {
            channel_id,
            dialog,
            messages,
        } => {
            let peer = PeerKey::channel(*channel_id);
            if std::env::var_os("TDR_THREAD_LOG").is_some() {
                eprintln!(
                    "[thread] cache reset of {peer:?}: {} messages kept",
                    messages.len()
                );
            }
            w.delete_all_messages(peer)?;
            for row in messages.iter().filter_map(convert::message_row) {
                w.put_message(&row)?;
            }
            if let enums::Dialog::Dialog(d) = dialog {
                let top_date = messages
                    .iter()
                    .filter_map(convert::message_row)
                    .find(|m| m.id == d.top_message)
                    .map_or(0, |m| m.date);
                w.put_dialog(&DialogRow {
                    peer,
                    top_message: d.top_message,
                    top_date,
                    pinned: d.pinned,
                    folder_id: d.folder_id.unwrap_or(0),
                    unread_count: d.unread_count,
                    pts: d.pts,
                    read_inbox_max_id: d.read_inbox_max_id,
                    read_outbox_max_id: d.read_outbox_max_id,
                    mute_until: convert::mute_until(&d.notify_settings),
                    unread_mentions: d.unread_mentions_count,
                    unread_mark: d.unread_mark,
                    unread_reactions: d.unread_reactions_count,
                })?;
            }
        }
        Item::Update(u) => apply_update(w, u, self_id, applied)?,
    }
    Ok(())
}

/// Rewrites a cached message's TL blob (the `HistoryItem` setters): `f`
/// changes it and says whether it did. Returns whether it was stored.
fn patch_message(
    w: &tdr_storage::Writer<'_>,
    peer: PeerKey,
    id: i32,
    f: impl FnOnce(&mut enums::Message) -> bool,
) -> tdr_storage::Result<bool> {
    let Some(row) = w.message(peer, id)? else {
        return Ok(false);
    };
    let Some((layer, bytes)) = &row.raw else {
        return Ok(false);
    };
    let Some(mut message) = tdr_tl::from_stored::<enums::Message>(*layer, bytes) else {
        return Ok(false);
    };
    if !f(&mut message) {
        return Ok(false);
    }
    match convert::message_row(&message) {
        Some(row) => {
            w.put_message(&row)?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// `markMediaAndMentionRead`: a voice or round video played, a mention seen.
/// `HistoryItem::markContentsRead`: the media played, the mention and the
/// reactions seen (one fewer unread reaction for the chat).
fn read_contents(
    w: &tdr_storage::Writer<'_>,
    peer: PeerKey,
    id: i32,
    applied: &mut Applied,
) -> tdr_storage::Result<()> {
    let mut reactions_read = false;
    let changed = patch_message(w, peer, id, |m| {
        let media = clear_media_unread(m);
        let reactions = match m {
            enums::Message::Message(m) => m.reactions.as_mut(),
            enums::Message::Service(m) => m.reactions.as_mut(),
            enums::Message::Empty(_) => None,
        };
        reactions_read = reactions.is_some_and(describe::mark_reactions_read);
        media || reactions_read
    })?;
    if reactions_read {
        w.add_unread_reactions(peer, -1)?;
        applied.marks_changed = true;
    }
    if changed {
        applied.edited += 1;
    }
    Ok(())
}

fn patch_poll(
    w: &tdr_storage::Writer<'_>,
    peer: PeerKey,
    id: i32,
    poll: Option<&enums::Poll>,
    results: &enums::PollResults,
) -> tdr_storage::Result<bool> {
    patch_message(w, peer, id, |m| {
        polls::media_of(m).is_some_and(|m| polls::merge(m, poll, results))
    })
}

fn clear_media_unread(m: &mut enums::Message) -> bool {
    let flag = match m {
        enums::Message::Message(m) => &mut m.media_unread,
        enums::Message::Service(m) => &mut m.media_unread,
        enums::Message::Empty(_) => return false,
    };
    std::mem::replace(flag, false)
}

/// A post's views, forwards and comments as the server counts them now
/// (`changeViewsCount`, `setForwardsCount`, `setReplies`).
fn set_message_counters(
    m: &mut enums::Message,
    views: Option<i32>,
    forwards: Option<i32>,
    replies: Option<&enums::MessageReplies>,
) -> bool {
    let enums::Message::Message(m) = m else {
        return false;
    };
    let mut changed = false;
    if views.is_some_and(|v| m.views.is_none_or(|old| v > old)) {
        m.views = views;
        changed = true;
    }
    if forwards.is_some() && forwards != m.forwards {
        m.forwards = forwards;
        changed = true;
    }
    if let Some(replies) = replies
        && m.replies.as_ref() != Some(replies)
    {
        m.replies = Some(replies.clone());
        changed = true;
    }
    changed
}

fn set_pinned_flag(m: &mut enums::Message, pinned: bool) -> bool {
    match m {
        enums::Message::Message(m) if m.pinned != pinned => {
            m.pinned = pinned;
            true
        }
        _ => false,
    }
}

fn apply_update(
    w: &tdr_storage::Writer<'_>,
    u: &enums::Update,
    self_id: i64,
    applied: &mut Applied,
) -> tdr_storage::Result<()> {
    use enums::Update as U;
    match u {
        U::NewMessage(x) => {
            if let Some(row) = convert::message_row(&x.message) {
                new_message(w, row, applied)?;
            }
        }
        U::NewChannelMessage(x) => {
            if let Some(row) = convert::message_row(&x.message) {
                new_message(w, row, applied)?;
            }
        }
        U::EditMessage(x) => {
            if let Some(row) = convert::message_row(&x.message) {
                w.put_message(&row)?;
                applied.edited += 1;
            }
        }
        U::EditChannelMessage(x) => {
            if let Some(row) = convert::message_row(&x.message) {
                w.put_message(&row)?;
                applied.edited += 1;
            }
        }
        // `HistoryItem::updateReactions`: the cached message gets them (a `min`
        // list keeps which we chose).
        U::MessageReactions(x) => {
            let peer = convert::peer_key(&x.peer);
            // `HistoryItem::updateReactions`: a reaction we have not seen
            // counts the message among the chat's unread reactions.
            let mut unread = None;
            let changed = patch_message(w, peer, x.msg_id, |m| {
                let reactions = match m {
                    enums::Message::Message(m) => &mut m.reactions,
                    enums::Message::Service(m) => &mut m.reactions,
                    enums::Message::Empty(_) => return false,
                };
                let had = reactions.as_ref().is_some_and(describe::reactions_unread);
                let new = describe::reactions(&x.reactions, reactions.as_ref());
                unread = Some((had, describe::reactions_unread(&new)));
                *reactions = Some(new);
                true
            })?;
            match unread {
                Some((false, true)) => {
                    w.add_unread_reactions(peer, 1)?;
                    applied.marks_changed = true;
                }
                Some((true, false)) => {
                    w.add_unread_reactions(peer, -1)?;
                    applied.marks_changed = true;
                }
                Some(_) => {}
                // Not here: the count may have changed.
                None if describe::reactions_unread(&x.reactions) => {
                    applied.lost_tops.push(peer);
                }
                None => {}
            }
            if changed {
                applied.edited += 1;
            }
        }
        // Voices and round videos played, mentions seen (here or elsewhere,
        // also ours by the other side): their dots go away.
        U::ReadMessagesContents(x) => {
            for id in &x.messages {
                for peer in w.common_message_peers(*id)? {
                    read_contents(w, peer, *id, applied)?;
                }
            }
        }
        U::ChannelReadMessagesContents(x) => {
            let peer = PeerKey::channel(x.channel_id);
            for id in &x.messages {
                read_contents(w, peer, *id, applied)?;
            }
        }
        // `Session::processWebpage`: the preview of a sent link is ready.
        U::StarsBalance(x) => {
            let balance = stars::Amount::of(&x.balance);
            if !balance.ton {
                applied.stars_balance = Some(balance);
            }
        }
        U::WebPage(_) | U::ChannelWebPage(_) => {
            let webpage = match u {
                U::WebPage(x) => &x.webpage,
                U::ChannelWebPage(x) => &x.webpage,
                _ => return Ok(()),
            };
            if let Some(id) = web_pages::id_of(webpage) {
                for (peer, message) in web_pages::waiting(id) {
                    if patch_message(w, peer, message, |m| web_pages::put(m, webpage))? {
                        applied.edited += 1;
                    }
                }
                if !matches!(webpage, enums::WebPage::Pending(_)) {
                    web_pages::done(id);
                }
            }
        }
        U::ChannelMessageViews(x) => {
            let peer = PeerKey::channel(x.channel_id);
            if patch_message(w, peer, x.id, |m| {
                set_message_counters(m, Some(x.views), None, None)
            })? {
                applied.edited += 1;
            }
        }
        U::TranscribedAudio(x) => {
            applied
                .transcriptions
                .push((x.transcription_id, x.pending, x.text.clone()));
        }
        U::MessagePoll(x) => {
            if let Some((peer, id)) = x.peer.as_ref().zip(x.msg_id) {
                let peer = convert::peer_key(peer);
                if patch_poll(w, peer, id, x.poll.as_ref(), &x.results)? {
                    applied.edited += 1;
                }
            }
            applied.polls.push(PollUpdate {
                id: x.poll_id,
                poll: x.poll.clone(),
                results: x.results.clone(),
            });
        }
        U::ChannelMessageForwards(x) => {
            let peer = PeerKey::channel(x.channel_id);
            if patch_message(w, peer, x.id, |m| {
                set_message_counters(m, None, Some(x.forwards), None)
            })? {
                applied.edited += 1;
            }
        }
        // `setCommentsInboxReadTill`: the post's comments read this far.
        U::ReadChannelDiscussionInbox(x) => {
            let set_read = |m: &mut enums::Message| {
                let enums::Message::Message(m) = m else {
                    return false;
                };
                match &mut m.replies {
                    Some(enums::MessageReplies::MessageReplies(r))
                        if r.read_max_id.is_none_or(|old| old < x.read_max_id) =>
                    {
                        r.read_max_id = Some(x.read_max_id);
                        true
                    }
                    _ => false,
                }
            };
            if let (Some(channel), Some(post)) = (x.broadcast_id, x.broadcast_post)
                && patch_message(w, PeerKey::channel(channel), post, set_read)?
            {
                applied.edited += 1;
            }
        }
        // `Session::updatePinnedMessages` / `HistoryItem::setIsPinned`.
        U::PinnedMessages(x) => {
            let peer = convert::peer_key(&x.peer);
            for id in &x.messages {
                patch_message(w, peer, *id, |m| set_pinned_flag(m, x.pinned))?;
            }
            applied.edited += 1;
            if !applied.pinned_messages.contains(&peer) {
                applied.pinned_messages.push(peer);
            }
        }
        U::PinnedChannelMessages(x) => {
            let peer = PeerKey::channel(x.channel_id);
            for id in &x.messages {
                patch_message(w, peer, *id, |m| set_pinned_flag(m, x.pinned))?;
            }
            applied.edited += 1;
            if !applied.pinned_messages.contains(&peer) {
                applied.pinned_messages.push(peer);
            }
        }
        U::DeleteMessages(x) => {
            let tops = w.common_tops(&x.messages)?;
            w.delete_common_messages(&x.messages)?;
            applied.deleted += x.messages.len();
            (applied.deleted_common_messages).extend(&x.messages);
            for peer in tops {
                if !w.fix_deleted_top(peer)? {
                    applied.lost_tops.push(peer);
                }
            }
        }
        U::DeleteChannelMessages(x) => {
            let peer = PeerKey::channel(x.channel_id);
            w.delete_messages(peer, &x.messages)?;
            applied.deleted += x.messages.len();
            applied
                .deleted_channel_messages
                .extend(x.messages.iter().map(|&id| (peer, id)));
            if !w.fix_deleted_top(peer)? {
                applied.lost_tops.push(peer);
            }
        }
        // Everything up to a message, of a chat or of one of its topics.
        U::DeleteMessagesUpTo(x) => {
            let peer = convert::peer_key(&x.peer);
            let mut ids = w.messages_up_to(peer, x.max_id)?;
            if let Some(top) = x.top_msg_id {
                let mut of_topic = Vec::new();
                for id in ids {
                    let reply = w
                        .message(peer, id)?
                        .and_then(|m| describe::message_info(&m).reply);
                    if id == top || reply.is_some_and(|r| r.in_thread(top)) {
                        of_topic.push(id);
                    }
                }
                ids = of_topic;
            }
            w.delete_messages(peer, &ids)?;
            applied.deleted += ids.len();
            if peer.kind == PeerKind::Channel {
                applied
                    .deleted_channel_messages
                    .extend(ids.iter().map(|&id| (peer, id)));
            } else {
                applied.deleted_common_messages.extend(&ids);
            }
            if !w.fix_deleted_top(peer)? {
                applied.lost_tops.push(peer);
            }
        }
        // Login alerts and other notices: the server sends them as updates, the client
        // shows them as messages from "Telegram" (`Session::serviceNotification`).
        // Popups, forced log-outs and withdrawal notices are not messages.
        U::ServiceNotification(x)
            if !x.popup
                && !x.r#type.starts_with("AUTH_KEY_DROP_")
                && !x.r#type.starts_with("API_WITHDRAWAL_FEATURE_DISABLED_") =>
        {
            let peer = PeerKey::user(SERVICE_NOTIFICATIONS_ID);
            let date = x.inbox_date.unwrap_or_else(unix_now);
            if !w.has_local_message(peer, date, &x.message)? {
                // `Session::serviceNotification`: the account made up while it is
                // not loaded (no object, or no name).
                if !w.peer_loaded(peer)?
                    && let Some(row) =
                        convert::user_row(&convert::service_user(SERVICE_NOTIFICATIONS_ID))
                {
                    w.put_peer(&row)?;
                }
                let id = w.next_local_message_id()?;
                if let Some(row) = convert::service_message(SERVICE_NOTIFICATIONS_ID, id, date, x) {
                    new_message(w, row, applied)?;
                    applied.service_notification = true;
                }
            }
        }
        U::DraftMessage(x) if x.top_msg_id.is_none() && x.saved_peer_id.is_none() => {
            applied.cloud_drafts.push((
                convert::peer_key(&x.peer),
                convert::cloud_draft(&x.draft),
                false,
            ));
        }
        U::ReadHistoryInbox(x) if x.top_msg_id.is_none() => {
            w.set_read_inbox(convert::peer_key(&x.peer), x.max_id, x.still_unread_count)?;
            applied.marks_changed = true;
        }
        U::ReadChannelInbox(x) => {
            w.set_read_inbox(
                PeerKey::channel(x.channel_id),
                x.max_id,
                x.still_unread_count,
            )?;
            applied.marks_changed = true;
        }
        U::ReadHistoryOutbox(x) => {
            w.set_read_outbox(convert::peer_key(&x.peer), x.max_id)?;
            applied.marks_changed = true;
        }
        U::ReadChannelOutbox(x) => {
            w.set_read_outbox(PeerKey::channel(x.channel_id), x.max_id)?;
            applied.marks_changed = true;
        }
        U::NotifySettings(x) => {
            let mute = convert::mute_until(&x.notify_settings);
            match &x.peer {
                enums::NotifyPeer::NotifyPeer(p) => {
                    w.set_mute_until(convert::peer_key(&p.peer), mute)?;
                }
                enums::NotifyPeer::NotifyCommunity(c) => {
                    w.set_mute_until(PeerKey::channel(c.community_id), mute)?;
                }
                enums::NotifyPeer::NotifyUsers => {
                    w.set_meta_i64(MUTE_USERS, mute.unwrap_or(0).into())?
                }
                enums::NotifyPeer::NotifyChats => {
                    w.set_meta_i64(MUTE_CHATS, mute.unwrap_or(0).into())?
                }
                enums::NotifyPeer::NotifyBroadcasts => {
                    w.set_meta_i64(MUTE_BROADCASTS, mute.unwrap_or(0).into())?
                }
                _ => {}
            }
            applied.marks_changed = true;
        }
        U::UserStatus(x) => {
            if set_user_status(w, x.user_id, &x.status)? {
                applied.statuses_changed = true;
            }
            if x.user_id == self_id
                && matches!(
                    x.status,
                    enums::UserStatus::Offline(_) | enums::UserStatus::Empty
                )
            {
                applied.other_offline = true;
            }
        }
        U::UserEmojiStatus(x) => {
            if set_status_emoji(w, x.user_id, &x.emoji_status)? {
                applied.marks_changed = true;
            }
        }
        // Chats moved into the archive or out of it (`Session::processFolderPeers`):
        // a moved chat is no longer pinned there.
        U::FolderPeers(x) => {
            for f in &x.folder_peers {
                let enums::FolderPeer::FolderPeer(f) = f;
                w.set_dialog_folder(convert::peer_key(&f.peer), f.folder_id)?;
            }
            applied.pinned_changed = true;
        }
        U::DialogPinned(x) if x.folder_id.unwrap_or(0) == 0 => {
            if let Some(peer) = dialog_peer_key(&x.peer) {
                w.set_pinned(peer, x.pinned)?;
                applied.pinned_changed = true;
            }
        }
        U::PinnedDialogs(x) if x.folder_id.unwrap_or(0) == 0 => {
            // Without the order the next chat list refresh brings it.
            if let Some(order) = &x.order {
                let peers: Vec<PeerKey> = order.iter().filter_map(dialog_peer_key).collect();
                w.set_pinned_order(0, &peers)?;
                applied.pinned_changed = true;
            }
        }
        U::DialogUnreadMark(x) if x.saved_peer_id.is_none() => {
            if let enums::DialogPeer::DialogPeer(d) = &x.peer {
                w.set_unread_mark(convert::peer_key(&d.peer), x.unread)?;
                applied.marks_changed = true;
            }
        }
        U::StickerSets(_)
        | U::StickerSetsOrder(_)
        | U::NewStickerSet(_)
        | U::MoveStickerSetToTop(_)
        | U::RecentStickers
        | U::FavedStickers => applied.stickers_changed = true,
        U::SavedGifs => applied.gifs_changed = true,
        U::DialogFilter(_) | U::DialogFilterOrder(_) | U::DialogFilters => {
            applied.filters_changed = true;
        }
        U::Story(_) | U::ReadStories(_) => applied.stories.push(u.clone()),
        U::UserTyping(x) => {
            let user = PeerKey::user(x.user_id);
            let action = user_action(user, x.top_msg_id, user, &x.action, self_id);
            applied.send_actions.extend(action);
        }
        U::ChatUserTyping(x) => applied.send_actions.extend(user_action(
            PeerKey::chat(x.chat_id),
            None,
            convert::peer_key(&x.from_id),
            &x.action,
            self_id,
        )),
        U::ChannelUserTyping(x) => applied.send_actions.extend(user_action(
            PeerKey::channel(x.channel_id),
            x.top_msg_id,
            convert::peer_key(&x.from_id),
            &x.action,
            self_id,
        )),
        // The rest is not cached yet.
        _ => {}
    }
    Ok(())
}

/// `updateUserStatus`: the cached user gets the new status (tdesktop's
/// `UserData::setLastseen`). Returns whether a cached user changed.
fn set_user_status(
    w: &tdr_storage::Writer<'_>,
    user_id: i64,
    status: &enums::UserStatus,
) -> tdr_storage::Result<bool> {
    change_user(w, user_id, |u| u.status = Some(status.clone()))
}

/// `updateUserEmojiStatus`: the same for what stands after the name.
fn set_status_emoji(
    w: &tdr_storage::Writer<'_>,
    user_id: i64,
    status: &enums::EmojiStatus,
) -> tdr_storage::Result<bool> {
    let status = Some(status.clone()).filter(|s| !matches!(s, enums::EmojiStatus::Empty));
    change_user(w, user_id, |u| u.emoji_status = status)
}

/// Changes a cached user; whether there is one.
fn change_user(
    w: &tdr_storage::Writer<'_>,
    user_id: i64,
    change: impl FnOnce(&mut types::User),
) -> tdr_storage::Result<bool> {
    let Some(row) = w.peer(PeerKey::user(user_id))? else {
        return Ok(false);
    };
    let Some(mut user) = describe::user(&row) else {
        return Ok(false);
    };
    let enums::User::User(u) = &mut user else {
        return Ok(false);
    };
    change(u);
    match convert::user_row(&user) {
        Some(mut updated) => {
            // Keep what the stored row knew (a status update carries no more).
            updated.is_min = row.is_min;
            w.put_peer(&updated)?;
            Ok(true)
        }
        None => Ok(false),
    }
}

fn pinned_key(peer: PeerKey) -> String {
    format!("pinned:{}:{}", peer.kind as i64, peer.id)
}

/// `meta`: until when this account has no free transcriptions left (it got
/// `trial_remains_num` 0 or `FLOOD_WAIT_X` for one): the button's lock.
pub const TRANSCRIBE_TRIALS_OVER_KEY: &str = "transcribe_trials_over";

/// A server transcription's answer (`messages.transcribedAudio`).
#[derive(Debug, Clone)]
pub struct Transcribed {
    pub id: i64,
    /// The rest comes as `updateTranscribedAudio`.
    pub pending: bool,
    pub text: String,
    /// Without Premium: free ones left and until when (`trial_remains_*`).
    pub trial: Option<(i32, i32)>,
}

/// `variant`: who made it ("server", or "local:" and the languages heard).
fn transcript_key(peer: PeerKey, id: i32, variant: &str) -> String {
    format!("transcript:{}:{}:{id}:{variant}", peer.kind as i64, peer.id)
}

/// A voice message's text, once transcribed (here or by the server).
pub fn cached_transcript(store: &Storage, peer: PeerKey, id: i32, variant: &str) -> Option<String> {
    let raw = store.meta(&transcript_key(peer, id, variant)).ok()??;
    String::from_utf8(raw).ok()
}

/// The chat list entry an update names (not a folder).
fn dialog_peer_key(peer: &enums::DialogPeer) -> Option<PeerKey> {
    match peer {
        enums::DialogPeer::DialogPeer(d) => Some(convert::peer_key(&d.peer)),
        enums::DialogPeer::Community(c) => Some(PeerKey::channel(c.community_id)),
        enums::DialogPeer::Folder(_) => None,
    }
}

fn topics_key(peer: PeerKey) -> String {
    format!("topics:{}:{}", peer.kind as i64, peer.id)
}

fn topic_of(topic: &enums::ForumTopic, now: i32) -> Option<Topic> {
    let enums::ForumTopic::ForumTopic(f) = topic else {
        return None;
    };
    Some(Topic {
        id: f.id,
        title: f.title.clone(),
        icon_color: f.icon_color,
        icon_emoji: f.icon_emoji_id,
        top_message: f.top_message,
        unread: f.unread_count,
        pinned: f.pinned,
        closed: f.closed,
        hidden: f.hidden,
        muted: convert::mute_until(&f.notify_settings).is_some_and(|u| u > now),
        own_mute: convert::mute_until(&f.notify_settings).is_some(),
        read_inbox: f.read_inbox_max_id,
        my: f.my,
    })
}

/// The forum's topics as the server last listed them (its first page),
/// `None` when never loaded or unreadable by this layer.
pub fn cached_topics(store: &Storage, peer: PeerKey) -> Option<Vec<Topic>> {
    let raw = store.meta(&topics_key(peer)).ok()??;
    if raw.len() < 4 {
        return None;
    }
    let layer = i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i32);
    let mut out = Vec::new();
    let mut at = 4;
    while at + 4 <= raw.len() {
        let len = u32::from_le_bytes([raw[at], raw[at + 1], raw[at + 2], raw[at + 3]]) as usize;
        at += 4;
        let bytes = raw.get(at..at + len)?;
        at += len;
        let topic = tdr_tl::from_stored::<enums::ForumTopic>(layer, bytes)?;
        out.extend(topic_of(&topic, now));
    }
    Some(out)
}

fn wallpaper_key(peer: PeerKey) -> String {
    format!("wallpaper:{}:{}", peer.kind as i64, peer.id)
}

fn wallpaper_file_key(w: &describe::Wallpaper) -> Option<String> {
    match w.document.as_ref()? {
        enums::Document::Document(d) => Some(format!("wallpaper-file:{}", d.id)),
        enums::Document::Empty(_) => None,
    }
}

/// The chat's pinned messages as last loaded (oldest first), from the cache:
/// the bar shows at once when a chat is opened. `None`: never loaded.
pub fn cached_pinned(store: &Storage, peer: PeerKey) -> Option<Vec<MessageRow>> {
    let raw = store.meta(&pinned_key(peer)).ok()??;
    Some(
        raw.as_chunks::<4>()
            .0
            .iter()
            .filter_map(|c| store.message(peer, i32::from_le_bytes(*c)).ok().flatten())
            .collect(),
    )
}

/// The chat's own background as last loaded, from the cache: `None` when
/// unknown (never loaded, or its file is missing), `Some(None)` without one.
#[allow(clippy::type_complexity)]
pub fn cached_wallpaper(
    store: &Storage,
    peer: PeerKey,
) -> Option<Option<(describe::Wallpaper, Option<Vec<u8>>)>> {
    let raw = store.meta(&wallpaper_key(peer)).ok()??;
    if raw.len() < 4 {
        return Some(None);
    }
    let layer = i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let tl = tdr_tl::from_stored::<enums::WallPaper>(layer, &raw[4..])?;
    let Some(wallpaper) = describe::wallpaper(&tl) else {
        return Some(None);
    };
    let file = match wallpaper_file_key(&wallpaper) {
        Some(key) => Some(store.meta(&key).ok()??),
        None => None,
    };
    Some(Some((wallpaper, file)))
}

/// See [`Sync::history`].
#[derive(Debug)]
pub struct History {
    /// Newest first.
    pub messages: Vec<MessageRow>,
    /// How many came from the cache without a request.
    pub from_cache: usize,
    /// How many were loaded from the server.
    pub fetched: usize,
}

const HISTORY_PAGE: usize = 100;

impl Sync {
    /// The last `limit` messages of a chat: the cached segment first, older messages
    /// loaded from the server only if the cache does not have enough. For a channel its
    /// difference is fetched first (as tdesktop does when a channel is opened), since
    /// channel updates do not come through the common difference.
    /// One page of history around `offset_id` (`messages.getHistory` with
    /// `add_offset`), stored as plain messages (outside the cached segment). Newest
    /// first.
    pub async fn history_page(
        &mut self,
        peer: PeerKey,
        offset_id: i32,
        add_offset: i32,
        limit: i32,
    ) -> Result<Vec<MessageRow>> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Vec::new());
        };
        let answer = self
            .client
            .invoke(&functions::messages::GetHistory {
                peer: input,
                offset_id,
                offset_date: 0,
                add_offset,
                limit,
                max_id: 0,
                min_id: 0,
                hash: 0,
            })
            .await?;
        let (messages, chats, users) = match answer {
            enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::ChannelMessages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::NotModified(_) => return Ok(Vec::new()),
        };
        let mut rows: Vec<MessageRow> = messages.iter().filter_map(convert::message_row).collect();
        rows.sort_by_key(|m| std::cmp::Reverse(m.id));
        let peers: Vec<_> = users
            .iter()
            .filter_map(convert::user_row)
            .chain(chats.iter().filter_map(convert::chat_row))
            .collect();
        self.store.write(|w| {
            for p in &peers {
                w.put_peer(p)?;
            }
            for m in &rows {
                w.put_message(m)?;
            }
            Ok(())
        })?;
        Ok(rows)
    }

    /// A page of a thread (a topic, a post's comments; `messages.getReplies`)
    /// older than `offset_id` (0: its newest), newest first, with the thread's
    /// message count. The messages go to the cache.
    pub async fn replies_page(
        &mut self,
        peer: PeerKey,
        root: i32,
        offset_id: i32,
        add_offset: i32,
        limit: i32,
    ) -> Result<(Vec<MessageRow>, i32)> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok((Vec::new(), 0));
        };
        let answer = self
            .client
            .invoke(&functions::messages::GetReplies {
                peer: input,
                msg_id: root,
                offset_id,
                offset_date: 0,
                add_offset,
                limit,
                max_id: 0,
                min_id: 0,
                hash: 0,
            })
            .await?;
        self.thread_rows(answer)
    }

    /// What was forwarded to Saved Messages from a chat (`Data::SavedSublist`),
    /// likewise.
    pub async fn saved_page(
        &mut self,
        from: PeerKey,
        offset_id: i32,
        add_offset: i32,
        limit: i32,
    ) -> Result<(Vec<MessageRow>, i32)> {
        let access_hash = self.store.access_hash(from)?;
        let Some(peer) = convert::input_peer(from, access_hash) else {
            return Ok((Vec::new(), 0));
        };
        let answer = self
            .client
            .invoke(&functions::messages::GetSavedHistory {
                parent_peer: None,
                peer,
                offset_id,
                offset_date: 0,
                add_offset,
                limit,
                max_id: 0,
                min_id: 0,
                hash: 0,
            })
            .await?;
        self.thread_rows(answer)
    }

    fn thread_rows(&mut self, answer: enums::messages::Messages) -> Result<(Vec<MessageRow>, i32)> {
        let (messages, chats, users, count) = match answer {
            enums::messages::Messages::Messages(m) => {
                let count = m.messages.len() as i32;
                (m.messages, m.chats, m.users, count)
            }
            enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users, m.count),
            enums::messages::Messages::ChannelMessages(m) => {
                (m.messages, m.chats, m.users, m.count)
            }
            enums::messages::Messages::NotModified(_) => return Ok((Vec::new(), 0)),
        };
        let mut rows: Vec<MessageRow> = messages.iter().filter_map(convert::message_row).collect();
        rows.sort_by_key(|m| std::cmp::Reverse(m.id));
        self.store_loaded(&rows, &users, &chats)?;
        Ok((rows, count))
    }

    /// A post's discussion (`messages.getDiscussionMessage`): the group and the
    /// root message there (the post's copy), newest first (an album has several).
    pub async fn discussion(
        &mut self,
        channel: PeerKey,
        post: i32,
    ) -> Result<Option<(PeerKey, Vec<MessageRow>)>> {
        let access_hash = self.store.access_hash(channel)?;
        let Some(input) = convert::input_peer(channel, access_hash) else {
            return Ok(None);
        };
        let enums::messages::DiscussionMessage::DiscussionMessage(d) = self
            .client
            .invoke(&functions::messages::GetDiscussionMessage {
                peer: input,
                msg_id: post,
            })
            .await?;
        let mut rows: Vec<MessageRow> =
            d.messages.iter().filter_map(convert::message_row).collect();
        rows.sort_by_key(|m| std::cmp::Reverse(m.id));
        self.store_loaded(&rows, &d.users, &d.chats)?;
        Ok(rows.first().map(|m| m.peer).map(|group| (group, rows)))
    }

    /// A bot's inline button pressed (`messages.getBotCallbackAnswer`): its
    /// answer's text (shown as an alert when `true`) and URL.
    pub async fn bot_callback(
        &mut self,
        peer: PeerKey,
        msg_id: i32,
        data: Vec<u8>,
    ) -> Result<(Option<String>, bool, Option<String>)> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok((None, false, None));
        };
        let enums::messages::BotCallbackAnswer::BotCallbackAnswer(a) = self
            .client
            .invoke(&functions::messages::GetBotCallbackAnswer {
                game: false,
                peer: input,
                msg_id,
                data: Some(data.into()),
                password: None,
            })
            .await?;
        Ok((a.message.clone(), a.alert, a.url.clone()))
    }

    /// A chat's own background (`userFull.wallpaper`, `channelFull.wallpaper`)
    /// and its file's bytes (a pattern unpacked to SVG), kept in the cache
    /// (`cached_wallpaper` shows it at once next time).
    pub async fn chat_wallpaper(
        &mut self,
        peer: PeerKey,
    ) -> Result<Option<(describe::Wallpaper, Option<Vec<u8>>)>> {
        let tl: Option<enums::WallPaper> = match peer.kind {
            PeerKind::User => {
                let Some(enums::InputPeer::User(u)) = self.input_peer(peer) else {
                    return Ok(None);
                };
                let enums::users::UserFull::UserFull(full) = self
                    .client
                    .invoke(&functions::users::GetFullUser {
                        id: enums::InputUser::InputUser(types::InputUser {
                            user_id: u.user_id,
                            access_hash: u.access_hash,
                        }),
                    })
                    .await?;
                // Kept: a bot's menu button (`describe::bot_menu`).
                let raw = tdr_tl::Serializable::to_bytes(&full.full_user);
                self.store
                    .write(|w| w.put_peer_full(peer, &(tdr_tl::LAYER, raw)))?;
                let enums::UserFull::UserFull(user) = &full.full_user;
                user.wallpaper.clone()
            }
            PeerKind::Channel => {
                match describe::parse::<enums::ChatFull>(&self.store.peer_full(peer)?) {
                    Some(enums::ChatFull::ChannelFull(c)) => c.wallpaper.clone(),
                    _ => None,
                }
            }
            PeerKind::Chat => None,
        };
        let mut raw = Vec::new();
        if let Some(tl) = &tl {
            raw.extend_from_slice(&tdr_tl::LAYER.to_le_bytes());
            raw.extend_from_slice(&tdr_tl::Serializable::to_bytes(tl));
        }
        let key = wallpaper_key(peer);
        self.store.write(|w| w.set_meta(&key, &raw))?;
        let Some(wallpaper) = tl.as_ref().and_then(describe::wallpaper) else {
            return Ok(None);
        };
        let file = match wallpaper
            .document
            .as_ref()
            .and_then(|d| media::doc_ref(d, false, false, false))
        {
            Some(doc) => {
                let file_key = wallpaper_file_key(&wallpaper);
                match file_key
                    .as_ref()
                    .and_then(|k| self.store.meta(k).ok().flatten())
                {
                    Some(bytes) => Some(bytes),
                    None => {
                        let bytes = media::download(&self.client, &doc.file()).await?;
                        let bytes = if wallpaper.pattern {
                            let mut svg = Vec::new();
                            match std::io::Read::read_to_end(
                                &mut flate2::read::GzDecoder::new(bytes.as_slice()),
                                &mut svg,
                            ) {
                                Ok(_) => svg,
                                Err(_) => bytes,
                            }
                        } else {
                            bytes
                        };
                        if let Some(k) = &file_key {
                            self.store.write(|w| w.set_meta(k, &bytes))?;
                        }
                        Some(bytes)
                    }
                }
            }
            None => None,
        };
        Ok(Some((wallpaper, file)))
    }

    /// Polls an open channel (`Updates::addActiveChat`: its difference every
    /// second, or as the server's `timeout` says). Returns when to poll again.
    pub async fn poll_channel(&mut self, peer: PeerKey) -> Result<(Applied, Duration)> {
        const WAIT: Duration = Duration::from_secs(1); // kWaitForChannelGetDifference
        let Some(pts) = (peer.kind == PeerKind::Channel)
            .then(|| self.engine.channel_pts(peer.id))
            .flatten()
        else {
            return Ok((Applied::default(), WAIT));
        };
        self.channel_timeout = None;
        let applied = self
            .run(Output {
                items: vec![],
                actions: vec![Action::GetChannelDifference {
                    channel_id: peer.id,
                    pts,
                }],
            })
            .await?;
        let wait = self
            .channel_timeout
            .filter(|t| *t > 0)
            .map_or(WAIT, |t| Duration::from_secs(t as u64));
        Ok((applied, wait))
    }

    /// A poll's new results for the messages it is in. `true`: something changed.
    pub fn apply_poll(&mut self, update: &PollUpdate, at: &[(PeerKey, i32)]) -> Result<bool> {
        Ok(self.store.write(|w| {
            let mut changed = false;
            for (peer, id) in at {
                changed |= patch_poll(w, *peer, *id, update.poll.as_ref(), &update.results)?;
            }
            Ok(changed)
        })?)
    }

    /// `account.updateStatus`: online while a window is active and the user
    /// not idle (`Updates::updateOnline`), so the server sends us what an
    /// online client gets (statuses among them).
    pub async fn update_status(&mut self, offline: bool) -> Result<()> {
        self.client
            .invoke(&functions::account::UpdateStatus { offline })
            .await?;
        Ok(())
    }

    /// `ViewsManager::viewsIncrement`: shown posts are counted as viewed, and
    /// their views, forwards and comments come fresh.
    pub async fn message_views(&mut self, peer: PeerKey, ids: Vec<i32>) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Applied::default());
        };
        let answer = fetch_message_views(&self.client, input, ids.clone()).await?;
        self.apply_message_views(peer, &ids, answer)
    }

    /// The answer of [`fetch_message_views`] (asked for outside the data
    /// loop, so a slow server never holds it) written to the cache.
    pub fn apply_message_views(
        &mut self,
        peer: PeerKey,
        ids: &[i32],
        answer: enums::messages::MessageViews,
    ) -> Result<Applied> {
        let enums::messages::MessageViews::MessageViews(answer) = answer;
        self.store_loaded(&[], &answer.users, &answer.chats)?;
        let mut applied = Applied::default();
        self.store.write(|w| {
            for (id, views) in ids.iter().zip(&answer.views) {
                let enums::MessageViews::MessageViews(v) = views;
                if patch_message(w, peer, *id, |m| {
                    set_message_counters(m, v.views, v.forwards, v.replies.as_ref())
                })? {
                    applied.edited += 1;
                }
            }
            Ok(())
        })?;
        Ok(applied)
    }

    /// `RepliesList::sendReadTillRequest`: a thread (comments, a forum topic)
    /// read up to `max_id`.
    pub async fn read_discussion(&mut self, peer: PeerKey, root: i32, max_id: i32) -> Result<()> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(());
        };
        self.client
            .invoke(&functions::messages::ReadDiscussion {
                peer: input,
                msg_id: root,
                read_max_id: max_id,
            })
            .await?;
        Ok(())
    }

    /// Keeps a voice message's text for the next time it is asked for.
    pub fn save_transcript(
        &mut self,
        peer: PeerKey,
        id: i32,
        variant: &str,
        text: &str,
    ) -> Result<()> {
        let key = transcript_key(peer, id, variant);
        self.store.write(|w| w.set_meta(&key, text.as_bytes()))?;
        Ok(())
    }

    /// `messages.transcribeAudio`: the server's text of a voice message
    /// (Premium, or a trial): its transcription id, still pending (the rest
    /// comes as `updateTranscribedAudio`), the text so far.
    pub async fn transcribe_audio(&mut self, peer: PeerKey, id: i32) -> Result<Transcribed> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Err(Error::Unsupported("transcription of this chat"));
        };
        let enums::messages::TranscribedAudio::TranscribedAudio(t) = self
            .client
            .invoke(&functions::messages::TranscribeAudio {
                peer: input,
                msg_id: id,
            })
            .await?;
        Ok(Transcribed {
            id: t.transcription_id,
            pending: t.pending,
            text: t.text,
            trial: t
                .trial_remains_num
                .map(|n| (n, t.trial_remains_until_date.unwrap_or(0))),
        })
    }

    /// Until when the free transcriptions of the week are used up (Unix
    /// time; 0: not known to be): `TRANSCRIBE_TRIALS_OVER_KEY`.
    pub fn set_trials_over(&mut self, until: i64) -> Result<()> {
        self.store
            .write(|w| w.set_meta_i64(TRANSCRIBE_TRIALS_OVER_KEY, until))?;
        Ok(())
    }

    /// The first of the chat's messages with unseen reactions
    /// (`UnreadThings::requestReactions`: `kFirstRequestLimit` from the
    /// oldest), stored; the server's count replaces ours.
    pub async fn unread_reactions(&mut self, peer: PeerKey) -> Result<Vec<i32>> {
        const LIMIT: i32 = 10;
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Vec::new());
        };
        let answer = self
            .client
            .invoke(&functions::messages::GetUnreadReactions {
                peer: input,
                top_msg_id: None,
                saved_peer_id: None,
                offset_id: 1,
                add_offset: -LIMIT,
                limit: LIMIT,
                max_id: 0,
                min_id: 0,
            })
            .await?;
        let (messages, chats, users, count) = match answer {
            enums::messages::Messages::Messages(m) => {
                let count = m.messages.len() as i32;
                (m.messages, m.chats, m.users, count)
            }
            enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users, m.count),
            enums::messages::Messages::ChannelMessages(m) => {
                (m.messages, m.chats, m.users, m.count)
            }
            enums::messages::Messages::NotModified(_) => return Ok(Vec::new()),
        };
        let rows: Vec<MessageRow> = messages.iter().filter_map(convert::message_row).collect();
        self.store_loaded(&rows, &users, &chats)?;
        self.store.write(|w| w.set_unread_reactions(peer, count))?;
        let mut ids: Vec<i32> = rows.iter().map(|m| m.id).collect();
        ids.sort_unstable();
        Ok(ids)
    }

    /// `ApiWrap::markContentsRead`: messages seen with their unread
    /// reactions (or media, mentions): read here first, then on the server
    /// (`messages.readMessageContents`, `channels.readMessageContents`).
    pub async fn read_message_contents(&mut self, peer: PeerKey, ids: &[i32]) -> Result<Applied> {
        let mut applied = Applied::default();
        self.store.write(|w| {
            for id in ids {
                read_contents(w, peer, *id, &mut applied)?;
            }
            Ok(())
        })?;
        let access_hash = self.store.access_hash(peer)?;
        if peer.kind == PeerKind::Channel {
            let Some(enums::InputPeer::Channel(c)) = convert::input_peer(peer, access_hash) else {
                return Ok(applied);
            };
            self.client
                .invoke(&functions::channels::ReadMessageContents {
                    channel: types::InputChannel {
                        channel_id: c.channel_id,
                        access_hash: c.access_hash,
                    }
                    .into(),
                    id: ids.to_vec(),
                })
                .await?;
            return Ok(applied);
        }
        let enums::messages::AffectedMessages::AffectedMessages(affected) = self
            .client
            .invoke(&functions::messages::ReadMessageContents { id: ids.to_vec() })
            .await?;
        let update = types::UpdateReadMessagesContents {
            messages: ids.to_vec(),
            pts: affected.pts,
            pts_count: affected.pts_count,
            date: None,
        };
        let more = self
            .feed(
                types::UpdateShort {
                    update: update.into(),
                    date: self.client.server_time(),
                }
                .into(),
            )
            .await?;
        applied.merge(more);
        Ok(applied)
    }

    /// The chat's pinned messages (`messages.search` with
    /// `inputMessagesFilterPinned`), oldest first, stored.
    pub async fn pinned_messages(&mut self, peer: PeerKey) -> Result<Vec<MessageRow>> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Vec::new());
        };
        let answer = self
            .client
            .invoke(&functions::messages::Search {
                peer: input,
                q: String::new(),
                from_id: None,
                saved_peer_id: None,
                saved_reaction: None,
                top_msg_id: None,
                filter: enums::MessagesFilter::InputMessagesFilterPinned,
                min_date: 0,
                max_date: 0,
                offset_id: 0,
                add_offset: 0,
                limit: 100,
                max_id: 0,
                min_id: 0,
                hash: 0,
            })
            .await?;
        let (messages, chats, users) = match answer {
            enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::ChannelMessages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::NotModified(_) => return Ok(Vec::new()),
        };
        let mut rows: Vec<MessageRow> = messages.iter().filter_map(convert::message_row).collect();
        self.store_loaded(&rows, &users, &chats)?;
        rows.sort_by_key(|m| m.id);
        let ids: Vec<u8> = rows.iter().flat_map(|m| m.id.to_le_bytes()).collect();
        let key = pinned_key(peer);
        self.store.write(|w| w.set_meta(&key, &ids))?;
        Ok(rows)
    }

    /// Pins or unpins a message (`messages.updatePinnedMessage`): `silent`
    /// without notifying, `pm_oneside` only for us in a private chat.
    pub async fn update_pinned(
        &mut self,
        peer: PeerKey,
        id: i32,
        unpin: bool,
        silent: bool,
        pm_oneside: bool,
    ) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Applied::default());
        };
        let updates = self
            .client
            .invoke(&functions::messages::UpdatePinnedMessage {
                silent,
                unpin,
                pm_oneside,
                peer: input,
                id,
            })
            .await?;
        self.feed(updates).await
    }

    /// Whom we may post as in a group or channel (`channels.getSendAs`), with
    /// whether each needs Premium; the peers are stored.
    pub async fn send_as_peers(&mut self, peer: PeerKey) -> Result<Vec<(PeerKey, bool)>> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Vec::new());
        };
        let enums::channels::SendAsPeers::SendAsPeers(list) = self
            .client
            .invoke(&functions::channels::GetSendAs {
                for_paid_reactions: false,
                for_live_stories: false,
                peer: input,
            })
            .await?;
        self.store_loaded(&[], &list.users, &list.chats)?;
        Ok(list
            .peers
            .iter()
            .map(|p| {
                let enums::SendAsPeer::SendAsPeer(p) = p;
                (convert::peer_key(&p.peer), p.premium_required)
            })
            .collect())
    }

    /// Posts in `peer` go as `chosen` (`None`: ourselves).
    pub fn set_send_as(&mut self, peer: PeerKey, chosen: Option<PeerKey>) {
        match chosen.filter(|c| *c != PeerKey::user(self.self_id)) {
            Some(c) => {
                self.send_as.insert(peer, c);
            }
            None => {
                self.send_as.remove(&peer);
            }
        }
    }

    /// `messages.saveDefaultSendAs` (`SendAsPeers::saveChosen`).
    pub async fn save_send_as(&mut self, peer: PeerKey, chosen: PeerKey) -> Result<()> {
        let input = convert::input_peer(peer, self.store.access_hash(peer)?);
        let send_as = convert::input_peer(chosen, self.store.access_hash(chosen)?);
        if let (Some(input), Some(send_as)) = (input, send_as) {
            self.client
                .invoke(&functions::messages::SaveDefaultSendAs {
                    peer: input,
                    send_as,
                })
                .await?;
        }
        self.set_send_as(peer, Some(chosen));
        Ok(())
    }

    fn send_as_input(&self, peer: PeerKey) -> Result<Option<enums::InputPeer>> {
        Ok(match self.send_as.get(&peer) {
            Some(&chosen) => convert::input_peer(chosen, self.store.access_hash(chosen)?),
            None => None,
        })
    }

    /// A forum's topics (`messages.getForumTopics`), as the server orders them
    /// (pinned first, then by their last message), with their last messages
    /// stored.
    pub async fn forum_topics(&mut self, peer: PeerKey, limit: i32) -> Result<Vec<Topic>> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Vec::new());
        };
        let enums::messages::ForumTopics::ForumTopics(t) = self
            .client
            .invoke(&functions::messages::GetForumTopics {
                peer: input,
                q: None,
                icon_emoji_id: None,
                closed: None,
                offset_date: 0,
                offset_id: 0,
                offset_topic: 0,
                limit,
            })
            .await?;
        let rows: Vec<MessageRow> = t.messages.iter().filter_map(convert::message_row).collect();
        self.store_loaded(&rows, &t.users, &t.chats)?;
        // Kept for the next opening (shown before the server answers).
        let mut raw = tdr_tl::LAYER.to_le_bytes().to_vec();
        for topic in &t.topics {
            let bytes = tdr_tl::Serializable::to_bytes(topic);
            raw.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            raw.extend_from_slice(&bytes);
        }
        let key = topics_key(peer);
        self.store.write(|w| w.set_meta(&key, &raw))?;
        let now = self.client.server_time();
        Ok(t.topics.iter().filter_map(|f| topic_of(f, now)).collect())
    }

    /// Stores what a request brought: its messages (no history segments change)
    /// and peers.
    fn store_loaded(
        &mut self,
        rows: &[MessageRow],
        users: &[enums::User],
        chats: &[enums::Chat],
    ) -> Result<()> {
        let peers: Vec<_> = users
            .iter()
            .filter_map(convert::user_row)
            .chain(chats.iter().filter_map(convert::chat_row))
            .collect();
        self.store.write(|w| {
            for p in &peers {
                w.put_peer(p)?;
            }
            for m in rows {
                w.put_message(m)?;
            }
            Ok(())
        })?;
        Ok(())
    }

    /// A window of history around `id` for a message the cached segment does not
    /// reach (tdesktop's jump to a message): `None` when the segment has it.
    pub async fn history_around(
        &mut self,
        peer: PeerKey,
        id: i32,
        limit: i32,
    ) -> Result<Option<Vec<MessageRow>>> {
        if self.store.count_from(peer, id)?.is_some() {
            return Ok(None);
        }
        Ok(Some(self.history_page(peer, id, -limit / 2, limit).await?))
    }

    /// A window (newest first) that reached the newest messages joins the cached
    /// segment: the part below the segment continues it downwards.
    pub fn join_window(&mut self, peer: PeerKey, window: &[MessageRow]) -> Result<()> {
        let Some(from) = self.store.cached_from(peer)? else {
            return Ok(());
        };
        let older: Vec<MessageRow> = window.iter().filter(|m| m.id < from).cloned().collect();
        if older.is_empty() {
            return Ok(());
        }
        // Not fewer than asked for: this is not the start of the chat.
        self.store
            .write(|w| w.extend_history(peer, from, false, &older))?;
        Ok(())
    }

    pub async fn history(&mut self, peer: PeerKey, limit: usize) -> Result<History> {
        if peer.kind == PeerKind::Channel
            && let Some(pts) = self.engine.channel_pts(peer.id)
        {
            let out = Output {
                items: vec![],
                actions: vec![Action::GetChannelDifference {
                    channel_id: peer.id,
                    pts,
                }],
            };
            self.run(out).await?;
        }
        let cached = self.store.history(peer, limit)?;
        let from_cache = cached.messages.len();
        let mut fetched = 0;
        let mut have = cached.messages.len();
        let mut offset = cached.cached_from.unwrap_or(0);
        let mut complete = cached.complete;
        while have < limit && !complete {
            let access_hash = self.store.access_hash(peer)?;
            let Some(input) = convert::input_peer(peer, access_hash) else {
                break;
            };
            let page = (limit - have).min(HISTORY_PAGE);
            let answer = self
                .client
                .invoke(&functions::messages::GetHistory {
                    peer: input,
                    offset_id: offset,
                    offset_date: 0,
                    add_offset: 0,
                    limit: page as i32,
                    max_id: 0,
                    min_id: 0,
                    hash: 0,
                })
                .await?;
            // `messages.messages` is the whole history at once; otherwise only an
            // empty page says the start was reached (a short one may not).
            let (messages, chats, users, whole) = match answer {
                enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users, true),
                enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users, false),
                enums::messages::Messages::ChannelMessages(m) => {
                    (m.messages, m.chats, m.users, false)
                }
                enums::messages::Messages::NotModified(_) => break,
            };
            let start_reached = messages.is_empty() || (whole && messages.len() < page);
            let rows: Vec<MessageRow> = messages.iter().filter_map(convert::message_row).collect();
            let peers: Vec<_> = users
                .iter()
                .filter_map(convert::user_row)
                .chain(chats.iter().filter_map(convert::chat_row))
                .collect();
            // A chat without a row (a channel looked at, whose dialog the server
            // did not give): its newest message makes one, the history hangs on it.
            let newest = rows.iter().max_by_key(|m| m.id);
            let made_row = match newest {
                Some(top) if offset == 0 && !self.store.has_dialog(peer)? => Some(DialogRow {
                    peer,
                    top_message: top.id,
                    top_date: top.date,
                    pinned: false,
                    folder_id: 0,
                    unread_count: 0,
                    pts: None,
                    read_inbox_max_id: top.id,
                    read_outbox_max_id: 0,
                    mute_until: None,
                    unread_mentions: 0,
                    unread_mark: false,
                    unread_reactions: 0,
                }),
                // Nothing was ever written in it.
                None if offset == 0 && start_reached && !self.store.has_dialog(peer)? => {
                    Some(DialogRow {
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
                    })
                }
                _ => None,
            };
            let extend_from = made_row.as_ref().map_or(offset, |r| r.top_message);
            self.store.write(|w| {
                for p in &peers {
                    w.put_peer(p)?;
                }
                if let Some(row) = &made_row {
                    w.put_dialog(row)?;
                }
                w.extend_history(peer, extend_from, start_reached, &rows)
            })?;
            fetched += rows.len();
            have += rows.len();
            complete = start_reached;
            match rows.iter().map(|m| m.id).min() {
                Some(oldest) => offset = oldest,
                None => break,
            }
        }
        let messages = self.store.history(peer, limit)?.messages;
        Ok(History {
            messages,
            from_cache,
            fetched,
        })
    }

    /// Asks again for the last messages whose link previews never came. `true`: some
    /// are complete now.
    pub async fn finish_previews(&mut self, peer: PeerKey, limit: usize) -> Result<bool> {
        let ids: Vec<i32> = (self.store.history(peer, limit)?.messages.iter())
            .filter(|m| web_pages::unfinished(m))
            .map(|m| m.id)
            .take(100)
            .collect();
        if ids.is_empty() {
            return Ok(false);
        }
        Ok(!self.fetch_messages(peer, &ids).await?.is_empty())
    }

    /// Reloads the chat list if a `differenceTooLong` made it stale.
    pub async fn reload_if_stale(&mut self) -> Result<bool> {
        if self.store.meta_i64("dialogs_stale")? != Some(1) {
            return Ok(false);
        }
        self.store.write(|w| w.clear_dialogs())?;
        self.load_dialogs(INITIAL_DIALOGS).await?;
        self.store.write(|w| w.set_meta_i64("dialogs_stale", 0))?;
        Ok(true)
    }
}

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
