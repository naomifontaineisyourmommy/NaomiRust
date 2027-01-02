//! The data side of the app: a background thread with its own async runtime that owns
//! the network client and the cache. The UI thread never waits for the network or the
//! disk; it sends [`Command`]s and receives ready-to-draw [`Update`]s.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::RenderImage;
use tdr_data::describe::{self, PeerKind as ChatKind};
use tdr_data::tdr_storage::FileCache;

use crate::file_cache::Files;

use chrono::Local;
use tdr_api::{Client, Config, SessionData};
use tdr_data::chat_actions::ChatAction;
use tdr_data::filters::{self, ChatFilter, ChatTraits, FilterEntry, FilterIcon};
use tdr_data::tdr_storage::{DialogView, MessageRow, PeerKey, PeerKind, Storage};
use tdr_data::{Applied, Sync};
use tokio::sync::mpsc;
use tracing::{debug, error, info};

pub mod about;
pub mod card;
pub mod community;
mod demo_cards;
pub mod gift_message;
pub mod gifts;
pub mod polls;
pub mod profile;
pub mod search;
pub mod service_message;
pub mod stars;
pub mod stickers;
pub mod stories;

use crate::present;
use crate::rich_text::{Kind as TextKind, TextEntity};

/// What "Share to" sends.
#[derive(Debug, Clone)]
pub enum Shared {
    Messages(tdr_data::message_actions::OutForward),
    /// The comment goes under it, in the same message (`ShareLinkText`).
    Link(String),
    /// A picture (PNG) with its caption (`FastShareImage`).
    Picture {
        png: Vec<u8>,
        caption: String,
    },
}

#[derive(Debug, Clone)]
pub enum Command {
    /// The search over the chat list.
    Search(search::Request),
    /// Votes and the like (`bridge::polls`).
    Poll(polls::Request),
    /// The panel's stickers and GIFs.
    Stickers(stickers::Request),
    /// The server's stories (`bridge::stories`).
    StoriesLoaded(Arc<tdr_data::stories::Loaded>),
    /// A chat's context menu: archive, pin, mark read or unread.
    ChatAction {
        peer: PeerKey,
        action: ChatAction,
    },
    OpenChat(PeerKey),
    /// The window showing this account became active or not: online status
    /// (`Updates::updateOnline`).
    WindowActive(bool),
    /// Posts shown on screen (`ViewsManager::scheduleIncrement`).
    ViewMessages {
        peer: PeerKey,
        ids: Vec<i32>,
    },
    /// The answer to `ViewMessages` (the data loop's own command).
    ViewsLoaded {
        peer: PeerKey,
        ids: Vec<i32>,
        answer: Box<tdr_data::tdr_tl::enums::messages::MessageViews>,
    },
    /// A thread (comments, a forum topic) read up to `max_id`
    /// (`RepliesList::readTill`).
    ReadThread {
        peer: PeerKey,
        root: i32,
        max_id: i32,
    },
    /// An inline button with callback data pressed.
    BotCallback {
        peer: PeerKey,
        msg_id: i32,
        data: Vec<u8>,
    },
    /// Pin or unpin a message (`messages.updatePinnedMessage`).
    Pin {
        peer: PeerKey,
        id: i32,
        unpin: bool,
        /// Members are not notified (the box's checkbox off).
        silent: bool,
        /// A private chat's pin only for us (`pm_oneside`).
        one_side: bool,
    },
    /// Post in a chat as another of its send-as peers (`saveDefaultSendAs`).
    SaveSendAs {
        peer: PeerKey,
        chosen: PeerKey,
    },
    /// Open a chat where it was left (its scroll state was kept): the same part of
    /// its history as then, plus a page.
    ReopenChat(PeerKey),
    /// The chat list was scrolled near its end: show (and load) more chats.
    LoadMoreDialogs,
    /// The pinned chats were dragged into this order.
    ReorderPinned(Vec<PeerKey>),
    /// The chat view was closed (Esc).
    CloseChat,
    /// Show the chats of this folder (0: all chats).
    SelectFolder(i32),
    /// The window shows this account again (switched to it): everything it shows
    /// is sent anew, no chat open.
    Refresh,
    /// The user scrolled to the top of the open chat: load older messages.
    LoadOlder(PeerKey),
    /// Open a chat on top of the open one (the "go to original" button, a mention,
    /// a t.me link): at a message (its history around it, the message focused) or
    /// at its latest messages. Back returns.
    OpenChatAt {
        peer: PeerKey,
        msg_id: Option<i32>,
    },
    /// A `@username` or `t.me/username[/post]` link: resolve it, then the UI opens it.
    OpenUsername {
        username: String,
        post: Option<i32>,
        /// A mention: a person's shows the profile, not the chat
        /// (`MentionClickHandler`).
        mention: bool,
    },
    /// A phone number's menu: who has it (`contacts.resolvePhone`).
    ResolvePhone(String),
    /// A card number's menu: its bank (`payments.getBankCardData`).
    BankCard(String),
    /// A chat shown around an older message was scrolled to its bottom: load newer.
    LoadNewer(PeerKey),
    /// Back to the chat open before the last `OpenChatAt`, with the same history.
    Back,
    Send {
        peer: PeerKey,
        text: String,
        entities: Vec<tdr_data::OutEntity>,
        reply_to: Option<tdr_data::OutReply>,
        /// The user wrote it: not sent, it goes back to the field (a bot's command
        /// or button text does not).
        typed: bool,
    },
    /// Deletes messages (`Histories::deleteMessages`).
    Delete {
        peer: PeerKey,
        ids: Vec<i32>,
        /// For everyone.
        revoke: bool,
    },
    /// Changes a message's text (`Api::EditTextMessage`), answered by
    /// `Update::Edited`.
    Edit {
        peer: PeerKey,
        id: i32,
        text: String,
        entities: Vec<tdr_data::OutEntity>,
    },
    /// Forwards messages to a chat (into its thread `top_id`); `toast` is
    /// shown once they are sent.
    Forward {
        to: PeerKey,
        forward: tdr_data::message_actions::OutForward,
        top_id: Option<i32>,
        toast: Option<String>,
    },
    /// The chats messages can be forwarded to (`Update::ForwardTargets`).
    ForwardTargets,
    /// "Clear history" for days chosen in the calendar (`till` excluded).
    DeleteDays {
        peer: PeerKey,
        from: i32,
        till: i32,
        revoke: bool,
    },
    /// "Share to": the messages (a link, a picture) go to every chat (a topic of it),
    /// after a comment; the toast is said once they are there.
    Share {
        to: Vec<(PeerKey, Option<i32>)>,
        what: Shared,
        comment: Option<(String, Vec<tdr_data::OutEntity>)>,
        toast: String,
    },
    /// A forum's topics for "Share to" (`Update::ShareTopics`).
    ShareTopics(PeerKey),
    /// A post's `t.me` link (`Update::PostLink`).
    PostLink {
        peer: PeerKey,
        id: i32,
    },
    /// A recorded voice message or round video (`VoiceRecordBar::sendVoiceRequests`).
    SendRecorded {
        peer: PeerKey,
        media: tdr_data::OutRecorded,
        reply_to: Option<tdr_data::OutReply>,
        /// The local copy's file key: the upload's progress comes as
        /// `Update::MediaProgress` of it.
        progress_key: Option<String>,
    },
    /// The recording is uploaded: `messages.sendMedia` (sent by the upload
    /// task to the data loop).
    SendUploaded {
        peer: PeerKey,
        media: tdr_data::OutRecorded,
        file: tdr_data::Uploaded,
        reply_to: Option<tdr_data::OutReply>,
        progress_key: Option<String>,
    },
    /// The local copy with this file key was cancelled (`cancelUpload`): its
    /// upload stops, and it is never sent.
    CancelUpload {
        key: String,
    },
    /// A recording could not be finished (the round video's encoder failed):
    /// its local copy goes away (`Update::SendFailed`).
    RecordedFailed {
        peer: PeerKey,
    },
    /// "Recording a voice message" and the like in the chat (`sendActionUpdates`).
    SendAction {
        peer: PeerKey,
        action: tdr_data::OutAction,
    },
    /// The AI Editor's request (`ComposeWithAi::request`); the answer is
    /// `Update::AiComposed` with this serial.
    AiCompose {
        serial: u64,
        request: tdr_data::ai_compose::Request,
    },
    /// The writing styles (`AiComposeTones::refresh`): `Update::AiTones`.
    AiTones,
    /// "New Style" (`AiComposeTones::create`): `Update::AiToneCreated`.
    AiCreateTone {
        title: String,
        prompt: String,
        emoji_id: i64,
        display_author: bool,
    },
    /// Deletes our style or removes another's (`AiComposeTones::remove`).
    AiRemoveTone(tdr_data::ai_compose::Tone),
    /// "Edit Style" (`AiComposeTones::update`): `Update::AiToneUpdated`.
    AiUpdateTone {
        tone: tdr_data::ai_compose::Tone,
        title: String,
        prompt: String,
        emoji_id: i64,
        display_author: bool,
    },
    /// A style by its link (`t.me/addstyle/<slug>`): `Update::AiToneResolved`.
    AiResolveTone(String),
    /// The preview's example `num` (`getToneExample`): `Update::AiToneExample`.
    AiToneExample {
        serial: u64,
        tone: tdr_data::ai_compose::Tone,
        num: i32,
    },
    /// "Add Style" (`AiComposeTones::save`): `Update::AiToneSaved`.
    AiSaveTone(tdr_data::ai_compose::Tone),
    /// The user saw the open chat's messages up to `max_id`: mark them read.
    Read {
        peer: PeerKey,
        max_id: i32,
    },
    /// A voice message's text (`Transcribes::load`): on this computer
    /// (`transcribe`) or by the server (`messages.transcribeAudio`);
    /// `refreshed` once its file reference was asked for again.
    Transcribe {
        peer: PeerKey,
        msg_id: i32,
        local: bool,
        refreshed: bool,
    },
    /// A local transcription ended with text: kept, and the voice message
    /// counts as listened.
    TranscriptDone {
        peer: PeerKey,
        msg_id: i32,
        text: String,
    },
    /// Messages seen with their unread reactions (`markContentsRead`).
    ReadContents {
        peer: PeerKey,
        ids: Vec<i32>,
    },
    /// Custom emoji are needed (their documents and files; once per id).
    LoadCustomEmoji(Vec<i64>),
    /// The installed and featured emoji sets (the emoji panel).
    LoadEmojiSets,
    /// The emoji search's groups (`messages.getEmojiGroups`).
    LoadEmojiGroups,
    /// The server's reactions (`messages.getAvailableReactions`), once.
    LoadReactions,
    /// A picture of a message's media (a photo size, a thumbnail, a map), and
    /// the message it is in (its file reference may need refreshing).
    LoadMedia(tdr_data::media::FileLoc, Option<(PeerKey, i32)>),
    /// Whether a document is in the file cache; downloaded when `autoload`
    /// (`Data::AutoDownload`).
    LoadDocument {
        loc: tdr_data::media::FileLoc,
        origin: Option<(PeerKey, i32)>,
        autoload: bool,
    },
    /// A video to play while it downloads (`Update::VideoStream`): from the
    /// file cache, or streamed from the server.
    StreamVideo {
        loc: tdr_data::media::FileLoc,
        origin: Option<(PeerKey, i32)>,
        size: usize,
    },
    /// Downloads a message's file or photo to the Downloads folder
    /// (`DocumentSaveClickHandler::SaveAndTrack`), or to `save_as`.
    Download {
        loc: tdr_data::media::FileLoc,
        origin: (PeerKey, i32),
        save_as: Option<PathBuf>,
    },
    /// `DocumentData::cancel`.
    CancelDownload(String),
    /// The Downloads list (`Update::Downloads`).
    LoadDownloads,
    /// "Delete from disk" of the list's entries.
    DeleteDownloads(Vec<i64>),
    /// Neither on the disk nor in the file cache (the file thread looked):
    /// download it to the disk.
    FetchDownload(Box<DownloadJob>),
    /// Our own profile photo's video, if any (`Update::VideoUserpic`).
    LoadVideoUserpic,
    /// Not in the file cache (the file thread looked): stream it.
    FetchStream {
        loc: tdr_data::media::FileLoc,
        origin: Option<(PeerKey, i32)>,
        size: usize,
        /// Parts kept from the last run.
        parts: Vec<(usize, Vec<u8>)>,
    },
    /// Not in the file cache (the file thread looked): download it.
    FetchMedia(tdr_data::media::FileLoc, Option<(PeerKey, i32)>),
    /// A download failed with an expired file reference
    /// (`ApiWrap::refreshFileReference`): the message is asked for again and
    /// the picture (or the sticker `doc`) downloaded with the new reference.
    RefreshFileReference {
        loc: Option<tdr_data::media::FileLoc>,
        doc: Option<i64>,
        /// A download to the disk goes on with it.
        download: Option<Box<DownloadJob>>,
        origin: (PeerKey, i32),
    },
    /// The animated emoji shown for messages of one emoji
    /// (`inputStickerSetAnimatedEmoji`), once.
    LoadAnimatedEmoji,
    /// What the status panel offers.
    LoadStatuses,
    /// Our own status, for some seconds or until it is changed.
    SetEmojiStatus {
        choice: Option<tdr_data::emoji_sets::StatusChoice>,
        seconds: Option<i32>,
    },
    /// The boxes gifts of Stars and of Premium come in, once.
    LoadGiftBoxes,
    /// The stickers of a dice, by its emoji.
    LoadDice(String),
    /// The usual greeting stickers.
    LoadGreetings,
    GiveawayInfo {
        peer: PeerKey,
        id: i32,
    },
    /// Marks a checklist's task as done or not.
    ToggleTodo {
        peer: PeerKey,
        id: i32,
        task: i32,
        done: bool,
    },
    /// What Premium costs now (`help.getPremiumPromo`).
    LoadPremium,
    /// The chat of the bot that sells Premium, started (`StartPremiumPayment`):
    /// by the chosen option's link, or the app config's bot.
    OpenPremiumBot(String),
    /// Our Saved Messages tags again (they changed).
    LoadSavedTags,
    /// Our reaction to a message is chosen or taken back
    /// (`HistoryItem::toggleReaction`).
    ToggleReaction {
        peer: PeerKey,
        msg_id: i32,
        key: describe::ReactionKey,
    },
    /// Emoji keywords: which of `languages` the server has, then each one's
    /// keywords since the version kept (`versions`).
    RefreshEmojiKeywords {
        languages: Vec<String>,
        versions: Vec<(String, i32)>,
    },
    /// One set by id or link name (the set box).
    LoadEmojiSet(tdr_data::emoji_sets::SetRef),
    /// Adds or removes an emoji set.
    ToggleEmojiSet {
        set: tdr_data::emoji_sets::SetRef,
        install: bool,
    },
    /// Not in the file cache (the file thread looked): fetch and download.
    FetchCustomEmoji(Vec<i64>),
    /// A userpic is needed (once per photo).
    LoadUserpic {
        peer: PeerKey,
        photo_id: i64,
        dc_id: i32,
    },
    /// The input field of `peer` holds `text`. `cloud`: also save it to the server
    /// soon (the chat was left, or typing paused for a while).
    SaveDraft {
        peer: PeerKey,
        text: String,
        cloud: bool,
    },
    /// "Log out" (`Main::Account::logOut`): `auth.logOut`, then the account's
    /// session, cache and files go; [`Update::LoggedOut`] follows.
    LogOut,
    /// A channel's "Mute" / "Unmute" button: notifications off forever, or on.
    SetMuted {
        peer: PeerKey,
        mute: bool,
    },
    /// "Mute" / "Unmute" of a forum's topic.
    SetTopicMuted {
        peer: PeerKey,
        topic: i32,
        mute: bool,
    },
    /// The archive was opened: its list comes as `Update::Dialogs` of
    /// [`ARCHIVE_LIST`] (loaded further as it scrolls), until `CloseArchive`.
    OpenArchive,
    CloseArchive,
    /// The next part of the archive the cache lacks (its unread messages count).
    PreloadArchive,
    /// Wakes the data loop.
    Nothing,
    /// "Move to main menu" (`true`) / "Move to chat list" of the archive.
    ArchiveInMenu(bool),
    /// "Hide with Spoiler" of the own number in Settings.
    SetPhoneHidden(bool),
    /// "Leave group" / "Leave channel" / "Delete and leave" (confirmed).
    Leave(PeerKey),
    /// "Join Channel" / "Join Group" / "Apply to Join Group".
    Join(PeerKey),
    /// A post's comments (`messages.getDiscussionMessage`), shown as a thread of
    /// its discussion group over the open chat (Back returns).
    OpenComments {
        channel: PeerKey,
        post: i32,
    },
    /// A forum topic's messages, as a thread (Back returns).
    /// `msg_id`: open at this message of it.
    OpenThread {
        peer: PeerKey,
        root: i32,
        msg_id: Option<i32>,
    },
    /// What was saved from a chat, as a thread of Saved Messages (Back returns).
    OpenSaved {
        from: PeerKey,
    },
    /// A forum's topics list.
    OpenForum(PeerKey),
    /// A community's box or list is shown (`Update::Community` follows, also on
    /// every change of the chat list), or hidden.
    WatchCommunity {
        peer: PeerKey,
        on: bool,
    },
    /// "Show as One Chat".
    CollapseCommunity {
        peer: PeerKey,
        on: bool,
    },
    /// What profiles show and do (`bridge/profile.rs`).
    Profile(profile::Request),
}

/// A download to the disk on its way to the data loop.
#[derive(Debug, Clone)]
pub struct DownloadJob {
    loc: tdr_data::media::FileLoc,
    origin: (PeerKey, i32),
    save_as: Option<PathBuf>,
    name: String,
    row: MessageRow,
    size: u64,
    /// Its file reference was refreshed once.
    refreshed: bool,
}

/// The text of a message that was not sent.
#[derive(Debug, Clone)]
pub struct FailedText {
    pub text: String,
    pub entities: Vec<tdr_data::OutEntity>,
    pub typed: bool,
}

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
pub enum Update {
    /// A poll's results, the end of a vote.
    Poll(polls::Answer),
    Stickers(stickers::Answer),
    /// Someone is typing (recording, ...) in a chat or its thread `root`;
    /// `None`: not any more.
    SendAction {
        peer: PeerKey,
        root: i32,
        user: PeerKey,
        /// The first name.
        name: String,
        action: Option<tdr_data::SendAction>,
    },
    /// The search over the chat list.
    Search(search::Answer),
    /// Who has stories now.
    Stories(Arc<stories::StoriesView>),
    /// A chat's own background (`None`: the theme's).
    Wallpaper {
        peer: PeerKey,
        wallpaper: Option<Arc<crate::wallpaper::ChatWallpaper>>,
    },
    /// A URL to open (a bot's callback answer).
    OpenUrl(String),
    /// A bot answered a button of this message (or failed to): its loading
    /// ends.
    BotAnswered {
        peer: PeerKey,
        msg_id: i32,
    },
    /// How a voice message's transcription goes.
    Transcript {
        peer: PeerKey,
        msg_id: i32,
        state: TranscriptState,
    },
    /// The free transcriptions of the week (without Premium): how many are
    /// left (when the server said) and until when; `left` 0 locks the button.
    TranscribeTrials {
        left: Option<i32>,
        until: i64,
    },
    /// An edited message was saved, or not.
    Edited {
        peer: PeerKey,
        id: i32,
        /// Why it was not saved.
        error: Option<String>,
    },
    /// Chats to forward to, Saved Messages first, and the folders they are in.
    ForwardTargets {
        list: Vec<DialogItem>,
        folders: HashMap<i32, Vec<PeerKey>>,
    },
    ShareTopics {
        peer: PeerKey,
        topics: Vec<TopicItem>,
    },
    PostLink(String),
    /// A message could not be sent: its local copy goes, a written text goes back
    /// to the field. `text` is `None` for recordings.
    SendFailed {
        peer: PeerKey,
        text: Option<FailedText>,
    },
    /// The first of a chat's messages with reactions we have not seen,
    /// oldest first (`UnreadThings`: the corner button goes to them).
    UnreadReactions {
        peer: PeerKey,
        ids: Vec<i32>,
    },
    /// A chat's pinned messages, oldest first (`HistoryView::PinnedTracker`).
    Pinned {
        peer: PeerKey,
        list: Vec<PinnedItem>,
    },
    /// Whom we may post as in a chat, and whom we do (`SendAsPeers`).
    SendAs {
        peer: PeerKey,
        list: Vec<SendAsItem>,
        chosen: PeerKey,
    },
    /// A custom emoji's document and file.
    CustomEmoji {
        doc: tdr_data::emoji_sets::EmojiDocument,
        bytes: Vec<u8>,
    },
    /// A custom emoji that could not be loaded.
    CustomEmojiFailed(i64),
    /// A media picture came, decoded (its `FileLoc::key`).
    MediaImage {
        key: String,
        image: Arc<RenderImage>,
        size: (u32, u32),
    },
    MediaFailed(String),
    /// A document is in the file cache (or not).
    DocumentState {
        key: String,
        loaded: bool,
        /// Where it is on the disk.
        path: Option<PathBuf>,
    },
    /// The Downloads list, newest first.
    Downloads(Vec<crate::downloads::DownloadItem>),
    /// A download the user asked for started (its progress comes as
    /// `MediaProgress`), is done (its entry of the list), or was cancelled or
    /// failed.
    DownloadStarted(crate::downloads::DownloadItem),
    DownloadDone(crate::downloads::DownloadItem),
    DownloadGone {
        key: String,
        failed: bool,
    },
    /// Our profile photo's video and its size (`None`: there is none).
    VideoUserpic(Option<(tdr_data::media::FileLoc, usize)>),
    /// A video's file to play, maybe still downloading (`Command::StreamVideo`).
    VideoStream {
        key: String,
        file: Arc<crate::stream::StreamFile>,
    },
    /// How much of a media picture or document came, bytes.
    MediaProgress {
        key: String,
        loaded: usize,
    },
    /// The animated emoji for messages of one emoji: each emoji's document.
    AnimatedEmoji(Vec<(String, tdr_data::emoji_sets::EmojiDocument)>),
    GiftBoxes(tdr_data::gift_message::GiftBoxes),
    Dice(String, Vec<(i32, i64)>),
    Greetings(Vec<i64>),
    /// `None`: the server didn't tell.
    GiveawayInfo(Option<card::GiveawayInfo>),
    Statuses(tdr_data::emoji_sets::StatusLists),
    /// A language's emoji keywords since its kept version; `remote`: the
    /// languages the server has keywords for.
    EmojiKeywords {
        remote: Vec<String>,
        lang: String,
        version: i32,
        changes: Vec<tdr_data::emoji_keywords::KeywordChange>,
    },
    /// The emoji search's groups.
    EmojiGroups(Vec<tdr_data::emoji_sets::EmojiGroup>),
    /// The server's reactions with their animations' documents.
    AvailableReactions {
        list: Vec<tdr_data::reactions::Available>,
        top: Vec<describe::ReactionKey>,
        recent: Vec<describe::ReactionKey>,
        /// The tags offered to everyone and ours.
        tags: Vec<describe::ReactionKey>,
        my_tags: Vec<tdr_data::reactions::SavedTag>,
    },
    SavedTags(Vec<tdr_data::reactions::SavedTag>),
    PremiumOptions(Vec<tdr_data::premium::PeriodOption>),
    /// The installed emoji sets (the user's order) and the featured ones.
    EmojiSets {
        installed: Vec<EmojiSet>,
        featured: Vec<EmojiSet>,
    },
    /// One set for the set box (`None`: not found).
    EmojiSetLoaded {
        set: tdr_data::emoji_sets::SetRef,
        found: Option<EmojiSet>,
    },
    /// The archive's row, `None` while the archive is empty.
    Archive(Option<ArchiveInfo>),
    /// A bot's menu button.
    BotMenu {
        peer: PeerKey,
        menu: Option<describe::BotMenu>,
    },
    Community(Box<community::CommunityView>),
    Profile(profile::Answer),
    /// The chat list of a folder (0: all chats); the window shows the open one's.
    Dialogs {
        folder: i32,
        list: Vec<DialogItem>,
    },
    History {
        peer: PeerKey,
        messages: Vec<MessageItem>,
        /// The first message of the chat is loaded: nothing older to ask for.
        complete: bool,
        /// Newer messages exist below these (a window around an older message).
        newer: bool,
        /// Show this message (and highlight it).
        focus: Option<i32>,
        /// A thread of the chat (a topic, a post's comments): its root.
        thread: Option<i32>,
    },
    /// A post's comments could not be opened: the UI goes back to the channel.
    CommentsFailed {
        channel: PeerKey,
    },
    /// How many messages a thread has (its header: "12 comments", "5 messages").
    ThreadCount {
        peer: PeerKey,
        root: i32,
        count: i32,
    },
    /// A forum's topics, for its list.
    Topics {
        peer: PeerKey,
        topics: Vec<TopicItem>,
    },
    /// The draft of `peer` was changed from another device: the input field of that
    /// chat shows `text` now (`None`: empty).
    Draft {
        peer: PeerKey,
        text: Option<String>,
    },
    /// The member count of a group or channel arrived ("906 members").
    Members {
        peer: PeerKey,
        text: String,
    },
    /// A userpic is ready to draw: decoded, and its file (the window keeps only
    /// the file of userpics not shown lately and decodes it again when needed).
    Userpic {
        peer: PeerKey,
        photo_id: i64,
        image: Arc<RenderImage>,
        bytes: Arc<[u8]>,
    },
    /// An opened chat's header data, for chats not in the loaded chat list.
    ChatInfo(Box<DialogItem>),
    /// Whether the home DC is connected (`false`: "Connecting...").
    Connected(bool),
    /// The account's own user (the main menu, the accounts list).
    Me(MeInfo),
    /// The account's unread counters (its row in other accounts' menus, the archive).
    AccountState(AccountState),
    /// The folders for the column on the left; empty: no folders (no column).
    Folders(Vec<FolderItem>),
    /// A username resolved: open this chat (at this message).
    Resolved {
        peer: PeerKey,
        msg_id: Option<i32>,
        /// A person mentioned: the profile, not the chat.
        profile: bool,
    },
    /// Messages were deleted; the list without them comes next.
    Deleted {
        peer: PeerKey,
        ids: Vec<i32>,
    },
    /// Show a toast with this text.
    Toast(String),
    /// The answer to `Command::AiCompose`, or the error's type.
    AiComposed {
        serial: u64,
        result: Result<tdr_data::ai_compose::Composed, String>,
    },
    /// The account's writing styles.
    AiTones(Vec<tdr_data::ai_compose::Tone>),
    /// "New Style" made a style, or failed with this error.
    AiToneCreated(Result<tdr_data::ai_compose::Tone, String>),
    /// "Edit Style" saved, or the error's type.
    AiToneUpdated(Result<tdr_data::ai_compose::Tone, String>),
    /// A style link's style (`None`: deleted or invalid), or the error's type.
    AiToneResolved {
        slug: String,
        result: Result<Option<tdr_data::ai_compose::Tone>, String>,
    },
    AiToneExample {
        serial: u64,
        result: Result<tdr_data::ai_compose::Example, String>,
    },
    /// "Add Style" done (the style), or the error's type.
    AiToneSaved(Result<tdr_data::ai_compose::Tone, String>),
    /// Who has this phone number: `None` when it is not on Telegram.
    PhoneResolved {
        phone: String,
        user: Option<(PeerKey, String, Author)>,
    },
    /// A card's bank: `None` when it could not be found.
    BankCard {
        number: String,
        data: Option<tdr_data::BankCard>,
    },
    Fatal(String),
    /// The account logged out and its data is gone.
    LoggedOut,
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

/// tdesktop's `EmptyUserpic::InaccessibleName`: the initials of a deleted
/// account, drawn as its icon.
pub const INACCESSIBLE: &str = "\u{0}inaccessible";
/// The Replies chat's userpic (`EmptyUserpic::PaintRepliesMessages`).
pub const REPLIES_USERPIC: &str = "\u{0}replies";
/// `PeerData::isRepliesChat`: the Replies bot.
pub const REPLIES_ID: i64 = 1_271_266_957;

fn initials_of(name: &str, info: &describe::PeerInfo) -> String {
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
fn account_state(store: &Storage, ctx: &Context) -> AccountState {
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
fn me_info(store: &Storage) -> Option<MeInfo> {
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
static COUNTRIES: std::sync::OnceLock<Vec<tdr_data::login::Country>> = std::sync::OnceLock::new();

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
static ME_SENT: std::sync::LazyLock<std::sync::Mutex<HashMap<PeerKey, MeInfo>>> =
    std::sync::LazyLock::new(Default::default);

/// Tells the window about our own user when it has changed: a name, a photo or an
/// emoji status set on another device.
fn send_changed_me(store: &Storage, tx: &mpsc::UnboundedSender<Update>) {
    let Some(me) = me_info(store) else {
        return;
    };
    let mut sent = ME_SENT.lock().unwrap();
    if sent.get(&me.peer) != Some(&me) {
        sent.insert(me.peer, me.clone());
        let _ = tx.send(Update::Me(me));
    }
}

fn send_me(store: &Storage, tx: &mpsc::UnboundedSender<Update>) {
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

/// A folder in the column on the left (`Window::FiltersMenu`).
#[derive(Debug, Clone, PartialEq)]
pub struct FolderItem {
    /// 0: "All chats".
    pub id: i32,
    pub title: String,
    pub icon: FilterIcon,
    /// Unread chats, and whether all of them are muted (a grey badge).
    pub badge: Option<(u32, bool)>,
}

/// The folders and the one the chat list shows.
struct Folders {
    entries: Vec<FilterEntry>,
    active: i32,
    /// What the column was last sent (sent again only when it changes).
    sent: Option<Vec<FolderItem>>,
    /// The counters last sent.
    state_sent: Option<AccountState>,
    /// The archive is open (its list is sent too), with this many chats shown.
    archive_open: bool,
    archive_shown: usize,
    /// The archive row last sent.
    archive_sent: Option<Option<ArchiveInfo>>,
    /// The communities the window shows.
    communities: Vec<PeerKey>,
    /// The profiles it shows.
    profiles: Vec<profile::ProfileKey>,
}

impl Folders {
    fn new(entries: Vec<FilterEntry>) -> Self {
        Self {
            entries,
            active: 0,
            sent: None,
            state_sent: None,
            archive_open: false,
            archive_shown: DIALOGS,
            archive_sent: None,
            communities: Vec::new(),
            profiles: Vec::new(),
        }
    }

    fn any(&self) -> bool {
        self.entries
            .iter()
            .any(|e| matches!(e, FilterEntry::Folder(_)))
    }

    fn filter(&self, id: i32) -> Option<&ChatFilter> {
        self.entries.iter().find_map(|e| match e {
            FilterEntry::Folder(f) if f.id == id => Some(f),
            _ => None,
        })
    }

    fn set(&mut self, entries: Vec<FilterEntry>) {
        self.entries = entries;
        if self.filter(self.active).is_none() {
            self.active = 0;
        }
    }
}

/// What a folder needs to know about a cached chat.
fn chat_traits(store: &Storage, d: &DialogView, ctx: &Context) -> ChatTraits {
    let info = d.peer.as_ref().map(describe::peer_info).unwrap_or_default();
    let kind = match d.dialog.peer.kind {
        PeerKind::Chat => ChatKind::Group,
        _ => info.kind,
    };
    let muted = muted(store, d, &info, kind, ctx);
    let (unread, unread_muted) = if info.forum {
        let topics = forum_unread(store, ctx, d.dialog.peer, d.dialog.unread_count, muted);
        (topics.topics > 0, topics.unmuted == 0)
    } else {
        (d.dialog.unread_count > 0, muted)
    };
    ChatTraits {
        peer: d.dialog.peer,
        kind,
        contact: info.contact,
        muted,
        unread: unread || d.dialog.unread_mark,
        unread_muted,
        mention: d.dialog.unread_mentions > 0,
        archived: d.dialog.folder_id == 1,
    }
}

/// Notifications of the chat are off (its own setting, else its community's, else
/// the default of its kind: `NotifySettings::isMuted`).
fn muted(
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
fn community_mute(store: &Storage, community: Option<i64>) -> Option<i32> {
    store.own_mute(PeerKey::channel(community?)).ok().flatten()
}

/// The time a chat is sorted by (`adjustedChatListTimeId`: a draft lifts it).
fn list_time(d: &DialogView) -> i32 {
    d.dialog
        .top_date
        .max(d.draft.as_ref().map_or(0, |(_, date)| *date))
}

/// The second line of a chat-list row (`Dialogs::Ui::MessageView`): "Sender: ",
/// up to three mini pictures of the media, then the media's kind or a service
/// text in the accent color and the text (a caption) after it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LastLine {
    pub prefix: Option<String>,
    pub images: Vec<PreviewImage>,
    pub accent: Option<String>,
    pub text: String,
    /// Byte ranges of `text` under spoilers: its spoiler entities, and the login code
    /// of a "Telegram" notification (`SpoilerLoginCode`).
    pub spoilers: Vec<std::ops::Range<usize>>,
    /// Byte ranges of `text` drawn as custom emoji.
    pub custom: Vec<(std::ops::Range<usize>, i64)>,
    /// Byte ranges of `text` with their formatting (`PREVIEW_*` flags).
    pub formats: Vec<(std::ops::Range<usize>, u8)>,
    /// `ItemPreview::Icon::ForwardedMessage`: the arrow before it
    /// (`dialogsMiniForward`).
    pub forwarded: bool,
    /// The icon before a file's or a song's name without a picture
    /// (`dialogsMiniFileIcon`, `dialogsMiniAudioIcon`).
    pub type_icon: Option<TypeIcon>,
    /// A voice message not listened to: the dot before it
    /// (`lng_in_dlg_audio_unread`, `dialogsUnreadMediaDotEmoji`).
    pub unread_dot: bool,
    /// Byte ranges of `text` the search found, in the service color.
    pub marks: Vec<std::ops::Range<usize>>,
}

impl LastLine {
    /// How much of `accent` is in the service color: not the comma before the
    /// caption (`lng_dialogs_text_media_wrapped`).
    pub fn accent_colored(&self) -> usize {
        let accent = self.accent.as_deref().unwrap_or_default();
        match accent.strip_suffix(',') {
            Some(name) if !self.text.is_empty() => name.len(),
            _ => accent.len(),
        }
    }
}

/// The icon before a file's preview in the chat list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeIcon {
    File,
    Audio,
    /// `dialogsMiniInvoiceIcon` before an invoice's title.
    Invoice,
    /// `dialogsMiniPollIcon` before a poll's question.
    Poll,
    /// `dialogsMiniGiftIcon` before what is told of a gift.
    Gift,
}

/// The formatting a chat list's preview keeps (`DialogsPreviewText`: italic,
/// underline, strikethrough and code; code blocks become code, bold goes).
pub const PREVIEW_ITALIC: u8 = 1;
pub const PREVIEW_UNDERLINE: u8 = 2;
pub const PREVIEW_STRIKE: u8 = 4;
pub const PREVIEW_CODE: u8 = 8;

/// A mini picture of a message's media in the chat list (`ItemPreviewImage`,
/// `dialogsMiniPreview`): a photo's small size or a document's thumbnail,
/// round for video messages, with a play icon on videos.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewImage {
    pub loc: Option<tdr_data::media::FileLoc>,
    /// The inline blurred preview while the picture loads: its cache key and bytes.
    pub stripped: Option<(String, Vec<u8>)>,
    /// The message it is in (an expired file reference is refreshed from it).
    pub origin: (PeerKey, i32),
    pub play: bool,
    pub round: bool,
    pub spoiler: bool,
}

/// `kMaxPreviewImages`.
const MAX_PREVIEW_IMAGES: usize = 3;

/// `Media::replyPreview`: the picture beside a reply.
fn reply_image(view: &tdr_data::media::MediaView, origin: (PeerKey, i32)) -> Option<PreviewImage> {
    use tdr_data::media::MediaView as V;
    // Any picture there is, a sticker's too (`Media::hasReplyPreview`).
    let of_doc = |doc: &tdr_data::media::DocRef, spoiler| doc_preview(doc, spoiler, origin);
    match view {
        V::Document { doc, spoiler } => of_doc(doc, *spoiler),
        V::WebPage(page) => match (&page.document, &page.photo) {
            (Some(doc), _) if doc.thumb().is_some() => of_doc(doc, false),
            (_, Some(photo)) => {
                let view = V::Photo {
                    photo: photo.clone(),
                    spoiler: false,
                };
                preview_images(&view, origin).into_iter().next()
            }
            _ => None,
        },
        _ => preview_images(view, origin).into_iter().next(),
    }
}

fn doc_preview(
    doc: &tdr_data::media::DocRef,
    spoiler: bool,
    origin: (PeerKey, i32),
) -> Option<PreviewImage> {
    use tdr_data::media::DocKind;
    let thumb = doc.thumb()?;
    Some(PreviewImage {
        loc: Some(doc.thumb_file(thumb)),
        stripped: doc
            .stripped
            .clone()
            .map(|b| (format!("stripped:doc:{}", doc.id), b)),
        origin,
        play: matches!(doc.kind, DocKind::Video | DocKind::Round),
        round: doc.kind == DocKind::Round,
        spoiler,
    })
}

/// `toPreview`'s images: a photo, a video's or a file's thumbnail (not of
/// stickers and audio), a link preview's photo or video.
pub fn preview_images(
    view: &tdr_data::media::MediaView,
    origin: (PeerKey, i32),
) -> Vec<PreviewImage> {
    use tdr_data::media::{DocKind, MediaView as V};
    let photo = |photo: &tdr_data::media::PhotoRef, spoiler: bool| PreviewImage {
        loc: photo.small().map(|s| photo.file(s)),
        stripped: photo
            .stripped
            .clone()
            .map(|b| (format!("stripped:photo:{}", photo.id), b)),
        origin,
        play: false,
        round: false,
        spoiler,
    };
    let doc = |doc: &tdr_data::media::DocRef, spoiler: bool| doc_preview(doc, spoiler, origin);
    match view {
        V::Photo { photo: p, spoiler } => vec![photo(p, *spoiler)],
        V::Document { doc: d, spoiler }
            if !matches!(d.kind, DocKind::Sticker | DocKind::Audio | DocKind::Voice) =>
        {
            doc(d, *spoiler).into_iter().collect()
        }
        V::WebPage(page) if matches!(page.kind.as_str(), "photo" | "video" | "document") => {
            match (&page.photo, &page.document) {
                (Some(p), _) => vec![photo(p, false)],
                (None, Some(d)) if matches!(d.kind, DocKind::Gif | DocKind::Video) => {
                    doc(d, false).into_iter().collect()
                }
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

/// `ComputeAlbumCountsString`: "3 photos", "2 videos", "4 media", ...
fn album_counts(views: &[tdr_data::media::MediaView]) -> String {
    use tdr_data::media::{DocKind, MediaView as V};
    let (mut photos, mut videos, mut audios, mut files) = (0, 0, 0, 0);
    for v in views {
        match v {
            V::Photo { .. } => photos += 1,
            V::Document { doc, .. } => match doc.kind {
                DocKind::Video => videos += 1,
                DocKind::Audio => audios += 1,
                _ => files += 1,
            },
            _ => {}
        }
    }
    let many =
        |n: usize, one: &str, other: &str| format!("{n} {}", if n == 1 { one } else { other });
    if photos > 0 && videos > 0 {
        format!("{} media", photos + videos)
    } else if photos > 1 {
        many(photos, "photo", "photos")
    } else if photos == 1 {
        "Photo".into()
    } else if videos > 1 {
        many(videos, "video", "videos")
    } else if videos == 1 {
        "Video".into()
    } else if audios > 1 {
        many(audios, "audio", "audio")
    } else if audios == 1 {
        "Audio".into()
    } else if files > 1 {
        many(files, "file", "files")
    } else if files == 1 {
        "File".into()
    } else {
        "Album".into()
    }
}

/// A one-line preview text with its spoilers, custom emoji and formatting
/// (byte ranges).
type PreviewText = (
    String,
    Vec<std::ops::Range<usize>>,
    Vec<(std::ops::Range<usize>, i64)>,
    Vec<(std::ops::Range<usize>, u8)>,
);

/// `DialogsPreviewText`: a message's whole text on one line (line breaks as
/// spaces, trimmed), with its spoilers and custom emoji moved along.
fn preview_text(m: &MessageRow, info: &describe::MessageInfo) -> PreviewText {
    let (text, spoilers, custom, formats) = preview_lines(m, info);
    (text.replace(['\n', '\r'], " "), spoilers, custom, formats)
}

/// The same with its line breaks (a reply's text: `ItemTextDefaultOptions`).
fn preview_lines(m: &MessageRow, info: &describe::MessageInfo) -> PreviewText {
    let full = row_text(m, info);
    let lead = full.len() - full.trim_start().len();
    let text = full.trim().to_string();
    let shift = |r: std::ops::Range<usize>| {
        let (a, b) = (r.start.max(lead) - lead, r.end.max(lead) - lead);
        (a < b && b <= text.len()).then_some(a..b)
    };
    let spoilers = info
        .entities
        .iter()
        .filter(|e| e.kind == describe::EntityKind::Spoiler)
        .filter_map(|e| e.byte_range(&full))
        .filter_map(shift)
        .collect();
    let custom = info
        .entities
        .iter()
        .filter_map(|e| match e.kind {
            describe::EntityKind::CustomEmoji(id) => e.byte_range(&full).map(|r| (r, id)),
            _ => None,
        })
        .filter_map(|(r, id)| shift(r).map(|r| (r, id)))
        .collect();
    let formats = info
        .entities
        .iter()
        .filter_map(|e| {
            let flag = match e.kind {
                describe::EntityKind::Italic => PREVIEW_ITALIC,
                describe::EntityKind::Underline => PREVIEW_UNDERLINE,
                describe::EntityKind::Strike => PREVIEW_STRIKE,
                describe::EntityKind::Code | describe::EntityKind::Pre { .. } => PREVIEW_CODE,
                _ => return None,
            };
            e.byte_range(&full).and_then(shift).map(|r| (r, flag))
        })
        .collect();
    (text, spoilers, custom, formats)
}

/// `HistoryItem::toPreview` without the sender: a service text; an album's
/// pictures with its caption or its counts; a media's pictures with its
/// caption, or its kind in the accent color (with the caption after a comma
/// when there is no picture: `WithCaptionNotificationText`); a link preview's
/// picture with the text (or the link); the text.
fn last_line_of(store: &Storage, m: &MessageRow, is_channel: bool) -> LastLine {
    let (media, service, info) = message_content(store, m, is_channel);
    if let Some(s) = service {
        return LastLine {
            accent: Some(s),
            type_icon: matches!(info.service, Some(describe::Service::Gift(_)))
                .then_some(TypeIcon::Gift),
            ..Default::default()
        };
    }
    // `MediaInvoice::toPreview`: the card icon and the title, as text.
    if let Some(tdr_data::media::MediaView::Invoice { title, .. }) =
        tdr_data::media::of_message(&m.raw)
    {
        return LastLine {
            type_icon: Some(TypeIcon::Invoice),
            text: title,
            forwarded: info.forward.is_some(),
            ..Default::default()
        };
    }
    let mut line = last_line_content(store, m, media, &info);
    line.forwarded = info.forward.is_some();
    // `MediaFile::toPreview`: an icon before a song's or a file's name when
    // there is no picture, the dot before an unplayed voice message.
    if let Some(tdr_data::media::MediaView::Document { doc, .. }) =
        tdr_data::media::of_message(&m.raw).filter(|_| line.images.is_empty())
    {
        use tdr_data::media::DocKind;
        line.type_icon = match doc.kind {
            DocKind::Audio => Some(TypeIcon::Audio),
            DocKind::File => Some(TypeIcon::File),
            _ => None,
        };
        line.unread_dot = doc.kind == DocKind::Voice && info.media_unread;
    }
    if matches!(info.media, Some(describe::Media::Poll(_))) {
        line.type_icon = Some(TypeIcon::Poll);
    }
    line
}

fn last_line_content(
    store: &Storage,
    m: &MessageRow,
    media: Option<String>,
    info: &describe::MessageInfo,
) -> LastLine {
    let origin = (m.peer, m.id);
    let (text, spoilers, custom, formats) = match info.media {
        // `consumeMessageText`: a poll's and a game's text is theirs, not a caption.
        Some(describe::Media::Poll(_) | describe::Media::Game(_)) => Default::default(),
        _ => preview_text(m, info),
    };
    let view = tdr_data::media::of_message(&m.raw);
    // An album: its messages before this one with the same group.
    if let (Some(group), Some(view)) = (info.grouped_id, &view) {
        let mut items = vec![(m.clone(), view.clone())];
        for id in (m.id - 10..m.id).rev() {
            let Some(row) = store.message(m.peer, id).ok().flatten() else {
                continue;
            };
            if describe::message_info(&row).grouped_id != Some(group) {
                continue;
            }
            if let Some(v) = tdr_data::media::of_message(&row.raw) {
                items.push((row, v));
            }
        }
        if items.len() > 1 {
            items.reverse();
            let mut images = Vec::new();
            for (row, v) in &items {
                if images.len() < MAX_PREVIEW_IMAGES {
                    images.extend(preview_images(v, (row.peer, row.id)).into_iter().take(1));
                }
            }
            let captions: Vec<_> = items
                .iter()
                .map(|(row, _)| {
                    let info = describe::message_info(row);
                    preview_text(row, &info)
                })
                .filter(|(t, ..)| !t.is_empty())
                .collect();
            let views: Vec<_> = items.into_iter().map(|(_, v)| v).collect();
            return match captions.as_slice() {
                [(text, spoilers, custom, formats)] => LastLine {
                    images,
                    text: text.clone(),
                    spoilers: spoilers.clone(),
                    custom: custom.clone(),
                    formats: formats.clone(),
                    ..Default::default()
                },
                _ => LastLine {
                    images,
                    accent: Some(album_counts(&views)),
                    ..Default::default()
                },
            };
        }
    }
    let images = view
        .as_ref()
        .map(|v| preview_images(v, origin))
        .unwrap_or_default();
    let page_url = match &view {
        Some(tdr_data::media::MediaView::WebPage(page)) => Some(page.url.clone()),
        _ => None,
    };
    match (media, page_url) {
        // `MediaWebPage::toPreview`: the text, or the link.
        (_, Some(url)) => {
            if text.is_empty() {
                LastLine {
                    images,
                    accent: Some(url),
                    ..Default::default()
                }
            } else {
                LastLine {
                    images,
                    text,
                    spoilers,
                    custom,
                    formats,
                    ..Default::default()
                }
            }
        }
        (Some(label), None) if text.is_empty() => LastLine {
            images,
            accent: Some(label),
            ..Default::default()
        },
        (Some(_), None) if !images.is_empty() => LastLine {
            images,
            text,
            spoilers,
            custom,
            formats,
            ..Default::default()
        },
        (Some(label), None) => LastLine {
            accent: Some(format!("{label},")),
            text,
            spoilers,
            custom,
            formats,
            ..Default::default()
        },
        (None, None) => LastLine {
            text,
            spoilers,
            custom,
            formats,
            ..Default::default()
        },
    }
}

/// What the message's own flags say about its menu's actions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MessagePerms {
    /// It can't be forwarded or copied (`noforwards`).
    pub noforwards: bool,
    /// We sent it (a channel's post too, which is never `out` here).
    pub mine: bool,
    /// Its text or caption can be changed (`Media::allowsEditCaption`; not a
    /// forward, not a bot's).
    pub editable: bool,
    /// A service message that takes no reactions (`HistoryItem::canReact`).
    pub no_reactions: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MessageItem {
    pub id: i32,
    pub out: bool,
    pub text: String,
    /// Shown instead of media that is not drawn yet ("Photo", "Voice message", ...).
    pub media: Option<String>,
    /// A service message: centered grey bubble with this text.
    pub service: Option<String>,
    /// Whose names are in it: a click shows them.
    pub service_names: Vec<(std::ops::Range<usize>, PeerKey)>,
    pub edited: bool,
    /// Outgoing messages: read by the other side (✓✓) or only sent (✓).
    pub read: Option<bool>,
    /// Ours not on the server yet (the clock, `Flag::Sending`).
    pub sending: bool,
    pub time: String,
    /// Unix time, for grouping and date dividers.
    pub date: i32,
    /// Sender name and color in groups (incoming messages only).
    pub sender: Option<(String, u8)>,
    pub author: Author,
    /// "Forwarded from" line: the original sender's name and userpic.
    pub forwarded: Option<ForwardLine>,
    /// The "go to original" button's target (`saved_from_peer`, `saved_from_msg_id`).
    pub original: Option<(PeerKey, i32)>,
    /// The caption goes above the media (`invert_media`).
    pub invert_media: bool,
    /// The views of a channel post's copy in its discussion group.
    pub views_text: Option<String>,
    /// "@bot" it was sent through (`HistoryMessageVia`).
    pub via: Option<String>,
    /// The badge by the sender's name in groups (`RightBadge`).
    pub badge: Option<Badge>,
    /// A voice or round video message not played yet (`isUnreadMedia`).
    pub media_unread: bool,
    /// The chat was added to a community: a card instead of the text.
    pub community: Option<Arc<community::CommunityCard>>,
    /// About a gift: its card under the text.
    pub gift: Option<Arc<gift_message::GiftCard>>,
    /// Other cards, and whom its media names.
    pub card: Option<Arc<card::MessageCard>>,
    /// A call (`HistoryView::Call`): drawn as its own media.
    pub call: Option<CallLine>,
    /// Pinned in its chat (the menu's "Pin" / "Unpin").
    pub pinned: bool,
    /// A bot's buttons: inline ones under it, a keyboard for the field.
    pub markup: Option<Arc<describe::Markup>>,
    /// Formatting and links of `text`, as byte ranges of it.
    pub entities: Vec<TextEntity>,
    /// When the original of a forward was sent, when it was edited (its menu
    /// shows the date).
    pub forward_date: Option<i32>,
    pub edit_date: Option<i32>,
    pub perms: MessagePerms,
    /// A channel post: its own bubble with the channel's name, no userpic.
    pub post: Option<Post>,
    pub reply: Option<ReplyLine>,
    /// The thread it belongs to (`reply_to_top_id`, or the replied message when
    /// that is the root): its reply to the root is not shown inside the thread.
    pub thread_root: Option<i32>,
    /// Its reactions under the text (`Reactions::InlineList`).
    pub reactions: Option<MessageReactions>,
    /// What its media is, drawn in the bubble (`HistoryView::Media`).
    pub media_view: Option<Arc<tdr_data::media::MediaView>>,
    /// Messages of one album share it (`groupedId`).
    pub grouped_id: Option<i64>,
}

impl MessageItem {
    /// A rich message (`tdr_data::rich::article`).
    pub fn is_article(&self) -> bool {
        (self.entities.iter()).any(|e| matches!(e.kind, TextKind::Block(_)))
    }
}

/// A message's reactions as drawn (`InlineListData`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MessageReactions {
    pub buttons: Vec<ReactionButton>,
    /// Saved Messages tags (`reactions_as_tags`): drawn as tags.
    pub tags: bool,
    /// A reaction to our message not seen yet (`hasUnreadReaction`).
    pub unread: bool,
}

/// One reaction under a message: its count or who chose it.
#[derive(Debug, Clone, PartialEq)]
pub struct ReactionButton {
    pub key: describe::ReactionKey,
    pub count: i32,
    /// Ours (`MessageReaction::my`).
    pub chosen: bool,
    /// Their userpics instead of the count (`InlineListData::recent`).
    pub userpics: Option<Vec<Author>>,
    /// A Saved Messages tag's name (set by the window from our tags).
    pub title: Option<String>,
}

/// Documents downloaded like custom emoji though `getCustomEmojiDocuments`
/// does not know them (reaction animations, stickers): their ids are enough.
static KNOWN_DOCS: std::sync::LazyLock<
    std::sync::Mutex<HashMap<i64, tdr_data::tdr_tl::enums::Document>>,
> = std::sync::LazyLock::new(Default::default);

/// The message each sticker came in (its file reference is refreshed from it).
static KNOWN_ORIGINS: std::sync::LazyLock<std::sync::Mutex<HashMap<i64, (PeerKey, i32)>>> =
    std::sync::LazyLock::new(Default::default);

/// Downloads a media picture (its progress to the window); an expired file
/// reference asks for the message again (`origin`).
fn spawn_media_download(
    client: &Client,
    loc: tdr_data::media::FileLoc,
    origin: Option<(PeerKey, i32)>,
    (done, tx, refresh): (
        &std::sync::mpsc::Sender<PicJob>,
        &mpsc::UnboundedSender<Update>,
        &mpsc::UnboundedSender<Command>,
    ),
    downloads: Arc<tokio::sync::Semaphore>,
) {
    let (client, done, tx, refresh) = (client.clone(), done.clone(), tx.clone(), refresh.clone());
    tokio::spawn(async move {
        let _permit = downloads.acquire().await;
        let key = loc.key();
        let progress_tx = tx.clone();
        let progress_key = key.clone();
        let mut progress = move |loaded: usize| {
            let _ = progress_tx.send(Update::MediaProgress {
                key: progress_key.clone(),
                loaded,
            });
        };
        match tdr_data::media::download_with_progress(&client, &loc, &mut progress).await {
            Ok(bytes) => {
                let _ = done.send(PicJob::MediaDownloaded { loc, origin, bytes });
            }
            Err(e) => {
                tracing::debug!("media file: {e}");
                match origin.filter(|_| tdr_data::media::is_file_reference_error(&e)) {
                    Some(origin) => {
                        let _ = refresh.send(Command::RefreshFileReference {
                            loc: Some(loc),
                            doc: None,
                            download: None,
                            origin,
                        });
                    }
                    None => {
                        let _ = tx.send(Update::MediaFailed(key));
                    }
                }
            }
        }
    });
}

/// Streams a video (`Media::Streaming::Loader`): part by part, the part its
/// player waits for first; stored in the file cache once complete. It stops
/// when nobody holds the file anymore (the window let it go).
fn spawn_stream_download(
    client: &Client,
    loc: tdr_data::media::FileLoc,
    origin: Option<(PeerKey, i32)>,
    file: Arc<crate::stream::StreamFile>,
    (done, tx, refresh): (
        &std::sync::mpsc::Sender<PicJob>,
        &mpsc::UnboundedSender<Update>,
        &mpsc::UnboundedSender<Command>,
    ),
) {
    // Several downloaders, each on its own part (the one the player waits
    // for first): the last to finish hands the whole file over.
    let workers = Arc::new(std::sync::atomic::AtomicUsize::new(STREAM_DOWNLOADERS));
    for _ in 0..STREAM_DOWNLOADERS {
        spawn_stream_downloader(
            client,
            loc.clone(),
            origin,
            file.clone(),
            workers.clone(),
            (done, tx, refresh),
        );
    }
}

/// Streamed files up to this size keep their parts between runs (a bigger one
/// would push everything else out of the file cache).
const STREAM_KEPT_MAX: usize = 128 * 1024 * 1024;

/// A part of a file not downloaded whole yet, in the file cache.
fn stream_part_key(key: &str, part: usize) -> String {
    format!("part:{key}:{part}")
}

fn stream_parts(files: &FileCache, key: &str) -> Vec<usize> {
    let prefix = format!("part:{key}:");
    let keys = files.keys(&prefix, 10_000).unwrap_or_default();
    (keys.iter())
        .filter_map(|k| k.strip_prefix(&prefix)?.parse().ok())
        .collect()
}

/// Parts of a streamed video downloaded at once.
const STREAM_DOWNLOADERS: usize = 4;

fn spawn_stream_downloader(
    client: &Client,
    loc: tdr_data::media::FileLoc,
    origin: Option<(PeerKey, i32)>,
    file: Arc<crate::stream::StreamFile>,
    workers: Arc<std::sync::atomic::AtomicUsize>,
    (done, tx, refresh): (
        &std::sync::mpsc::Sender<PicJob>,
        &mpsc::UnboundedSender<Update>,
        &mpsc::UnboundedSender<Command>,
    ),
) {
    let (client, done, tx, refresh) = (client.clone(), done.clone(), tx.clone(), refresh.clone());
    tokio::spawn(async move {
        let key = loc.key();
        let finish = |file: &Arc<crate::stream::StreamFile>| {
            workers.fetch_sub(1, std::sync::atomic::Ordering::AcqRel) == 1
                && !file.failed()
                && file.is_complete()
        };
        while let Some(part) = file.take_part() {
            // Nobody but the downloaders holds it: the player went away.
            if Arc::strong_count(&file) <= workers.load(std::sync::atomic::Ordering::Acquire) {
                file.stop(false);
                return;
            }
            let offset = crate::stream::StreamFile::part_offset(part);
            match tdr_data::media::download_part(&client, &loc, offset).await {
                Ok(bytes) if !bytes.is_empty() => {
                    file.put(part, &bytes);
                    if file.size() <= STREAM_KEPT_MAX {
                        let key = key.clone();
                        let _ = done.send(PicJob::StreamPart { key, part, bytes });
                    }
                }
                result => {
                    file.release(part);
                    if file.stopped() {
                        workers.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                        return;
                    }
                    file.stop(true);
                    match result {
                        Err(e) => {
                            tracing::debug!("video stream: {e}");
                            if let Some(origin) =
                                origin.filter(|_| tdr_data::media::is_file_reference_error(&e))
                            {
                                // Downloaded whole with the new reference, then
                                // played from the cache.
                                let _ = refresh.send(Command::RefreshFileReference {
                                    loc: Some(loc),
                                    doc: None,
                                    download: None,
                                    origin,
                                });
                                return;
                            }
                        }
                        Ok(_) => tracing::debug!("video stream: an empty part"),
                    }
                    let _ = tx.send(Update::MediaFailed(key));
                    workers.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                    return;
                }
            }
        }
        if finish(&file)
            && let Some(bytes) = file.bytes()
        {
            let _ = done.send(PicJob::MediaDownloaded { loc, origin, bytes });
        }
    });
}

pub(crate) fn know_document(doc: &tdr_data::tdr_tl::enums::Document) {
    if let tdr_data::tdr_tl::enums::Document::Document(d) = doc {
        KNOWN_DOCS.lock().unwrap().insert(d.id, doc.clone());
    }
}

/// The order of the server's emoji reactions (`Reactions::list(Type::All)`),
/// for sorting reactions of equal count.
static REACTION_ORDER: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// `InlineListDataFromMessage` and `InlineList::layoutButtons`: the buttons in
/// tdesktop's order, with userpics where all who reacted are known (always in
/// private chats, else at most three).
fn reaction_buttons(
    reactions: Option<&describe::Reactions>,
    private: Option<PeerKey>,
    me: PeerKey,
    author: &mut dyn FnMut(PeerKey) -> Author,
) -> Option<MessageReactions> {
    use describe::ReactionKey;
    let r = reactions?;
    let mut list: Vec<&describe::ReactionCount> = r.list.iter().collect();
    if !r.tags {
        let order = REACTION_ORDER.lock().unwrap();
        let rank = |k: &ReactionKey| match k {
            ReactionKey::Emoji(e) => order.iter().position(|o| o == e).unwrap_or(order.len()),
            _ => order.len() + 1,
        };
        list.sort_by(|a, b| {
            let without_mine =
                |c: &describe::ReactionCount| c.count - i32::from(c.chosen_order.is_some());
            (b.key == ReactionKey::Paid)
                .cmp(&(a.key == ReactionKey::Paid))
                .then(without_mine(b).cmp(&without_mine(a)))
                .then(rank(&a.key).cmp(&rank(&b.key)))
        });
    }
    let show_userpics = private.is_some() || {
        let mut sum = 0;
        list.iter().all(|c| {
            sum += c.count;
            let known = r.recent.iter().filter(|(_, k, _)| *k == c.key).count();
            sum <= 3 && known as i32 == c.count
        }) && list
            .iter()
            .all(|c| r.recent.iter().any(|(_, k, _)| *k == c.key))
    };
    let buttons = list
        .into_iter()
        .map(|c| {
            let mine = c.chosen_order.is_some();
            let userpics = (show_userpics && !r.tags).then(|| match private {
                Some(user) => {
                    let mut pics = Vec::new();
                    if !mine || c.count > 1 {
                        pics.push(author(user));
                    }
                    if mine {
                        pics.push(author(me));
                    }
                    pics
                }
                None => r
                    .recent
                    .iter()
                    .filter(|(_, k, _)| *k == c.key)
                    .map(|(p, _, _)| author(*p))
                    .collect(),
            });
            ReactionButton {
                key: c.key.clone(),
                count: c.count,
                chosen: mine,
                userpics,
                title: None,
            }
        })
        .collect();
    Some(MessageReactions {
        buttons,
        tags: r.tags,
        unread: r.unread,
    })
}

/// What a channel post shows besides its text (`Message` with `isPost`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Post {
    /// The view count before the time (`BottomInfo::_views`, short: "12.3K").
    pub views: Option<String>,
    /// The author's signature before the time ("Author, 12:30").
    pub signature: Option<String>,
    /// The comments button under the text: "3 comments", "Leave a comment".
    pub comments: Option<String>,
    /// The last commenters' userpics on it (`recent_repliers`).
    pub repliers: Vec<Author>,
    /// The discussion group its comments are in.
    pub discussion: Option<PeerKey>,
    /// The count under the round comments button beside media without a
    /// bubble (`repliesSmall`: empty without comments).
    pub comments_small: Option<String>,
}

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

/// The replied message over a message's text (`HistoryView::Reply`).
#[derive(Debug, Clone, PartialEq)]
pub struct ReplyLine {
    /// Where the replied message is (a click shows it there).
    pub peer: PeerKey,
    pub msg_id: i32,
    /// Its sender's name and color (`None`: no color, the service color).
    pub name: String,
    pub color: Option<u8>,
    /// Its first line, a media caption, "Loading..." or "Deleted message".
    pub text: String,
    /// How much of the text is not the message's own ("Photo", a file's name):
    /// in the link color.
    pub accent: usize,
    /// Byte ranges of the text drawn as custom emoji.
    pub custom: Vec<(std::ops::Range<usize>, i64)>,
    /// "Loading..." or "Deleted message" in place of it all (`_stateText`).
    pub missing: bool,
    /// The text is a quote of it (the quote icon).
    pub quote: bool,
    /// Its media's picture (`historyReplyPreview`), or the icon before a
    /// song's or a file's name.
    pub image: Option<PreviewImage>,
    pub type_icon: Option<TypeIcon>,
    /// A quote or a reply to another chat: the text on up to five lines
    /// (`HistoryMessageReply::_multiline`, `kNonExpandedLinesLimit`).
    pub multiline: bool,
    /// The other chat's kind before the name of an external reply
    /// (`Reply::PeerEmoji`).
    pub peer_icon: Option<ReplyPeerIcon>,
    /// A reply to someone in another group: its name after the sender's
    /// short name and the icon (`groupNameAdded`).
    pub group: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyPeerIcon {
    User,
    Group,
    Channel,
}

fn reply_peer_icon(store: &Storage, key: PeerKey) -> ReplyPeerIcon {
    match key.kind {
        PeerKind::User => ReplyPeerIcon::User,
        PeerKind::Chat => ReplyPeerIcon::Group,
        PeerKind::Channel => {
            let group = store
                .peer(key)
                .ok()
                .flatten()
                .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Group);
            if group {
                ReplyPeerIcon::Group
            } else {
                ReplyPeerIcon::Channel
            }
        }
    }
}

/// The badge by a sender's name (`Message::refreshRightBadge`): a member's
/// tag in grey, an admin's or the owner's title on a tinted pill.
#[derive(Debug, Clone, PartialEq)]
pub struct Badge {
    pub text: String,
    pub role: BadgeRole,
    /// "channel" on a post's copy in its discussion group (not in its thread).
    pub channel: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeRole {
    User,
    Admin,
    Creator,
}

/// The admins of the supergroups opened (user, owner, title), for the badges.
static GROUP_ADMINS: std::sync::LazyLock<std::sync::Mutex<HashMap<PeerKey, Admins>>> =
    std::sync::LazyLock::new(Default::default);

/// A group's admins: user id -> (the owner, their title).
type Admins = HashMap<i64, (bool, Option<String>)>;

/// Loads a supergroup's admins once per run; true when they came now.
async fn load_admins(sync: &mut Sync, peer: PeerKey) -> bool {
    if peer.kind != PeerKind::Channel || GROUP_ADMINS.lock().unwrap().contains_key(&peer) {
        return false;
    }
    let group = sync
        .store()
        .peer(peer)
        .ok()
        .flatten()
        .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Group);
    if !group {
        return false;
    }
    match sync.load_admins(peer).await {
        Ok(list) => {
            let map = list
                .into_iter()
                .map(|(id, creator, rank)| (id, (creator, rank)))
                .collect();
            GROUP_ADMINS.lock().unwrap().insert(peer, map);
            true
        }
        Err(e) => {
            error!("admins: {e}");
            false
        }
    }
}

/// A pinned message in the bar over the history (`Ui::MessageBar`'s content).
#[derive(Debug, Clone, PartialEq)]
pub struct PinnedItem {
    pub id: i32,
    /// Its line, or its media's or action's caption, and how many of its
    /// first bytes are in the service color.
    pub text: String,
    pub service: usize,
    pub image: Option<PreviewImage>,
}

/// Asks for the chat's own background (and its file) and sends it.
async fn load_wallpaper(sync: &mut Sync, peer: PeerKey, tx: &mpsc::UnboundedSender<Update>) {
    let menu = |sync: &Sync| describe::bot_menu(&sync.store().peer_full(peer).ok().flatten());
    let was = (peer.kind == PeerKind::User).then(|| menu(sync));
    let wallpaper = match sync.chat_wallpaper(peer).await {
        Ok(w) => w.map(chat_wallpaper),
        Err(e) => {
            error!("wallpaper: {e}");
            return;
        }
    };
    let _ = tx.send(Update::Wallpaper { peer, wallpaper });
    // The bot's menu button came or changed.
    if was.is_some_and(|was| was != menu(sync)) {
        let menu = menu(sync);
        let _ = tx.send(Update::BotMenu { peer, menu });
    }
}

fn chat_wallpaper(
    (w, file): (describe::Wallpaper, Option<Vec<u8>>),
) -> Arc<crate::wallpaper::ChatWallpaper> {
    let (pattern, picture) = if w.pattern {
        (file, None)
    } else {
        (None, file)
    };
    Arc::new(crate::wallpaper::ChatWallpaper {
        colors: w.colors,
        rotation: w.rotation,
        intensity: w.intensity,
        pattern,
        picture,
        blur: w.blur,
    })
}

/// Shows an opened chat from the cache at once (its messages, pinned bar and
/// background, as last seen), on its own connection: the data thread may be
/// busy with the network for a while (the start's sync, the previous chat's
/// requests). The data thread sends the fresh state after.
/// What the cache reader shows at once: an opened chat, an opened forum's
/// topics.
#[derive(Clone, Copy, PartialEq)]
enum CacheJob {
    Chat(PeerKey),
    Forum(PeerKey),
}

fn spawn_cache_reader(
    path: PathBuf,
    tx: mpsc::UnboundedSender<Update>,
) -> std::sync::mpsc::Sender<CacheJob> {
    let (job_tx, job_rx) = std::sync::mpsc::channel::<CacheJob>();
    std::thread::Builder::new()
        .name("cache reader".into())
        .spawn(move || {
            let mut store: Option<Storage> = None;
            while let Ok(mut job) = job_rx.recv() {
                // Only the last of quick clicks.
                while let Ok(next) = job_rx.try_recv() {
                    job = next;
                }
                if store.is_none() {
                    store = Storage::open_reader(&path).ok();
                }
                let Some(store) = &store else { continue };
                let peer = match job {
                    CacheJob::Chat(peer) => peer,
                    CacheJob::Forum(peer) => {
                        if let Some(topics) = tdr_data::cached_topics(store, peer) {
                            let ctx = Context::load(store);
                            let topics = topic_items(store, peer, &topics, &ctx);
                            let _ = tx.send(Update::Topics { peer, topics });
                        }
                        continue;
                    }
                };
                let shown = Shown::Latest(open_count(store, peer));
                if let Err(e) = send_history(store, peer, &shown, None, &tx) {
                    debug!("cached history: {e}");
                }
                if let Some(rows) = tdr_data::cached_pinned(store, peer) {
                    let list = pinned_items(store, peer, &rows);
                    let _ = tx.send(Update::Pinned { peer, list });
                }
                if let Some(w) = tdr_data::cached_wallpaper(store, peer) {
                    let _ = tx.send(Update::Wallpaper {
                        peer,
                        wallpaper: w.map(chat_wallpaper),
                    });
                }
            }
        })
        .expect("spawn cache reader");
    job_tx
}

/// How long the user may be away (no input) and still count as online
/// (`ServerConfig::offlineIdleTimeout`), and how often an online client says
/// so again (`onlineUpdatePeriod`).
const OFFLINE_IDLE: Duration = Duration::from_millis(30_000);
const ONLINE_PERIOD: Duration = Duration::from_millis(120_000);

/// The time since the last keyboard or mouse input anywhere
/// (`Core::App().lastNonIdleTime()`, `base::Platform::LastUserInputTime`).
fn idle_time() -> Duration {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::SystemInformation::GetTickCount;
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut info).as_bool() {
            return Duration::from_millis(GetTickCount().wrapping_sub(info.dwTime) as u64);
        }
    }
    Duration::ZERO
}

/// `Updates::updateOnline`'s state.
struct Online {
    window_active: bool,
    /// What the server was told last (`_lastWasOnline`), and when.
    sent: Option<bool>,
    set_at: Instant,
    /// When to look again.
    check_at: tokio::time::Instant,
}

impl Online {
    fn new() -> Self {
        Self {
            window_active: false,
            sent: None,
            set_at: Instant::now(),
            check_at: tokio::time::Instant::now(),
        }
    }

    /// Sends the status if it changed or is due again; plans the next look.
    async fn update(&mut self, sync: &mut Sync, other_offline: bool) {
        let idle = idle_time();
        let online = self.window_active && idle < OFFLINE_IDLE;
        let now = Instant::now();
        let due = self.set_at + ONLINE_PERIOD <= now;
        if self.sent != Some(online) || (online && (due || other_offline)) {
            match sync.update_status(!online).await {
                Ok(()) => {
                    self.sent = Some(online);
                    self.set_at = now;
                }
                Err(e) => error!("online: {e}"),
            }
        }
        let next = if online {
            (ONLINE_PERIOD.saturating_sub(self.set_at.elapsed())).min(OFFLINE_IDLE - idle)
        } else if self.window_active {
            // Away: back as soon as there is input (`checkIdleFinish`).
            Duration::from_millis(900)
        } else {
            ONLINE_PERIOD
        };
        self.check_at = tokio::time::Instant::now() + next.max(Duration::from_millis(100));
    }
}

/// Asks for the chat's pinned messages and sends them.
async fn load_pinned(sync: &mut Sync, peer: PeerKey, tx: &mpsc::UnboundedSender<Update>) {
    let rows = match sync.pinned_messages(peer).await {
        Ok(rows) => rows,
        Err(e) => {
            error!("pinned: {e}");
            return;
        }
    };
    let list = pinned_items(sync.store(), peer, &rows);
    let _ = tx.send(Update::Pinned { peer, list });
}

/// The bar's lines for pinned messages (oldest first).
fn pinned_items(store: &Storage, peer: PeerKey, rows: &[MessageRow]) -> Vec<PinnedItem> {
    let is_channel = store
        .peer(peer)
        .ok()
        .flatten()
        .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Channel);
    rows.iter()
        .map(|m| {
            let (media, service, info) = message_content(store, m, is_channel);
            let full = row_text(m, &info);
            // `TextUtilities::SingleLine`: the whole text, its line breaks
            // as spaces (cut by the bar's width).
            let image = tdr_data::media::of_message(&m.raw)
                .as_ref()
                .and_then(|v| preview_images(v, (peer, m.id)).into_iter().next());
            let (text, service) = in_reply_text(media.or(service).as_deref(), &full);
            PinnedItem {
                id: m.id,
                text,
                service,
                image,
            }
        })
        .collect()
}

/// A peer we may post as (`Ui::ChooseSendAsBox`'s rows).
#[derive(Debug, Clone, PartialEq)]
pub struct SendAsItem {
    pub key: PeerKey,
    pub name: String,
    pub initials: String,
    pub color: u8,
    pub photo: Option<(i64, i32)>,
    /// "personal account", "Anonymous admin", "N subscribers".
    pub status: String,
    /// Locked without Telegram Premium.
    pub premium_required: bool,
}

/// Asks whom we may post as in a group or channel (`SendAsPeers::refresh`)
/// and whom we do (`ResolveChosen`), when there is a choice.
async fn load_send_as(
    sync: &mut Sync,
    peer: PeerKey,
    full: Option<&describe::FullInfo>,
    tx: &mpsc::UnboundedSender<Update>,
) {
    let list = match sync.send_as_peers(peer).await {
        Ok(list) => list,
        Err(e) => {
            error!("send as: {e}");
            return;
        }
    };
    let store = sync.store();
    let info = store
        .peer(peer)
        .ok()
        .flatten()
        .map(|p| describe::peer_info(&p))
        .unwrap_or_default();
    // `shouldChoose`: two at least; channels only with signatures (not here).
    if list.len() < 2 || info.kind != ChatKind::Group {
        return;
    }
    let ctx = Context::load(store);
    let me = PeerKey::user(ctx.self_id);
    let items: Vec<SendAsItem> = list
        .iter()
        .map(|&(key, premium_required)| {
            let row = store.peer(key).ok().flatten();
            let pinfo = row.as_ref().map(describe::peer_info).unwrap_or_default();
            let name = peer_name(store, key);
            let author = author_of(store, key);
            SendAsItem {
                key,
                status: if key == me {
                    "personal account".into()
                } else if pinfo.kind == ChatKind::Group {
                    "Anonymous admin".into()
                } else {
                    present::count_text(
                        pinfo.members.unwrap_or(0).max(1),
                        "subscriber",
                        "subscribers",
                    )
                },
                initials: author.initials,
                color: author.color,
                photo: pinfo.photo,
                name,
                premium_required,
            }
        })
        .collect();
    let fallback = if info.anonymous { peer } else { me };
    let wanted = full.and_then(|f| f.default_send_as).unwrap_or(fallback);
    let chosen = if items.iter().any(|i| i.key == wanted) {
        wanted
    } else {
        items[0].key
    };
    sync.set_send_as(peer, Some(chosen));
    let _ = tx.send(Update::SendAs {
        peer,
        list: items,
        chosen,
    });
}

/// A call in the history (`HistoryView::Call`).
#[derive(Debug, Clone, PartialEq)]
pub struct CallLine {
    pub title: String,
    /// The time, and the duration of a call that took place
    /// (`lng_call_duration_info`).
    pub status: String,
    pub missed: bool,
    pub video: bool,
}

fn call_line(service: &describe::Service, out: bool, date: i32) -> Option<CallLine> {
    let time = present::message_time(date);
    // `MediaCall::Text` with `conference`: an invitation until it is answered.
    if let describe::Service::Conference {
        missed,
        active,
        duration,
    } = service
    {
        let took = duration.filter(|d| *d > 0);
        let missed = &(*missed && took.is_none());
        let title = match (out, missed) {
            (true, true) => "Declined group call",
            (false, true) => "Missed group call",
            (true, false) if took.is_some() => "Outgoing group call",
            (false, false) if took.is_some() => "Incoming group call",
            _ if *active => "Ongoing group call",
            _ => "Group call invitation",
        };
        return Some(CallLine {
            title: title.into(),
            status: match took {
                Some(d) => format!("{time}, {}", present::duration_words(d)),
                None => time,
            },
            missed: *missed,
            video: false,
        });
    }
    let describe::Service::Call {
        video,
        missed,
        duration,
    } = service
    else {
        return None;
    };
    Some(CallLine {
        title: present::call_title(*video, *missed, out).to_string(),
        status: match duration.filter(|d| *d > 0 && !*missed) {
            Some(d) => format!("{time}, {}", present::duration_words(d)),
            None => time,
        },
        missed: *missed,
        video: *video,
    })
}

/// The "Forwarded from" line (`HistoryMessageForwarded::text`).
#[derive(Debug, Clone, PartialEq)]
pub struct ForwardLine {
    /// A click on the name opens the channel at the post
    /// (`JumpToMessageClickHandler` for `IsForwardedFromChannel`).
    pub link: Option<(PeerKey, Option<i32>)>,
    pub name: String,
    /// The original sender (hidden senders have no userpic there).
    pub author: Option<Author>,
    /// It is a story.
    pub story: bool,
}

impl ForwardLine {
    /// Where a click on it goes: the post, else the sender.
    pub fn opens(&self) -> Option<(PeerKey, Option<i32>)> {
        self.link
            .or_else(|| Some((self.author.as_ref()?.key?, None)))
    }
}

/// Who wrote a message: for the userpic next to it and for grouping.
#[derive(Debug, Clone, PartialEq)]
pub struct Author {
    pub key: Option<PeerKey>,
    pub initials: String,
    pub color: u8,
    pub photo: Option<(i64, i32)>,
    /// A verification icon by an organization (`FromNameVerification`).
    pub verification: Option<i64>,
    /// After the name in a bubble (`_fromNameStatus`): a Premium user's star or
    /// emoji status, a channel's emoji status.
    pub badge: PeerBadge,
}

/// tdesktop's peer color for an id (`Data::DecideColorIndex`: `id % 7`).
pub fn color_index(id: i64) -> u8 {
    (id.rem_euclid(7)) as u8
}

fn initials(name: &str) -> String {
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
struct Context {
    self_id: i64,
    now: i64,
    mute_users: i64,
    mute_chats: i64,
    mute_broadcasts: i64,
}

impl Context {
    fn load(store: &Storage) -> Self {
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

fn peer_name(store: &Storage, key: PeerKey) -> String {
    store
        .peer(key)
        .ok()
        .flatten()
        .map_or_else(|| "…".into(), |p| p.name)
}

/// First name for "Name: text" in the chat list (`PeerData::shortName`).
fn short_name(store: &Storage, key: PeerKey, self_id: i64) -> String {
    if key == PeerKey::user(self_id) {
        return "You".into();
    }
    match store.peer(key).ok().flatten() {
        Some(row) => describe::peer_info(&row)
            .first_name
            .filter(|n| !n.is_empty())
            .unwrap_or(row.name),
        None => "…".into(),
    }
}

/// Whose name stands in a service text: marks around it while the text is made.
const NAME_OPEN: char = '\u{F0001}';
const NAME_MID: char = '\u{F0002}';
const NAME_CLOSE: char = '\u{F0003}';

fn marked_name(store: &Storage, key: PeerKey) -> String {
    marked(key, &peer_name(store, key))
}

fn marked(key: PeerKey, name: &str) -> String {
    let kind = match key.kind {
        PeerKind::User => 'u',
        PeerKind::Chat => 'g',
        PeerKind::Channel => 'c',
    };
    format!("{NAME_OPEN}{kind}{}{NAME_MID}{name}{NAME_CLOSE}", key.id)
}

/// A service text without the marks, and where the names are in it.
pub fn split_names(text: &str) -> (String, Vec<(std::ops::Range<usize>, PeerKey)>) {
    let mut out = String::with_capacity(text.len());
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(NAME_OPEN) {
        out.push_str(&rest[..at]);
        let after = &rest[at + NAME_OPEN.len_utf8()..];
        let parts = after.split_once(NAME_MID).and_then(|(who, tail)| {
            let (name, tail) = tail.split_once(NAME_CLOSE)?;
            let id: i64 = who.get(1..)?.parse().ok()?;
            let key = match who.as_bytes().first()? {
                b'u' => PeerKey::user(id),
                b'g' => PeerKey::chat(id),
                _ => PeerKey::channel(id),
            };
            Some((key, name, tail))
        });
        let Some((key, name, tail)) = parts else {
            rest = after;
            continue;
        };
        names.push((out.len()..out.len() + name.len(), key));
        out.push_str(name);
        rest = tail;
    }
    out.push_str(rest);
    (out, names)
}

/// Media caption and service text of a message.
fn message_content(
    store: &Storage,
    m: &MessageRow,
    is_channel: bool,
) -> (Option<String>, Option<String>, describe::MessageInfo) {
    let (media, service, info) = marked_content(store, m, is_channel);
    (media, service.map(|s| split_names(&s).0), info)
}

/// [`message_content`] with the names in a service text marked ([`split_names`]).
fn marked_content(
    store: &Storage,
    m: &MessageRow,
    is_channel: bool,
) -> (Option<String>, Option<String>, describe::MessageInfo) {
    let info = describe::message_info(m);
    let service = info.service.as_ref().map(|s| {
        let from_id = m.from.map(|f| f.id);
        let from = marked_name(store, m.from.unwrap_or(m.peer));
        if *s == describe::Service::PinMessage {
            // `preparePinnedText`: the message's media or "text" once it is
            // here, "Loading..." while asked for, a deleted one otherwise.
            let what = match info.reply.as_ref().and_then(|r| r.msg_id) {
                Some(id) => pinned_what(store, m.peer, id),
                None => Pinned::Deleted,
            };
            return match what {
                Pinned::Media(media) => format!("{from} pinned {media}"),
                Pinned::Text(text) => format!("{from} pinned \"{text}\""),
                Pinned::Loading => format!("{from} pinned Loading..."),
                Pinned::Deleted => format!("{from} pinned a deleted message"),
            };
        }
        if let Some((text, _)) = community::service(store, m, s, is_channel) {
            return text;
        }
        if let Some((text, _)) = gift_message::service(store, m, s) {
            return text;
        }
        if *s == describe::Service::StoryMention {
            return service_message::story_mention(store, m).0;
        }
        if let describe::Service::Action(action) = s {
            return service_message::text(store, m, action, info.reply.as_ref(), is_channel);
        }
        present::service_text(s, &from, from_id, m.out, is_channel, |id| {
            marked_name(store, PeerKey::user(id))
        })
    });
    let media = info.media.as_ref().map(present::media_label);
    (media, service, info)
}

/// `HistoryItem::inReplyText` on one line: the text, or its media's name before
/// it ("Photo, caption"), and how many bytes are the name, drawn in the
/// service color (`WithCaptionNotificationText`).
pub fn in_reply_text(media: Option<&str>, text: &str) -> (String, usize) {
    let text = without_objects(text);
    let text = text.replace(['\n', '\r'], " ").trim().to_string();
    match media.filter(|m| !m.is_empty()) {
        None => (text, 0),
        Some(media) if text.is_empty() => (media.to_string(), media.len()),
        Some(media) => (format!("{media}, {text}"), media.len()),
    }
}

/// What a pin service message names (`HistoryService::preparePinnedText`).
enum Pinned {
    /// `Media::pinnedTextSubstring`: "a photo", "«question»".
    Media(String),
    /// The text cut at `kPinnedMessageTextLimit`.
    Text(String),
    /// Not here yet: asked for like a reply's message.
    Loading,
    Deleted,
}

fn pinned_what(store: &Storage, peer: PeerKey, id: i32) -> Pinned {
    let Some(row) = store.message(peer, id).ok().flatten() else {
        let key = (peer, id);
        if DELETED_REPLIES.lock().unwrap().contains(&key) {
            return Pinned::Deleted;
        }
        if ASKED_REPLIES.lock().unwrap().insert(key) {
            PENDING_REPLIES.lock().unwrap().push(key);
        }
        return Pinned::Loading;
    };
    let info = describe::message_info(&row);
    use describe::Media as M;
    let media = match info.media.as_ref() {
        Some(M::Photo) => Some("a photo".to_string()),
        Some(M::Video) => Some("a video".into()),
        Some(M::Gif) => Some("a GIF".into()),
        Some(M::VoiceMessage) => Some("a voice message".into()),
        Some(M::VideoMessage) => Some("a video message".into()),
        Some(M::Audio(_)) => Some("an audio file".into()),
        Some(M::Sticker(e)) if !e.is_empty() => Some(format!("a {e} sticker")),
        Some(M::Sticker(_)) => Some("a sticker".into()),
        Some(M::File(_)) => Some("a file".into()),
        Some(M::Contact) => Some("a contact information".into()),
        Some(M::Location | M::LiveLocation | M::Venue(_)) => Some("a location mark".into()),
        Some(M::Game(g)) => Some(format!("the game «{g}»")),
        Some(M::Story) => Some("a story".into()),
        Some(M::Poll(q) | M::Invoice(q) | M::Dice(q)) => Some(format!("«{q}»")),
        _ => None,
    };
    if let Some(media) = media {
        return Pinned::Media(media);
    }
    // Up to 16 characters, cut only when more than 5 would go.
    const LIMIT: usize = 16;
    let text = row_text(&row, &info);
    let count = text.chars().count();
    if count > LIMIT + 5 {
        Pinned::Text(format!("{}…", text.chars().take(LIMIT).collect::<String>()))
    } else {
        Pinned::Text(text)
    }
}

/// What a transcription has so far.
#[derive(Debug, Clone, PartialEq)]
pub enum TranscriptState {
    /// The text so far, more to come (`Transcribes::Entry::pending`).
    Partial(String),
    Done(String),
    Failed(String),
    /// A local one was stopped (another took its place, or the button).
    Stopped,
    /// No local model may be used: the Transcription box opens.
    Unavailable,
}

/// Server transcriptions waiting for `updateTranscribedAudio`: by id.
static SERVER_TRANSCRIPTS: std::sync::LazyLock<std::sync::Mutex<HashMap<i64, (PeerKey, i32)>>> =
    std::sync::LazyLock::new(Default::default);

/// The voice message's file, from the cached message.
fn voice_file(store: &Storage, peer: PeerKey, msg_id: i32) -> Option<tdr_data::media::FileLoc> {
    let row = store.message(peer, msg_id).ok().flatten()?;
    match tdr_data::media::of_message(&row.raw)? {
        tdr_data::media::MediaView::Document { doc, .. } => Some(doc.file()),
        _ => None,
    }
}

/// Who makes a transcription, as its cache knows it: the server, or this
/// computer.
fn transcript_variant(local: bool) -> String {
    if local { "local:2" } else { "server" }.into()
}

/// The seconds of a `FLOOD_WAIT_X` error.
fn flood_seconds(e: &tdr_data::Error) -> Option<i64> {
    let s = e.to_string();
    let at = s.find("FLOOD_WAIT_")? + "FLOOD_WAIT_".len();
    let digits: String = s[at..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Our account has Telegram Premium.
fn self_premium(store: &Storage) -> bool {
    store
        .meta_i64("self_id")
        .ok()
        .flatten()
        .and_then(|id| store.peer(PeerKey::user(id)).ok().flatten())
        .is_some_and(|p| describe::peer_info(&p).premium)
}

/// `lng_audio_transcribe_trials_over`: the text, its bold date and its link
/// ("Telegram Premium").
pub fn trials_over_text(until: i64) -> (String, std::ops::Range<usize>, &'static str) {
    const LINK: &str = "Telegram Premium";
    let date = trials_date(until);
    let head = "You have used all your free transcriptions this week. Wait until ";
    let text = format!("{head}{date} to use it again or subscribe to {LINK} now.");
    (text, head.len()..head.len() + date.len(), LINK)
}

/// `{date}` of the trial texts: "Dec 8 at 05:05".
pub fn trials_date(until: i64) -> String {
    use chrono::TimeZone;
    match Local.timestamp_opt(until, 0).single() {
        Some(t) => t.format("%b %-d at %H:%M").to_string(),
        None => "next week".into(),
    }
}

/// tdesktop's texts for a failed server transcription
/// (`lng_audio_transcribe_long`, `lng_attach_failed`).
fn transcribe_error(e: &tdr_data::Error) -> String {
    if e.to_string().contains("MSG_VOICE_TOO_LONG") {
        "This voice message is too long.".into()
    } else {
        "Failed".into()
    }
}

/// A message we send, shown at once (`HistoryItem` with a local id and
/// `Flag::Sending`) until the server's copy replaces it.
/// A text with the API's entities (UTF-16) as shown text with its spans.
pub fn out_text(text: &str, entities: &[tdr_data::OutEntity]) -> (String, Vec<TextEntity>) {
    message_text(text, &describe_entities(entities))
}

fn describe_entities(entities: &[tdr_data::OutEntity]) -> Vec<describe::Entity> {
    use describe::EntityKind as E;
    use tdr_data::OutKind as O;
    entities
        .iter()
        .map(|e| describe::Entity {
            offset: e.offset,
            length: e.length,
            kind: match &e.kind {
                O::Bold => E::Bold,
                O::Italic => E::Italic,
                O::Underline => E::Underline,
                O::Strike => E::Strike,
                O::Code => E::Code,
                O::Pre(language) => E::Pre {
                    language: language.clone(),
                },
                O::Blockquote => E::Blockquote { collapsed: false },
                O::Spoiler => E::Spoiler,
                O::TextUrl(url) => E::TextUrl(url.clone()),
                O::CustomEmoji(id) => E::CustomEmoji(*id),
            },
        })
        .collect()
}

pub fn local_echo(
    id: i32,
    text: &str,
    entities: &[tdr_data::OutEntity],
    author: Author,
    reply: Option<ReplyLine>,
) -> MessageItem {
    let entities = describe_entities(entities);
    let date = Local::now().timestamp() as i32;
    let (text, entities) = message_text(text, &entities);
    MessageItem {
        id,
        out: true,
        text,
        media: None,
        service_names: Vec::new(),
        service: None,
        edited: false,
        sending: true,
        read: Some(false),
        time: present::message_time(date),
        date,
        sender: None,
        author,
        forwarded: None,
        original: None,
        invert_media: false,
        views_text: None,
        via: None,
        badge: None,
        media_unread: false,
        community: None,
        gift: None,
        card: None,
        call: None,
        pinned: false,
        markup: None,
        entities,
        forward_date: None,
        edit_date: None,
        perms: MessagePerms::default(),
        post: None,
        reply,
        thread_root: None,
        media_view: None,
        grouped_id: None,
        reactions: None,
    }
}

/// `Media::allowsEditCaption` (a text may have a link preview).
fn editable_media(media: Option<&tdr_data::media::MediaView>) -> bool {
    use tdr_data::media::{DocKind, MediaView};
    match media {
        None | Some(MediaView::WebPage(_) | MediaView::Photo { .. }) => true,
        Some(MediaView::Document { doc, .. }) => {
            !matches!(doc.kind, DocKind::Sticker | DocKind::Round)
        }
        _ => false,
    }
}

/// Text of a message row: older cache rows stored placeholders for media and service
/// messages.
/// The text a message shows and its entities as byte ranges. A formatted date with
/// a format replaces its text (`BlockParser`'s replaced entities).
fn message_text(text: &str, entities: &[describe::Entity]) -> (String, Vec<TextEntity>) {
    use describe::EntityKind as E;
    let now = Local::now().timestamp() as i32;
    let mut ranged: Vec<(std::ops::Range<usize>, &E)> = entities
        .iter()
        .filter_map(|e| Some((e.byte_range(text)?, &e.kind)))
        .collect();
    ranged.sort_by_key(|(r, _)| r.start);
    // Replacements: (original range, new text), not overlapping.
    let mut replaced: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for (r, kind) in &ranged {
        if let E::FormattedDate { date, flags } = kind
            && flags.any()
            && replaced.last().is_none_or(|(last, _)| last.end <= r.start)
        {
            replaced.push((r.clone(), present::formatted_date(*date, *flags, now)));
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (r, shown) in &replaced {
        out.push_str(&text[at..r.start]);
        out.push_str(shown);
        at = r.end;
    }
    out.push_str(&text[at..]);
    // An offset in `text` as an offset in `out`: inside a replaced range it moves to
    // that range's start (or end).
    let map = |i: usize| -> usize {
        let mut shift: isize = 0;
        for (r, shown) in &replaced {
            if i >= r.end {
                shift += shown.len() as isize - r.len() as isize;
            } else if i > r.start {
                return (r.start as isize + shift) as usize;
            }
        }
        (i as isize + shift) as usize
    };
    let mut converted: Vec<TextEntity> = ranged
        .iter()
        .map(|(r, kind)| {
            let kind = match kind {
                E::Bold => TextKind::Bold,
                E::Italic => TextKind::Italic,
                E::Underline => TextKind::Underline,
                E::Strike => TextKind::Strike,
                E::Spoiler => TextKind::Spoiler,
                E::Code => TextKind::Code,
                E::Pre { language } => TextKind::Pre(language.clone()),
                E::Blockquote { collapsed } => TextKind::Blockquote {
                    collapsed: *collapsed,
                },
                E::Url => TextKind::Url(text[r.clone()].to_string()),
                E::TextUrl(url) => TextKind::Url(url.clone()),
                E::Email => TextKind::Email,
                E::Mention => TextKind::Mention,
                E::MentionName(id) => TextKind::MentionName(*id),
                E::Hashtag => TextKind::Hashtag,
                E::Cashtag => TextKind::Cashtag,
                E::BotCommand => TextKind::BotCommand,
                E::Phone => TextKind::Phone,
                E::BankCard => TextKind::BankCard,
                E::CustomEmoji(id) => TextKind::CustomEmoji(*id),
                E::Block(block) => TextKind::Block(block.clone()),
                E::Frame(frame) => TextKind::Frame(frame.clone()),
                E::Marked => TextKind::Marked,
                E::Math(tex) => TextKind::Math(tex.clone()),
                E::Button { button, link } => TextKind::Button {
                    button: button.clone(),
                    link: *link,
                },
                E::FormattedDate { date, .. } => TextKind::Date(*date),
            };
            TextEntity {
                range: map(r.start)..map(r.end).max(map(r.start)),
                kind,
            }
        })
        .collect();
    add_syntax(&out, &mut converted);
    (out, converted)
}

/// Code blocks with a language get their syntax colors.
fn add_syntax(out: &str, converted: &mut Vec<TextEntity>) {
    let blocks: Vec<(std::ops::Range<usize>, String)> = converted
        .iter()
        .filter_map(|e| match &e.kind {
            TextKind::Pre(language) if !language.is_empty() => {
                Some((e.range.clone(), language.clone()))
            }
            _ => None,
        })
        .collect();
    for (range, language) in blocks {
        if let Some(code) = out.get(range.clone()) {
            for (r, color) in syntax_colors(code, &language) {
                converted.push(TextEntity {
                    range: range.start + r.start..range.start + r.end,
                    kind: TextKind::Syntax(color),
                });
            }
        }
    }
}

/// tdesktop's syntax highlighting (libprisma), remembered: histories are sent
/// again on every change, the code stays the same. The highlighter (its
/// grammars and the patterns compiled so far: ~20 MB for 25 languages) is let
/// go after a minute unused and loaded again for new code (milliseconds).
fn syntax_colors(code: &str, language: &str) -> Vec<(std::ops::Range<usize>, u8)> {
    use std::sync::{LazyLock, Mutex};
    type Cache = HashMap<(String, String), Vec<(std::ops::Range<usize>, u8)>>;
    static HIGHLIGHTER: Mutex<Option<(tdr_prism::Highlighter, Instant)>> = Mutex::new(None);
    static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);
    static RELEASER: std::sync::Once = std::sync::Once::new();
    const KEEP: Duration = Duration::from_secs(60);
    let key = (language.to_string(), code.to_string());
    if let Some(runs) = CACHE.lock().unwrap().get(&key) {
        return runs.clone();
    }
    RELEASER.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("syntax-release".into())
            .spawn(|| {
                loop {
                    std::thread::sleep(KEEP / 2);
                    let mut h = HIGHLIGHTER.lock().unwrap();
                    if h.as_ref().is_some_and(|(_, used)| used.elapsed() > KEEP) {
                        *h = None;
                    }
                }
            });
    });
    let runs = {
        let mut h = HIGHLIGHTER.lock().unwrap();
        let (highlighter, used) = h.get_or_insert_with(|| {
            (
                tdr_prism::Highlighter::load(include_bytes!(
                    "../../../assets/libprisma/grammars.dat"
                )),
                Instant::now(),
            )
        });
        *used = Instant::now();
        highlighter.highlight(code, language)
    };
    let mut cache = CACHE.lock().unwrap();
    if cache.len() > 500 {
        cache.clear();
    }
    cache.insert(key, runs.clone());
    runs
}

/// An article's text without the characters its pictures and buttons stand in
/// (one-line previews).
pub fn without_objects(text: &str) -> String {
    let object = tdr_data::rich::OBJECT;
    text.replace(&format!("{object}\n"), "").replace(object, "")
}

/// `kMinLoginCode`: codes of "Telegram" are hidden from five characters on.
const LOGIN_CODE_MIN: usize = 5;

/// A message's text: the stored one, or a rich message's flattened text.
fn row_text(m: &MessageRow, info: &describe::MessageInfo) -> String {
    if let Some(rich) = &info.rich_text {
        return rich.clone();
    }
    match m.text.as_str() {
        "[media]" | "[service message]" => String::new(),
        t => t.to_string(),
    }
}

fn dialog_item(store: &Storage, d: &DialogView, ctx: &Context) -> DialogItem {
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
const SHOW_TOPICS: usize = 8;

fn row_extra(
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

fn author_of(store: &Storage, key: PeerKey) -> Author {
    let row = store.peer(key).ok().flatten();
    let name = row.as_ref().map_or_else(String::new, |p| p.name.clone());
    let info = row.as_ref().map(describe::peer_info).unwrap_or_default();
    Author {
        key: Some(key),
        initials: initials_of(&name, &info),
        color: info.color.unwrap_or_else(|| color_index(key.id)),
        photo: info.photo,
        verification: info.bot_verification,
        badge: match info.emoji_status {
            Some(id) => PeerBadge::Status {
                id,
                verified: false,
            },
            None if info.premium => PeerBadge::Premium,
            None => PeerBadge::None,
        },
    }
}

pub(crate) fn message_items(
    store: &Storage,
    peer: PeerKey,
    messages: &[MessageRow],
) -> Vec<MessageItem> {
    let ctx = Context::load(store);
    let peer_kind = match peer.kind {
        PeerKind::Chat => ChatKind::Group,
        _ => store
            .peer(peer)
            .ok()
            .flatten()
            .map(|p| describe::peer_info(&p).kind)
            .unwrap_or_default(),
    };
    let is_group = peer_kind == ChatKind::Group;
    let is_channel = peer_kind == ChatKind::Channel;
    let is_saved = peer == PeerKey::user(ctx.self_id);
    let is_replies = peer == PeerKey::user(REPLIES_ID);
    let read_outbox = store
        .read_marks(peer)
        .ok()
        .flatten()
        .map_or(0, |(_, _, outbox)| outbox);
    let mut authors: std::collections::HashMap<PeerKey, Author> = Default::default();
    // Oldest first for display.
    messages
        .iter()
        .rev()
        .map(|m| {
            let (media, service, info) = marked_content(store, m, is_channel);
            let (service, service_names) = match service.map(|s| split_names(&s)) {
                Some((text, names)) => (Some(text), names),
                None => (None, Vec::new()),
            };
            let community = (info.service.as_ref())
                .and_then(|s| community::service(store, m, s, is_channel))
                .and_then(|(_, card)| card);
            let gift = (info.service.as_ref())
                .and_then(|s| gift_message::service(store, m, s))
                .and_then(|(_, card)| card);
            let of_media = tdr_data::media::of_message(&m.raw);
            let of_service = match &info.service {
                Some(describe::Service::StoryMention) => {
                    Some(service_message::story_mention(store, m).1)
                }
                Some(s) => service_message::card(store, m, s),
                None => None,
            };
            let card = (of_service.map(card::MessageCard::Parts))
                .or_else(|| card::of_media(store, of_media.as_ref()?));
            let story = match &of_media {
                Some(tdr_data::media::MediaView::Story {
                    peer,
                    id,
                    media,
                    gone,
                }) if info.service.is_none() => {
                    Some((*peer, story_media((*peer, *id), media.as_deref(), *gone)))
                }
                _ => None,
            };
            if gift.is_some() {
                let docs = tdr_data::gift_message::documents(m);
                docs.iter().for_each(know_document);
            }
            let fwd = info.forward.as_ref();
            let me = PeerKey::user(ctx.self_id);
            // `Message::hasOutLayout`: in Saved Messages everything is drawn as
            // outgoing except forwards from others; posts never are.
            let post = info.post && service.is_none();
            let out = if is_saved {
                fwd.is_none_or(|f| f.outgoing_in_saved(me))
            } else {
                m.out && !post
            };
            // `HistoryItem::displayFrom`: Saved Messages show forwards under their
            // original sender (or whom they were saved from).
            let saved_from = fwd.filter(|_| (is_saved && !out) || is_replies).map(|f| {
                if f.forward_of_forward && !is_replies {
                    (f.saved_from, f.saved_from_name.clone())
                } else {
                    (f.from, f.from_name.clone())
                }
            });
            let (author, sender) = match &saved_from {
                Some((Some(key), _)) => {
                    let author = authors
                        .entry(*key)
                        .or_insert_with(|| author_of(store, *key))
                        .clone();
                    let name = peer_name(store, *key);
                    let color = author.color;
                    (author, Some((name, color)))
                }
                Some((None, name)) => {
                    let name = name.clone().unwrap_or_default();
                    let author = hidden_author(&name);
                    let color = author.color;
                    (author, Some((name, color)))
                }
                // `hasFromName` without `hasFromPhoto`: the channel's name on every
                // post (posts are never attached), its color.
                None if post => {
                    let author = authors
                        .entry(peer)
                        .or_insert_with(|| author_of(store, peer))
                        .clone();
                    let color = author.color;
                    (author, Some((peer_name(store, peer), color)))
                }
                None => {
                    // Sent as the group or a channel (`SendAsPeers`): ours, under
                    // that name (`displayFrom` is not us).
                    let sent_as = (m.out && is_group)
                        .then(|| m.from.unwrap_or(peer))
                        .filter(|k| *k != me);
                    let key = match sent_as {
                        Some(k) => k,
                        None if m.out => me,
                        None => m.from.unwrap_or(peer),
                    };
                    let author = authors
                        .entry(key)
                        .or_insert_with(|| author_of(store, key))
                        .clone();
                    let sender = if let Some(k) = sent_as {
                        Some((peer_name(store, k), author.color))
                    } else {
                        (is_group && !m.out)
                            .then(|| m.from.map(|from| (peer_name(store, from), author.color)))
                            .flatten()
                    };
                    (author, sender)
                }
            };
            // `displayForwardedFrom`: in Saved Messages only when it was saved from
            // someone else than its original sender; never on a channel's post
            // copied to its discussion group (`discussionPostOriginalSender`).
            let discussion_post = is_group
                && fwd.is_some_and(|f| {
                    f.from
                        .is_some_and(|k| k.kind == tdr_data::tdr_storage::PeerKind::Channel)
                        && f.original.is_some_and(|(k, _)| Some(k) == f.from)
                });
            let forwarded = fwd
                .filter(|_| !discussion_post && !is_replies)
                .filter(|f| {
                    !is_saved
                        || (f.forward_of_forward
                            && (f.saved_from_name.is_some() || f.saved_from != f.from))
                })
                .map(|f| {
                    let name = f
                        .from
                        .map(|k| peer_name(store, k))
                        .or_else(|| f.from_name.clone())
                        .unwrap_or_default();
                    ForwardLine {
                        link: f
                            .from
                            .filter(|k| k.kind == PeerKind::Channel)
                            .map(|k| (k, f.channel_post)),
                        // `lng_forwarded_signed`: "Channel (Author)".
                        name: match &f.post_author {
                            Some(a) => format!("{name} ({a})"),
                            None => name,
                        },
                        author: f.from.map(|k| {
                            authors
                                .entry(k)
                                .or_insert_with(|| author_of(store, k))
                                .clone()
                        }),
                        story: false,
                    }
                });
            // Calls are bubbles with their own media, not service lines.
            let call_item = info
                .service
                .as_ref()
                .and_then(|s| call_line(s, out, m.date));
            let call = call_item.is_some();
            let article = (info.rich_text.as_ref())
                .and_then(|_| tdr_data::rich::article_of(&m.raw))
                .filter(|flat| !flat.text.is_empty());
            let is_article = article.is_some();
            let (text, entities) = if call {
                (String::new(), Vec::new())
            } else if let Some(flat) = article {
                message_text(&flat.text, &flat.entities)
            } else if matches!(story, Some((_, StoryMedia::Gone))) {
                ("This story has expired.".into(), Vec::new())
            } else {
                message_text(&row_text(m, &info), &info.entities)
            };
            MessageItem {
                id: m.id,
                out,
                date: m.date,
                text,
                entities,
                forward_date: info.forward.as_ref().map(|f| f.date),
                edit_date: info.edit_date,
                perms: MessagePerms {
                    noforwards: info.noforwards,
                    mine: m.out,
                    editable: info.forward.is_none()
                        && info.via_bot.is_none()
                        && info.rich_text.is_none()
                        && info.service.is_none()
                        && editable_media(tdr_data::media::of_message(&m.raw).as_ref()),
                    no_reactions: info.service.is_some() && !info.reactions_possible,
                },
                post: post.then(|| Post {
                    views: info.views.map(present::count_short),
                    signature: info.post_author.clone(),
                    comments: info.comments.map(present::comments_text),
                    repliers: info
                        .recent_repliers
                        .iter()
                        .take(3)
                        .map(|&k| {
                            authors
                                .entry(k)
                                .or_insert_with(|| author_of(store, k))
                                .clone()
                        })
                        .collect(),
                    discussion: info.comments_channel.map(PeerKey::channel),
                    comments_small: info.comments.filter(|&n| n > 0).map(present::count_short),
                }),
                reply: info
                    .reply
                    .as_ref()
                    .and_then(|r| reply_line(store, peer, r, &ctx)),
                thread_root: info.reply.as_ref().and_then(|r| r.top_id.or(r.msg_id)),
                reactions: reaction_buttons(
                    info.reactions.as_ref(),
                    (peer.kind == PeerKind::User && !is_saved).then_some(peer),
                    PeerKey::user(ctx.self_id),
                    &mut |k| {
                        authors
                            .entry(k)
                            .or_insert_with(|| author_of(store, k))
                            .clone()
                    },
                ),
                media: media.filter(|_| !is_article),
                // An article has its pictures in its text.
                media_view: match story.as_ref() {
                    Some((_, StoryMedia::Known(media))) => Some((**media).clone()),
                    Some(_) => None,
                    None => of_media,
                }
                .filter(|_| !is_article)
                .map(|v| {
                    let v = polls::seen(v, &m.raw, (peer, m.id), ctx.self_id);
                    // Stickers (and a set link's) are downloaded like custom
                    // emoji.
                    let know = |raw: &tdr_data::tdr_tl::enums::Document| {
                        know_document(raw);
                        if let tdr_data::tdr_tl::enums::Document::Document(d) = raw {
                            KNOWN_ORIGINS.lock().unwrap().insert(d.id, (peer, m.id));
                        }
                    };
                    match &v {
                        tdr_data::media::MediaView::Document { doc, .. } => {
                            if let Some(raw) = &doc.raw {
                                know(raw);
                            }
                        }
                        tdr_data::media::MediaView::WebPage(w) => {
                            for raw in w.set_stickers.iter().chain(&w.gift_docs) {
                                know(raw);
                            }
                        }
                        _ => {}
                    }
                    Arc::new(v)
                }),
                grouped_id: info.grouped_id,
                service_names,
                service: service.filter(|_| !call),
                edited: info.edited,
                // Saved Messages are never unread: their outgoing ones show ✓✓.
                sending: false,
                read: if is_saved {
                    out.then_some(true)
                } else {
                    (m.out && !is_channel).then_some(m.id <= read_outbox)
                },
                time: match fwd {
                    // `FillDates`: a forward tells when it was sent there.
                    Some(f) if f.original.is_some() && f.saved_date.is_some() => {
                        present::date_and_time(f.saved_date.unwrap_or(f.date))
                    }
                    Some(f) if is_saved && f.date > 0 => present::date_and_time(f.date),
                    _ => present::message_time(m.date),
                },
                sender,
                author,
                forwarded: match &story {
                    Some((of, _)) => {
                        let author = author_of(store, *of);
                        Some(ForwardLine {
                            link: None,
                            name: peer_name(store, *of),
                            author: Some(author),
                            story: true,
                        })
                    }
                    None => forwarded,
                },
                original: fwd.and_then(|f| f.original),
                invert_media: info.invert_media,
                media_unread: info.media_unread,
                community,
                gift,
                card: card.map(Arc::new),
                call: call_item,
                pinned: info.pinned,
                markup: info.markup.clone().map(Arc::new),
                // Forwards of channel posts carry their views too.
                views_text: info.views.filter(|_| !post).map(present::count_short),
                via: info.via_bot.and_then(|id| {
                    store
                        .peer(PeerKey::user(id))
                        .ok()
                        .flatten()
                        .and_then(|row| describe::username(&row))
                        .map(|name| format!("@{name}"))
                }),
                badge: if out || post {
                    None
                } else if discussion_post {
                    Some(Badge {
                        text: "channel".into(),
                        role: BadgeRole::User,
                        channel: true,
                    })
                } else if is_group {
                    let admins = GROUP_ADMINS.lock().unwrap();
                    let admin = m
                        .from
                        .filter(|k| k.kind == PeerKind::User)
                        .and_then(|k| admins.get(&peer)?.get(&k.id).cloned());
                    match admin {
                        Some((creator, rank)) => Some(Badge {
                            text: rank.filter(|r| !r.is_empty()).unwrap_or_else(|| {
                                if creator { "owner" } else { "admin" }.to_string()
                            }),
                            role: if creator {
                                BadgeRole::Creator
                            } else {
                                BadgeRole::Admin
                            },
                            channel: false,
                        }),
                        // An anonymous admin signs with their title.
                        None if m.from == Some(peer) => {
                            info.post_author.clone().map(|text| Badge {
                                text,
                                role: BadgeRole::User,
                                channel: false,
                            })
                        }
                        None => info
                            .from_rank
                            .clone()
                            .filter(|r| !r.is_empty())
                            .map(|text| Badge {
                                text,
                                role: BadgeRole::User,
                                channel: false,
                            }),
                    }
                } else {
                    None
                },
            }
        })
        .collect()
}

/// The demo archive's row, as `archive_info` makes it.
fn demo_archive_row(archived: &[DialogItem], in_menu: bool) -> ArchiveInfo {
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

/// Replied messages not in the cache yet, asked for once
/// (`ApiWrap::requestMessageData`); those the server does not have are deleted.
static PENDING_REPLIES: std::sync::Mutex<Vec<(PeerKey, i32)>> = std::sync::Mutex::new(Vec::new());
static ASKED_REPLIES: std::sync::LazyLock<std::sync::Mutex<HashSet<(PeerKey, i32)>>> =
    std::sync::LazyLock::new(Default::default);
static DELETED_REPLIES: std::sync::LazyLock<std::sync::Mutex<HashSet<(PeerKey, i32)>>> =
    std::sync::LazyLock::new(Default::default);

/// The replied message's line (`Reply::update`): its sender and first line from
/// the cache; "Loading..." while it is asked for, "Deleted message" if it is gone.
fn reply_line(
    store: &Storage,
    chat: PeerKey,
    reply: &describe::ReplyTo,
    ctx: &Context,
) -> Option<ReplyLine> {
    let msg_id = reply.msg_id?;
    let peer = reply.peer.unwrap_or(chat);
    let quote = reply.quote.clone();
    let Some(row) = store.message(peer, msg_id).ok().flatten() else {
        // A reply to a chat we can't see: the sender only (`reply_from`).
        if let Some(name) = reply
            .from_name
            .clone()
            .or_else(|| reply.from.map(|k| peer_name(store, k)))
        {
            return Some(ReplyLine {
                peer,
                msg_id,
                color: reply.from.map(|k| author_of(store, k).color),
                name,
                text: quote.clone().unwrap_or_default(),
                quote: quote.is_some(),
                image: None,
                type_icon: None,
                accent: 0,
                custom: Vec::new(),
                missing: false,
                multiline: true,
                peer_icon: reply.from.map(|k| reply_peer_icon(store, k)),
                group: None,
            });
        }
        let key = (peer, msg_id);
        let deleted = DELETED_REPLIES.lock().unwrap().contains(&key);
        if !deleted && ASKED_REPLIES.lock().unwrap().insert(key) {
            PENDING_REPLIES.lock().unwrap().push(key);
        }
        return Some(ReplyLine {
            peer,
            msg_id,
            name: if deleted {
                "Deleted message".into()
            } else {
                "Loading...".into()
            },
            color: None,
            text: String::new(),
            quote: false,
            image: None,
            type_icon: None,
            accent: 0,
            custom: Vec::new(),
            missing: true,
            multiline: false,
            peer_icon: None,
            group: None,
        });
    };
    let me = PeerKey::user(ctx.self_id);
    let sender = if row.out && peer.kind != PeerKind::Channel {
        me
    } else {
        row.from.unwrap_or(peer)
    };
    let is_channel = store
        .peer(peer)
        .ok()
        .flatten()
        .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Channel);
    let (media, service, info) = message_content(store, &row, is_channel);
    // `Reply::paint`: the media's picture (`replyPreview`), or the icon of a
    // song or a file before its name.
    let view = tdr_data::media::of_message(&row.raw);
    let image = view.as_ref().and_then(|v| reply_image(v, (peer, msg_id)));
    let type_icon = match &view {
        Some(tdr_data::media::MediaView::Document { doc, .. }) if image.is_none() => match doc.kind
        {
            tdr_data::media::DocKind::Audio => Some(TypeIcon::Audio),
            tdr_data::media::DocKind::File => Some(TypeIcon::File),
            _ => None,
        },
        _ if matches!(info.media, Some(describe::Media::Poll(_))) => Some(TypeIcon::Poll),
        _ => None,
    }
    .filter(|_| quote.is_none());
    // `HistoryItem::inReplyText`: the chat list's line without its sender and
    // its pictures.
    let (text, accent, custom) = match (quote.clone(), service) {
        (Some(q), _) => (q, 0, Vec::new()),
        (None, Some(service)) => {
            let accent = service.len();
            (service, accent, Vec::new())
        }
        (None, None) => {
            let (text, _, custom, _) = match info.media {
                Some(describe::Media::Poll(_) | describe::Media::Game(_)) => Default::default(),
                _ => preview_lines(&row, &info),
            };
            let label = match &view {
                Some(tdr_data::media::MediaView::WebPage(page)) => {
                    text.is_empty().then(|| page.url.clone())
                }
                _ => media,
            };
            match label {
                Some(label) if text.is_empty() => {
                    let accent = label.len();
                    (label, accent, Vec::new())
                }
                // `WithCaptionNotificationText`: with a picture the caption alone.
                Some(_) if image.is_some() => (text, 0, custom),
                Some(label) => {
                    let lead = label.len() + 2;
                    let custom = (custom.into_iter())
                        .map(|(r, id)| (r.start + lead..r.end + lead, id))
                        .collect();
                    (format!("{label}, {text}"), label.len(), custom)
                }
                None => (text, 0, custom),
            }
        }
    };
    let external = peer != chat;
    let group_added = external
        && sender != peer
        && (peer.kind == PeerKind::Chat
            || store
                .peer(peer)
                .ok()
                .flatten()
                .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Group));
    Some(ReplyLine {
        peer,
        msg_id,
        name: if group_added {
            // Ours is not "You" here.
            short_name(store, sender, 0)
        } else {
            peer_name(store, sender)
        },
        group: group_added.then(|| peer_name(store, peer)),
        color: Some(author_of(store, sender).color),
        text,
        accent,
        custom,
        missing: false,
        quote: quote.is_some(),
        image,
        type_icon,
        multiline: quote.is_some() || peer != chat,
        peer_icon: (peer != chat).then(|| reply_peer_icon(store, peer)),
    })
}

/// Asks the server for the replied messages that were missing, then shows the
/// open chat again with them.
/// What a forwarded story shows.
enum StoryMedia {
    Known(Box<tdr_data::media::MediaView>),
    Gone,
    Asked,
}

type StoryKey = (PeerKey, i32);

/// Stories asked for because of their forwards: `None` is one that is gone.
static STORIES: std::sync::LazyLock<
    std::sync::Mutex<HashMap<StoryKey, Option<tdr_data::media::MediaView>>>,
> = std::sync::LazyLock::new(Default::default);
static PENDING_STORIES: std::sync::Mutex<Vec<StoryKey>> = std::sync::Mutex::new(Vec::new());
static ASKED_STORIES: std::sync::LazyLock<std::sync::Mutex<HashSet<StoryKey>>> =
    std::sync::LazyLock::new(Default::default);

fn story_media(key: StoryKey, own: Option<&tdr_data::media::MediaView>, gone: bool) -> StoryMedia {
    if let Some(media) = own {
        return StoryMedia::Known(Box::new(media.clone()));
    } else if gone {
        return StoryMedia::Gone;
    }
    match STORIES.lock().unwrap().get(&key) {
        Some(Some(media)) => StoryMedia::Known(Box::new(media.clone())),
        Some(None) => StoryMedia::Gone,
        None => {
            if ASKED_STORIES.lock().unwrap().insert(key) {
                PENDING_STORIES.lock().unwrap().push(key);
            }
            StoryMedia::Asked
        }
    }
}

/// Loads the stories the shown messages forward; whether there were any.
async fn resolve_stories(sync: &Sync, client: &tdr_api::Client) -> bool {
    let pending = std::mem::take(&mut *PENDING_STORIES.lock().unwrap());
    let mut by_peer: HashMap<PeerKey, Vec<i32>> = HashMap::new();
    for (peer, id) in pending {
        by_peer.entry(peer).or_default().push(id);
    }
    let any = !by_peer.is_empty();
    for (peer, ids) in by_peer {
        let Some(input) = sync.input_peer(peer) else {
            (STORIES.lock().unwrap()).extend(ids.iter().map(|id| ((peer, *id), None)));
            continue;
        };
        match tdr_data::extras::stories(client, input, &ids).await {
            Ok(list) => STORIES
                .lock()
                .unwrap()
                .extend(list.into_iter().map(|(id, media)| ((peer, id), media))),
            Err(e) => tracing::debug!("stories of forwards: {e}"),
        }
    }
    any
}

async fn resolve_replies(
    sync: &mut Sync,
    open: Option<PeerKey>,
    shown: &Shown,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<bool> {
    let pending: Vec<(PeerKey, i32)> = std::mem::take(&mut *PENDING_REPLIES.lock().unwrap());
    if pending.is_empty() {
        return Ok(false);
    }
    let mut by_peer: HashMap<PeerKey, Vec<i32>> = HashMap::new();
    for (peer, id) in pending {
        by_peer.entry(peer).or_default().push(id);
    }
    for (peer, ids) in by_peer {
        match sync.fetch_messages(peer, &ids).await {
            Ok(found) => {
                let mut deleted = DELETED_REPLIES.lock().unwrap();
                for id in ids.iter().filter(|id| !found.contains(id)) {
                    deleted.insert((peer, *id));
                }
            }
            Err(e) => {
                error!("replied messages: {e}");
                let mut deleted = DELETED_REPLIES.lock().unwrap();
                for id in &ids {
                    deleted.insert((peer, *id));
                }
            }
        }
    }
    if let Some(peer) = open {
        send_history(sync.store(), peer, shown, None, tx)?;
    }
    Ok(true)
}

/// The id a hidden sender's color comes from (`Data::FakePeerIdForJustName`): the
/// name's CRC-32 in UTF-16.
fn fake_id(name: &str) -> i64 {
    let crc = !(name.encode_utf16().flat_map(u16::to_le_bytes)).fold(!0u32, |crc, b| {
        (0..8).fold(crc ^ u32::from(b), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
        })
    });
    let base = if name.is_empty() {
        777
    } else {
        (crc as i32).unsigned_abs()
    };
    (0xFE << 32) + i64::from(base)
}

/// A hidden sender ("Forwarded from" a name only): initials and a color from the
/// name.
fn hidden_author(name: &str) -> Author {
    Author {
        key: None,
        initials: initials(name),
        color: color_index(fake_id(name)),
        photo: None,
        verification: None,
        badge: PeerBadge::None,
    }
}

/// Chats shown at first; every `LoadMoreDialogs` adds a page.
const DIALOGS: usize = 200;
const DIALOGS_STEP: usize = 100;
const HISTORY: usize = 60;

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

/// Userpics are drawn at up to 46 px (dialogs) on screens up to 2x: decode once at this
/// size, off the UI thread.
const USERPIC_SIZE: u32 = 96;

pub(crate) fn userpic_image(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let decoded = image::load_from_memory(bytes).ok()?.to_rgba8();
    let mut scaled = image::imageops::resize(
        &decoded,
        USERPIC_SIZE,
        USERPIC_SIZE,
        image::imageops::FilterType::Triangle,
    );
    for px in scaled.pixels_mut() {
        px.0.swap(0, 2); // GPUI wants BGRA
    }
    Some(Arc::new(RenderImage::new(smallvec::smallvec![
        image::Frame::new(scaled)
    ])))
}

/// How many messages to load when a chat opens: enough to reach the first unread one
/// (tdesktop opens there), within reason.
fn open_count(store: &Storage, peer: PeerKey) -> usize {
    let unread = store
        .read_marks(peer)
        .ok()
        .flatten()
        .map_or(0, |(unread, _, _)| unread.max(0) as usize);
    HISTORY.max((unread + 20).min(400))
}

fn members_text(store: &Storage, peer: PeerKey, count: i32) -> String {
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

/// Starts the data thread.
/// An emoji set with its emoji.
#[derive(Clone, Debug)]
pub struct EmojiSet {
    pub info: tdr_data::emoji_sets::SetInfo,
    pub emoji: Vec<tdr_data::emoji_sets::EmojiDocument>,
}

fn emoji_set_of(full: &tdr_data::emoji_sets::FullSet) -> EmojiSet {
    EmojiSet {
        info: full.info.clone(),
        emoji: full
            .documents
            .iter()
            .filter_map(tdr_data::emoji_sets::emoji_document)
            .collect(),
    }
}

/// The installed sets with their emoji (fetched together) and the featured ones.
async fn load_emoji_sets(
    client: &tdr_api::Client,
) -> anyhow::Result<(Vec<EmojiSet>, Vec<EmojiSet>)> {
    use tdr_data::emoji_sets::{self, SetRef};
    let infos = emoji_sets::installed_emoji_sets(client).await?;
    let mut tasks = Vec::new();
    for info in infos {
        let client = client.clone();
        tasks.push(tokio::spawn(async move {
            let raw =
                emoji_sets::sticker_set(&client, &SetRef::Id(info.id, info.access_hash)).await;
            raw.ok()
                .and_then(|r| emoji_sets::full_set(&r))
                .map(|f| emoji_set_of(&f))
        }));
    }
    let mut installed = Vec::new();
    for t in tasks {
        if let Ok(Some(set)) = t.await {
            installed.push(set);
        }
    }
    let listed: Vec<_> = emoji_sets::featured_emoji_sets(client)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|f| !installed.iter().any(|i| i.info.id == f.info.id))
        .collect();
    // Most trending sets come without their emoji (`stickerSetNoCovered`):
    // they are asked for, as tdesktop's `scheduleStickerSetRequest`, a few at
    // a time.
    let limit = std::sync::Arc::new(tokio::sync::Semaphore::new(8));
    let mut tasks = Vec::new();
    for f in listed {
        let client = client.clone();
        let limit = limit.clone();
        tasks.push(tokio::spawn(async move {
            let mut emoji: Vec<_> = f
                .documents
                .iter()
                .filter_map(emoji_sets::emoji_document)
                .collect();
            if emoji.len() < f.info.count.max(1) as usize {
                let _permit = limit.acquire().await;
                let raw =
                    emoji_sets::sticker_set(&client, &SetRef::Id(f.info.id, f.info.access_hash))
                        .await;
                if let Some(full) = raw.ok().and_then(|r| emoji_sets::full_set(&r)) {
                    emoji = emoji_set_of(&full).emoji;
                }
            }
            EmojiSet {
                info: f.info,
                emoji,
            }
        }));
    }
    let mut featured = Vec::new();
    for t in tasks {
        if let Ok(set) = t.await {
            featured.push(set);
        }
    }
    Ok((installed, featured))
}

/// Work for the userpic thread.
enum PicJob {
    /// The user downloads a file.
    Download {
        loc: tdr_data::media::FileLoc,
        origin: (PeerKey, i32),
        save_as: Option<PathBuf>,
    },
    ListDownloads,
    DeleteDownloads(Vec<i64>),
    /// The UI wants to know whether this document is downloaded.
    WantDocument {
        loc: tdr_data::media::FileLoc,
        origin: Option<(PeerKey, i32)>,
        autoload: bool,
    },
    /// The UI wants this media picture.
    WantMedia(tdr_data::media::FileLoc, Option<(PeerKey, i32)>),
    /// The UI wants a video to play: from the cache, else streamed.
    WantStream {
        loc: tdr_data::media::FileLoc,
        origin: Option<(PeerKey, i32)>,
        size: usize,
    },
    /// A media picture was downloaded: store it and show it.
    MediaDownloaded {
        loc: tdr_data::media::FileLoc,
        origin: Option<(PeerKey, i32)>,
        bytes: Vec<u8>,
    },
    /// A part of a streamed video came: kept for the next run.
    StreamPart {
        key: String,
        part: usize,
        bytes: Vec<u8>,
    },
    /// The UI wants this userpic.
    Want {
        peer: PeerKey,
        photo_id: i64,
        dc_id: i32,
    },
    /// The UI wants these custom emoji.
    WantEmoji(Vec<i64>),
    /// A custom emoji's document and file were downloaded: store and show them.
    EmojiDownloaded {
        doc_blob: Vec<u8>,
        bytes: Vec<u8>,
    },
    /// It was downloaded: store it and show it.
    Downloaded {
        peer: PeerKey,
        photo_id: i64,
        bytes: Vec<u8>,
    },
}

/// Media pictures are decoded at most this long on their longer side: the
/// chat draws them at up to `maxMediaSize` (430 px) on screens up to 2x.
const MEDIA_SIDE_MAX: u32 = 1024;

/// Decodes a media picture (BGRA for GPUI) and sends it to the window.
fn send_media_image(tx: &mpsc::UnboundedSender<Update>, key: String, bytes: &[u8]) {
    match media_image(bytes) {
        Some((image, size)) => {
            let _ = tx.send(Update::MediaImage { key, image, size });
        }
        None => {
            let _ = tx.send(Update::MediaFailed(key));
        }
    }
}

pub(crate) fn media_image(bytes: &[u8]) -> Option<(Arc<RenderImage>, (u32, u32))> {
    let decoded = image::load_from_memory(bytes).ok()?.to_rgba8();
    Some(bgra_image(decoded))
}

fn bgra_image(decoded: image::RgbaImage) -> (Arc<RenderImage>, (u32, u32)) {
    let (w, h) = decoded.dimensions();
    let side = w.max(h);
    let mut scaled = if side > MEDIA_SIDE_MAX {
        let (nw, nh) = (
            (w * MEDIA_SIDE_MAX / side).max(1),
            (h * MEDIA_SIDE_MAX / side).max(1),
        );
        image::imageops::resize(&decoded, nw, nh, image::imageops::FilterType::Triangle)
    } else {
        decoded
    };
    for px in scaled.pixels_mut() {
        px.0.swap(0, 2); // GPUI wants BGRA
    }
    let size = scaled.dimensions();
    (
        Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            scaled
        )])),
        size,
    )
}

/// The demo's pictures: a soft two-color gradient with a sun and hills, its
/// colors from `id`.
fn demo_picture(id: i64, w: i32, h: i32) -> (Arc<RenderImage>, (u32, u32)) {
    let (w, h) = (w.clamp(16, 1024) as u32, h.clamp(16, 1024) as u32);
    let palette: [([u8; 3], [u8; 3]); 6] = [
        ([255, 153, 102], [255, 94, 98]),
        ([86, 204, 242], [47, 128, 237]),
        ([168, 224, 99], [86, 171, 47]),
        ([247, 151, 30], [255, 210, 0]),
        ([142, 84, 233], [71, 118, 230]),
        ([238, 156, 167], [255, 221, 225]),
    ];
    let (a, b) = palette[(id.unsigned_abs() % palette.len() as u64) as usize];
    let mut img = image::RgbaImage::new(w, h);
    let (sx, sy, sr) = (w as f32 * 0.7, h as f32 * 0.32, w.min(h) as f32 * 0.14);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let t = (x as f32 / w as f32 * 0.4 + y as f32 / h as f32 * 0.6).clamp(0., 1.);
        let mix = |i: usize| (f32::from(a[i]) * (1. - t) + f32::from(b[i]) * t) as u8;
        let mut c = [mix(0), mix(1), mix(2)];
        let (dx, dy) = (x as f32 - sx, y as f32 - sy);
        if dx * dx + dy * dy < sr * sr {
            c = [255, 244, 214];
        }
        let hill = h as f32 * (0.78 - 0.08 * ((x as f32 / w as f32) * 6.3).sin());
        if y as f32 > hill {
            c = [c[0] / 2, c[1] / 2 + 40, c[2] / 3];
        }
        *px = image::Rgba([c[0], c[1], c[2], 255]);
    }
    bgra_image(img)
}

fn userpic_key(photo_id: i64) -> String {
    format!("userpic:{photo_id}:small")
}

/// Userpics come from the file cache on a thread of their own, from the first frame:
/// the data thread is busy catching up with the server at start (and once was the
/// only one reading the cache, so cached userpics waited for that). Misses go to the
/// data thread to download; downloads come back here to be stored.
fn misses_tx_emoji(misses: &mpsc::UnboundedSender<Command>, ids: Vec<i64>) -> bool {
    misses.send(Command::FetchCustomEmoji(ids)).is_ok()
}

fn spawn_userpics(
    (files_dir, base): (PathBuf, PathBuf),
    jobs: std::sync::mpsc::Receiver<PicJob>,
    misses: mpsc::UnboundedSender<Command>,
    tx: mpsc::UnboundedSender<Update>,
    downloads: crate::downloads::Shared,
) {
    let misses_cmd = misses.clone();
    std::thread::Builder::new()
        .name("userpics".into())
        .spawn(move || {
            let mut files = match Files::open(&files_dir, &base) {
                Ok(f) => f,
                Err(e) => {
                    error!("file cache: {e}");
                    return;
                }
            };
            for kind in ["photo:", "doc:", "thumb:", "map:"] {
                let keys = files.keys(kind, usize::MAX >> 1).unwrap_or_default();
                crate::downloads::remember_files(keys);
            }
            let mut from_cache = 0usize;
            for job in jobs {
                match job {
                    PicJob::Want {
                        peer,
                        photo_id,
                        dc_id,
                    } => match files.get(&userpic_key(photo_id)) {
                        Some(bytes) if let Some(image) = userpic_image(&bytes) => {
                            from_cache += 1;
                            if from_cache == 1 || from_cache.is_multiple_of(10) {
                                tracing::info!(
                                    elapsed = ?crate::STARTED.elapsed(),
                                    from_cache,
                                    "userpics from the file cache"
                                );
                            }
                            let _ = tx.send(Update::Userpic {
                                peer,
                                photo_id,
                                image,
                                bytes: bytes.into(),
                            });
                        }
                        _ => {
                            let _ = misses.send(Command::LoadUserpic {
                                peer,
                                photo_id,
                                dc_id,
                            });
                        }
                    },
                    PicJob::WantMedia(loc, origin) => {
                        let key = loc.key();
                        match files.get(&key) {
                            Some(bytes) => {
                                if matches!(loc, tdr_data::media::FileLoc::Photo { .. }) {
                                    downloads.lock().unwrap().save_auto(&key, origin, &bytes);
                                }
                                send_media_image(&tx, key, &bytes);
                            }
                            _ => {
                                // Too old for the cache, or saved by another
                                // account: it is in the Downloads folder.
                                let saved = match downloads.lock().unwrap().locate(&key) {
                                    crate::downloads::Located::Saved(path) => {
                                        std::fs::read(path).ok()
                                    }
                                    _ => None,
                                };
                                if let Some(bytes) = saved {
                                    if let Err(e) = files.put(&key, &bytes) {
                                        error!("file cache: {e}");
                                    }
                                    send_media_image(&tx, key, &bytes);
                                } else {
                                    crate::downloads::forget_file(&key);
                                    let _ = misses_cmd.send(Command::FetchMedia(loc, origin));
                                }
                            }
                        }
                    }
                    PicJob::StreamPart { key, part, bytes } => {
                        if let Err(e) = files.put(&stream_part_key(&key, part), &bytes) {
                            error!("file cache: {e}");
                        }
                    }
                    PicJob::MediaDownloaded { loc, origin, bytes } => {
                        let key = loc.key();
                        let path = downloads.lock().unwrap().save_auto(&key, origin, &bytes);
                        let document = matches!(loc, tdr_data::media::FileLoc::Document { .. });
                        // A video in the Downloads folder is played from there.
                        if (path.is_none() || !document)
                            && let Err(e) = files.put(&key, &bytes)
                        {
                            error!("file cache: {e}");
                        }
                        crate::downloads::remember_files([key.clone()]);
                        // The whole file is here: its parts aren't needed.
                        for part in stream_parts(&files, &key) {
                            let _ = files.remove(&stream_part_key(&key, part));
                        }
                        if document {
                            let _ = tx.send(Update::DocumentState {
                                key,
                                loaded: true,
                                path,
                            });
                        } else {
                            send_media_image(&tx, key, &bytes);
                        }
                    }
                    PicJob::WantStream { loc, origin, size } => {
                        let key = loc.key();
                        let saved = match downloads.lock().unwrap().locate(&key) {
                            crate::downloads::Located::Saved(path) => std::fs::read(path).ok(),
                            _ => None,
                        };
                        let from_disk = saved.is_some();
                        let bytes = saved.or_else(|| files.get(&key));
                        match bytes {
                            Some(bytes) => {
                                if !from_disk {
                                    downloads.lock().unwrap().save_auto(&key, origin, &bytes);
                                }
                                let _ = tx.send(Update::VideoStream {
                                    key,
                                    file: crate::stream::StreamFile::complete(bytes),
                                });
                            }
                            _ => {
                                // What came before the last run ended isn't
                                // downloaded again.
                                let parts = stream_parts(&files, &key)
                                    .into_iter()
                                    .filter_map(|n| {
                                        let bytes = files.get(&stream_part_key(&key, n))?;
                                        Some((n, bytes))
                                    })
                                    .collect();
                                crate::downloads::forget_file(&key);
                                let _ = misses_cmd.send(Command::FetchStream {
                                    loc,
                                    origin,
                                    size,
                                    parts,
                                });
                            }
                        }
                    }
                    PicJob::WantDocument {
                        loc,
                        origin,
                        autoload,
                    } => {
                        use crate::downloads::{Auto, Located};
                        let key = loc.key();
                        let located = downloads.lock().unwrap().locate(&key);
                        let state = |loaded, path| {
                            let _ = tx.send(Update::DocumentState {
                                key: key.clone(),
                                loaded,
                                path,
                            });
                        };
                        if let Located::Saved(path) = located {
                            state(true, Some(path));
                        } else if files.contains(&key) {
                            // Cached before (or protected): what the rules
                            // save goes to the folder now.
                            let path = files.get(&key).and_then(|bytes| {
                                downloads.lock().unwrap().save_auto(&key, origin, &bytes)
                            });
                            state(true, path);
                        } else if !autoload || located == Located::Deleted {
                            state(false, None);
                        } else {
                            let auto = downloads.lock().unwrap().auto(&key, origin);
                            match (auto, origin) {
                                (Auto::Save(target), Some(origin)) => {
                                    let target = *target;
                                    let _ = misses_cmd.send(Command::FetchDownload(Box::new(
                                        DownloadJob {
                                            loc,
                                            origin,
                                            save_as: None,
                                            name: target.name,
                                            row: target.row,
                                            size: target.size,
                                            refreshed: false,
                                        },
                                    )));
                                }
                                (Auto::Never, _) => state(false, None),
                                _ => {
                                    let _ = misses_cmd.send(Command::FetchMedia(loc, origin));
                                }
                            }
                        }
                    }
                    PicJob::Download {
                        loc,
                        origin,
                        save_as,
                    } => download_asked(
                        &mut files,
                        &downloads,
                        (loc, origin, save_as),
                        &misses_cmd,
                        &tx,
                    ),
                    PicJob::ListDownloads => {
                        let mut d = downloads.lock().unwrap();
                        let _ = tx.send(Update::Downloads(d.list()));
                        // A window opened now knows nothing of these.
                        for item in d.running.values().filter_map(|r| r.item.clone()) {
                            let _ = tx.send(Update::DownloadStarted(item));
                        }
                    }
                    PicJob::DeleteDownloads(started) => {
                        let mut d = downloads.lock().unwrap();
                        let gone: Vec<String> = d
                            .list()
                            .into_iter()
                            .filter(|i| started.contains(&i.started))
                            .map(|i| i.key)
                            .collect();
                        d.delete(&started);
                        for key in gone {
                            let _ = tx.send(Update::DocumentState {
                                key,
                                loaded: false,
                                path: None,
                            });
                        }
                        let _ = tx.send(Update::Downloads(d.list()));
                    }
                    PicJob::WantEmoji(ids) => {
                        let mut misses = Vec::new();
                        for id in ids {
                            let doc = files
                                .get(&format!("emoji-doc:{id}"))
                                .and_then(|b| tdr_data::emoji_sets::decode_document(&b));
                            let file = doc
                                .as_ref()
                                .and_then(|_| files.get(&format!("emoji-file:{id}")));
                            match (doc, file) {
                                (Some(doc), Some(bytes)) => {
                                    let _ = tx.send(Update::CustomEmoji { doc, bytes });
                                }
                                _ => misses.push(id),
                            }
                        }
                        if !misses.is_empty() {
                            let _ = misses_tx_emoji(&misses_cmd, misses);
                        }
                    }
                    PicJob::EmojiDownloaded { doc_blob, bytes } => {
                        let Some(doc) = tdr_data::emoji_sets::decode_document(&doc_blob) else {
                            continue;
                        };
                        if let Err(e) = files.put(&format!("emoji-doc:{}", doc.id), &doc_blob) {
                            error!("file cache: {e}");
                        }
                        if let Err(e) = files.put(&format!("emoji-file:{}", doc.id), &bytes) {
                            error!("file cache: {e}");
                        }
                        let _ = tx.send(Update::CustomEmoji { doc, bytes });
                    }
                    PicJob::Downloaded {
                        peer,
                        photo_id,
                        bytes,
                    } => {
                        if let Err(e) = files.put(&userpic_key(photo_id), &bytes) {
                            error!("file cache: {e}");
                        }
                        if let Some(image) = userpic_image(&bytes) {
                            let _ = tx.send(Update::Userpic {
                                peer,
                                photo_id,
                                image,
                                bytes: bytes.into(),
                            });
                        }
                    }
                }
            }
        })
        .expect("spawn userpic thread");
}

/// A click on a file's download button or "Save As...": it may be on the disk
/// or in the file cache already.
fn download_asked(
    files: &mut Files,
    downloads: &crate::downloads::Shared,
    (loc, origin, save_as): (tdr_data::media::FileLoc, (PeerKey, i32), Option<PathBuf>),
    data: &mpsc::UnboundedSender<Command>,
    tx: &mpsc::UnboundedSender<Update>,
) {
    use crate::downloads::Located;
    let key = loc.key();
    let mut d = downloads.lock().unwrap();
    let gone = |failed| {
        let _ = tx.send(Update::DownloadGone {
            key: key.clone(),
            failed,
        });
    };
    // Protected content is never saved.
    let Some(target) = d.target(&key, origin, true) else {
        gone(false);
        return;
    };
    let located = d.locate(&key);
    if let (Located::Saved(path), None) = (&located, &save_as) {
        let _ = tx.send(Update::DocumentState {
            key,
            loaded: true,
            path: Some(path.clone()),
        });
        return;
    }
    // "Save As" of a file on the disk copies it.
    if let (Located::Saved(path), Some(to)) = (&located, &save_as) {
        let (from, to, tx, key) = (path.clone(), to.clone(), tx.clone(), key.clone());
        std::thread::spawn(move || {
            if from != to
                && let Err(e) = std::fs::copy(&from, &to)
            {
                error!("save as: {e}");
                let _ = tx.send(Update::DownloadGone { key, failed: true });
            }
        });
        return;
    }
    if let Some(bytes) = files.get(&key) {
        match d.save(&key, &target.name, save_as, &bytes) {
            Ok(file) => {
                let photo = matches!(loc, tdr_data::media::FileLoc::Photo { .. });
                if !photo {
                    let started = d.next_started();
                    if let Some(item) = d.add_loaded(started, &key, &target.row, &file) {
                        let _ = tx.send(Update::DownloadDone(item));
                    }
                }
                let _ = tx.send(Update::DocumentState {
                    key,
                    loaded: true,
                    path: Some(file.path),
                });
            }
            Err(e) => {
                error!("save a file: {e}");
                gone(true);
            }
        }
        return;
    }
    // On its way by itself: now the user waits for it (`addLoading`).
    let started = d.next_started();
    let item = d.pending_item(started, &key, &target);
    if let Some(running) = d.running.get_mut(&key) {
        if running.started == 0 {
            running.started = started;
            running.item = Some(item.clone());
            let _ = tx.send(Update::DownloadStarted(item));
        }
        return;
    }
    d.running.insert(
        key,
        crate::downloads::Running {
            abort: None,
            started,
            item: Some(item.clone()),
        },
    );
    let _ = tx.send(Update::DownloadStarted(item));
    let _ = data.send(Command::FetchDownload(Box::new(DownloadJob {
        loc,
        origin,
        save_as,
        name: target.name,
        row: target.row,
        size: target.size,
        refreshed: false,
    })));
}

/// The file of a download that stops midway goes away with it.
struct WritingGuard {
    downloads: crate::downloads::Shared,
    writing: Option<crate::downloads::Writing>,
}

impl Drop for WritingGuard {
    fn drop(&mut self) {
        if let Some(writing) = self.writing.take() {
            self.downloads.lock().unwrap().abort(writing);
        }
    }
}

/// Downloads a file to the disk part by part.
fn spawn_download(
    client: &Client,
    job: DownloadJob,
    downloads: crate::downloads::Shared,
    tx: &mpsc::UnboundedSender<Update>,
    refresh: &mpsc::UnboundedSender<Command>,
    limit: Arc<tokio::sync::Semaphore>,
) {
    let key = job.loc.key();
    let (client, tx, refresh, shared) = (
        client.clone(),
        tx.clone(),
        refresh.clone(),
        downloads.clone(),
    );
    let mut d = downloads.lock().unwrap();
    let running = d
        .running
        .entry(key.clone())
        .or_insert(crate::downloads::Running {
            abort: None,
            started: 0,
            item: None,
        });
    if running.abort.is_some() && !job.refreshed {
        return;
    }
    let task = tokio::spawn(async move {
        let _permit = limit.acquire().await;
        let failed = |shared: &crate::downloads::Shared| {
            shared.lock().unwrap().running.remove(&key);
            let _ = tx.send(Update::DocumentState {
                key: key.clone(),
                loaded: false,
                path: None,
            });
            let _ = tx.send(Update::DownloadGone {
                key: key.clone(),
                failed: true,
            });
        };
        let begun = shared
            .lock()
            .unwrap()
            .begin(&key, &job.name, job.save_as.clone());
        let mut guard = WritingGuard {
            downloads: shared.clone(),
            writing: match begun {
                Ok(writing) => Some(writing),
                Err(e) => {
                    error!("download a file: {e}");
                    failed(&shared);
                    return;
                }
            },
        };
        let mut broken = None;
        let result = {
            let writing = guard.writing.as_mut().expect("writing");
            let (tx, key, broken) = (tx.clone(), key.clone(), &mut broken);
            tdr_data::media::download_into(&client, &job.loc, &mut move |bytes| {
                if let Err(e) = writing.write(bytes) {
                    *broken = Some(e);
                    return false;
                }
                let _ = tx.send(Update::MediaProgress {
                    key: key.clone(),
                    loaded: writing.written() as usize,
                });
                true
            })
            .await
        };
        if let Err(e) = &result
            && !job.refreshed
            && tdr_data::media::is_file_reference_error(e)
        {
            drop(guard);
            let origin = job.origin;
            let _ = refresh.send(Command::RefreshFileReference {
                loc: None,
                doc: None,
                download: Some(Box::new(DownloadJob {
                    refreshed: true,
                    ..job
                })),
                origin,
            });
            return;
        }
        let writing = guard.writing.take().expect("writing");
        let short = job.size > 0 && writing.written() != job.size;
        if result.is_err() || broken.is_some() || short {
            debug!(
                "download: {:?} {broken:?}, {} of {} bytes",
                result.err(),
                writing.written(),
                job.size
            );
            shared.lock().unwrap().abort(writing);
            failed(&shared);
            return;
        }
        let mut d = shared.lock().unwrap();
        match d.finish(writing) {
            Ok(file) => {
                let started = d.running.remove(&key).map_or(0, |r| r.started);
                let item = (started > 0)
                    .then(|| d.add_loaded(started, &key, &job.row, &file))
                    .flatten();
                drop(d);
                let _ = tx.send(Update::DocumentState {
                    key,
                    loaded: true,
                    path: Some(file.path),
                });
                if let Some(item) = item {
                    let _ = tx.send(Update::DownloadDone(item));
                }
            }
            Err(e) => {
                error!("finish a download: {e}");
                drop(d);
                failed(&shared);
            }
        }
    });
    running.abort = Some(task.abort_handle());
}

/// `DocumentData::cancel`.
fn cancel_download(
    downloads: &crate::downloads::Shared,
    key: String,
    tx: &mpsc::UnboundedSender<Update>,
) {
    let running = downloads.lock().unwrap().running.remove(&key);
    if let Some(running) = running {
        if let Some(abort) = running.abort {
            abort.abort();
        }
        let _ = tx.send(Update::DownloadGone {
            key: key.clone(),
            failed: false,
        });
        let _ = tx.send(Update::DocumentState {
            key,
            loaded: false,
            path: None,
        });
    }
}

pub fn start(
    config: Config,
    paths: Paths,
) -> (
    mpsc::UnboundedSender<Command>,
    mpsc::UnboundedReceiver<Update>,
) {
    let (cmd_tx, mut ui_rx) = mpsc::unbounded_channel::<Command>();
    let (data_tx, cmd_rx) = mpsc::unbounded_channel::<Command>();
    let (up_tx, up_rx) = mpsc::unbounded_channel();
    let (pics_tx, pics_rx) = std::sync::mpsc::channel::<PicJob>();
    let downloads = crate::downloads::Downloads::open(
        &paths.downloads,
        &paths.saved,
        paths.cache.clone(),
        crate::downloads::default_folder(),
    );
    let base = paths.saved.parent().unwrap_or(&paths.files).to_path_buf();
    spawn_userpics(
        (paths.files.clone(), base),
        pics_rx,
        data_tx.clone(),
        up_tx.clone(),
        downloads.clone(),
    );
    let cache_reader = spawn_cache_reader(paths.cache.clone(), up_tx.clone());
    let server = profile::reader::Server::default();
    let profiles = profile::reader::start(
        paths.cache.clone(),
        server.clone(),
        data_tx.clone(),
        up_tx.clone(),
    );
    let self_tx = data_tx.clone();
    // Userpic requests go to the userpic thread, everything else to the data thread.
    {
        let pics_tx = pics_tx.clone();
        let (downloads, up_tx) = (downloads.clone(), up_tx.clone());
        std::thread::Builder::new()
            .name("commands".into())
            .spawn(move || {
                while let Some(cmd) = ui_rx.blocking_recv() {
                    match cmd {
                        Command::LoadUserpic {
                            peer,
                            photo_id,
                            dc_id,
                        } => {
                            let _ = pics_tx.send(PicJob::Want {
                                peer,
                                photo_id,
                                dc_id,
                            });
                        }
                        Command::LoadCustomEmoji(ids) => {
                            let _ = pics_tx.send(PicJob::WantEmoji(ids));
                        }
                        Command::LoadMedia(loc, origin) => {
                            let _ = pics_tx.send(PicJob::WantMedia(loc, origin));
                        }
                        Command::Download {
                            loc,
                            origin,
                            save_as,
                        } => {
                            let _ = pics_tx.send(PicJob::Download {
                                loc,
                                origin,
                                save_as,
                            });
                        }
                        Command::CancelDownload(key) => cancel_download(&downloads, key, &up_tx),
                        Command::LoadDownloads => {
                            let _ = pics_tx.send(PicJob::ListDownloads);
                        }
                        Command::DeleteDownloads(started) => {
                            let _ = pics_tx.send(PicJob::DeleteDownloads(started));
                        }
                        Command::StreamVideo { loc, origin, size } => {
                            let _ = pics_tx.send(PicJob::WantStream { loc, origin, size });
                        }
                        Command::LoadDocument {
                            loc,
                            origin,
                            autoload,
                        } => {
                            let _ = pics_tx.send(PicJob::WantDocument {
                                loc,
                                origin,
                                autoload,
                            });
                        }
                        cmd => {
                            use profile::reader::{Job, takes};
                            if let Command::Profile(request) = &cmd
                                && takes(request)
                            {
                                let job = Job::Ask(request.clone(), profiles.clone());
                                let _ = profiles.send(job);
                                // The loop keeps what is open up to date.
                                if !matches!(request, profile::Request::Open(_)) {
                                    continue;
                                }
                            }
                            if let Command::OpenChat(peer) = &cmd {
                                let _ = cache_reader.send(CacheJob::Chat(*peer));
                                let _ = profiles.send(Job::Preload(*peer, profiles.clone()));
                            }
                            if let Command::OpenForum(peer) = &cmd {
                                let _ = cache_reader.send(CacheJob::Forum(*peer));
                            }
                            if data_tx.send(cmd).is_err() {
                                break;
                            }
                        }
                    }
                }
            })
            .expect("spawn command thread");
    }
    std::thread::Builder::new()
        .name("data".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("tokio runtime");
            let account = paths.account;
            rt.block_on(async move {
                let channels = (cmd_rx, self_tx, server);
                if let Err(e) =
                    run(config, paths, channels, up_tx.clone(), pics_tx, downloads).await
                {
                    error!("data thread: {e:#}");
                    let _ = up_tx.send(Update::Fatal(format!("{e:#}")));
                }
            });
            crate::speech::detach(account);
        })
        .expect("spawn data thread");
    (cmd_tx, up_rx)
}

/// Every cached chat, the main list and the archive (what folders pick from).
const ALL_DIALOGS: usize = 100_000;

/// The full info of an opened supergroup or channel: its member count for the
/// header, then the list and the header data again (the gift button).
async fn load_full(
    sync: &mut Sync,
    peer: PeerKey,
    shown_dialogs: usize,
    folders: &mut Folders,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<()> {
    load_pinned(sync, peer, tx).await;
    load_wallpaper(sync, peer, tx).await;
    // A basic group: its participants' online state and its full info (the
    // reactions it allows).
    if peer.kind == PeerKind::Chat {
        let members = sync
            .store()
            .peer(peer)
            .ok()
            .flatten()
            .and_then(|p| describe::peer_info(&p).members)
            .unwrap_or(0);
        send_online(sync, peer, members, tx).await;
        match sync.load_full(peer).await {
            Ok(Some(_)) => {
                if let Some(item) = chat_info(sync.store(), peer) {
                    let _ = tx.send(Update::ChatInfo(Box::new(item)));
                }
            }
            Ok(None) => {}
            Err(e) => error!("full chat: {e}"),
        }
        return Ok(());
    }
    match sync.load_full(peer).await {
        Ok(Some(full)) => {
            load_send_as(sync, peer, Some(&full), tx).await;
            if let Some(n) = full.members {
                let text = members_text(sync.store(), peer, n);
                let _ = tx.send(Update::Members { peer, text });
                let group = sync
                    .store()
                    .peer(peer)
                    .ok()
                    .flatten()
                    .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Group);
                if group && full.can_view_participants {
                    send_online(sync, peer, n, tx).await;
                }
            }
            send_dialogs(sync.store(), shown_dialogs, folders, tx)?;
            if let Some(item) = chat_info(sync.store(), peer) {
                let _ = tx.send(Update::ChatInfo(Box::new(item)));
            }
        }
        Ok(None) => {}
        Err(e) => error!("full info: {e}"),
    }
    Ok(())
}

/// The toast after a failed join (`ApiWrap::joinChannel`'s errors).
fn join_error_text(kind: &str, channel: bool) -> Option<&'static str> {
    Some(match kind {
        "INVITE_REQUEST_SENT" if channel => {
            "You will be added to the channel once its admins approve your request."
        }
        "INVITE_REQUEST_SENT" => {
            "You will be added to the group once an admin approves your request."
        }
        "CHANNEL_PRIVATE" | "CHANNEL_PUBLIC_GROUP_NA" | "USER_BANNED_IN_CHANNEL" if channel => {
            "Sorry, this channel is not accessible."
        }
        "CHANNEL_PRIVATE" | "CHANNEL_PUBLIC_GROUP_NA" | "USER_BANNED_IN_CHANNEL" => {
            "Sorry, this group is not accessible."
        }
        "USERS_TOO_MUCH" => "Sorry, this group is full.",
        // tdesktop shows `ChannelsLimitBox` here (not done yet).
        "CHANNELS_TOO_MUCH" => "Too Many Communities. Please leave some before joining a new one.",
        _ => return None,
    })
}

/// "26 members, 3 online" (`lng_chat_status_members_online`) when someone besides
/// us is online.
async fn send_online(
    sync: &mut Sync,
    peer: PeerKey,
    members: i32,
    tx: &mpsc::UnboundedSender<Update>,
) {
    match sync.online_members(peer, members).await {
        Ok(Some((members, online, only_me))) if online > 0 && !only_me => {
            let text = format!(
                "{}, {online} online",
                present::count_text(members, "member", "members")
            );
            let _ = tx.send(Update::Members { peer, text });
        }
        Ok(_) => {}
        Err(e) => error!("online: {e}"),
    }
}

/// `History::shouldBeInChatList`: not a basic group upgraded to a supergroup, and
/// not a group or channel we are not in (one opened by a link has its row, for its
/// history, but no place in the list), and not a chat without messages.
fn in_chat_list(d: &DialogView) -> bool {
    let empty = d.dialog.top_message == 0 && d.dialog.peer.kind != PeerKind::Chat;
    if empty && !d.dialog.pinned {
        return false;
    }
    d.peer.as_ref().is_none_or(|p| {
        let info = describe::peer_info(p);
        !info.migrated && (p.key.kind == PeerKind::User || !info.left)
    })
}

fn send_dialogs(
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
const ARCHIVE_NAMES: usize = 8;
/// Archived chats looked at for the row (their unread count, the latest ones).
const ARCHIVE_SCAN: usize = 1000;

/// The archive's row from the cache (`Folder::lastHistories`,
/// `ComposeFolderListEntryText`): the 8 latest chats by their last message, the
/// last of them left out when only one more would follow ("and 2 more chats").
fn archive_info(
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
fn chat_info(store: &Storage, peer: PeerKey) -> Option<DialogItem> {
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
fn sublist_item(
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
fn under_link(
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
fn forward_targets(store: &Storage, folders: &Folders) -> anyhow::Result<ForwardTargets> {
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
type ForwardTargets = (Vec<DialogItem>, HashMap<i32, Vec<PeerKey>>);

/// A post's link (`exportDirectMessageLink`): private channels by their id.
fn post_link(peer: PeerKey, id: i32, username: Option<String>) -> String {
    match username {
        Some(name) => format!("https://t.me/{name}/{id}"),
        None => format!("https://t.me/c/{}/{id}", peer.id),
    }
}

/// What part of the open chat's history is shown.
enum Shown {
    /// The newest messages of the cached segment.
    Latest(usize),
    /// A thread (`messages.getReplies`): its loaded messages, newest first; a
    /// post's comments begin with the root (the post's copy in the group).
    Thread {
        root: i32,
        /// It is what was saved from this chat (`messages.getSavedHistory`).
        saved: Option<PeerKey>,
        rows: Vec<MessageRow>,
        older_done: bool,
        /// The rows reach its newest message (not opened at an older one).
        newer_done: bool,
        /// The roots of a post's comments (shown first, "Discussion started").
        roots: Vec<MessageRow>,
    },
    /// A window around a message the segment does not reach (newest first), grown by
    /// scrolling until it meets the newest messages.
    Window {
        rows: Vec<MessageRow>,
        older_done: bool,
        /// Nothing newer: the window reached the chat's last message (a chat with
        /// no cached dialog to join, e.g. one the chat list does not have).
        newer_done: bool,
    },
}

/// The "root" of what was saved from a chat: there is no message for it.
pub fn saved_root(from: PeerKey) -> i32 {
    -1000 - (from.id.unsigned_abs() % 1_000_000_000) as i32
}

/// A thread's root that is no message: it stands for a chat ([`saved_root`]).
pub fn is_saved_root(root: i32) -> bool {
    root <= -1000
}

/// A page of a thread.
async fn thread_page(
    sync: &mut Sync,
    peer: PeerKey,
    (root, saved): (i32, Option<PeerKey>),
    offset: i32,
    add: i32,
) -> tdr_data::Result<(Vec<MessageRow>, i32)> {
    match saved {
        Some(from) => sync.saved_page(from, offset, add, WINDOW_PAGE).await,
        None => {
            sync.replies_page(peer, root, offset, add, WINDOW_PAGE)
                .await
        }
    }
}

/// Messages per page of a window.
const WINDOW_PAGE: i32 = 50;
/// The "Discussion started" line of a post's comments (not a real message).
pub const DISCUSSION_STARTED_ID: i32 = i32::MIN + 100;
/// Topics asked for at once.
const TOPICS_PAGE: i32 = 100;

/// What a chat left shows when it is opened again: a thread is not kept.
fn keep_shown(shown: Shown) -> Shown {
    match shown {
        Shown::Thread { .. } => Shown::Latest(HISTORY),
        other => other,
    }
}

/// New messages of an open thread join it (they belong to it by their reply
/// header: `reply_to_top_id`, or a reply to the root itself).
fn absorb_into_thread(shown: &mut Shown, peer: PeerKey, new: &[MessageRow]) {
    // Not at its end: they come when it is scrolled there.
    let Shown::Thread {
        root,
        rows,
        newer_done: true,
        ..
    } = shown
    else {
        return;
    };
    for m in new.iter().filter(|m| m.peer == peer) {
        let in_thread = describe::message_info(m)
            .reply
            .is_some_and(|r| r.in_thread(*root));
        if in_thread && !rows.iter().any(|r| r.id == m.id) {
            rows.insert(0, m.clone());
        }
    }
    rows.sort_by_key(|m| std::cmp::Reverse(m.id));
}

/// Messages the server deleted leave an open thread (its rows are kept even
/// when the cache loses them, see `send_history`).
fn forget_in_thread(shown: &mut Shown, deleted: &[(PeerKey, i32)]) -> bool {
    let Shown::Thread { rows, roots, .. } = shown else {
        return false;
    };
    let before = rows.len() + roots.len();
    let gone = |m: &MessageRow| deleted.contains(&(m.peer, m.id));
    rows.retain(|m| !gone(m));
    roots.retain(|m| !gone(m));
    rows.len() + roots.len() != before
}

/// A forum's topics as its list shows them (`Dialogs::Ui::PaintRow` of a topic):
/// the last message's sender and text, its time, the unread count.
/// A forum's unread state: its topics' (`History::chatListUnreadState`), never the
/// dialog's own count.
#[derive(Clone, Copy, Default)]
struct ForumUnread {
    /// Unread topics, and those of them not muted.
    topics: i32,
    unmuted: i32,
    messages: u32,
    messages_muted: u32,
}

impl ForumUnread {
    fn of(topics: &[tdr_data::Topic], forum_muted: bool) -> Self {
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
    fn badge(self) -> (i32, bool) {
        if self.unmuted > 0 {
            (self.unmuted, false)
        } else {
            (self.topics, self.topics > 0)
        }
    }
}

/// A forum's topics as last seen, the dialog's unread count then, and when they
/// were asked for (`None`: the cached ones of an earlier run).
struct SeenForum {
    topics: Vec<tdr_data::Topic>,
    dialog_unread: i32,
    asked: Option<std::time::Instant>,
}

/// By account and forum: accounts may be in the same one.
static FORUMS_SEEN: std::sync::LazyLock<std::sync::Mutex<HashMap<(i64, PeerKey), SeenForum>>> =
    std::sync::LazyLock::new(Default::default);
/// Forums whose topics are wanted (asked at the top of the data loop).
static FORUMS_WANTED: std::sync::Mutex<Vec<(i64, PeerKey)>> = std::sync::Mutex::new(Vec::new());
/// Asked again at most this often while its unread count keeps changing.
const FORUM_UNREAD_REFRESH: std::time::Duration = std::time::Duration::from_secs(60);
/// Forums asked for in one turn of the data loop.
const FORUMS_AT_ONCE: usize = 2;

/// The forum's unread state from its known topics (`Data::Forum::preloadTopics`);
/// when there are none yet, or its unread count changed long enough ago, they are
/// asked for.
fn forum_unread(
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
fn known_topics(store: &Storage, ctx: &Context, peer: PeerKey) -> Vec<tdr_data::Topic> {
    match FORUMS_SEEN.lock().unwrap().get(&(ctx.self_id, peer)) {
        Some(seen) => seen.topics.clone(),
        None => tdr_data::cached_topics(store, peer).unwrap_or_default(),
    }
}

/// `None`: they could not be loaded, not asked again until something changes.
fn remember_forum(store: &Storage, peer: PeerKey, topics: Option<&[tdr_data::Topic]>) {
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
async fn preload_forums(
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

fn topic_items(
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
struct ForumState {
    /// We may close and reopen topics.
    manage: bool,
    muted: bool,
    member: bool,
    read_inbox: i32,
}

impl ForumState {
    fn load(store: &Storage, peer: PeerKey, ctx: &Context) -> Self {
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

fn topic_item(t: &tdr_data::Topic, forum: ForumState, last: LastLine, time: String) -> TopicItem {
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

fn send_history(
    store: &Storage,
    peer: PeerKey,
    shown: &Shown,
    focus: Option<i32>,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<()> {
    let update = match shown {
        Shown::Latest(count) => {
            let h = store.history(peer, *count)?;
            // Complete only once every cached message is shown, not just cached.
            let complete = h.complete && h.messages.len() < *count;
            let mut messages = message_items(store, peer, &h.messages);
            if complete {
                messages.splice(0..0, about::of_chat(store, peer, h.messages.is_empty()));
            }
            Update::History {
                peer,
                messages,
                complete,
                newer: false,
                focus,
                thread: None,
            }
        }
        Shown::Window {
            rows,
            older_done,
            newer_done,
        } => Update::History {
            peer,
            messages: {
                let mut messages = message_items(store, peer, rows);
                if *older_done {
                    messages.splice(0..0, about::of_chat(store, peer, rows.is_empty()));
                }
                messages
            },
            complete: *older_done,
            newer: !*newer_done,
            focus,
            thread: None,
        },
        Shown::Thread {
            root,
            rows,
            older_done,
            newer_done,
            roots,
            ..
        } => {
            // Edited ones as the cache has them now. A row the cache lost stays:
            // a busy discussion group's cache is reset by a too long difference
            // (`channelDifferenceTooLong`), which wiped the whole thread while
            // scrolling; deleted messages leave through `forget_in_thread`.
            let fresh = |r: &MessageRow| match store.message(r.peer, r.id) {
                Ok(Some(row)) => Some(row),
                _ => Some(r.clone()),
            };
            let rows: Vec<MessageRow> = rows.iter().filter_map(fresh).collect();
            let mut messages = Vec::new();
            if *older_done {
                let roots: Vec<MessageRow> = roots.iter().filter_map(fresh).collect();
                messages = message_items(store, peer, &roots);
                // `lng_replies_discussion_started` under the post.
                if let Some(last) = messages.last().cloned() {
                    messages.push(MessageItem {
                        id: DISCUSSION_STARTED_ID,
                        out: false,
                        text: String::new(),
                        media: None,
                        service_names: Vec::new(),
                        service: Some("Discussion started".into()),
                        edited: false,
                        sending: false,
                        read: None,
                        time: last.time.clone(),
                        date: last.date,
                        sender: None,
                        author: last.author.clone(),
                        forwarded: None,
                        original: None,
                        invert_media: false,
                        views_text: None,
                        via: None,
                        badge: None,
                        media_unread: false,
                        community: None,
                        gift: None,
                        card: None,
                        call: None,
                        pinned: false,
                        markup: None,
                        entities: Vec::new(),
                        forward_date: None,
                        edit_date: None,
                        perms: MessagePerms::default(),
                        post: None,
                        reply: None,
                        thread_root: None,
                        media_view: None,
                        grouped_id: None,
                        reactions: None,
                    });
                }
            }
            messages.extend(message_items(store, peer, &rows));
            Update::History {
                peer,
                messages,
                complete: *older_done,
                newer: !*newer_done,
                focus,
                thread: Some(*root),
            }
        }
    };
    let _ = tx.send(update);
    Ok(())
}

fn changed(a: &Applied) -> bool {
    !a.pinned_messages.is_empty()
        || !a.transcriptions.is_empty()
        || !a.new_messages.is_empty()
        || a.edited > 0
        || a.deleted > 0
        || a.reloaded
        || a.marks_changed
        || a.pinned_changed
        || a.statuses_changed
        || !a.draft_changes.is_empty()
}

/// `UnreadThings::preloadEnoughReactions`: the chat's first messages with
/// unseen reactions, when it has any (not in broadcast channels).
async fn load_unread_reactions(sync: &mut Sync, peer: PeerKey, tx: &mpsc::UnboundedSender<Update>) {
    let count = sync.store().unread_reactions(peer).unwrap_or(0);
    let broadcast = peer.kind == PeerKind::Channel
        && sync
            .store()
            .peer(peer)
            .ok()
            .flatten()
            .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Channel);
    let ids = if count > 0 && !broadcast {
        match sync.unread_reactions(peer).await {
            Ok(ids) => ids,
            Err(e) => {
                error!("unread reactions: {e}");
                return;
            }
        }
    } else {
        Vec::new()
    };
    let _ = tx.send(Update::UnreadReactions { peer, ids });
}

/// Who is typing; a message ends what its sender was doing
/// (`History::newItemAdded`).
fn send_user_actions(sync: &Sync, applied: &Applied, tx: &mpsc::UnboundedSender<Update>) {
    for a in &applied.send_actions {
        // Only users we know (`peerLoaded`).
        if !matches!(sync.store().peer(a.user), Ok(Some(_))) {
            continue;
        }
        let _ = tx.send(Update::SendAction {
            peer: a.peer,
            root: a.root,
            user: a.user,
            name: short_name(sync.store(), a.user, 0),
            action: a.action,
        });
    }
    for m in applied.new_messages.iter().filter(|m| !m.out) {
        let user = m.from.unwrap_or(m.peer);
        if user.kind == PeerKind::User {
            let _ = tx.send(Update::SendAction {
                peer: m.peer,
                root: 0,
                user,
                name: String::new(),
                action: None,
            });
        }
    }
}

/// What changed reaches the screen: the chat list, the open chat, its pinned
/// bar.
async fn after_applied(
    sync: &mut Sync,
    applied: &Applied,
    open: Option<PeerKey>,
    shown: &mut Shown,
    shown_dialogs: usize,
    folders: &mut Folders,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<()> {
    if let Some(balance) = applied.stars_balance {
        let answer = profile::Answer::Stars(stars::Answer::Balance(balance));
        let _ = tx.send(Update::Profile(answer));
    }
    for update in &applied.polls {
        let me = sync.store().meta_i64("self_id").ok().flatten();
        if let Some((view, at)) = polls::changed(update, me.unwrap_or(0)) {
            sync.apply_poll(update, &at)?;
            let _ = tx.send(Update::Poll(polls::Answer::Changed(Box::new(view))));
        }
    }
    send_changed_me(sync.store(), tx);
    if !changed(applied) && !applied.filters_changed {
        return Ok(());
    }
    // Server transcriptions going on (`Transcribes::apply`).
    for (id, pending, text) in &applied.transcriptions {
        let found = if *pending {
            SERVER_TRANSCRIPTS.lock().unwrap().get(id).copied()
        } else {
            SERVER_TRANSCRIPTS.lock().unwrap().remove(id)
        };
        if let Some((peer, msg_id)) = found {
            if !*pending {
                let _ = sync.save_transcript(peer, msg_id, "server", text);
            }
            let _ = tx.send(Update::Transcript {
                peer,
                msg_id,
                state: if *pending {
                    TranscriptState::Partial(text.clone())
                } else {
                    TranscriptState::Done(text.clone())
                },
            });
        }
    }
    for &peer in &applied.lost_tops {
        if let Err(e) = sync.load_dialog_entry(peer).await {
            debug!("dialog entry after a deleted top: {e}");
        }
    }
    send_dialogs(sync.store(), shown_dialogs, folders, tx)?;
    send_draft_changes(applied, tx);
    if let Some(peer) = open {
        absorb_into_thread(shown, peer, &applied.new_messages);
        forget_in_thread(shown, &applied.deleted_channel_messages);
        let ids: Vec<i32> = if peer.kind == PeerKind::Channel {
            (applied.deleted_channel_messages.iter())
                .filter(|(p, _)| *p == peer)
                .map(|&(_, id)| id)
                .collect()
        } else {
            applied.deleted_common_messages.clone()
        };
        if !ids.is_empty() {
            let _ = tx.send(Update::Deleted { peer, ids });
        }
        let touched = applied.new_messages.iter().any(|m| m.peer == peer)
            || applied.edited + applied.deleted > 0
            || applied.marks_changed;
        if touched {
            send_history(sync.store(), peer, shown, None, tx)?;
        }
        if applied.pinned_messages.contains(&peer) {
            load_pinned(sync, peer, tx).await;
        }
    }
    Ok(())
}

/// Loads pages of the server's chat list until the `shown` first chats are confirmed
/// (or the list ends). Returns whether anything was loaded.
async fn confirm_dialogs(sync: &mut Sync, shown: usize) -> bool {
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

/// Drafts changed from another device go to the input fields.
fn send_draft_changes(applied: &Applied, tx: &mpsc::UnboundedSender<Update>) {
    for (peer, text) in &applied.draft_changes {
        let _ = tx.send(Update::Draft {
            peer: *peer,
            text: text.clone(),
        });
    }
}

/// tdesktop's `kSaveCloudDraftTimeout`: drafts go to the server this long after the
/// chat is left (changes in the meantime are batched).
const SAVE_CLOUD_DRAFT_DELAY: Duration = Duration::from_millis(1000);

async fn run(
    config: Config,
    paths: Paths,
    (mut commands, self_tx, server): (
        mpsc::UnboundedReceiver<Command>,
        mpsc::UnboundedSender<Command>,
        profile::reader::Server,
    ),
    tx: mpsc::UnboundedSender<Update>,
    pics: std::sync::mpsc::Sender<PicJob>,
    disk: crate::downloads::Shared,
) -> anyhow::Result<()> {
    // 1. The cached chat list, before any network.
    if let Some(dir) = paths.cache.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let store = Storage::open(&paths.cache)?;
    // How many chats the list shows (grows as it is scrolled down).
    let mut shown_dialogs = DIALOGS;
    let mut folders = Folders::new(tdr_data::cached_dialog_filters(&store).unwrap_or_default());
    send_dialogs(&store, shown_dialogs, &mut folders, &tx)?;
    send_me(&store, &tx);
    info!(elapsed = ?crate::STARTED.elapsed(), "data: cached chat list sent");

    let session = match std::fs::read(&paths.session) {
        Ok(d) => SessionData::from_bytes(&d).map_err(|e| {
            anyhow::anyhow!(
                "The saved session is damaged ({e}). Run `tdr login` once, then start the app again."
            )
        })?,
        Err(_) => anyhow::bail!(
            "Not logged in. Run `tdr login` once (the console client), then start the app again."
        ),
    };
    if !session.is_authorized() {
        anyhow::bail!("Not logged in. Run `tdr login` once, then start the app again.");
    }
    let client = Client::new(config, session);
    let _ = server.set((client.clone(), tokio::runtime::Handle::current()));
    let sync_clock = |client: &Client| {
        present::set_server_time_offset(
            client.server_time() - chrono::Utc::now().timestamp() as i32,
        );
    };
    sync_clock(&client);
    let save = |client: &Client| {
        if let Err(e) = client.save_session(&paths.session) {
            error!("session save: {e}");
        }
    };

    // The "Connecting..." state follows the home DC's connection.
    {
        let mut connected = client.connected();
        let tx = tx.clone();
        tokio::spawn(async move {
            loop {
                let now = *connected.borrow_and_update();
                if tx.send(Update::Connected(now)).is_err() || connected.changed().await.is_err() {
                    break;
                }
            }
        });
    }

    // 2. Catch up with the server.
    let mut sync = Sync::new(client.clone(), store)?;
    let started = std::time::Instant::now();
    let applied = sync.start().await?;
    sync_clock(&client);
    info!(elapsed = ?started.elapsed(), "synced");
    save(&client);
    send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
    send_draft_changes(&applied, &tx);
    send_me(sync.store(), &tx);
    // On-device speech models come through the active account's client.
    crate::speech::attach(paths.account, client.clone(), self_premium(sync.store()));
    // The folders, and more addresses of the DCs for the next connections.
    match sync.dialog_filters().await {
        Ok(list) => {
            folders.set(list);
            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
        }
        Err(e) => error!("folders: {e}"),
    }
    if let Err(e) = client.refresh_dc_options().await {
        error!("config: {e}");
    }
    save(&client);
    if COUNTRIES.get().is_none() {
        let list = tdr_data::login::countries(&client).await;
        if !list.is_empty() {
            let _ = COUNTRIES.set(list);
            send_me(sync.store(), &tx);
        }
    }
    // The shown part of the cached list may be stale below what the start refreshed.
    if confirm_dialogs(&mut sync, shown_dialogs).await {
        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
    }
    // `ApiWrap::requestMoreDialogsIfNeeded`: the whole archive, when some of it
    // never came.
    {
        let store = sync.store();
        let archived = store.meta_i64(tdr_data::ARCHIVE_COUNT_KEY)?.unwrap_or(0);
        if (store.dialogs(tdr_data::ARCHIVE_FOLDER, ARCHIVE_SCAN)?.len() as i64) < archived {
            let _ = self_tx.send(Command::PreloadArchive);
        }
    }
    // When to save drafts to the cloud. Drafts left unsaved last time (the app quit
    // first) go up right away.
    let mut cloud_save_at = sync
        .has_unsaved_drafts()
        .then(|| tokio::time::Instant::now() + SAVE_CLOUD_DRAFT_DELAY);

    // Userpics: from the file cache, or downloaded in the background (a few at once).
    let (pics_tx, mut pics_rx) = mpsc::unbounded_channel::<(PeerKey, i64, Option<Vec<u8>>)>();
    let downloads = Arc::new(tokio::sync::Semaphore::new(4));
    // Custom emoji files are small and many on screen at once: their own, wider
    // limit, so they never wait behind userpics (8 at a time measured best).
    let emoji_downloads = Arc::new(tokio::sync::Semaphore::new(8));
    let media_downloads = Arc::new(tokio::sync::Semaphore::new(4));
    // Files written to the disk have their own limit: big ones must not hold
    // up the chat's pictures.
    let disk_downloads = Arc::new(tokio::sync::Semaphore::new(4));
    let mut media_loading: HashSet<String> = HashSet::new();
    // Videos streaming now (one download per file, shared by its players).
    let mut streams: HashMap<String, std::sync::Weak<crate::stream::StreamFile>> = HashMap::new();
    // Uploads of recorded messages by their local copy's key, and the copies
    // cancelled (maybe before their file was ready).
    let mut uploads: HashMap<String, tokio::task::AbortHandle> = HashMap::new();
    let mut cancelled_uploads: HashSet<String> = HashSet::new();
    // Documents known without `getCustomEmojiDocuments` (the reactions'
    // animations, stickers): downloaded like custom emoji when one is painted.
    let known_docs: &'static std::sync::Mutex<HashMap<i64, tdr_data::tdr_tl::enums::Document>> =
        &KNOWN_DOCS;
    let mut loading: HashSet<i64> = HashSet::new();

    // 3. Commands and live updates.
    let mut open: Option<PeerKey> = None;
    // How many messages of the open chat are shown (grows as the user scrolls up).
    let mut shown = Shown::Latest(HISTORY);
    // Chats `OpenChatAt` went away from, with what they showed (`Back` returns).
    let mut back: Vec<(PeerKey, Shown)> = Vec::new();
    // What chats left this session showed (`History::scrollTopItem` keeps the
    // place in tdesktop): `ReopenChat` shows it again.
    let mut remembered: HashMap<PeerKey, Shown> = HashMap::new();
    let mut search_state = search::State::default();
    let mut profile_state = profile::State::default();
    let stickers_state = stickers::State::new(&paths);
    let _ = self_tx.send(Command::Search(search::Request::LoadChats));
    // The prices are there before anything offers Premium.
    let _ = self_tx.send(Command::LoadPremium);
    let mut logging_out = false;
    let mut online = Online::new();
    // The open channel's next short poll (`Updates::addActiveChat`).
    let mut poll_at: Option<tokio::time::Instant> = None;
    loop {
        // Replied and pinned messages the previews name ("pinned a voice
        // message"): the chat list too (`requestDependentMessageItem`).
        if resolve_stories(&sync, &client).await
            && let Some(peer) = open
        {
            send_history(sync.store(), peer, &shown, None, &tx)?;
        }
        if resolve_replies(&mut sync, open, &shown, &tx).await? {
            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
        }
        // Polled while open, as tdesktop's active chats.
        if open.is_none_or(|p| p.kind != PeerKind::Channel) {
            poll_at = None;
        } else if poll_at.is_none() {
            poll_at = Some(tokio::time::Instant::now() + Duration::from_secs(1));
        }
        preload_forums(&mut sync, &self_tx, shown_dialogs, &mut folders, &tx).await?;
        stories::step(&mut sync, &self_tx, &tx);
        tokio::select! {
            cmd = commands.recv() => {
                let Some(cmd) = cmd else { break };
                if matches!(cmd, Command::LogOut) {
                    tdr_data::login::log_out(&client, LOG_OUT_TIMEOUT).await;
                    logging_out = true;
                    break;
                }
                let (cmd, restore) = match cmd {
                    Command::ReopenChat(peer) => (Command::OpenChat(peer), true),
                    cmd => (cmd, false),
                };
                let timing = crate::profile::thread_log().then(|| {
                    let name = format!("{cmd:?}");
                    let name = name.split(['(', ' ', '{']).next().unwrap_or("").to_string();
                    (name, std::time::Instant::now())
                });
                match cmd {
                    Command::Search(request) => {
                        search::handle(request, &mut sync, &mut search_state, &self_tx, &tx)
                            .await?;
                    }
                    Command::Stickers(stickers::Request::Send(sending)) => {
                        let stickers::Sending { peer, what, reply_to, options, .. } = *sending;
                        match sync.send_from_panel(peer, &what, reply_to, &options).await {
                            Ok(applied) => {
                                absorb_into_thread(&mut shown, peer, &applied.new_messages);
                                send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                if open == Some(peer) {
                                    send_history(sync.store(), peer, &shown, None, &tx)?;
                                }
                            }
                            Err(e) => {
                                error!("send from panel: {e}");
                                let _ = tx.send(Update::Toast(format!("Not sent: {e}")));
                                let _ = tx.send(Update::SendFailed { peer, text: None });
                            }
                        }
                    }
                    Command::Stickers(request) => {
                        let input = match &request {
                            stickers::Request::SearchGifs { peer, .. } => sync.input_peer(*peer),
                            _ => None,
                        };
                        stickers_state.ask(&client, input, request, &tx);
                    }
                    Command::Poll(polls::Request::Got(updates, poll)) => {
                        let applied = sync.feed((*updates).clone()).await?;
                        after_applied(&mut sync, &applied, open, &mut shown, shown_dialogs, &mut folders, &tx).await?;
                        if let Some(poll) = poll {
                            let _ = tx.send(Update::Poll(polls::Answer::Done(poll, None)));
                        }
                    }
                    Command::Poll(request) => {
                        let input = request.peer().and_then(|p| sync.input_peer(p));
                        polls::ask(client.clone(), input, request, self_tx.clone(), tx.clone());
                    }
                    Command::Profile(request) => {
                        // The full info of the person whose chat is open: what stands
                        // over its messages (a bot's text, a greeting) comes from it.
                        let about = request.of_person().filter(|p| open == Some(*p));
                        let changed = profile::handle(
                            request,
                            &mut sync,
                            &mut profile_state,
                            &mut folders.profiles,
                            &mut search_state,
                            &self_tx,
                            &tx,
                        )
                        .await?;
                        if changed {
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        }
                        if let Some(peer) = about
                            && !matches!(shown, Shown::Thread { .. })
                        {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                            if let Some(item) = chat_info(sync.store(), peer) {
                                let _ = tx.send(Update::ChatInfo(Box::new(item)));
                            }
                        }
                    }
                    Command::StoriesLoaded(loaded) => {
                        let now = sync.client().server_time();
                        if let Err(e) = sync.apply_loaded_stories(&loaded, now) {
                            error!("stories: {e}");
                        }
                    }
                    Command::ChatAction { peer, action } => {
                        match sync.chat_action(peer, action).await {
                            Ok(_) => {
                                send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                search_state.changed(&sync, &tx)?;
                            }
                            Err(e) => {
                                error!("chat action: {e}");
                                let _ = tx.send(Update::Toast(e.to_string()));
                            }
                        }
                    }
                    Command::Refresh => {
                        if let Some(previous) = open.take() {
                            remembered.insert(
                                previous,
                                keep_shown(std::mem::replace(&mut shown, Shown::Latest(HISTORY))),
                            );
                        }
                        folders.active = 0;
                        folders.sent = None;
                        folders.state_sent = None;
                        // The new window knows nothing of the archive.
                        folders.archive_sent = None;
                        folders.archive_open = false;
                        folders.communities.clear();
                        folders.profiles.clear();
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        send_me(sync.store(), &tx);
                        stories::send(&sync, &tx);
                        let _ = tx.send(Update::Connected(*client.connected().borrow()));
                    }
                    Command::SetMuted { peer, mute } => match sync.set_muted(peer, mute).await {
                        Ok(()) => send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?,
                        Err(e) => error!("mute: {e}"),
                    },
                    Command::SetTopicMuted { peer, topic, mute } => {
                        match sync.set_topic_muted(peer, topic, mute).await {
                            Ok(()) => {
                                let _ = self_tx.send(Command::OpenForum(peer));
                            }
                            Err(e) => error!("mute topic: {e}"),
                        }
                    }
                    Command::SelectFolder(id) => {
                        folders.active = id;
                        if folders.filter(id).is_none() {
                            folders.active = 0;
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                    }
                    Command::OpenArchive => {
                        folders.archive_open = true;
                        folders.archive_shown = DIALOGS;
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        if !sync.archive_complete() {
                            match sync.load_more_archive().await {
                                Ok(_) => send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?,
                                Err(e) => error!("archive: {e}"),
                            }
                        }
                    }
                    Command::CloseArchive => folders.archive_open = false,
                    Command::WatchCommunity { peer, on } => {
                        folders.communities.retain(|p| *p != peer);
                        if on {
                            folders.communities.push(peer);
                            community::send(sync.store(), &[peer], &tx)?;
                            if let Err(e) = community::load(&mut sync, peer).await {
                                error!("community: {e}");
                            }
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        }
                    }
                    Command::CollapseCommunity { peer, on } => {
                        match sync.toggle_community_collapsed(peer, on).await {
                            Ok(applied) => send_draft_changes(&applied, &tx),
                            Err(e) => {
                                error!("community: {e}");
                                let _ = tx.send(Update::Toast(e.to_string()));
                            }
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                    }
                    Command::Nothing => {}
                    Command::PreloadArchive => match sync.load_more_archive().await {
                        Ok(n) => {
                            if n > 0 && !sync.archive_complete() {
                                let _ = self_tx.send(Command::PreloadArchive);
                            }
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        }
                        Err(e) => error!("archive: {e}"),
                    },
                    Command::OpenComments { channel, post } => {
                        match sync.discussion(channel, post).await {
                            Ok(Some((group, roots))) => {
                                let root = roots.last().map_or(0, |m| m.id);
                                if let Some(previous) = open {
                                    back.push((previous, std::mem::replace(&mut shown, Shown::Latest(HISTORY))));
                                }
                                open = Some(group);
                                if let Some(item) = chat_info(sync.store(), group) {
                                    let _ = tx.send(Update::ChatInfo(Box::new(item)));
                                }
                                let (rows, count, done) = match sync.replies_page(group, root, 0, 0, WINDOW_PAGE).await {
                                    Ok((rows, count)) => {
                                        let done = (rows.len() as i32) < WINDOW_PAGE;
                                        (rows, count, done)
                                    }
                                    Err(e) => {
                                        error!("comments: {e}");
                                        (Vec::new(), 0, true)
                                    }
                                };
                                let _ = tx.send(Update::ThreadCount { peer: group, root, count });
                                shown = Shown::Thread {
                                    root,
                                    saved: None,
                                    rows,
                                    older_done: done,
                                    newer_done: true,
                                    roots,
                                };
                                send_history(sync.store(), group, &shown, None, &tx)?;
                            }
                            Ok(None) => {
                                let _ = tx.send(Update::CommentsFailed { channel });
                            }
                            Err(e) => {
                                error!("discussion: {e}");
                                if crate::profile::thread_log() {
                                    let cached = sync.store().message(channel, post).ok().flatten();
                                    eprintln!(
                                        "[thread] discussion failed: channel={channel:?} post={post} cached={} open={:?}",
                                        cached.is_some(),
                                        open
                                    );
                                }
                                // `showRepliesForMessage`'s fail: a toast for the
                                // known errors only (a post whose discussion copy is
                                // gone answers MSG_ID_INVALID in tdesktop too).
                                let error = e.to_string();
                                let toast = if error.contains("CHANNEL_PRIVATE")
                                    || error.contains("USER_BANNED_IN_CHANNEL")
                                {
                                    Some("Sorry, this group is not accessible.")
                                } else if error.contains("MSG_ID_INVALID") {
                                    Some("Message doesn't exist.")
                                } else {
                                    None
                                };
                                if let Some(text) = toast {
                                    let _ = tx.send(Update::Toast(text.into()));
                                }
                                let _ = tx.send(Update::CommentsFailed { channel });
                            }
                        }
                    }
                    Command::OpenThread { peer, root, msg_id } => {
                        // The thread open already, at another message: a post's
                        // comments keep their way back and the post over them.
                        let mut roots_were = Vec::new();
                        let same = open == Some(peer)
                            && match &mut shown {
                                Shown::Thread { root: r, roots, .. } if *r == root => {
                                    roots_were = std::mem::take(roots);
                                    true
                                }
                                _ => false,
                            };
                        // From the topics list, like a chat from the chat list: no
                        // way back to the chat open before.
                        if !same && let Some(previous) = open.take() {
                            remembered.insert(
                                previous,
                                keep_shown(std::mem::replace(&mut shown, Shown::Latest(HISTORY))),
                            );
                        }
                        if !same {
                            back.clear();
                        }
                        open = Some(peer);
                        if let Some(item) = chat_info(sync.store(), peer) {
                            let _ = tx.send(Update::ChatInfo(Box::new(item)));
                        }
                        // Around the asked message, or from the newest ones.
                        let page = match msg_id {
                            Some(id) => {
                                sync.replies_page(peer, root, id, -WINDOW_PAGE, WINDOW_PAGE * 2).await
                            }
                            None => sync.replies_page(peer, root, 0, 0, WINDOW_PAGE).await,
                        };
                        let (rows, count, done) = match page {
                            Ok((rows, count)) => {
                                let done = msg_id.is_none() && (rows.len() as i32) < WINDOW_PAGE;
                                (rows, count, done)
                            }
                            Err(e) => {
                                error!("topic: {e}");
                                (Vec::new(), 0, true)
                            }
                        };
                        let _ = tx.send(Update::ThreadCount { peer, root, count });
                        shown = Shown::Thread {
                            root,
                            saved: None,
                            newer_done: msg_id.is_none() || rows.is_empty(),
                            rows,
                            older_done: done,
                            roots: roots_were,
                        };
                        send_history(sync.store(), peer, &shown, msg_id, &tx)?;
                    }
                    Command::OpenSaved { from } => {
                        let me = PeerKey::user(sync.store().meta_i64("self_id").ok().flatten().unwrap_or(0));
                        if let Some(previous) = open {
                            back.push((previous, std::mem::replace(&mut shown, Shown::Latest(HISTORY))));
                        }
                        open = Some(me);
                        if let Some(item) = chat_info(sync.store(), me) {
                            let _ = tx.send(Update::ChatInfo(Box::new(item)));
                        }
                        let root = saved_root(from);
                        let (rows, count, failed) = match thread_page(&mut sync, me, (root, Some(from)), 0, 0).await {
                            Ok((rows, count)) => (rows, count, false),
                            Err(e) => {
                                error!("saved: {e}");
                                (Vec::new(), 0, true)
                            }
                        };
                        let _ = tx.send(Update::ThreadCount { peer: me, root, count });
                        shown = Shown::Thread {
                            root,
                            saved: Some(from),
                            older_done: failed || rows.len() as i32 >= count,
                            rows,
                            newer_done: true,
                            roots: Vec::new(),
                        };
                        send_history(sync.store(), me, &shown, None, &tx)?;
                    }
                    Command::OpenForum(peer) => match sync.forum_topics(peer, TOPICS_PAGE).await {
                        Ok(topics) => {
                            remember_forum(sync.store(), peer, Some(&topics));
                            // Its header's members (`_subsectionTopBar`).
                            load_full(&mut sync, peer, shown_dialogs, &mut folders, &tx).await?;
                            let ctx = Context::load(sync.store());
                            let topics = topic_items(sync.store(), peer, &topics, &ctx);
                            let _ = tx.send(Update::Topics { peer, topics });
                        }
                        Err(e) => error!("topics: {e}"),
                    },
                    Command::Join(peer) => {
                        match sync.join(peer).await {
                            Ok(Ok(applied)) => send_draft_changes(&applied, &tx),
                            Ok(Err(kind)) => {
                                let channel = sync
                                    .store()
                                    .peer(peer)
                                    .ok()
                                    .flatten()
                                    .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Channel);
                                if let Some(text) = join_error_text(&kind, channel) {
                                    let _ = tx.send(Update::Toast(text.into()));
                                }
                            }
                            Err(e) => error!("join: {e}"),
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        if let Some(item) = chat_info(sync.store(), peer) {
                            let _ = tx.send(Update::ChatInfo(Box::new(item)));
                        }
                        if open == Some(peer) {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::WindowActive(active) => {
                        online.window_active = active;
                        online.update(&mut sync, false).await;
                    }
                    // Asked for in a task: a slow answer (the server's -500s took
                    // ten seconds) held every command after it, scrolled-to
                    // history included.
                    Command::ViewMessages { peer, ids } => {
                        if let Some(input) = sync.input_peer(peer) {
                            let (client, back) = (client.clone(), self_tx.clone());
                            tokio::spawn(async move {
                                match tdr_data::fetch_message_views(&client, input, ids.clone()).await {
                                    Ok(answer) => {
                                        let _ = back.send(Command::ViewsLoaded {
                                            peer,
                                            ids,
                                            answer: Box::new(answer),
                                        });
                                    }
                                    Err(e) => error!("views: {e}"),
                                }
                            });
                        }
                    }
                    Command::ViewsLoaded { peer, ids, answer } => {
                        match sync.apply_message_views(peer, &ids, *answer) {
                            Ok(applied) => {
                                if applied.edited > 0 && open == Some(peer) {
                                    send_history(sync.store(), peer, &shown, None, &tx)?;
                                }
                            }
                            Err(e) => error!("views: {e}"),
                        }
                    }
                    Command::ReadThread { peer, root, max_id } => {
                        if let Err(e) = sync.read_discussion(peer, root, max_id).await {
                            error!("read thread: {e}");
                        }
                        // A forum's topics and the chat's own counter.
                        let forum = sync
                            .store()
                            .peer(peer)
                            .ok()
                            .flatten()
                            .is_some_and(|p| describe::peer_info(&p).forum);
                        if forum {
                            if let Err(e) = sync.request_dialog_entry(peer).await {
                                error!("dialog: {e}");
                            }
                            match sync.forum_topics(peer, TOPICS_PAGE).await {
                                Ok(topics) => {
                                    remember_forum(sync.store(), peer, Some(&topics));
                                    let ctx = Context::load(sync.store());
                                    let topics = topic_items(sync.store(), peer, &topics, &ctx);
                                    let _ = tx.send(Update::Topics { peer, topics });
                                }
                                Err(e) => error!("topics: {e}"),
                            }
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        }
                    }
                    Command::BotCallback { peer, msg_id, data } => {
                        match sync.bot_callback(peer, msg_id, data).await {
                            Ok((message, _alert, url)) => {
                                if let Some(text) = message.filter(|t| !t.is_empty()) {
                                    let _ = tx.send(Update::Toast(text));
                                }
                                if let Some(url) = url {
                                    let _ = tx.send(Update::OpenUrl(url));
                                }
                            }
                            Err(e) => error!("bot callback: {e}"),
                        }
                        let _ = tx.send(Update::BotAnswered { peer, msg_id });
                    }
                    Command::Pin {
                        peer,
                        id,
                        unpin,
                        silent,
                        one_side,
                    } => {
                        match sync.update_pinned(peer, id, unpin, silent, one_side).await {
                            Ok(applied) => send_draft_changes(&applied, &tx),
                            Err(e) => {
                                error!("pin: {e}");
                                let _ = tx.send(Update::Toast(format!("Couldn't pin: {e}")));
                            }
                        }
                        load_pinned(&mut sync, peer, &tx).await;
                        if open == Some(peer) {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::Delete { peer, ids, revoke } => {
                        let gone: Vec<_> = ids.iter().map(|&id| (peer, id)).collect();
                        forget_in_thread(&mut shown, &gone);
                        let at_once = |sync: &Sync, _: &Applied| {
                            if open == Some(peer) {
                                let _ = tx.send(Update::Deleted {
                                    peer,
                                    ids: ids.clone(),
                                });
                                let _ = send_history(sync.store(), peer, &shown, None, &tx);
                            }
                        };
                        match sync.delete_messages(peer, &ids, revoke, at_once).await {
                            Ok(applied) => {
                                after_applied(
                                    &mut sync,
                                    &applied,
                                    open,
                                    &mut shown,
                                    shown_dialogs,
                                    &mut folders,
                                    &tx,
                                )
                                .await?;
                            }
                            Err(e) => {
                                error!("delete: {e}");
                                let _ = tx.send(Update::Toast(format!("Couldn't delete: {e}")));
                                // They are still on the server: back again.
                                if let Err(e) = sync.fetch_messages(peer, &ids).await {
                                    error!("messages not deleted: {e}");
                                }
                                if let Err(e) = sync.load_dialog_entry(peer).await {
                                    error!("chat of messages not deleted: {e}");
                                }
                                send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                if open == Some(peer) {
                                    send_history(sync.store(), peer, &shown, None, &tx)?;
                                }
                            }
                        }
                    }
                    Command::DeleteDays {
                        peer,
                        from,
                        till,
                        revoke,
                    } => match sync.delete_days(peer, (from, till), revoke).await {
                        Ok(applied) => {
                            after_applied(
                                &mut sync,
                                &applied,
                                open,
                                &mut shown,
                                shown_dialogs,
                                &mut folders,
                                &tx,
                            )
                            .await?;
                        }
                        Err(e) => {
                            error!("delete days: {e}");
                            let _ = tx.send(Update::Toast(format!("Couldn't delete: {e}")));
                        }
                    },
                    Command::Edit {
                        peer,
                        id,
                        text,
                        entities,
                    } => {
                        let error = match sync.edit_message(peer, id, &text, &entities).await {
                            Ok(applied) => {
                                after_applied(
                                    &mut sync,
                                    &applied,
                                    open,
                                    &mut shown,
                                    shown_dialogs,
                                    &mut folders,
                                    &tx,
                                )
                                .await?;
                                None
                            }
                            Err(e) => {
                                error!("edit: {e}");
                                Some(e.to_string())
                            }
                        };
                        let _ = tx.send(Update::Edited { peer, id, error });
                    }
                    Command::Forward {
                        to,
                        forward,
                        top_id,
                        toast,
                    } => match sync.forward_messages(to, &forward, top_id).await {
                        Ok(applied) => {
                            after_applied(
                                &mut sync,
                                &applied,
                                open,
                                &mut shown,
                                shown_dialogs,
                                &mut folders,
                                &tx,
                            )
                            .await?;
                            if let Some(text) = toast {
                                let _ = tx.send(Update::Toast(text));
                            }
                        }
                        Err(e) => {
                            error!("forward: {e}");
                            let _ = tx.send(Update::Toast(format!("Couldn't forward: {e}")));
                        }
                    },
                    Command::ForwardTargets => {
                        let (list, in_folders) = forward_targets(sync.store(), &folders)?;
                        let _ = tx.send(Update::ForwardTargets {
                            list,
                            folders: in_folders,
                        });
                    }
                    Command::Share {
                        to,
                        what,
                        comment,
                        toast,
                    } => {
                        let mut failed = None;
                        for (peer, topic) in to {
                            // In a topic a message replies to its root.
                            let reply = topic.filter(|t| *t != 1).map(|t| tdr_data::OutReply {
                                msg_id: t,
                                top_id: Some(t),
                                quote: None,
                            });
                            let mut all = Vec::new();
                            if let Shared::Link(link) = &what {
                                let (text, entities) = under_link(link, comment.as_ref());
                                let reply = reply.clone();
                                all.push(sync.share_text(peer, &text, &entities, reply).await);
                            } else if let Some((text, entities)) = &comment {
                                let reply = reply.clone();
                                all.push(sync.share_text(peer, text, entities, reply).await);
                            }
                            let topic = topic.filter(|t| *t != 1);
                            match &what {
                                Shared::Messages(forward) => {
                                    all.push(sync.forward_messages(peer, forward, topic).await);
                                }
                                Shared::Link(_) => {}
                                Shared::Picture { png, caption } => {
                                    let name = "image.png";
                                    let file =
                                        tdr_data::upload_file(&client, png, name, &|_| {}).await;
                                    all.push(match file {
                                        Ok(file) => {
                                            sync.send_photo(peer, file, caption, reply).await
                                        }
                                        Err(e) => Err(e),
                                    });
                                }
                            }
                            for result in all {
                                match result {
                                    Ok(applied) => {
                                        after_applied(
                                            &mut sync,
                                            &applied,
                                            open,
                                            &mut shown,
                                            shown_dialogs,
                                            &mut folders,
                                            &tx,
                                        )
                                        .await?;
                                    }
                                    Err(e) => {
                                        error!("share: {e}");
                                        failed = Some(format!("Couldn't send: {e}"));
                                    }
                                }
                            }
                        }
                        let _ = tx.send(Update::Toast(failed.unwrap_or(toast)));
                    }
                    Command::ShareTopics(peer) => {
                        let topics = match sync.forum_topics(peer, TOPICS_PAGE).await {
                            Ok(topics) => {
                                let ctx = Context::load(sync.store());
                                topic_items(sync.store(), peer, &topics, &ctx)
                            }
                            Err(e) => {
                                error!("topics: {e}");
                                Vec::new()
                            }
                        };
                        let _ = tx.send(Update::ShareTopics { peer, topics });
                    }
                    Command::PostLink { peer, id } => {
                        let row = sync.store().peer(peer)?;
                        let name = row.as_ref().and_then(describe::username);
                        let _ = tx.send(Update::PostLink(post_link(peer, id, name)));
                    }
                    Command::SaveSendAs { peer, chosen } => {
                        if let Err(e) = sync.save_send_as(peer, chosen).await {
                            error!("send as: {e}");
                        }
                    }
                    Command::Leave(peer) => {
                        match sync.leave(peer).await {
                            Ok(applied) => send_draft_changes(&applied, &tx),
                            Err(e) => {
                                error!("leave: {e}");
                                let _ = tx.send(Update::Toast(format!("Couldn't leave: {e}")));
                            }
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                    }
                    Command::SetPhoneHidden(hidden) => {
                        if let Err(e) = sync.set_phone_hidden(hidden) {
                            error!("phone setting: {e}");
                        }
                        send_me(sync.store(), &tx);
                    }
                    Command::ArchiveInMenu(in_menu) => {
                        if let Err(e) = sync.set_archive_in_menu(in_menu) {
                            error!("archive setting: {e}");
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                    }
                    Command::LoadMoreDialogs if folders.archive_open => {
                        folders.archive_shown += DIALOGS_STEP;
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        if !sync.archive_complete() {
                            match sync.load_more_archive().await {
                                Ok(_) => send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?,
                                Err(e) => error!("archive: {e}"),
                            }
                        }
                    }
                    Command::LoadMoreDialogs => {
                        shown_dialogs += DIALOGS_STEP;
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        if confirm_dialogs(&mut sync, shown_dialogs).await {
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        }
                    }
                    Command::ReorderPinned(order) => {
                        if let Err(e) = sync.reorder_pinned(order).await {
                            error!("pinned order: {e}");
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                    }
                    Command::OpenChat(peer) => {
                        back.clear();
                        if let Some(previous) = open.filter(|p| *p != peer) {
                            remembered.insert(
                                previous,
                                keep_shown(std::mem::replace(&mut shown, Shown::Latest(HISTORY))),
                            );
                        }
                        open = Some(peer);
                        // Where it was left: the same messages (a page more, so new
                        // ones at the bottom never push the shown ones out).
                        shown = match (restore, remembered.remove(&peer)) {
                            (true, Some(Shown::Latest(count))) => Shown::Latest(count + HISTORY),
                            (true, Some(window)) => window,
                            _ => Shown::Latest(open_count(sync.store(), peer)),
                        };
                        send_history(sync.store(), peer, &shown, None, &tx)?;
                        load_unread_reactions(&mut sync, peer, &tx).await;
                        if let Shown::Latest(count) = shown {
                            match sync.history(peer, count).await {
                                Ok(_) => send_history(sync.store(), peer, &shown, None, &tx)?,
                                Err(e) => error!("history: {e}"),
                            }
                        }
                        match sync.finish_previews(peer, HISTORY).await {
                            Ok(true) => send_history(sync.store(), peer, &shown, None, &tx)?,
                            Ok(false) => {}
                            Err(e) => error!("previews: {e}"),
                        }
                        // A private chat's status, fresh from the server.
                        if let Err(e) = sync.refresh_user(peer).await {
                            error!("user: {e}");
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        // Supergroups and channels: the full info (members, gifts).
                        load_full(&mut sync, peer, shown_dialogs, &mut folders, &tx).await?;
                        // A person's: what stands over the messages, whether they are blocked.
                        if peer.kind == PeerKind::User {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                            if let Some(item) = chat_info(sync.store(), peer) {
                                let _ = tx.send(Update::ChatInfo(Box::new(item)));
                            }
                        }
                        // A supergroup's admins for the badges by the names.
                        if load_admins(&mut sync, peer).await {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::Transcribe {
                        peer,
                        msg_id,
                        local,
                        refreshed,
                    } => {
                        let send = |state| {
                            let _ = tx.send(Update::Transcript {
                                peer,
                                msg_id,
                                state,
                            });
                        };
                        if let Some(text) = tdr_data::cached_transcript(
                            sync.store(),
                            peer,
                            msg_id,
                            &transcript_variant(local),
                        ) {
                            send(TranscriptState::Done(text));
                            continue;
                        }
                        if refreshed && let Err(e) = sync.fetch_messages(peer, &[msg_id]).await {
                            error!("transcription: {e}");
                        }
                        if local {
                            let Some(loc) = voice_file(sync.store(), peer, msg_id) else {
                                send(TranscriptState::Failed("No voice message here.".into()));
                                continue;
                            };
                            let (client, tx, back) = (client.clone(), tx.clone(), self_tx.clone());
                            tokio::spawn(async move {
                                let bytes = match tdr_data::media::download(&client, &loc).await {
                                    Ok(bytes) => bytes,
                                    Err(e) if !refreshed && tdr_data::media::is_file_reference_error(&e) => {
                                        let _ = back.send(Command::Transcribe {
                                            peer,
                                            msg_id,
                                            local,
                                            refreshed: true,
                                        });
                                        return;
                                    }
                                    Err(e) => {
                                        let _ = tx.send(Update::Transcript {
                                            peer,
                                            msg_id,
                                            state: TranscriptState::Failed(format!("Couldn't download it: {e}")),
                                        });
                                        return;
                                    }
                                };
                                crate::transcribe::start((peer, msg_id), bytes, move |event| {
                                    use crate::transcribe::Event as E;
                                    let send = |state| {
                                        let _ = tx.send(Update::Transcript { peer, msg_id, state });
                                    };
                                    match event {
                                        E::Partial(text) => {
                                            let _ = tx.send(Update::Transcript {
                                                peer,
                                                msg_id,
                                                state: TranscriptState::Partial(text),
                                            });
                                        }
                                        E::Done(text) => {
                                            let _ = back.send(Command::TranscriptDone { peer, msg_id, text });
                                        }
                                        E::Failed(e) => {
                                            tracing::warn!("local transcription: {e}");
                                            send(TranscriptState::Failed(format!("Couldn't transcribe: {e}")));
                                        }
                                        E::TooLong => send(TranscriptState::Failed(
                                            "This voice message is too long.".into(),
                                        )),
                                        E::Stopped => send(TranscriptState::Stopped),
                                        E::Unavailable => send(TranscriptState::Unavailable),
                                    }
                                });
                            });
                        } else {
                            match sync.transcribe_audio(peer, msg_id).await {
                                Ok(t) => {
                                    // `ShowTrialTranscribesToast`; none left: locked
                                    // until the week's refresh.
                                    if let Some((left, until)) = t.trial {
                                        let over = if left <= 0 { i64::from(until) } else { 0 };
                                        let _ = sync.set_trials_over(over);
                                        let _ = tx.send(Update::TranscribeTrials {
                                            left: Some(left),
                                            until: i64::from(until),
                                        });
                                    }
                                    if t.pending {
                                        SERVER_TRANSCRIPTS.lock().unwrap().insert(t.id, (peer, msg_id));
                                        send(TranscriptState::Partial(t.text));
                                    } else {
                                        let _ = sync.save_transcript(peer, msg_id, "server", &t.text);
                                        send(TranscriptState::Done(t.text));
                                    }
                                }
                                // Without Premium, `FLOOD_WAIT_X` is the week's free
                                // transcriptions used up: X seconds to their refresh.
                                Err(e) if flood_seconds(&e).is_some() && !self_premium(sync.store()) => {
                                    let until = chrono::Utc::now().timestamp()
                                        + flood_seconds(&e).unwrap_or(0);
                                    let _ = sync.set_trials_over(until);
                                    let _ = tx.send(Update::TranscribeTrials {
                                        left: Some(0),
                                        until,
                                    });
                                    send(TranscriptState::Failed("Failed".into()));
                                }
                                Err(e) if !refreshed && tdr_data::media::is_file_reference_error(&e) => {
                                    let _ = self_tx.send(Command::Transcribe {
                                        peer,
                                        msg_id,
                                        local,
                                        refreshed: true,
                                    });
                                }
                                Err(e) => send(TranscriptState::Failed(transcribe_error(&e))),
                            }
                        }
                    }
                    Command::TranscriptDone { peer, msg_id, text } => {
                        if let Err(e) = sync.save_transcript(peer, msg_id, &transcript_variant(true), &text) {
                            error!("transcription: {e}");
                        }
                        let heard = !text.trim().is_empty();
                        let _ = tx.send(Update::Transcript {
                            peer,
                            msg_id,
                            state: TranscriptState::Done(text),
                        });
                        // Listened only once there is text: an incoming voice
                        // message not played yet (`markContentsRead`).
                        let unread = sync.store().message(peer, msg_id).ok().flatten().is_some_and(|m| {
                            !m.out && describe::message_info(&m).media_unread
                        });
                        if heard && unread {
                            match sync.read_message_contents(peer, &[msg_id]).await {
                                Ok(_) => {
                                    send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                    if open == Some(peer) {
                                        send_history(sync.store(), peer, &shown, None, &tx)?;
                                    }
                                }
                                Err(e) => error!("read contents: {e}"),
                            }
                        }
                    }
                    Command::ReadContents { peer, ids } => {
                        match sync.read_message_contents(peer, &ids).await {
                            Ok(_) => {
                                send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                if open == Some(peer) {
                                    send_history(sync.store(), peer, &shown, None, &tx)?;
                                }
                            }
                            Err(e) => error!("read contents: {e}"),
                        }
                        load_unread_reactions(&mut sync, peer, &tx).await;
                    }
                    Command::Read { peer, max_id } => match sync.read_history(peer, max_id).await {
                        Ok(_) => send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?,
                        Err(e) => error!("read: {e}"),
                    },
                    Command::LoadCustomEmoji(_) => {}
                    Command::LoadMedia(..)
                    | Command::Download { .. }
                    | Command::CancelDownload(_)
                    | Command::LoadDownloads
                    | Command::DeleteDownloads(_)
                    | Command::LoadDocument { .. }
                    | Command::StreamVideo { .. } => {}
                    Command::LoadReactions => {
                        let client = client.clone();
                        let tx = tx.clone();
                        let known = known_docs;
                        tokio::spawn(async move {
                            match tdr_data::reactions::available(&client).await {
                                Ok((list, raw)) => {
                                    *REACTION_ORDER.lock().unwrap() =
                                        list.iter().map(|r| r.emoticon.clone()).collect();
                                    {
                                        let mut known = known.lock().unwrap();
                                        for doc in raw {
                                            if let tdr_data::tdr_tl::enums::Document::Document(d) = &doc {
                                                known.insert(d.id, doc);
                                            }
                                        }
                                    }
                                    let top = tdr_data::reactions::top(&client)
                                        .await
                                        .map_err(|e| tracing::debug!("top reactions: {e}"))
                                        .unwrap_or_default();
                                    let recent = tdr_data::reactions::recent(&client)
                                        .await
                                        .map_err(|e| tracing::debug!("recent reactions: {e}"))
                                        .unwrap_or_default();
                                    let tags = tdr_data::reactions::default_tags(&client)
                                        .await
                                        .map_err(|e| tracing::debug!("default tags: {e}"))
                                        .unwrap_or_default();
                                    let my_tags = tdr_data::reactions::saved_tags(&client)
                                        .await
                                        .map_err(|e| tracing::debug!("saved tags: {e}"))
                                        .unwrap_or_default();
                                    let _ = tx.send(Update::AvailableReactions {
                                        list,
                                        top,
                                        recent,
                                        tags,
                                        my_tags,
                                    });
                                }
                                Err(e) => tracing::debug!("available reactions: {e}"),
                            }
                        });
                    }
                    Command::LoadEmojiGroups => stickers_state.emoji_groups(&client, &tx),
                    Command::RefreshEmojiKeywords { languages, versions } => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            let remote = match tdr_data::emoji_keywords::languages(&client, languages).await {
                                Ok(remote) => remote,
                                Err(e) => {
                                    tracing::debug!("emoji keywords languages: {e}");
                                    return;
                                }
                            };
                            for lang in &remote {
                                let version = versions
                                    .iter()
                                    .find(|(l, _)| l == lang)
                                    .map_or(0, |(_, v)| *v);
                                match tdr_data::emoji_keywords::difference(&client, lang, version).await {
                                    Ok(d) if d.lang_code == *lang => {
                                        let _ = tx.send(Update::EmojiKeywords {
                                            remote: remote.clone(),
                                            lang: lang.clone(),
                                            version: d.version,
                                            changes: d.changes,
                                        });
                                    }
                                    Ok(_) => {}
                                    Err(e) => tracing::debug!("emoji keywords: {e}"),
                                }
                            }
                        });
                    }
                    Command::LoadEmojiSets => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            match load_emoji_sets(&client).await {
                                Ok((installed, featured)) => {
                                    let _ = tx.send(Update::EmojiSets { installed, featured });
                                }
                                Err(e) => tracing::debug!("emoji sets: {e}"),
                            }
                        });
                    }
                    Command::LoadEmojiSet(set) => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            let found = tdr_data::emoji_sets::sticker_set(&client, &set)
                                .await
                                .ok()
                                .and_then(|r| tdr_data::emoji_sets::full_set(&r))
                                .inspect(|f| f.documents.iter().for_each(know_document))
                                .map(|f| emoji_set_of(&f));
                            let _ = tx.send(Update::EmojiSetLoaded { set, found });
                        });
                    }
                    Command::ToggleEmojiSet { set, install } => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            let done = if install {
                                tdr_data::emoji_sets::install_set(&client, &set).await
                            } else {
                                tdr_data::emoji_sets::uninstall_set(&client, &set).await
                            };
                            if let Err(e) = done {
                                tracing::debug!("emoji set: {e}");
                            }
                            if let Ok((installed, featured)) = load_emoji_sets(&client).await {
                                let _ = tx.send(Update::EmojiSets { installed, featured });
                            }
                        });
                    }
                    // Not in the file cache (the file thread looked): fetch the
                    // documents (`getCustomEmojiDocuments`) and download the files.
                    Command::FetchCustomEmoji(ids) => {
                        let ids: Vec<i64> = ids.into_iter().filter(|id| loading.insert(*id)).collect();
                        let (known, ids) = {
                            let map = known_docs.lock().unwrap();
                            let known: Vec<tdr_data::tdr_tl::enums::Document> =
                                ids.iter().filter_map(|id| map.get(id).cloned()).collect();
                            let rest: Vec<i64> =
                                ids.into_iter().filter(|id| !map.contains_key(id)).collect();
                            (known, rest)
                        };
                        if !ids.is_empty() || !known.is_empty() {
                            let client = client.clone();
                            let done = pics.clone();
                            let downloads = emoji_downloads.clone();
                            let tx = tx.clone();
                            let refresh = self_tx.clone();
                            tokio::spawn(async move {
                                let mut docs = known;
                                if !ids.is_empty() {
                                    match tdr_data::emoji_sets::custom_emoji_documents(&client, &ids).await {
                                        Ok(more) => docs.extend(more),
                                        Err(e) => {
                                            tracing::debug!("custom emoji documents: {e}");
                                            for id in ids {
                                                let _ = tx.send(Update::CustomEmojiFailed(id));
                                            }
                                        }
                                    }
                                }
                                let mut tasks = Vec::new();
                                for raw in docs {
                                    let Some(doc) = tdr_data::emoji_sets::emoji_document(&raw) else {
                                        continue;
                                    };
                                    let blob = tdr_data::emoji_sets::encode(&raw);
                                    let client = client.clone();
                                    let done = done.clone();
                                    let downloads = downloads.clone();
                                    let tx = tx.clone();
                                    let refresh = refresh.clone();
                                    tasks.push(tokio::spawn(async move {
                                        let _permit = downloads.acquire().await;
                                        let known = KNOWN_ORIGINS.lock().unwrap().contains_key(&doc.id);
                                        let mut blob = blob;
                                        let mut loaded = tdr_data::emoji_sets::download_document(&client, &doc).await;
                                        // A sticker of a kept set: a new reference comes
                                        // from the set.
                                        if let Err(e) = &loaded
                                            && !known
                                            && doc.set.is_some()
                                            && tdr_data::media::is_file_reference_error(e)
                                        {
                                            let sticker = tdr_data::stickers::Known::sticker(&doc);
                                            if let Ok(Some(raw)) =
                                                tdr_data::stickers::refreshed(&client, &sticker).await
                                                && let Some(doc) = tdr_data::emoji_sets::emoji_document(&raw)
                                            {
                                                know_document(&raw);
                                                blob = tdr_data::emoji_sets::encode(&raw);
                                                loaded = tdr_data::emoji_sets::download_document(&client, &doc).await;
                                            }
                                        }
                                        match loaded {
                                            Ok(bytes) => {
                                                let _ = done.send(PicJob::EmojiDownloaded { doc_blob: blob, bytes });
                                            }
                                            Err(e) => {
                                                tracing::debug!("custom emoji file: {e}");
                                                // A sticker of a message: its reference
                                                // is refreshed once.
                                                let origin = tdr_data::media::is_file_reference_error(&e)
                                                    .then(|| KNOWN_ORIGINS.lock().unwrap().get(&doc.id).copied())
                                                    .flatten();
                                                match origin {
                                                    Some(origin) => {
                                                        let _ = refresh.send(Command::RefreshFileReference {
                                                            loc: None,
                                                            doc: Some(doc.id),
                                                            download: None,
                                                            origin,
                                                        });
                                                    }
                                                    None => {
                                                        let _ = tx.send(Update::CustomEmojiFailed(doc.id));
                                                    }
                                                }
                                            }
                                        }
                                    }));
                                }
                                for t in tasks {
                                    let _ = t.await;
                                }
                            });
                        }
                    }
                    Command::LoadVideoUserpic => match sync.self_video_userpic().await {
                        Ok(found) => {
                            let _ = tx.send(Update::VideoUserpic(found));
                        }
                        Err(e) => error!("video userpic: {e}"),
                    },
                    Command::FetchStream {
                        loc,
                        origin,
                        size,
                        parts,
                    } => {
                        let key = loc.key();
                        streams.retain(|_, file| {
                            file.upgrade().is_some_and(|f| !f.stopped())
                        });
                        let file = match streams.get(&key).and_then(|f| f.upgrade()) {
                            Some(file) => file,
                            None => {
                                let file = crate::stream::StreamFile::new(size);
                                for (part, bytes) in &parts {
                                    file.put(*part, bytes);
                                }
                                streams.insert(key.clone(), Arc::downgrade(&file));
                                spawn_stream_download(
                                    &client,
                                    loc,
                                    origin,
                                    file.clone(),
                                    (&pics, &tx, &self_tx),
                                );
                                file
                            }
                        };
                        let _ = tx.send(Update::VideoStream { key, file });
                    }
                    Command::FetchMedia(loc, origin) => {
                        let key = loc.key();
                        if media_loading.insert(key.clone()) {
                            spawn_media_download(
                                &client,
                                loc,
                                origin,
                                (&pics, &tx, &self_tx),
                                media_downloads.clone(),
                            );
                        }
                    }
                    Command::FetchDownload(job) => {
                        // Cancelled before it started: only one that nobody
                        // asked for has no entry yet.
                        spawn_download(
                            &client,
                            *job,
                            disk.clone(),
                            &tx,
                            &self_tx,
                            disk_downloads.clone(),
                        );
                    }
                    Command::RefreshFileReference {
                        loc,
                        doc,
                        download,
                        origin,
                    } => {
                        let (peer, msg_id) = origin;
                        if let Some(loc) = &loc {
                            media_loading.remove(&loc.key());
                        }
                        if let Some(id) = doc {
                            loading.remove(&id);
                        }
                        let found = if msg_id > 0 {
                            sync.fetch_messages(peer, &[msg_id]).await.map(|_| ())
                        } else {
                            // A song of a profile: in no message.
                            Err(tdr_data::Error::Unsupported("no message"))
                        };
                        let row = match found {
                            Ok(()) => sync.store().message(peer, msg_id).ok().flatten(),
                            Err(e) => {
                                tracing::debug!("refresh file reference: {e}");
                                None
                            }
                        };
                        let fresh = (row.as_ref())
                            .and_then(|row| tdr_data::media::of_message(&row.raw));
                        let locations = (row.as_ref())
                            .map(|row| tdr_data::media::message_locations(&row.raw))
                            .unwrap_or_default();
                        if let Some(loc) = loc {
                            let key = loc.key();
                            let again = locations.iter().find(|l| l.key() == key).cloned();
                            match again {
                                Some(again) if media_loading.insert(key.clone()) => {
                                    // Once: no origin, so no second refresh.
                                    spawn_media_download(
                                        &client,
                                        again,
                                        None,
                                        (&pics, &tx, &self_tx),
                                        media_downloads.clone(),
                                    );
                                }
                                _ => {
                                    let _ = tx.send(Update::MediaFailed(key));
                                }
                            }
                        }
                        if let Some(mut job) = download {
                            let key = job.loc.key();
                            let again = locations.iter().find(|l| l.key() == key).cloned();
                            let wanted = disk.lock().unwrap().running.contains_key(&key);
                            match again {
                                Some(again) if wanted => {
                                    job.loc = again;
                                    spawn_download(
                                        &client,
                                        *job,
                                        disk.clone(),
                                        &tx,
                                        &self_tx,
                                        disk_downloads.clone(),
                                    );
                                }
                                Some(_) => {}
                                None => {
                                    disk.lock().unwrap().running.remove(&key);
                                    let _ = tx.send(Update::DocumentState {
                                        key: key.clone(),
                                        loaded: false,
                                        path: None,
                                    });
                                    let _ = tx.send(Update::DownloadGone { key, failed: true });
                                }
                            }
                        }
                        if let Some(id) = doc {
                            if let Some(tdr_data::media::MediaView::Document { doc: d, .. }) = &fresh
                                && let Some(raw) = &d.raw
                            {
                                know_document(raw);
                                KNOWN_ORIGINS.lock().unwrap().remove(&id);
                                let _ = self_tx.send(Command::FetchCustomEmoji(vec![id]));
                            } else {
                                let _ = tx.send(Update::CustomEmojiFailed(id));
                            }
                        }
                        if open == Some(peer) {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::LoadStatuses => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            match tdr_data::emoji_sets::status_lists(&client).await {
                                Ok(lists) => drop(tx.send(Update::Statuses(lists))),
                                Err(e) => tracing::debug!("statuses: {e}"),
                            }
                        });
                    }
                    Command::SetEmojiStatus { choice, seconds } => {
                        let now = chrono::Utc::now().timestamp() as i32;
                        let until = seconds.map(|s| now + s);
                        match sync.set_emoji_status(choice.as_ref(), until).await {
                            Ok(()) => send_me(sync.store(), &tx),
                            Err(e) => {
                                error!("emoji status: {e}");
                                let _ = tx.send(Update::Toast(e.to_string()));
                            }
                        }
                    }
                    Command::LoadGiftBoxes => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            match tdr_data::gift_message::boxes(&client).await {
                                Ok((boxes, docs)) => {
                                    docs.iter().for_each(know_document);
                                    let _ = tx.send(Update::GiftBoxes(boxes));
                                }
                                Err(e) => tracing::debug!("gift boxes: {e}"),
                            }
                        });
                    }
                    Command::LoadDice(emoji) => {
                        let (client, tx) = (client.clone(), tx.clone());
                        tokio::spawn(async move {
                            match tdr_data::extras::dice(&client, &emoji).await {
                                Ok((list, docs)) => {
                                    docs.iter().for_each(know_document);
                                    let _ = tx.send(Update::Dice(emoji, list));
                                }
                                Err(e) => tracing::debug!("dice: {e}"),
                            }
                        });
                    }
                    Command::LoadGreetings => {
                        let (client, tx) = (client.clone(), tx.clone());
                        tokio::spawn(async move {
                            match tdr_data::extras::greetings(&client).await {
                                Ok(docs) => {
                                    docs.iter().for_each(know_document);
                                    let ids = docs.iter().filter_map(|d| match d {
                                        tdr_data::tdr_tl::enums::Document::Document(d) => Some(d.id),
                                        _ => None,
                                    });
                                    let _ = tx.send(Update::Greetings(ids.collect()));
                                }
                                Err(e) => tracing::debug!("greetings: {e}"),
                            }
                        });
                    }
                    Command::GiveawayInfo { peer, id } => {
                        let info = match sync.input_peer(peer) {
                            Some(input) => tdr_data::extras::giveaway_info(&client, input, id).await,
                            None => continue,
                        };
                        let info = info
                            .map_err(|e| tracing::debug!("giveaway: {e}"))
                            .ok()
                            .and_then(|info| card::giveaway_info(sync.store(), (peer, id), &info));
                        let _ = tx.send(Update::GiveawayInfo(info));
                    }
                    Command::ToggleTodo { peer, id, task, done } => {
                        if let Err(e) = sync.toggle_todo(peer, id, task, done).await {
                            error!("checklist: {e}");
                        }
                        if open == Some(peer) {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::LoadAnimatedEmoji => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            match tdr_data::emoji_sets::animated_emoji(&client).await {
                                Ok((list, raw)) => {
                                    for doc in &raw {
                                        know_document(doc);
                                    }
                                    let _ = tx.send(Update::AnimatedEmoji(list));
                                }
                                Err(e) => tracing::debug!("animated emoji: {e}"),
                            }
                        });
                    }
                    // Not in the file cache (the userpic thread looked): download.
                    Command::LoadUserpic { peer, photo_id, dc_id } => {
                        if loading.insert(photo_id)
                            && let Some(input) = sync.input_peer(peer)
                        {
                            let client = client.clone();
                            let done = pics_tx.clone();
                            let downloads = downloads.clone();
                            tokio::spawn(async move {
                                let _permit = downloads.acquire().await;
                                let bytes = tdr_data::download_userpic(&client, input, photo_id, dc_id)
                                    .await
                                    .map_err(|e| tracing::debug!("userpic: {e}"))
                                    .ok();
                                let _ = done.send((peer, photo_id, bytes));
                            });
                        }
                    }
                    Command::CloseChat => {
                        if let Some(previous) = open.take() {
                            remembered.insert(
                                previous,
                                keep_shown(std::mem::replace(&mut shown, Shown::Latest(HISTORY))),
                            );
                        }
                    }
                    // Handled before the match.
                    Command::LogOut => {}
                    Command::SaveDraft { peer, text, cloud } => {
                        if sync.set_draft(peer, &text)? {
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        }
                        if cloud && sync.has_unsaved_drafts() && cloud_save_at.is_none() {
                            cloud_save_at = Some(tokio::time::Instant::now() + SAVE_CLOUD_DRAFT_DELAY);
                        }
                    }
                    Command::LoadOlder(peer) if open == Some(peer) => match &mut shown {
                        Shown::Thread {
                            root,
                            saved,
                            rows,
                            older_done,
                            ..
                        } => {
                            if !*older_done {
                                let oldest = rows.last().map_or(0, |m| m.id);
                                match thread_page(&mut sync, peer, (*root, *saved), oldest, 0).await {
                                    Ok((page, _)) => {
                                        *older_done = page.is_empty();
                                        let before = rows.len();
                                        let got = page.len();
                                        rows.extend(page.into_iter().filter(|m| oldest == 0 || m.id < oldest));
                                        if crate::profile::thread_log() {
                                            eprintln!(
                                                "[thread] older page: oldest={oldest} got={got} added={}",
                                                rows.len() - before
                                            );
                                        }
                                    }
                                    Err(e) => error!("thread: {e}"),
                                }
                            }
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                        Shown::Latest(count) => {
                            *count += HISTORY;
                            let count = *count;
                            if let Err(e) = sync.history(peer, count).await {
                                error!("history: {e}");
                            }
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                        Shown::Window {
                            rows, older_done, ..
                        } => {
                            if let Some(oldest) = rows.last().map(|m| m.id) {
                                match sync.history_page(peer, oldest, 0, WINDOW_PAGE).await {
                                    Ok(page) => {
                                        // Only an empty page is the start.
                                        *older_done = page.is_empty();
                                        rows.extend(page.into_iter().filter(|m| m.id < oldest));
                                    }
                                    Err(e) => error!("history: {e}"),
                                }
                            }
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    },
                    Command::LoadOlder(peer) => {
                        if crate::profile::thread_log() {
                            eprintln!("[thread] load older ignored: {peer:?} open={open:?}");
                        }
                    }
                    Command::LoadNewer(peer) if open == Some(peer) => {
                        if let Shown::Thread {
                            root,
                            saved,
                            rows,
                            newer_done,
                            ..
                        } = &mut shown
                        {
                            let newest = rows.first().map_or(0, |m| m.id);
                            match thread_page(&mut sync, peer, (*root, *saved), newest, -WINDOW_PAGE)
                                .await
                            {
                                Ok((page, _)) => {
                                    let mut newer: Vec<MessageRow> =
                                        page.into_iter().filter(|m| m.id > newest).collect();
                                    *newer_done = newer.is_empty();
                                    newer.append(rows);
                                    *rows = newer;
                                }
                                Err(e) => error!("thread: {e}"),
                            }
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        } else if let Shown::Window {
                            rows, newer_done, ..
                        } = &mut shown
                            && let Some(newest) = rows.first().map(|m| m.id)
                        {
                            let mut got_newer = false;
                            match sync.history_page(peer, newest, -WINDOW_PAGE, WINDOW_PAGE).await {
                                Ok(page) => {
                                    let mut newer: Vec<MessageRow> =
                                        page.into_iter().filter(|m| m.id > newest).collect();
                                    got_newer = !newer.is_empty();
                                    newer.append(rows);
                                    *rows = newer;
                                }
                                Err(e) => error!("history: {e}"),
                            }
                            // The window met the newest message of the cached history:
                            // it joins it and the chat is shown as usual from here. A
                            // chat without a cached dialog (not in the chat list) stays
                            // a window, complete once nothing newer comes.
                            let top = sync.store().history(peer, 1)?.messages.first().map(|m| m.id);
                            let reached = top.is_some_and(|top| rows.first().is_some_and(|m| m.id >= top));
                            if top.is_none() && !got_newer {
                                *newer_done = true;
                            }
                            if reached {
                                let window = std::mem::take(rows);
                                if let Err(e) = sync.join_window(peer, &window) {
                                    error!("history: {e}");
                                }
                                shown = Shown::Latest(window.len().max(HISTORY));
                            }
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::LoadNewer(_) | Command::ReopenChat(_) => {}
                    Command::Back => {
                        if let Some((peer, was)) = back.pop() {
                            if let Some(previous) = open {
                                remembered.insert(
                                    previous,
                                    keep_shown(std::mem::replace(&mut shown, was)),
                                );
                            } else {
                                shown = was;
                            }
                            open = Some(peer);
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::OpenChatAt { peer, msg_id } => {
                        if let Some(previous) = open.filter(|p| *p != peer) {
                            back.push((previous, std::mem::replace(&mut shown, Shown::Latest(HISTORY))));
                        }
                        open = Some(peer);
                        if let Some(item) = chat_info(sync.store(), peer) {
                            let _ = tx.send(Update::ChatInfo(Box::new(item)));
                        }
                        // A chat never seen (a channel opened by its link): its row
                        // first, since its loaded history is read through it.
                        if !sync.store().has_dialog(peer)?
                            && let Err(e) = sync.request_dialog_entry(peer).await
                        {
                            error!("dialog entry: {e}");
                        }
                        // In the cached history: shown from the newest down to it.
                        let cached_from = match msg_id {
                            Some(id) => sync.store().count_from(peer, id)?,
                            None => None,
                        };
                        if let Some(n) = cached_from
                            && n > HISTORY * 2
                            && let Some(id) = msg_id
                        {
                            // Deep in the cached history: a window around it at
                            // once (`showAtPosition` loads around, not down to it).
                            let rows = sync.store().around(peer, id, WINDOW_PAGE as usize)?;
                            shown = Shown::Window {
                                rows,
                                older_done: false,
                                newer_done: false,
                            };
                        } else if let Some(n) = cached_from {
                            shown = Shown::Latest(open_count(sync.store(), peer).max(n + 30));
                        } else if msg_id.is_none() {
                            // The latest messages: the cached ones now, then fresh.
                            shown = Shown::Latest(open_count(sync.store(), peer));
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                            if let Err(e) = sync.history(peer, open_count(sync.store(), peer)).await {
                                error!("history: {e}");
                            }
                        } else {
                            let msg_id = msg_id.unwrap_or(0);
                            match sync.history_around(peer, msg_id, WINDOW_PAGE * 2).await {
                                Ok(Some(rows)) => {
                                    shown = Shown::Window {
                                        rows,
                                        older_done: false,
                                        newer_done: false,
                                    };
                                }
                                Ok(None) => {
                                    let n = sync.store().count_from(peer, msg_id)?.unwrap_or(0);
                                    shown = Shown::Latest(HISTORY.max(n + 30));
                                }
                                Err(e) => {
                                    error!("history: {e}");
                                    shown = Shown::Latest(open_count(sync.store(), peer));
                                }
                            }
                        }
                        send_history(sync.store(), peer, &shown, msg_id, &tx)?;
                        // Its peer came with the history if it was unknown.
                        if let Some(item) = chat_info(sync.store(), peer) {
                            let _ = tx.send(Update::ChatInfo(Box::new(item)));
                        }
                        // Not in the chat list: it joins it by its last message, as
                        // tdesktop lists every chat it loaded; the list shows far
                        // enough down to have it.
                        if let Err(e) = sync.request_dialog_entry(peer).await {
                            error!("dialog entry: {e}");
                        }
                        let mut all = sync.store().dialogs(0, usize::MAX >> 1)?;
                        all.retain(in_chat_list);
                        if let Some(pos) = all.iter().position(|d| d.dialog.peer == peer) {
                            shown_dialogs = shown_dialogs.max(pos + 1);
                        }
                        if let Err(e) = sync.refresh_user(peer).await {
                            error!("user: {e}");
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        // Supergroups and channels: the full info (members, gifts).
                        load_full(&mut sync, peer, shown_dialogs, &mut folders, &tx).await?;
                        // A person's: what stands over the messages, whether they are blocked.
                        if peer.kind == PeerKind::User {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                            if let Some(item) = chat_info(sync.store(), peer) {
                                let _ = tx.send(Update::ChatInfo(Box::new(item)));
                            }
                        }
                        // A supergroup's admins for the badges by the names.
                        if load_admins(&mut sync, peer).await {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::OpenUsername {
                        username,
                        post,
                        mention,
                    } => {
                        match sync.resolve_username(&username).await {
                            Ok(Some(peer)) => {
                                let person = mention
                                    && sync.store().peer(peer)?.is_some_and(|row| {
                                        describe::peer_info(&row).kind == ChatKind::User
                                    });
                                let _ = tx.send(Update::Resolved {
                                    peer,
                                    msg_id: post,
                                    profile: person,
                                });
                            }
                            Ok(None) => {
                                // tdesktop says it in a box (`lng_username_not_found`).
                                let _ = tx.send(Update::Toast(format!(
                                    "Username @{username} not found."
                                )));
                            }
                            Err(e) => error!("resolve: {e}"),
                        }
                    }
                    Command::ResolvePhone(phone) => match sync.resolve_phone(&phone).await {
                        Ok(found) => {
                            let user = found.map(|peer| {
                                (peer, peer_name(sync.store(), peer), author_of(sync.store(), peer))
                            });
                            let _ = tx.send(Update::PhoneResolved { phone, user });
                        }
                        Err(e) => error!("resolve phone: {e}"),
                    },
                    Command::BankCard(number) => {
                        let data = match sync.bank_card(&number).await {
                            Ok(data) => data,
                            Err(e) => {
                                error!("bank card: {e}");
                                None
                            }
                        };
                        let _ = tx.send(Update::BankCard { number, data });
                    }
                    Command::LoadPremium => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            for wait in [1, 5, 20] {
                                match tdr_data::premium::options(&client).await {
                                    Ok(options) => {
                                        let _ = tx.send(Update::PremiumOptions(options));
                                        return;
                                    }
                                    Err(e) => tracing::debug!("premium options: {e}"),
                                }
                                tokio::time::sleep(Duration::from_secs(wait)).await;
                            }
                        });
                    }
                    Command::OpenPremiumBot(url) => {
                        let bot = match tdr_data::premium::bot_of_url(&url) {
                            Some(bot) => Some(bot),
                            None => match tdr_data::premium::bot_username(&client).await {
                                Ok(name) => name.map(|n| (n, String::new())),
                                Err(e) => {
                                    error!("premium bot: {e}");
                                    None
                                }
                            },
                        };
                        let opened = match bot {
                            Some((name, param)) => match sync.resolve_username(&name).await {
                                Ok(Some(peer)) => {
                                    if let Err(e) = sync.start_bot(peer, &param).await {
                                        error!("start bot: {e}");
                                    }
                                    let _ = tx.send(Update::Resolved {
                                        peer,
                                        msg_id: None,
                                        profile: false,
                                    });
                                    send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                    true
                                }
                                Ok(None) => false,
                                Err(e) => {
                                    error!("premium bot: {e}");
                                    false
                                }
                            },
                            None => false,
                        };
                        if !opened {
                            let _ = tx.send(Update::Toast("Can't open the Premium bot now.".into()));
                        }
                    }
                    Command::LoadSavedTags => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            match tdr_data::reactions::saved_tags(&client).await {
                                Ok(tags) => {
                                    let _ = tx.send(Update::SavedTags(tags));
                                }
                                Err(e) => tracing::debug!("saved tags: {e}"),
                            }
                        });
                    }
                    Command::ToggleReaction { peer, msg_id, key } => {
                        // Shown at once, then sent.
                        let local = sync.toggle_reaction(peer, msg_id, &key).await;
                        if open == Some(peer) {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                        let sent = match local {
                            Ok(Some((keys, adding))) => sync
                                .send_reaction(peer, msg_id, &keys, adding)
                                .await
                                .map(|_| ()),
                            Ok(None) => Ok(()),
                            Err(e) => Err(e),
                        };
                        if let Err(e) = sent {
                            error!("reaction: {e}");
                        }
                        if open == Some(peer) {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::Send {
                        peer,
                        text,
                        entities,
                        reply_to,
                        typed,
                    } => {
                        match sync.send_text(peer, &text, &entities, reply_to).await {
                            Ok(applied) => {
                                absorb_into_thread(&mut shown, peer, &applied.new_messages);
                                send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                if open == Some(peer) {
                                    send_history(sync.store(), peer, &shown, None, &tx)?;
                                }
                            }
                            Err(e) => {
                                error!("send: {e}");
                                let _ = tx.send(Update::Toast(format!("Not sent: {e}")));
                                let _ = tx.send(Update::SendFailed {
                                    peer,
                                    text: Some(FailedText {
                                        text,
                                        entities,
                                        typed,
                                    }),
                                });
                            }
                        }
                    }
                    Command::SendRecorded {
                        peer,
                        media,
                        reply_to,
                        progress_key,
                    } => {
                        if let Some(key) = &progress_key
                            && cancelled_uploads.remove(key)
                        {
                            continue;
                        }
                        play_recorded(&tx, &media, &progress_key);
                        // `FileUploader`: the upload runs beside the data
                        // loop (the local copy shows its progress), then the
                        // message is sent.
                        let (client, tx, back) = (client.clone(), tx.clone(), self_tx.clone());
                        let task_key = progress_key.clone();
                        let task = tokio::spawn(async move {
                            let (bytes, name) = media.file();
                            let report = |loaded: usize| {
                                if let Some(key) = &progress_key {
                                    let _ = tx.send(Update::MediaProgress {
                                        key: key.clone(),
                                        loaded,
                                    });
                                }
                            };
                            match tdr_data::upload_file(&client, bytes, name, &report).await {
                                Ok(file) => {
                                    let _ = back.send(Command::SendUploaded {
                                        peer,
                                        media,
                                        file,
                                        reply_to,
                                        progress_key,
                                    });
                                }
                                Err(e) => {
                                    error!("upload recorded: {e}");
                                    let _ = tx.send(Update::Toast(format!("Not sent: {e}")));
                                    let _ = tx.send(Update::SendFailed { peer, text: None });
                                }
                            }
                        });
                        if let Some(key) = task_key {
                            uploads.retain(|_, t: &mut tokio::task::AbortHandle| !t.is_finished());
                            uploads.insert(key, task.abort_handle());
                        }
                    }
                    Command::RecordedFailed { peer } => {
                        let _ = tx.send(Update::Toast("Not sent: the video could not be made".into()));
                        let _ = tx.send(Update::SendFailed { peer, text: None });
                    }
                    Command::CancelUpload { key } => {
                        if let Some(task) = uploads.remove(&key) {
                            task.abort();
                        }
                        cancelled_uploads.insert(key);
                    }
                    Command::SendUploaded {
                        peer,
                        media,
                        file,
                        reply_to,
                        progress_key,
                    } => match progress_key.as_ref().is_some_and(|k| cancelled_uploads.remove(k)) {
                        true => {}
                        false => match sync.send_uploaded(peer, &media, file, reply_to).await {
                        Ok(applied) => {
                            if let Some(key) = &progress_key {
                                uploads.remove(key);
                            }
                            // The file we have is the sent document's
                            // (`Data::Document::setDataAndCache`): it plays
                            // from the cache instead of being downloaded.
                            for row in &applied.new_messages {
                                if row.peer == peer
                                    && row.out
                                    && let Some(tdr_data::media::MediaView::Document { doc, .. }) =
                                        tdr_data::media::of_message(&row.raw)
                                    && matches!(
                                        doc.kind,
                                        tdr_data::media::DocKind::Voice
                                            | tdr_data::media::DocKind::Round
                                    )
                                {
                                    let _ = pics.send(PicJob::MediaDownloaded {
                                        loc: doc.file(),
                                        origin: None,
                                        bytes: media.file().0.to_vec(),
                                    });
                                }
                            }
                            absorb_into_thread(&mut shown, peer, &applied.new_messages);
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                            if open == Some(peer) {
                                send_history(sync.store(), peer, &shown, None, &tx)?;
                            }
                        }
                        Err(e) => {
                            error!("send recorded: {e}");
                            let _ = tx.send(Update::Toast(format!("Not sent: {e}")));
                            let _ = tx.send(Update::SendFailed { peer, text: None });
                        }
                    },
                    },
                    Command::SendAction { peer, action } => {
                        if let Err(e) = sync.send_action(peer, action).await {
                            debug!("send action: {e}");
                        }
                    }
                    Command::AiCompose { serial, request } => {
                        let (client, tx) = (client.clone(), tx.clone());
                        tokio::spawn(async move {
                            let result = tdr_data::ai_compose::compose(&client, &request)
                                .await
                                .map_err(rpc_error_type);
                            let _ = tx.send(Update::AiComposed { serial, result });
                        });
                    }
                    Command::AiTones => {
                        let (client, tx) = (client.clone(), tx.clone());
                        tokio::spawn(async move {
                            match tdr_data::ai_compose::tones(&client, 0).await {
                                Ok(Some((_, tones))) => {
                                    let _ = tx.send(Update::AiTones(tones));
                                }
                                Ok(None) => {}
                                Err(e) => debug!("AI tones: {e}"),
                            }
                        });
                    }
                    Command::AiCreateTone {
                        title,
                        prompt,
                        emoji_id,
                        display_author,
                    } => {
                        let (client, tx, back) = (client.clone(), tx.clone(), self_tx.clone());
                        tokio::spawn(async move {
                            let result = tdr_data::ai_compose::create_tone(
                                &client,
                                &title,
                                &prompt,
                                emoji_id,
                                display_author,
                            )
                            .await
                            .map_err(rpc_error_type);
                            let _ = tx.send(Update::AiToneCreated(result));
                            let _ = back.send(Command::AiTones);
                        });
                    }
                    Command::AiRemoveTone(tone) => {
                        let (client, back) = (client.clone(), self_tx.clone());
                        tokio::spawn(async move {
                            if let Err(e) = tdr_data::ai_compose::remove_tone(&client, &tone).await {
                                debug!("AI remove tone: {e}");
                            }
                            let _ = back.send(Command::AiTones);
                        });
                    }
                    Command::AiUpdateTone {
                        tone,
                        title,
                        prompt,
                        emoji_id,
                        display_author,
                    } => {
                        let (client, tx, back) = (client.clone(), tx.clone(), self_tx.clone());
                        tokio::spawn(async move {
                            let result = tdr_data::ai_compose::update_tone(
                                &client,
                                &tone,
                                &title,
                                &prompt,
                                emoji_id,
                                display_author,
                            )
                            .await
                            .map_err(rpc_error_type);
                            let _ = tx.send(Update::AiToneUpdated(result));
                            let _ = back.send(Command::AiTones);
                        });
                    }
                    Command::AiResolveTone(slug) => {
                        let (client, tx) = (client.clone(), tx.clone());
                        tokio::spawn(async move {
                            let result = tdr_data::ai_compose::resolve(&client, &slug)
                                .await
                                .map_err(rpc_error_type);
                            let _ = tx.send(Update::AiToneResolved { slug, result });
                        });
                    }
                    Command::AiToneExample { serial, tone, num } => {
                        let (client, tx) = (client.clone(), tx.clone());
                        tokio::spawn(async move {
                            let result = tdr_data::ai_compose::example(&client, &tone, num)
                                .await
                                .map_err(rpc_error_type);
                            let _ = tx.send(Update::AiToneExample { serial, result });
                        });
                    }
                    Command::AiSaveTone(tone) => {
                        let (client, tx, back) = (client.clone(), tx.clone(), self_tx.clone());
                        tokio::spawn(async move {
                            let result = tdr_data::ai_compose::save_tone(&client, &tone)
                                .await
                                .map(|()| tone)
                                .map_err(rpc_error_type);
                            let _ = tx.send(Update::AiToneSaved(result));
                            let _ = back.send(Command::AiTones);
                        });
                    }
                }
                if let Some((name, at)) = timing
                    && at.elapsed() > Duration::from_millis(300)
                {
                    eprintln!("[thread] slow command {name}: {} ms", at.elapsed().as_millis());
                }
            }
            Some((peer, photo_id, bytes)) = pics_rx.recv() => {
                loading.remove(&photo_id);
                if let Some(bytes) = bytes {
                    let _ = pics.send(PicJob::Downloaded { peer, photo_id, bytes });
                }
            }
            _ = tokio::time::sleep_until(online.check_at) => {
                online.update(&mut sync, false).await;
            }
            _ = async {
                match poll_at {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            } => {
                let Some(peer) = open else { continue };
                match sync.poll_channel(peer).await {
                    Ok((applied, wait)) => {
                        poll_at = Some(tokio::time::Instant::now() + wait);
                        after_applied(&mut sync, &applied, open, &mut shown, shown_dialogs, &mut folders, &tx).await?;
                    }
                    Err(e) => {
                        debug!("channel poll: {e}");
                        poll_at = Some(tokio::time::Instant::now() + Duration::from_secs(5));
                    }
                }
            }
            _ = async {
                match cloud_save_at {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            } => {
                cloud_save_at = None;
                if let Err(e) = sync.save_drafts_to_cloud().await {
                    error!("drafts: {e}");
                }
            }
            event = sync.wait_event(Duration::from_secs(5)) => {
                let at = std::time::Instant::now();
                let applied = sync.process(event).await?;
                if crate::profile::thread_log() && at.elapsed() > Duration::from_millis(300) {
                    eprintln!("[thread] slow update processing: {} ms", at.elapsed().as_millis());
                }
                sync_clock(&client);
                if applied.filters_changed {
                    match sync.dialog_filters().await {
                        Ok(list) => folders.set(list),
                        Err(e) => error!("folders: {e}"),
                    }
                }
                if applied.other_offline {
                    online.update(&mut sync, true).await;
                }
                send_user_actions(&sync, &applied, &tx);
                for (changed, gifs) in
                    [(applied.stickers_changed, false), (applied.gifs_changed, true)]
                {
                    if changed {
                        let _ = tx.send(Update::Stickers(stickers::Answer::Changed { gifs }));
                    }
                }
                if changed(&applied) || applied.filters_changed || !applied.polls.is_empty() {
                    after_applied(&mut sync, &applied, open, &mut shown, shown_dialogs, &mut folders, &tx).await?;
                    save(&client);
                }
            }
        }
    }
    if logging_out {
        // The cache closes before its files go.
        drop(sync);
        drop(client);
        remove_account_files(&paths);
        let _ = tx.send(Update::LoggedOut);
        return Ok(());
    }
    save(&client);
    Ok(())
}

/// The demo's third-party verification icon (a demo custom emoji).
const DEMO_VERIFICATION: i64 = DEMO_CUSTOM_EMOJI[2].0;

/// How long "Log out" waits for the server.
const LOG_OUT_TIMEOUT: Duration = Duration::from_secs(5);

/// Demo messages with formatting: (outgoing, text, entities).
/// The demo's custom emoji: ids and tdesktop's animations.
const DEMO_CUSTOM_EMOJI: [(i64, &str, &[u8]); 4] = [
    (
        9001,
        "👋",
        include_bytes!("../../../assets/tdesktop-animations/demo__hello_status.tgs"),
    ),
    (
        9002,
        "🎂",
        include_bytes!("../../../assets/tdesktop-animations/demo__cake.tgs"),
    ),
    (
        9003,
        "💎",
        include_bytes!("../../../assets/tdesktop-animations/demo__diamond.tgs"),
    ),
    (
        9004,
        "🤖",
        include_bytes!("../../../assets/tdesktop-animations/demo__robot.tgs"),
    ),
];

/// The demo's installed set: its custom emoji.
fn demo_emoji_sets() -> Update {
    let emoji = DEMO_CUSTOM_EMOJI
        .iter()
        .filter_map(|(id, _, _)| match demo_custom_emoji(*id) {
            Some(Update::CustomEmoji { doc, .. }) => Some(doc),
            _ => None,
        })
        .collect::<Vec<_>>();
    let info = |id: i64, title: &str, installed: bool| tdr_data::emoji_sets::SetInfo {
        id,
        access_hash: 0,
        title: title.into(),
        short_name: title.replace(' ', ""),
        count: emoji.len() as i32,
        hash: 0,
        emojis: true,
        archived: false,
        official: false,
        installed,
        text_color: false,
        creator: false,
        thumb_document_id: None,
    };
    let mut stress: Vec<_> = (0..demo_stress_count())
        .filter_map(|k| match demo_custom_emoji(DEMO_STRESS_ID + k) {
            Some(Update::CustomEmoji { doc, .. }) => Some(doc),
            _ => None,
        })
        .collect();
    stress.extend(
        demo_real_ids()
            .into_iter()
            .filter_map(|id| match demo_real_doc(id, false) {
                Some(Update::CustomEmoji { doc, .. }) => Some(doc),
                _ => None,
            }),
    );
    let mut installed = vec![EmojiSet {
        info: info(1, "tdesktop animations @tdesktop", true),
        emoji: emoji.clone(),
    }];
    if !stress.is_empty() {
        installed.push(EmojiSet {
            info: tdr_data::emoji_sets::SetInfo {
                count: stress.len() as i32,
                ..info(3, "Stress", true)
            },
            emoji: stress,
        });
    }
    Update::EmojiSets {
        installed,
        featured: vec![EmojiSet {
            info: info(2, "Featured demo", false),
            emoji,
        }],
    }
}

/// The first id of the stress set (`TDR_DEMO_EMOJI=N`: N more custom emoji
/// for memory and speed checks, the demo animations under other ids).
const DEMO_STRESS_ID: i64 = 20_000;

fn demo_stress_count() -> i64 {
    std::env::var("TDR_DEMO_EMOJI")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// `TDR_DEMO_EMOJI=real`: the custom emoji in the file cache (public sets'
/// animations, read only) as the stress set, for checks with real animations.
fn demo_real_cache() -> Option<&'static std::sync::Mutex<FileCache>> {
    static CACHE: std::sync::OnceLock<Option<std::sync::Mutex<FileCache>>> =
        std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            (std::env::var("TDR_DEMO_EMOJI").as_deref() == Ok("real"))
                .then(|| FileCache::open_read_only(crate::data_dir().join("files")).ok())
                .flatten()
                .map(std::sync::Mutex::new)
        })
        .as_ref()
}

fn demo_real_doc(id: i64, with_file: bool) -> Option<Update> {
    let mut cache = demo_real_cache()?.lock().unwrap();
    let blob = cache.get(&format!("emoji-doc:{id}")).ok()??;
    let doc = tdr_data::emoji_sets::decode_document(&blob)?;
    let bytes = if with_file {
        cache.get(&format!("emoji-file:{id}")).ok()??
    } else {
        Vec::new()
    };
    Some(Update::CustomEmoji { doc, bytes })
}

fn demo_real_ids() -> Vec<i64> {
    let Some(cache) = demo_real_cache() else {
        return Vec::new();
    };
    let keys = cache
        .lock()
        .unwrap()
        .keys("emoji-file:", 5000)
        .unwrap_or_default();
    keys.iter()
        .filter_map(|k| k.strip_prefix("emoji-file:")?.parse().ok())
        .collect()
}

fn demo_custom_emoji(id: i64) -> Option<Update> {
    if let Some(update) = demo_real_doc(id, true) {
        return Some(update);
    }
    let (_, alt, bytes) = if (DEMO_STRESS_ID..DEMO_STRESS_ID + demo_stress_count()).contains(&id) {
        &DEMO_CUSTOM_EMOJI[((id - DEMO_STRESS_ID) % DEMO_CUSTOM_EMOJI.len() as i64) as usize]
    } else if stickers::DEMO_STICKERS.contains(&id) {
        &DEMO_CUSTOM_EMOJI[(id % DEMO_CUSTOM_EMOJI.len() as i64) as usize]
    } else {
        DEMO_CUSTOM_EMOJI.iter().find(|e| e.0 == id)?
    };
    Some(Update::CustomEmoji {
        doc: tdr_data::emoji_sets::EmojiDocument {
            id,
            access_hash: 0,
            file_reference: Vec::new(),
            dc_id: 0,
            size: bytes.len() as i64,
            format: tdr_data::emoji_sets::EmojiFormat::Tgs,
            alt: (*alt).into(),
            set: Some((1, 0)),
            text_color: false,
            free: stickers::DEMO_STICKERS.contains(&id) && id % 7 != 3,
            sticker: stickers::DEMO_STICKERS.contains(&id),
            path: None,
        },
        bytes: bytes.to_vec(),
    })
}

fn demo_formatted(date: i32) -> Vec<(bool, String, Vec<TextEntity>)> {
    use TextKind as K;
    let build = |parts: &[(&str, &[K])]| {
        let mut text = String::new();
        let mut entities = Vec::new();
        for (part, kinds) in parts {
            let start = text.len();
            text.push_str(part);
            for kind in kinds.iter() {
                entities.push(TextEntity {
                    range: start..text.len(),
                    kind: kind.clone(),
                });
            }
        }
        (text, entities)
    };
    let link = K::Url("https://telegram.org".into());
    let (a, ae) = build(&[
        ("Underlined line", &[K::Underline]),
        ("\n", &[]),
        ("Bold italic struck", &[K::Bold, K::Italic, K::Strike]),
        (" then bold", &[K::Bold]),
        ("\n", &[]),
        ("x", &[K::Spoiler]),
        (" text with ", &[]),
        ("an underlined part", &[K::Underline]),
        ("\nplain line\n", &[]),
        ("A quoted line", &[K::Blockquote { collapsed: false }]),
        ("\n", &[]),
        ("Bold line", &[K::Bold]),
        ("\ncode ", &[]),
        ("abc", &[K::Spoiler]),
        ("\n", &[]),
        ("hidden link", std::slice::from_ref(&link)),
        ("\n", &[]),
        ("a whole hidden line", &[K::Spoiler]),
        ("\n", &[]),
        ("a marked date", &[K::Date(date)]),
    ]);
    let (b, be) = build(&[
        ("Inline ", &[]),
        ("code", &[K::Code]),
        (", a mention ", &[]),
        ("@durov", &[K::Mention]),
        (", a link ", &[]),
        ("https://telegram.org", std::slice::from_ref(&link)),
        (" and a block:\n", &[]),
        (
            "fn main() {\n    println!(\"Hello\");\n}",
            &[K::Pre("rust".into())],
        ),
        ("\nAnd one without a language:\n", &[]),
        ("line one\nline two", &[K::Pre(String::new())]),
        ("\nCall ", &[]),
        ("+1 555 0100", &[K::Phone]),
        (", pay to ", &[]),
        ("4242 4242 4242 4242", &[K::BankCard]),
        (", write to ", &[]),
        ("hello@example.com", &[K::Email]),
        ("\n", &[]),
        ("one-line code", &[K::Code]),
        ("\n", &[]),
        ("another code line", &[K::Code]),
    ]);
    let mut be = be;
    add_syntax(&b, &mut be);
    // Custom emoji (`--demo` answers them with tdesktop's own animations).
    let (c, ce) = build(&[
        ("Custom emoji: ", &[]),
        ("👋", &[K::CustomEmoji(DEMO_CUSTOM_EMOJI[0].0)]),
        (" hello ", &[]),
        ("🎂", &[K::CustomEmoji(DEMO_CUSTOM_EMOJI[1].0)]),
        ("💎", &[K::CustomEmoji(DEMO_CUSTOM_EMOJI[2].0)]),
        (" and ", &[K::Bold]),
        ("🤖", &[K::CustomEmoji(DEMO_CUSTOM_EMOJI[3].0)]),
        (" next to 😀 a regular one", &[]),
    ]);
    vec![(false, a, ae), (true, b, be), (false, c, ce)]
}

/// The demo's reactions: some messages of Alice's chat (userpics), the groups
/// (counts, a custom emoji) and the channel.
fn demo_reactions(chat: i64, m: &MessageItem) -> Option<MessageReactions> {
    use describe::ReactionKey as K;
    // The channel's tracks have none: the time gets a line of its own there.
    if m.service.is_some() || (chat == 4 && m.grouped_id.is_some()) {
        return None;
    }
    // Saved Messages: tags.
    if chat == 3 {
        let tag = |e: &str| ReactionButton {
            key: K::Emoji(e.into()),
            count: 1,
            chosen: true,
            userpics: None,
            title: None,
        };
        return match m.id % 3 {
            0 => Some(MessageReactions {
                buttons: vec![tag("❤"), tag("👍")],
                tags: true,
                unread: false,
            }),
            1 => Some(MessageReactions {
                buttons: vec![tag("🔥")],
                tags: true,
                unread: false,
            }),
            _ => None,
        };
    }
    let private = chat == 1;
    let button = |key: K, count: i32, chosen: bool, pics: &[bool]| ReactionButton {
        key,
        count,
        chosen,
        userpics: private.then(|| pics.iter().map(|out| demo_author(*out)).collect()),
        title: None,
    };
    match m.id % 4 {
        1 => Some(MessageReactions {
            buttons: vec![
                button(K::Emoji("❤".into()), 2, true, &[false, true]),
                button(K::Emoji("👍".into()), 1, false, &[false]),
            ],
            tags: false,
            unread: m.out,
        }),
        3 if !private => Some(MessageReactions {
            buttons: vec![
                button(K::Emoji("🔥".into()), 12, false, &[]),
                button(K::Custom(DEMO_CUSTOM_EMOJI[1].0), 5, true, &[]),
                button(K::Emoji("😂".into()), 3, false, &[]),
                button(K::Emoji("🎉".into()), 1_234, false, &[]),
            ],
            tags: false,
            unread: false,
        }),
        _ => None,
    }
}

/// `toggleReaction` on the demo's list (no Premium: one of ours).
/// Our reaction put on a message or taken off it, before the server answers
/// (without Premium there is one at most).
pub fn toggled(
    reactions: Option<MessageReactions>,
    key: &describe::ReactionKey,
    premium: bool,
) -> Option<MessageReactions> {
    let mut r = reactions.unwrap_or_default();
    let was = r.buttons.iter().any(|b| b.chosen && b.key == *key);
    let limit = if premium { 3 } else { 1 };
    let ours = r.buttons.iter().filter(|b| b.chosen).count();
    let mut extra = if was {
        0
    } else {
        (ours + 1).saturating_sub(limit)
    };
    for b in &mut r.buttons {
        if b.chosen && (b.key == *key || extra > 0) {
            if b.key != *key {
                extra -= 1;
            }
            b.chosen = false;
            b.count -= 1;
            // Whose pictures are left is known from the server.
            b.userpics = None;
        }
    }
    if !was {
        match r.buttons.iter_mut().find(|b| b.key == *key) {
            Some(b) => {
                b.chosen = true;
                b.count += 1;
                b.userpics = None;
            }
            None => r.buttons.push(ReactionButton {
                key: key.clone(),
                count: 1,
                chosen: true,
                userpics: None,
                title: None,
            }),
        }
    }
    r.buttons.retain(|b| b.count > 0);
    (!r.buttons.is_empty()).then_some(r)
}

fn demo_toggle(
    reactions: Option<MessageReactions>,
    key: &describe::ReactionKey,
    private: bool,
) -> Option<MessageReactions> {
    let mut r = reactions.unwrap_or_default();
    let was = r.buttons.iter().any(|b| b.chosen && b.key == *key);
    for b in &mut r.buttons {
        if b.chosen {
            b.chosen = false;
            b.count -= 1;
            if let Some(pics) = &mut b.userpics {
                pics.retain(|a| a.key != demo_author(true).key);
            }
        }
    }
    if !was {
        match r.buttons.iter_mut().find(|b| b.key == *key) {
            Some(b) => {
                b.chosen = true;
                b.count += 1;
                if let Some(pics) = &mut b.userpics {
                    pics.push(demo_author(true));
                }
            }
            None => r.buttons.push(ReactionButton {
                key: key.clone(),
                count: 1,
                chosen: true,
                userpics: private.then(|| vec![demo_author(true)]),
                title: None,
            }),
        }
    }
    r.buttons.retain(|b| b.count > 0);
    (!r.buttons.is_empty()).then_some(r)
}

/// The demo's "Enhance": sentences capitalized and ended, fillers gone.
/// An API error's type (`MTP::Error::type`); other failures give none.
fn rpc_error_type(e: tdr_data::Error) -> String {
    match e {
        tdr_data::Error::Api(tdr_api::Error::Rpc(rpc)) => rpc.message,
        other => {
            debug!("AI compose: {other}");
            String::new()
        }
    }
}

/// The demo's styles: the server's eight with the demo's animations, then
/// the ones made in this run.
fn demo_ai_tones(own: &[tdr_data::ai_compose::Tone]) -> Vec<tdr_data::ai_compose::Tone> {
    let defaults = [
        ("voice", "Voice"),
        ("formal", "Formal"),
        ("short", "Short"),
        ("tribal", "Tribal"),
        ("corp", "Corp"),
        ("biblical", "Biblical"),
        ("viking", "Viking"),
        ("zen", "Zen"),
    ];
    defaults
        .iter()
        .enumerate()
        .map(|(i, (tone, title))| tdr_data::ai_compose::Tone {
            title: (*title).into(),
            emoji_id: DEMO_CUSTOM_EMOJI[i % DEMO_CUSTOM_EMOJI.len()].0,
            is_default: true,
            default_type: (*tone).into(),
            ..Default::default()
        })
        .chain(own.iter().cloned())
        .collect()
}

/// The demo's style of another user ("Pirate" by Alice, `t.me/addstyle/pirate`).
fn demo_pirate_tone() -> tdr_data::ai_compose::Tone {
    tdr_data::ai_compose::Tone {
        id: 7100,
        access_hash: 1,
        slug: "pirate".into(),
        title: "Pirate".into(),
        emoji_id: DEMO_CUSTOM_EMOJI[3 % DEMO_CUSTOM_EMOJI.len()].0,
        installs: 1284,
        author_id: 1,
        author_name: "Alice".into(),
        example: Some(demo_pirate_example(0)),
        ..Default::default()
    }
}

/// The preview's examples of the demo style.
fn demo_pirate_example(num: i32) -> tdr_data::ai_compose::Example {
    let pairs = [
        (
            "Hi! Are we still meeting tomorrow at 10?",
            "Ahoy, matey! Be we still droppin' anchor together on the morrow at ten bells?",
        ),
        (
            "Sorry, I'll be a bit late today.",
            "Beggin' yer pardon, the winds be against me — I'll reach port a wee bit late today!",
        ),
        (
            "Thanks for the help with the project!",
            "Many thanks for helpin' hoist the sails on this here voyage, ye fine sea dog!",
        ),
    ];
    let (from, to) = pairs[num.rem_euclid(pairs.len() as i32) as usize];
    tdr_data::ai_compose::Example {
        from: (from.into(), Vec::new()),
        to: (to.into(), Vec::new()),
    }
}

/// The demo's AI: proofreading marks a made-up change, a translation and a
/// style are tidier texts.
fn demo_ai_composed(request: &tdr_data::ai_compose::Request) -> tdr_data::ai_compose::Composed {
    use tdr_data::ai_compose::{Composed, Diff, DiffEntity, DiffKind};
    let tidy = demo_enhanced(&request.text);
    let mut text = match (&request.translate_to, &request.tone) {
        (Some(lang), _) => format!("[{lang}] {tidy}"),
        (None, Some(tdr_data::ai_compose::ToneRef::Default(tone))) if tone != "voice" => {
            format!("{tidy} ({tone})")
        }
        _ => tidy,
    };
    if request.emojify {
        text.push_str(" ✨");
    }
    let diff = request.proofread.then(|| {
        let units = |s: &str| s.encode_utf16().count() as i32;
        let first = text.split_whitespace().next().unwrap_or("").to_string();
        Diff {
            text: format!("{}{}", first, &text[first.len()..]),
            entities: vec![DiffEntity {
                offset: 0,
                length: units(&first),
                kind: DiffKind::Replace(first.to_lowercase()),
            }],
        }
    });
    Composed {
        text,
        entities: Vec::new(),
        diff,
    }
}

fn demo_enhanced(text: &str) -> String {
    let mut out = String::new();
    for sentence in text.split_inclusive(['.', '!', '?']) {
        let words: Vec<&str> = sentence
            .split_whitespace()
            .filter(|w| !matches!(w.to_lowercase().trim_matches(','), "um" | "uh" | "like"))
            .collect();
        if words.is_empty() {
            continue;
        }
        let mut sentence = words.join(" ");
        if let Some(first) = sentence.chars().next() {
            sentence.replace_range(..first.len_utf8(), &first.to_uppercase().to_string());
        }
        if !sentence.ends_with(['.', '!', '?']) {
            sentence.push('.');
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&sentence);
    }
    out
}

/// The demo's media messages (Daniel's chat, `--open=7`): every kind the
/// chat draws, the pictures drawn locally (`FileLoc::Demo`).
/// The demo's view of a message the user recorded.
/// A round video being sent plays from its file at once (the local copy).
fn play_recorded(
    tx: &mpsc::UnboundedSender<Update>,
    media: &tdr_data::OutRecorded,
    key: &Option<String>,
) {
    if let (Some(key), tdr_data::OutRecorded::Round { mp4, .. }) = (key, media) {
        let _ = tx.send(Update::VideoStream {
            key: key.clone(),
            file: crate::stream::StreamFile::complete(mp4.clone()),
        });
    }
}

/// A recording's document as a message shows it, before the server has it
/// (the local copy, the demo).
pub fn recorded_view(doc_id: i64, media: &tdr_data::OutRecorded) -> tdr_data::media::MediaView {
    use tdr_data::OutRecorded as R;
    let (kind, duration_ms, waveform, side, size) = match media {
        R::Voice {
            ogg,
            duration_ms,
            waveform,
            ..
        } => (
            tdr_data::media::DocKind::Voice,
            *duration_ms,
            waveform.as_slice(),
            0,
            ogg.len(),
        ),
        R::Round {
            mp4,
            duration_ms,
            side,
            ..
        } => (
            tdr_data::media::DocKind::Round,
            *duration_ms,
            &[][..],
            *side,
            mp4.len(),
        ),
    };
    recorded_doc_view(doc_id, kind, duration_ms, waveform, side, size)
}

/// The same from what is known before the file is ready (a round video
/// still encoding: its size estimated).
pub fn recorded_doc_view(
    doc_id: i64,
    kind: tdr_data::media::DocKind,
    duration_ms: u64,
    waveform: &[u8],
    side: u32,
    size: usize,
) -> tdr_data::media::MediaView {
    use tdr_data::media::{DocKind, DocRef, MediaView as V};
    let (side, mime) = match kind {
        DocKind::Round => (side as i32, "video/mp4"),
        _ => (0, "audio/ogg"),
    };
    let waveform = tdr_data::media::decode_waveform(waveform);
    V::Document {
        doc: DocRef {
            id: doc_id,
            access_hash: 0,
            file_reference: Vec::new(),
            dc_id: 0,
            size: size as i64,
            mime: mime.into(),
            name: String::new(),
            kind,
            w: side,
            h: side,
            duration: duration_ms as f64 / 1000.,
            waveform,
            performer: String::new(),
            title: String::new(),
            sticker: None,
            alt: String::new(),
            thumbs: Vec::new(),
            stripped: None,
            small_video: None,
            raw: None,
        },
        spoiler: false,
    }
}

/// A file with nothing in it, for the demo's to be made of.
fn demo_document() -> tdr_data::media::DocRef {
    tdr_data::media::DocRef {
        id: 0,
        access_hash: 0,
        file_reference: Vec::new(),
        dc_id: 0,
        size: 0,
        mime: String::new(),
        name: String::new(),
        kind: tdr_data::media::DocKind::File,
        w: 0,
        h: 0,
        duration: 0.,
        waveform: Vec::new(),
        performer: String::new(),
        title: String::new(),
        sticker: None,
        alt: String::new(),
        thumbs: Vec::new(),
        stripped: None,
        small_video: None,
        raw: None,
    }
}

fn demo_media_history(start: i32) -> Vec<MessageItem> {
    use tdr_data::media::{
        ContactView, DocKind, DocRef, GeoView, MediaView as V, PhotoRef, PollAnswerView, PollView,
        SizeRef, StickerFormat, WebPageView,
    };
    let size = |kind: &str, w: i32, h: i32| SizeRef {
        kind: kind.into(),
        w,
        h,
        size: w * h / 8,
    };
    let photo = |id: i64, w: i32, h: i32| PhotoRef {
        id,
        access_hash: 0,
        file_reference: Vec::new(),
        dc_id: 0,
        sizes: vec![size("x", w, h)],
        stripped: None,
        web: None,
    };
    let doc = |id: i64, kind: DocKind| DocRef {
        id,
        kind,
        ..demo_document()
    };
    let video = |id: i64, kind: DocKind, w: i32, h: i32, duration: f64, bytes: i64| DocRef {
        w,
        h,
        duration,
        size: bytes,
        mime: "video/mp4".into(),
        thumbs: vec![size("m", 320, 320 * h / w.max(1))],
        ..doc(id, kind)
    };
    let mut entries: Vec<(bool, String, Option<V>, Option<i64>)> = Vec::new();
    let mut push = |out: bool, text: &str, view: Option<V>, group: Option<i64>| {
        entries.push((out, text.to_string(), view, group));
    };
    push(
        false,
        "A photo with a caption under it.",
        Some(V::Photo {
            photo: photo(501, 1280, 853),
            spoiler: false,
        }),
        None,
    );
    push(
        true,
        "",
        Some(V::Photo {
            photo: photo(502, 900, 1200),
            spoiler: false,
        }),
        None,
    );
    for (k, (w, h)) in [(1280, 960), (800, 1200), (1200, 800)]
        .into_iter()
        .enumerate()
    {
        push(
            false,
            if k == 0 { "An album of three" } else { "" },
            Some(V::Photo {
                photo: photo(503 + k as i64, w, h),
                spoiler: false,
            }),
            Some(77),
        );
    }
    for (k, (w, h)) in [(1000, 1000), (1280, 720), (720, 1280), (900, 900)]
        .into_iter()
        .enumerate()
    {
        push(
            true,
            "",
            Some(V::Photo {
                photo: photo(510 + k as i64, w, h),
                spoiler: false,
            }),
            Some(78),
        );
    }
    push(
        false,
        "",
        Some(V::Document {
            doc: video(520, DocKind::Video, 1280, 720, 95., 15_400_000),
            spoiler: false,
        }),
        None,
    );
    push(
        true,
        "",
        Some(V::Document {
            doc: video(521, DocKind::Gif, 480, 270, 3., 820_000),
            spoiler: false,
        }),
        None,
    );
    push(
        false,
        "",
        Some(V::Document {
            doc: video(522, DocKind::Round, 240, 240, 12., 900_000),
            spoiler: false,
        }),
        None,
    );
    // An own round video too (its transcribe button sits left of it).
    push(
        true,
        "",
        Some(V::Document {
            doc: video(523, DocKind::Round, 240, 240, 9., 640_000),
            spoiler: false,
        }),
        None,
    );
    push(
        false,
        "",
        Some(V::Document {
            doc: DocRef {
                w: 512,
                h: 512,
                sticker: Some(StickerFormat::Tgs),
                alt: "🎂".into(),
                ..doc(DEMO_CUSTOM_EMOJI[1].0, DocKind::Sticker)
            },
            spoiler: false,
        }),
        None,
    );
    push(true, "❤", None, None);
    push(false, "😀😎", None, None);
    push(true, "👍👍👍", None, None);
    // Custom emoji only (`\u{1}` marks them): two, then five in two lines.
    push(false, "\u{1}👋🎂", None, None);
    push(true, "\u{1}👋🎂👋\n🎂👋", None, None);
    push(
        false,
        "",
        Some(V::Document {
            doc: DocRef {
                name: "Quarterly report 2026.pdf".into(),
                mime: "application/pdf".into(),
                size: 2_457_600,
                ..doc(530, DocKind::File)
            },
            spoiler: false,
        }),
        None,
    );
    push(
        true,
        "The file with a preview.",
        Some(V::Document {
            doc: DocRef {
                name: "sunset.png".into(),
                mime: "image/png".into(),
                size: 12_812_000,
                thumbs: vec![size("m", 320, 213)],
                ..doc(531, DocKind::File)
            },
            spoiler: false,
        }),
        None,
    );
    push(
        false,
        "",
        Some(V::Document {
            doc: DocRef {
                performer: "Daft Punk".into(),
                title: "Get Lucky".into(),
                duration: 248.,
                size: 9_961_472,
                mime: "audio/mpeg".into(),
                ..doc(532, DocKind::Audio)
            },
            spoiler: false,
        }),
        None,
    );
    push(
        true,
        "",
        Some(V::Document {
            doc: DocRef {
                duration: 12.,
                size: 48_000,
                mime: "audio/ogg".into(),
                waveform: (0..100)
                    .map(|i: i32| ((i * 37 % 29 + (i % 7) * 2) % 31) as u8)
                    .collect(),
                ..doc(533, DocKind::Voice)
            },
            spoiler: false,
        }),
        None,
    );
    let answer = |text: &str, voters: i32, chosen: bool| PollAnswerView {
        option: text.as_bytes().to_vec(),
        text: text.into(),
        voters,
        chosen,
        ..Default::default()
    };
    push(
        false,
        "",
        Some(V::Poll(PollView {
            question: "Which theme do you use?".into(),
            answers: vec![
                answer("Day", 0, false),
                answer("Night", 0, false),
                answer("Both, it depends", 0, false),
            ],
            id: 1,
            total_voters: 128,
            ..Default::default()
        })),
        None,
    );
    push(
        true,
        "",
        Some(V::Poll(PollView {
            question: "When is the next release?".into(),
            answers: vec![
                answer("This week", 34, true),
                answer("Next month", 51, false),
                answer("When it's done", 15, false),
            ],
            id: 2,
            total_voters: 100,
            public: true,
            voted: true,
            creator: true,
            recent: vec![PeerKey::user(1), PeerKey::user(2)],
            ..Default::default()
        })),
        None,
    );
    push(
        false,
        "",
        Some(V::Poll(PollView {
            question: "What does Rust call its package manager?".into(),
            answers: vec![
                answer("Crate", 4, false),
                answer("Cargo", 21, false),
                answer("Ferris", 9, false),
            ],
            id: 3,
            total_voters: 34,
            quiz: true,
            solution: Some((
                "Cargo builds the code and downloads its libraries, the crates.".into(),
                Vec::new(),
            )),
            ..Default::default()
        })),
        None,
    );
    push(
        false,
        "",
        Some(V::Poll(PollView {
            question: "Which features do you use every day?".into(),
            answers: vec![
                answer("Folders", 12, false),
                answer(
                    "Search in chats and in the posts of channels, with all of its tabs",
                    7,
                    false,
                ),
                answer("Voice messages", 0, false),
            ],
            id: 4,
            total_voters: 15,
            multiple: true,
            public: true,
            open: true,
            close_date: Some(chrono::Local::now().timestamp() as i32 + 90 * 60),
            recent: vec![PeerKey::user(3), PeerKey::user(1)],
            ..Default::default()
        })),
        None,
    );
    push(
        false,
        "https://telegram.org/blog",
        Some(V::WebPage(WebPageView {
            url: "https://telegram.org/blog".into(),
            kind: "photo".into(),
            site_name: "Telegram".into(),
            title: "Telegram Desktop: fast and secure".into(),
            description:
                "A new version with message effects, tags in Saved Messages and much more.".into(),
            author: String::new(),
            photo: Some(photo(540, 1200, 630)),
            document: None,
            large_media: true,
            duration: None,
            iv: true,
            set_stickers: Vec::new(),
            emoji_set: false,
            gift: None,
            gift_docs: Vec::new(),
        })),
        None,
    );
    push(
        true,
        "https://github.com/telegramdesktop/tdesktop",
        Some(V::WebPage(WebPageView {
            url: "https://github.com/telegramdesktop/tdesktop".into(),
            kind: "article".into(),
            site_name: "GitHub".into(),
            title: "telegramdesktop/tdesktop".into(),
            description: "Telegram Desktop messaging app.".into(),
            author: String::new(),
            photo: Some(photo(541, 400, 400)),
            document: None,
            large_media: false,
            duration: None,
            iv: false,
            set_stickers: Vec::new(),
            emoji_set: false,
            gift: None,
            gift_docs: Vec::new(),
        })),
        None,
    );
    push(
        false,
        "",
        Some(V::Geo(GeoView {
            lat: 52.52,
            long: 13.40,
            access_hash: 0,
            title: "Brandenburger Tor".into(),
            address: "Pariser Platz, 10117 Berlin".into(),
            live_period: None,
        })),
        None,
    );
    push(
        true,
        "",
        Some(V::Geo(GeoView {
            lat: 48.85,
            long: 2.35,
            access_hash: 0,
            title: String::new(),
            address: String::new(),
            live_period: None,
        })),
        None,
    );
    push(
        false,
        "",
        Some(V::Contact(ContactView {
            first_name: "Alice".into(),
            last_name: "Johnson".into(),
            phone: "+1 555 0123".into(),
            user_id: 1,
        })),
        None,
    );
    push(false, "", Some(V::Unsupported), None);
    let gift = gifts::demo_gifts(PeerKey::user(1), Default::default())
        .into_iter()
        .next();
    push(
        true,
        "https://t.me/nft/DemoDiamond-1200",
        gift.map(|gift| {
            let u = gift.unique.expect("a collectible");
            V::WebPage(WebPageView {
                url: format!("https://t.me/nft/{}", u.slug),
                kind: "telegram_nft".into(),
                site_name: "Telegram".into(),
                title: format!("{} #{}", u.title, u.num),
                description: format!("Model: {}\nSymbol: {}", u.model.name, u.symbol.name),
                author: String::new(),
                photo: None,
                document: None,
                large_media: false,
                duration: None,
                iv: false,
                set_stickers: Vec::new(),
                emoji_set: false,
                gift: Some(Box::new(u)),
                gift_docs: Vec::new(),
            })
        }),
        None,
    );
    push(
        true,
        "https://t.me/durov",
        Some(V::WebPage(WebPageView {
            url: "https://t.me/durov".into(),
            kind: "telegram_user".into(),
            site_name: "Telegram".into(),
            title: "Pavel Durov".into(),
            description: String::new(),
            author: String::new(),
            photo: Some(photo(542, 320, 320)),
            document: None,
            large_media: false,
            duration: None,
            iv: false,
            set_stickers: Vec::new(),
            emoji_set: false,
            gift: None,
            gift_docs: Vec::new(),
        })),
        None,
    );
    for (k, (name, size)) in [("notes.txt", 184), ("report-final.pdf", 9_830_000)]
        .into_iter()
        .enumerate()
    {
        push(
            true,
            if k == 1 {
                "Two files in one message"
            } else {
                ""
            },
            Some(V::Document {
                doc: DocRef {
                    name: name.into(),
                    size,
                    mime: "text/plain".into(),
                    ..doc(550 + k as i64, DocKind::File)
                },
                spoiler: false,
            }),
            Some(79),
        );
    }
    for (k, title) in ["First track", "Second track", "Third track"]
        .into_iter()
        .enumerate()
    {
        push(
            false,
            "",
            Some(V::Document {
                doc: DocRef {
                    name: format!("{title} (demo mix) with a very long file name.mp3"),
                    duration: 99. + k as f64 * 10.,
                    size: 3_900_000,
                    mime: "audio/mpeg".into(),
                    ..doc(560 + k as i64, DocKind::Audio)
                },
                spoiler: false,
            }),
            Some(80),
        );
    }
    // A bot's invoices: with a picture, and one that is only a text.
    for (k, title) in ["A year of maps", "A month of maps"]
        .into_iter()
        .enumerate()
    {
        entries.push((
            false,
            String::new(),
            Some(V::Invoice {
                title: title.into(),
                description: "Fresh maps of all the lakes, every week, dry when they arrive."
                    .into(),
                amount: 129_900,
                currency: "RUB".into(),
                receipt: None,
                test: false,
                paid_media: false,
                photo: (k == 0).then(|| photo(650, 640, 360)),
            }),
            None,
        ));
    }
    let count = entries.len() as i32;
    entries
        .into_iter()
        .enumerate()
        .map(|(i, (out, text, view, group))| {
            let date = start + i as i32 * 60;
            // Every character of a `\u{1}` text is a custom emoji.
            let (text, entities) = match text.strip_prefix('\u{1}') {
                Some(rest) => {
                    let entities = rest
                        .char_indices()
                        .filter(|(_, ch)| *ch != '\n')
                        .enumerate()
                        .map(|(k, (at, ch))| TextEntity {
                            range: at..at + ch.len_utf8(),
                            kind: TextKind::CustomEmoji(
                                DEMO_CUSTOM_EMOJI[k % DEMO_CUSTOM_EMOJI.len()].0,
                            ),
                        })
                        .collect();
                    (rest.to_string(), entities)
                }
                None => (text, Vec::new()),
            };
            MessageItem {
                id: 3000 + i as i32,
                out,
                text,
                media: None,
                service_names: Vec::new(),
                service: None,
                edited: false,
                sending: false,
                read: out.then_some(i as i32 + 2 < count),
                time: present::message_time(date),
                date,
                sender: None,
                author: demo_author(out),
                forwarded: None,
                original: None,
                invert_media: false,
                views_text: None,
                via: None,
                badge: None,
                media_unread: false,
                community: None,
                gift: None,
                card: None,
                call: None,
                pinned: false,
                markup: None,
                entities,
                forward_date: None,
                edit_date: None,
                perms: MessagePerms::default(),
                post: None,
                reply: None,
                thread_root: None,
                media_view: view.map(Arc::new),
                grouped_id: group,
                reactions: None,
            }
        })
        .chain(
            // Calls: incoming with a duration, a missed one, an outgoing video.
            [
                (false, false, false, Some(343)),
                (false, true, false, None),
                (true, false, true, Some(42)),
            ]
            .into_iter()
            .enumerate()
            .map(|(k, (out, missed, video, duration))| {
                let date = start + (count + k as i32) * 60;
                let service = describe::Service::Call {
                    video,
                    missed,
                    duration,
                };
                MessageItem {
                    id: 3000 + count + k as i32,
                    out,
                    text: String::new(),
                    media: None,
                    service_names: Vec::new(),
                    service: None,
                    edited: false,
                    sending: false,
                    read: out.then_some(false),
                    time: present::message_time(date),
                    date,
                    sender: None,
                    author: demo_author(out),
                    forwarded: None,
                    original: None,
                    invert_media: false,
                    views_text: None,
                    via: None,
                    badge: None,
                    media_unread: false,
                    community: None,
                    gift: None,
                    card: None,
                    call: call_line(&service, out, date),
                    pinned: false,
                    markup: None,
                    entities: Vec::new(),
                    forward_date: None,
                    edit_date: None,
                    perms: MessagePerms::default(),
                    post: None,
                    reply: None,
                    thread_root: None,
                    media_view: None,
                    grouped_id: None,
                    reactions: None,
                }
            }),
        )
        .chain(demo_bot_messages(
            start + (count + 3) * 60,
            3000 + count + 3,
        ))
        .collect()
}

/// The demo's community.
const DEMO_COMMUNITY: i64 = 700;

/// The demo bot's commands.
fn demo_bot_menu() -> describe::BotMenu {
    let command = |command: &str, description: &str| describe::BotCommand {
        command: command.into(),
        description: description.into(),
    };
    describe::BotMenu {
        commands: vec![
            command("start", "start the bot"),
            command("help", "what the bot can do"),
            command("settings", "language, notifications and other settings"),
            command("status", "show the state of your orders"),
            command("stats", "your numbers for the last month"),
            command("cancel", "stop the current operation"),
        ],
        ..Default::default()
    }
}

/// The topics of the demo's forum.
fn demo_topics() -> Vec<TopicItem> {
    let now = Local::now().timestamp() as i32;
    let topic = |id: i32, title: &str, color: i32, text: &str, unread: i32| TopicItem {
        dot: id == 9,
        id,
        title: title.into(),
        icon_color: color,
        icon_emoji: (id == 9).then_some(DEMO_CUSTOM_EMOJI[0].0),
        general: id == 1,
        last: LastLine {
            prefix: Some("Bob".into()),
            text: text.into(),
            ..Default::default()
        },
        time: present::dialogs_date(now - id * 3600, Local::now()),
        unread,
        muted: matches!(id, 7 | 9),
        pinned: id == 2,
        closed: id == 11,
        can_write: id != 11,
    };
    vec![
        topic(2, "Chat rules", 0xFB6F5F, "Be nice to each other", 0),
        topic(1, "General", 0, "Hi everyone!", 12),
        topic(7, "Mockups", 0x6FB9F0, "New screens are up", 3),
        topic(9, "Releases", 0x8EEE98, "v0.2 is out", 0),
        topic(11, "Ideas", 0xFFD67E, "What about dark icons?", 0),
    ]
}

/// A bot's message with inline buttons, then one with a reply keyboard.
fn demo_bot_messages(date: i32, id: i32) -> Vec<MessageItem> {
    use describe::{BotAction as A, BotButton as B, ButtonColor as Color, Markup};
    let b = |text: &str, action: A| B {
        text: text.into(),
        action,
        color: Default::default(),
        icon: None,
    };
    let colored = |mut button: B, color: Color| {
        button.color = color;
        button
    };
    let inline = Markup::Inline(vec![
        vec![
            b("Open site", A::Url("https://telegram.org".into())),
            colored(b("Press me", A::Callback(b"demo".to_vec())), Color::Primary),
        ],
        vec![
            colored(b("Delete", A::Callback(b"demo".to_vec())), Color::Danger),
            colored(b("Confirm", A::Callback(b"demo".to_vec())), Color::Success),
        ],
        vec![b("Copy the code", A::Copy("NAOMI-2026".into()))],
        vec![b("Pay XTR 1,000", A::Buy)],
    ]);
    let keyboard = Markup::Keyboard {
        rows: vec![
            vec![
                colored(b("Yes", A::Text), Color::Success),
                colored(b("No", A::Text), Color::Danger),
            ],
            vec![b("Maybe later", A::Text)],
        ],
        resize: true,
        single_use: false,
        placeholder: None,
    };
    [
        ("Choose what to do:", inline),
        ("Do you like it?", keyboard),
    ]
    .into_iter()
    .enumerate()
    .map(|(k, (text, markup))| MessageItem {
        id: id + k as i32,
        out: false,
        text: text.into(),
        media: None,
        service_names: Vec::new(),
        service: None,
        edited: false,
        sending: false,
        read: None,
        time: present::message_time(date + k as i32 * 60),
        date: date + k as i32 * 60,
        sender: None,
        author: demo_author(false),
        forwarded: None,
        original: None,
        invert_media: false,
        views_text: None,
        via: None,
        badge: None,
        media_unread: false,
        community: None,
        gift: None,
        card: None,
        call: None,
        pinned: false,
        markup: Some(Arc::new(markup)),
        entities: Vec::new(),
        forward_date: None,
        edit_date: None,
        perms: MessagePerms::default(),
        post: None,
        reply: None,
        thread_root: None,
        media_view: None,
        grouped_id: None,
        reactions: None,
    })
    .collect()
}

/// A tag of the demo's Saved Messages put on or taken off.
fn demo_toggle_tag(
    reactions: Option<MessageReactions>,
    key: &describe::ReactionKey,
) -> Option<MessageReactions> {
    let mut r = reactions.unwrap_or(MessageReactions {
        buttons: Vec::new(),
        tags: true,
        unread: false,
    });
    if r.buttons.iter().any(|b| b.key == *key) {
        r.buttons.retain(|b| b.key != *key);
    } else {
        r.buttons.push(ReactionButton {
            key: key.clone(),
            count: 1,
            chosen: true,
            userpics: None,
            title: None,
        });
    }
    (!r.buttons.is_empty()).then_some(r)
}

/// The demo's messages as they come to the Replies chat: from groups, each with
/// what it replies to and where it is.
fn demo_as_replies(messages: &mut [MessageItem]) {
    let incoming = (messages.iter_mut()).filter(|m| !m.out && m.service.is_none());
    for (k, m) in incoming.enumerate() {
        m.author = demo_author(false);
        m.author.badge = match k % 3 {
            0 => PeerBadge::Premium,
            1 => PeerBadge::Status {
                id: DEMO_CUSTOM_EMOJI[1].0,
                verified: false,
            },
            _ => PeerBadge::None,
        };
        m.sender = Some(("Bob Smith".into(), m.author.color));
        m.original = Some((PeerKey::user(1), m.id));
        m.forwarded = None;
        let (group, text, accent, type_icon) = match k % 4 {
            0 => ("Weekend Hiking", "\u{1f600}", 0, None),
            1 => (
                "A group with a long name that takes two lines of the reply",
                "What do you think about the river trail this time?",
                0,
                None,
            ),
            2 => (
                "Rust Developers",
                "a song.mp3",
                "a song.mp3".len(),
                Some(TypeIcon::Audio),
            ),
            _ => (
                "Design Team",
                "A longer message that was replied to: it goes on for several lines, \
                 because a reply from another chat shows up to five lines of it here, \
                 and the rest of the text is cut at the end of the last one.",
                0,
                None,
            ),
        };
        let missing = k % 7 == 5;
        m.reply = Some(ReplyLine {
            peer: PeerKey::user(2),
            msg_id: 1001,
            name: if missing {
                "Deleted message".into()
            } else {
                "Alex".into()
            },
            color: (!missing).then(|| color_index(103)),
            text: text.into(),
            quote: false,
            image: None,
            type_icon,
            accent,
            custom: Vec::new(),
            missing,
            multiline: !missing,
            peer_icon: Some(ReplyPeerIcon::Group),
            group: Some(group.into()),
        });
    }
}

fn demo_author(out: bool) -> Author {
    if out {
        Author {
            key: Some(PeerKey::user(103)),
            initials: "ME".into(),
            color: color_index(103),
            photo: None,
            verification: None,
            badge: PeerBadge::None,
        }
    } else {
        Author {
            key: Some(PeerKey::user(202)),
            initials: "BO".into(),
            color: color_index(2),
            photo: None,
            verification: Some(DEMO_VERIFICATION),
            badge: PeerBadge::None,
        }
    }
}

/// Where the demo's downloads go: never the user's Downloads folder.
fn demo_downloads_folder() -> PathBuf {
    std::env::temp_dir().join("naomirust-demo-downloads")
}

/// Fake chats for screenshots and UI work without an account (`--demo`).
/// Fake chats for checks and screenshots. `account` (0-based) picks which demo account
/// this is (the accounts list of `--accounts`).
pub fn start_demo(
    account: usize,
) -> (
    mpsc::UnboundedSender<Command>,
    mpsc::UnboundedReceiver<Update>,
) {
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<Command>();
    let self_cmd = cmd_tx.downgrade();
    let mut demo_cancelled: HashSet<String> = HashSet::new();
    let demo_downloads: Arc<std::sync::Mutex<Vec<crate::downloads::DownloadItem>>> =
        Default::default();
    let demo_download_cancelled: Arc<std::sync::Mutex<HashSet<String>>> = Default::default();
    // Another's style saved earlier (its author shows under the result).
    let mut demo_tones: Vec<tdr_data::ai_compose::Tone> = vec![demo_pirate_tone()];
    let (up_tx, up_rx) = mpsc::unbounded_channel();
    // Reactions changed by clicks: (chat, message) to what it shows now.
    let mut demo_reacted: HashMap<(i64, i32), Option<MessageReactions>> = HashMap::new();
    let now = Local::now();
    let today = move |h: u32, m: u32| {
        now.date_naive()
            .and_hms_opt(h, m, 0)
            .and_then(|t| t.and_local_timezone(Local).single())
            .map_or(0, |t| t.timestamp() as i32)
    };
    let day = 86_400;
    let line = |prefix: Option<&str>, accent: Option<&str>, text: &str| LastLine {
        prefix: prefix.map(Into::into),
        accent: accent.map(Into::into),
        text: text.into(),
        ..Default::default()
    };
    // The demo's mini pictures (`ItemPreviewImage`).
    let mini = |id: i64, play: bool, round: bool| PreviewImage {
        loc: Some(tdr_data::media::FileLoc::Demo { id, w: 320, h: 240 }),
        stripped: None,
        origin: (PeerKey::user(0), 0),
        play,
        round,
        spoiler: false,
    };
    // name, kind, last line, unread, muted, pinned, our last message read
    let rows = [
        (
            "Alice Johnson",
            ChatKind::User,
            line(None, None, "See you tomorrow at 10!"),
            2,
            false,
            true,
            None,
            today(9, 0),
        ),
        (
            "Rust Developers",
            ChatKind::Group,
            // Formatting kept in the preview (`DialogsPreviewText`).
            LastLine {
                formats: vec![
                    (4..7, PREVIEW_ITALIC),
                    (8..22, PREVIEW_CODE),
                    (26..31, PREVIEW_UNDERLINE | PREVIEW_STRIKE),
                ],
                ..line(Some("Bob"), None, "the new borrow checker is great")
            },
            14,
            false,
            true,
            None,
            today(8, 7),
        ),
        (
            "Saved Messages",
            ChatKind::User,
            LastLine {
                images: vec![mini(901, false, false)],
                ..line(None, Some("Photo"), "")
            },
            0,
            false,
            true,
            None,
            today(7, 14) - day,
        ),
        (
            "Telegram Tips",
            ChatKind::Channel,
            LastLine {
                images: vec![
                    mini(902, false, false),
                    mini(903, true, false),
                    mini(904, false, false),
                ],
                ..line(None, None, "Pin your important chats")
            },
            554,
            true,
            false,
            None,
            today(6, 21) - day,
        ),
        (
            "Mom",
            ChatKind::User,
            line(None, None, "Call me when you can ❤"),
            0,
            false,
            false,
            Some(true),
            today(5, 28) - 2 * day,
        ),
        (
            "Weekend Hiking",
            ChatKind::Group,
            line(Some("Carol"), Some("Voice message"), ""),
            37,
            true,
            false,
            None,
            today(4, 35) - 3 * day,
        ),
        (
            "Daniel",
            ChatKind::User,
            LastLine {
                images: vec![mini(905, true, true)],
                ..line(None, Some("Video message"), "")
            },
            0,
            false,
            false,
            Some(false),
            today(3, 42) - 4 * day,
        ),
        (
            "Design Team",
            ChatKind::Group,
            line(None, Some("Eve joined the group"), ""),
            3,
            false,
            false,
            None,
            today(2, 49) - 10 * day,
        ),
        (
            "Smart Help",
            ChatKind::Bot,
            line(None, None, "Hello! How can I help?"),
            0,
            false,
            false,
            None,
            today(1, 0) - 20 * day,
        ),
    ];
    // `--replies`: the media chat looks as the Replies chat.
    let demo_replies = std::env::args().any(|a| a == "--replies");
    let dialogs: Vec<DialogItem> = rows
        .iter()
        .enumerate()
        .map(
            |(i, (name, kind, last, unread, muted, pinned, read, date))| DialogItem {
                peer: PeerKey::user(i as i64 + 1),
                unread_reactions: i32::from(i == 0),
                name: name.to_string(),
                initials: initials(name),
                color: color_index(i as i64 + 1),
                photo: None,
                kind: *kind,
                is_saved: *name == "Saved Messages",
                is_replies: i == 6 && demo_replies,
                // The demo shows every badge (an emoji status of a demo
                // custom emoji).
                badge: match *name {
                    "Telegram Tips" => PeerBadge::Verified,
                    "Alice Johnson" => PeerBadge::Premium,
                    "Mom" => PeerBadge::Status {
                        id: DEMO_CUSTOM_EMOJI[1].0,
                        verified: false,
                    },
                    _ => PeerBadge::None,
                },
                verification: (*kind == ChatKind::Bot || *name == "Design Team")
                    .then_some(DEMO_VERIFICATION),
                last: last.clone(),
                last_read: *read,
                time: present::dialogs_date(*date, now),
                unread: *unread,
                muted: *muted,
                pinned: *pinned,
                draft: None,
                // The last few messages of each chat are unread.
                read_inbox_max_id: 1005,
                // Alice is online, for the userpic dot.
                lastseen: match i {
                    0 => Some(describe::Lastseen::Online { until: i32::MAX }),
                    4 | 6 => Some(describe::Lastseen::Offline { was: *date }),
                    _ => None,
                },
                // The channel can't be posted to: "Mute" / "Unmute" with both buttons.
                compose: if *kind == ChatKind::Channel {
                    Compose::MuteUnmute {
                        direct: true,
                        gift: true,
                    }
                } else {
                    Compose::Field
                },
                mute_until: None,
                rights: ChatRights {
                    forum: *name == "Design Team",
                    // The first group takes no voice messages (forwards' checks).
                    send: if *kind == ChatKind::Group && *name != "Design Team" {
                        describe::SendBans::everyone(&[describe::SendKind::Voices])
                    } else {
                        Default::default()
                    },
                    ..ChatRights::default()
                },
                // The channel allows a few (`chatReactionsSome`).
                reactions: Some(if *kind == ChatKind::Channel {
                    describe::AllowedReactions {
                        kind: describe::AllowedKind::Some(
                            ["👍", "❤", "🔥", "🎉", "😁"]
                                .iter()
                                .map(|e| describe::ReactionKey::Emoji((*e).to_string()))
                                .collect(),
                        ),
                        ..Default::default()
                    }
                } else {
                    describe::AllowedReactions::all()
                }),
                extra: RowExtra {
                    main_app: *kind == ChatKind::Bot,
                    bot_menu: (*kind == ChatKind::Bot).then(demo_bot_menu),
                    topics: (*name == "Design Team").then(|| {
                        let mut topics = demo_topics();
                        topics.sort_by_key(|t| t.id != 7);
                        topics
                    }),
                    jump: *name == "Design Team",
                    linked: (*name == "Telegram Tips").then_some(PeerKey::channel(DEMO_COMMUNITY)),
                    ..Default::default()
                },
                status: match kind {
                    ChatKind::Group => "906 members".into(),
                    ChatKind::Channel => "8 subscribers".into(),
                    ChatKind::Bot => "bot".into(),
                    ChatKind::User => "last seen recently".into(),
                },
            },
        )
        .collect();
    // Older quiet chats below, so the list scrolls (scrollbar, "scroll to top").
    let fillers = [
        "Anna", "Boris", "Clara", "Dmitry", "Elena", "Felix", "Gleb", "Hanna",
    ];
    let mut dialogs = dialogs;
    if std::env::args().any(|a| a == "--greeting=bot") {
        dialogs[0].kind = ChatKind::Bot;
        dialogs[0].time = String::new();
    }
    for k in 0..30 {
        let id = rows.len() as i64 + 1 + k;
        let name = format!("{} {}", fillers[k as usize % fillers.len()], k + 1);
        dialogs.push(DialogItem {
            peer: PeerKey::user(id),
            unread_reactions: 0,
            initials: initials(&name),
            name,
            color: color_index(id),
            photo: None,
            kind: ChatKind::User,
            badge: PeerBadge::None,
            verification: None,
            is_saved: false,
            is_replies: false,
            last: line(None, None, "ok"),
            last_read: None,
            time: present::dialogs_date(today(12, 0) - (30 + k as i32) * day, now),
            unread: if k == 3 { 1_234_567 } else { 0 },
            muted: false,
            pinned: false,
            draft: None,
            read_inbox_max_id: 1005,
            status: "last seen a long time ago".into(),
            lastseen: None,
            compose: Compose::Field,
            mute_until: None,
            rights: ChatRights::default(),
            reactions: Some(describe::AllowedReactions::all()),
            extra: Default::default(),
        });
    }
    let _ = up_tx.send(Update::Dialogs {
        folder: 0,
        list: dialogs.clone(),
    });
    // The archive: old chats, two of them unread.
    let archived: Vec<DialogItem> = [
        "Old Project",
        "Crypto News",
        "School Friends",
        "Archived Forum",
        "Book Club",
        "Gym Buddies",
        "Travel 2024",
        "Neighbours",
        "Car Club",
        "Photo Tips",
    ]
    .iter()
    .enumerate()
    .map(|(k, name)| {
        let id = 500 + k as i64;
        DialogItem {
            peer: PeerKey::user(id),
            unread_reactions: i32::from(k == 1),
            initials: initials(name),
            name: name.to_string(),
            color: color_index(id),
            photo: None,
            kind: if k % 3 == 1 {
                ChatKind::Channel
            } else if k % 3 == 2 || k == 3 {
                ChatKind::Group
            } else {
                ChatKind::User
            },
            badge: PeerBadge::None,
            verification: None,
            is_saved: false,
            is_replies: false,
            last: line(None, None, "Archived a while ago"),
            last_read: None,
            time: present::dialogs_date(today(9, 0) - (2 + k as i32) * day, now),
            unread: if k == 1 || k == 4 { 3 } else { 0 },
            pinned: false,
            muted: false,
            draft: None,
            read_inbox_max_id: 1005,
            status: "last seen a long time ago".into(),
            lastseen: None,
            compose: Compose::Field,
            mute_until: Some(i32::MAX),
            rights: ChatRights {
                forum: k == 3,
                ..Default::default()
            },
            reactions: Some(describe::AllowedReactions::all()),
            extra: RowExtra {
                topics: (k == 3).then(demo_topics),
                archived: true,
                ..Default::default()
            },
        }
    })
    .collect();
    let mut archive_in_menu = false;
    let _ = up_tx.send(Update::Archive(Some(demo_archive_row(
        &archived,
        archive_in_menu,
    ))));
    let demo_stories = Arc::new(stories::demo(&dialogs, &archived));
    let _ = up_tx.send(Update::Stories(demo_stories.clone()));
    let mut demo_folder = 0;
    // `--community`: the demo's community is one row of the list.
    let mut demo_collapsed = std::env::args().any(|a| a == "--community");
    if demo_collapsed {
        let _ = up_tx.send(Update::Dialogs {
            folder: 0,
            list: community::demo_list(&dialogs, true),
        });
    }
    // `--folders`: the folder column with a few folders.
    let demo_folders = std::env::args().any(|a| a == "--folders");
    let folder_of = |id: i32, d: &DialogItem| match id {
        1 => matches!(d.kind, ChatKind::User | ChatKind::Bot),
        2 => d.kind == ChatKind::Group,
        3 => d.kind == ChatKind::Channel,
        4 => d.unread > 0,
        5 => matches!(d.peer.id, 2 | 8),
        6 => d.kind == ChatKind::Group,
        _ => true,
    };
    let folder_items = move |list: &[DialogItem]| -> Vec<FolderItem> {
        let folders = [
            (0, "All chats", FilterIcon::All),
            (1, "Personal", FilterIcon::Private),
            (2, "Groups", FilterIcon::Groups),
            (3, "Channels", FilterIcon::Channels),
            (4, "Unread", FilterIcon::Unread),
            (5, "Work", FilterIcon::Work),
            // A long title wraps (up to three lines).
            (6, "Rust and open source projects", FilterIcon::Study),
        ];
        folders
            .iter()
            .map(|(id, title, icon)| {
                let unread: Vec<&DialogItem> = list
                    .iter()
                    .filter(|d| d.unread > 0 && folder_of(*id, d))
                    .collect();
                FolderItem {
                    id: *id,
                    title: title.to_string(),
                    icon: *icon,
                    badge: (!unread.is_empty())
                        .then(|| (unread.len() as u32, unread.iter().all(|d| d.muted))),
                }
            })
            .collect()
    };
    if demo_folders {
        let _ = up_tx.send(Update::Folders(folder_items(&dialogs)));
    }
    // The demo account's own user and counters.
    let names = ["Alex Morgan", "Jamie Lee", "Sam Taylor"];
    let mut me = MeInfo {
        peer: PeerKey::user(103 + account as i64),
        name: names[account % names.len()].into(),
        initials: initials(names[account % names.len()]),
        color: color_index(103 + account as i64),
        photo: None,
        // The second account has Premium and an emoji status.
        premium: account == 1,
        badge: match account {
            1 => PeerBadge::Status {
                id: DEMO_CUSTOM_EMOJI[2].0,
                verified: false,
            },
            _ => PeerBadge::None,
        },
        phone: Some(
            ["+1 555 010 0001", "+44 7700 900123", "+49 151 2345 6789"][account % 3].into(),
        ),
        username: (account != 1).then(|| ["alex_morgan", "", "sam_taylor"][account % 3].into()),
        phone_hidden: false,
    };
    let state = match account {
        0 => AccountState {
            unread: dialogs.iter().map(|d| d.unread.max(0) as u32).sum(),
            unmuted: 3,
            ..Default::default()
        },
        1 => AccountState {
            unread: 303_412,
            unmuted: 1_376,
            ..Default::default()
        },
        _ => AccountState {
            unread: 55_804,
            unread_muted: true,
            ..Default::default()
        },
    };
    let _ = up_tx.send(Update::Me(me.clone()));
    let _ = up_tx.send(Update::AccountState(state));
    // `--typing`: people type and record in the first chats.
    if std::env::args().any(|a| a == "--typing") {
        use tdr_data::SendAction as A;
        let tx = up_tx.clone();
        let doing = [
            (1, 1, "Alice", A::Typing),
            (2, 21, "Bob", A::Typing),
            (2, 22, "Carol", A::Typing),
            (5, 5, "Mom", A::RecordVoice),
            (6, 6, "Work", A::UploadPhoto),
            (7, 7, "Daniel", A::ChooseSticker),
        ];
        std::thread::spawn(move || {
            loop {
                for (chat, user, name, action) in doing {
                    let sent = tx.send(Update::SendAction {
                        peer: PeerKey::user(chat),
                        root: 0,
                        user: PeerKey::user(user),
                        name: name.into(),
                        action: Some(action),
                    });
                    if sent.is_err() {
                        return;
                    }
                }
                std::thread::sleep(Duration::from_secs(4));
            }
        });
    }
    // `--connecting`: the "Connecting..." box, as if the connection were lost.
    let _ = up_tx.send(Update::Connected(
        !std::env::args().any(|a| a == "--connecting"),
    ));
    std::thread::spawn(move || {
        let text =
            |out: bool, text: &str| (out, Some(text.to_string()), None::<&str>, None::<&str>);
        let entries = [
            (false, None, None, Some("Bob Smith joined the group")),
            text(false, "Hey there"),
            text(false, "Hi! Did you try the new client?"),
            text(
                true,
                "Yes — the chat list opens from the cache in about 5 ms.",
            ),
            (false, None, Some("Photo"), None),
            text(false, "That's fast. And the colors?"),
            text(
                true,
                "Taken straight from tdesktop's palette, day and night.",
            ),
            text(
                false,
                "https://example.com/very/long/link/without/any/spaces?utm_source=demo&utm_medium=social&utm_content=link_in_bio&fbclid=PAZnRzaAVi_zNleHRuA2FlbQIxMQBwZG9mAmZkaWQWUSFgPoFLDSR14gI_z30rz-irR2s_T3NydGMGYXBwX2lkDzEyNDAyNDU3NDI4NzQxNAABp",
            ),
            text(
                true,
                "A long paragraph to check wrapping: Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.",
            ),
            (false, None, Some("Voice message"), None),
            text(
                false,
                "0101001101001101010110000100101101001001010011100101001101010000010000010100001101000101010100001001001100010101010100111001010100",
            ),
            text(false, "See you tomorrow at 10!"),
        ];
        let count = entries.len() as i32;
        // Two days ago, yesterday, today: date dividers in between.
        let start = today(10, 0) - 2 * day;
        let mut history: Vec<MessageItem> = entries
            .into_iter()
            .enumerate()
            .map(|(i, (out, body, media, service))| {
                let date = start + (i as i32 * 2 * day) / count;
                MessageItem {
                    id: 1000 + i as i32,
                    out,
                    text: body.unwrap_or_default(),
                    media: media.map(Into::into),
                    service_names: Vec::new(),
                    service: service.map(Into::into),
                    edited: i == 5,
                    sending: false,
                    read: out.then_some(i < 6),
                    time: present::message_time(date),
                    date,
                    sender: None,
                    author: demo_author(out),
                    forwarded: None,
                    original: None,
                    invert_media: false,
                    views_text: None,
                    via: None,
                    badge: None,
                    media_unread: false,
                    community: None,
                    gift: None,
                    card: None,
                    call: None,
                    pinned: false,
                    markup: None,
                    entities: Vec::new(),
                    forward_date: None,
                    edit_date: None,
                    perms: MessagePerms::default(),
                    post: None,
                    reply: None,
                    thread_root: None,
                    media_view: None,
                    grouped_id: None,
                    reactions: None,
                }
            })
            .collect();
        // Formatting: a message like the user's test one, then code and links.
        for (k, (out, text, entities)) in demo_formatted(today(10, 0)).into_iter().enumerate() {
            let date = today(10, 0) + k as i32 * 60;
            history.push(MessageItem {
                id: 1000 + count + k as i32,
                out,
                text,
                media: None,
                service_names: Vec::new(),
                service: None,
                edited: false,
                sending: false,
                read: out.then_some(true),
                time: present::message_time(date),
                date,
                sender: None,
                author: demo_author(out),
                forwarded: None,
                original: None,
                invert_media: false,
                views_text: None,
                via: None,
                badge: None,
                media_unread: false,
                community: None,
                gift: None,
                card: None,
                call: None,
                pinned: false,
                markup: None,
                entities,
                forward_date: None,
                edit_date: None,
                perms: MessagePerms::default(),
                post: None,
                reply: None,
                thread_root: None,
                media_view: None,
                grouped_id: None,
                reactions: None,
            });
        }
        // Older demo messages appear 20 at a time when the user scrolls up.
        let mut older_left = 60;
        let mut next_id = 2000;
        // Messages deleted, edited and forwarded in the demo.
        let mut demo_deleted: std::collections::HashSet<(PeerKey, i32)> = Default::default();
        let mut demo_edited: HashMap<(PeerKey, i32), (String, Vec<TextEntity>)> = HashMap::new();
        let mut demo_recent: Vec<PeerKey> = Vec::new();
        let mut demo_forwarded: Vec<(PeerKey, MessageItem)> = Vec::new();
        // The chats' messages as they were last sent.
        let mut demo_sent: HashMap<PeerKey, Vec<MessageItem>> = HashMap::new();
        let mut demo_profiles = profile::DemoState::default();
        // A "go to original" target, sent once with the next histories.
        let mut focus: Option<(PeerKey, i32)> = None;
        while let Some(cmd) = cmd_rx.blocking_recv() {
            match cmd {
                Command::Search(request) => {
                    search::demo(
                        request,
                        &dialogs,
                        &archived,
                        &demo_sent,
                        &mut demo_recent,
                        &up_tx,
                    );
                    continue;
                }
                Command::Poll(request) => {
                    std::thread::sleep(Duration::from_millis(350));
                    for answer in polls::demo(&request, &mut demo_sent) {
                        let _ = up_tx.send(Update::Poll(answer));
                    }
                    continue;
                }
                Command::Profile(request) => {
                    profile::demo(
                        request,
                        &dialogs,
                        &archived,
                        &demo_sent,
                        &mut demo_profiles,
                        &up_tx,
                    );
                    continue;
                }
                Command::ChatAction { .. } | Command::StoriesLoaded(_) => continue,
                Command::Refresh => {
                    demo_folder = 0;
                    let _ = up_tx.send(Update::Archive(Some(demo_archive_row(
                        &archived,
                        archive_in_menu,
                    ))));
                    let _ = up_tx.send(Update::Dialogs {
                        folder: 0,
                        list: community::demo_list(&dialogs, demo_collapsed),
                    });
                    if demo_folders {
                        let _ = up_tx.send(Update::Folders(folder_items(&dialogs)));
                    }
                    let _ = up_tx.send(Update::Stories(demo_stories.clone()));
                    let _ = up_tx.send(Update::Me(me.clone()));
                    let _ = up_tx.send(Update::AccountState(state));
                    let _ = up_tx.send(Update::Connected(true));
                }
                Command::SelectFolder(id) => {
                    demo_folder = id;
                    let shown: Vec<DialogItem> = dialogs
                        .iter()
                        .filter(|d| folder_of(id, d))
                        .cloned()
                        .collect();
                    // The demo answers late, as a server would: the window shows the
                    // folder at once, from what it had.
                    std::thread::sleep(std::time::Duration::from_millis(600));
                    let _ = up_tx.send(Update::Dialogs {
                        folder: id,
                        list: shown,
                    });
                }
                Command::ReorderPinned(order) => {
                    let rank = |d: &DialogItem| order.iter().position(|p| *p == d.peer);
                    let pinned = dialogs.iter().take_while(|d| d.pinned).count();
                    dialogs[..pinned].sort_by_key(|d| rank(d).unwrap_or(usize::MAX));
                    let _ = up_tx.send(Update::Dialogs {
                        folder: demo_folder,
                        list: dialogs.clone(),
                    });
                    continue;
                }
                Command::LoadMoreDialogs
                | Command::LoadNewer(_)
                | Command::Back
                | Command::ReopenChat(_) => continue,
                Command::OpenChatAt { peer, msg_id } => focus = msg_id.map(|m| (peer, m)),
                Command::OpenUsername { username, .. } => {
                    let _ = up_tx.send(Update::Toast(format!("Username @{username} not found.")));
                    continue;
                }
                // The demo has no server: a number nobody has, a known card.
                Command::ResolvePhone(phone) => {
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    let _ = up_tx.send(Update::PhoneResolved { phone, user: None });
                    continue;
                }
                Command::BankCard(number) => {
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    let _ = up_tx.send(Update::BankCard {
                        number,
                        data: Some(tdr_data::BankCard {
                            title: "Demo Bank, Visa".into(),
                            links: vec![("Open in Demo Bank".into(), "https://example.com".into())],
                        }),
                    });
                    continue;
                }
                Command::LogOut => {
                    let _ = up_tx.send(Update::LoggedOut);
                    break;
                }
                Command::OpenArchive => {
                    // Late, as a server would answer.
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    let _ = up_tx.send(Update::Dialogs {
                        folder: ARCHIVE_LIST,
                        list: archived.clone(),
                    });
                    continue;
                }
                Command::CloseArchive | Command::PreloadArchive | Command::Nothing => continue,
                Command::WatchCommunity { on, .. } => {
                    if on {
                        let view = community::demo(&dialogs, demo_collapsed);
                        let _ = up_tx.send(Update::Community(Box::new(view)));
                    }
                    continue;
                }
                Command::CollapseCommunity { on, .. } => {
                    demo_collapsed = on;
                    let view = community::demo(&dialogs, demo_collapsed);
                    let _ = up_tx.send(Update::Community(Box::new(view)));
                    let _ = up_tx.send(Update::Dialogs {
                        folder: demo_folder,
                        list: community::demo_list(&dialogs, demo_collapsed),
                    });
                    continue;
                }
                Command::Join(_) | Command::SetTopicMuted { .. } => continue,
                Command::SaveSendAs { .. } | Command::Pin { .. } => continue,
                Command::BotCallback { peer, msg_id, .. } => {
                    // A bot thinking for a while: the button's loading shows.
                    let up_tx = up_tx.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(1500));
                        let _ = up_tx.send(Update::Toast("Callback answer from the bot".into()));
                        let _ = up_tx.send(Update::BotAnswered { peer, msg_id });
                    });
                    continue;
                }
                Command::OpenForum(peer) => {
                    let topics = demo_topics();
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    let _ = up_tx.send(Update::Topics { peer, topics });
                    continue;
                }
                Command::OpenThread { peer, root, msg_id } => {
                    let mut messages: Vec<MessageItem> =
                        history.iter().rev().take(6).rev().cloned().collect();
                    for m in &mut messages {
                        m.sender = (!m.out).then(|| ("Bob Smith".to_string(), m.author.color));
                    }
                    let _ = up_tx.send(Update::ThreadCount {
                        peer,
                        root,
                        count: 7,
                    });
                    let _ = up_tx.send(Update::History {
                        peer,
                        messages,
                        complete: true,
                        newer: false,
                        focus: msg_id,
                        thread: Some(root),
                    });
                    continue;
                }
                Command::OpenSaved { from } => {
                    let me = PeerKey::user(3);
                    let root = saved_root(from);
                    let mut messages: Vec<MessageItem> =
                        history.iter().rev().take(4).rev().cloned().collect();
                    // From others they are forwards with their own time.
                    for (i, m) in messages.iter_mut().enumerate().filter(|_| from != me) {
                        m.original = Some((from, m.id));
                        let ago = [500, 30, 12, 3][i % 4] * 86_400;
                        m.time = present::date_and_time(present::server_now() as i32 - ago);
                    }
                    let count = messages.len() as i32;
                    let _ = up_tx.send(Update::ThreadCount {
                        peer: me,
                        root,
                        count,
                    });
                    let _ = up_tx.send(Update::History {
                        peer: me,
                        messages,
                        complete: true,
                        newer: false,
                        focus: None,
                        thread: Some(root),
                    });
                    continue;
                }
                Command::OpenComments { channel, post } => {
                    let group = PeerKey::user(2);
                    let root = 5000;
                    let original = history.iter().find(|m| m.id == post).cloned();
                    let mut messages = Vec::new();
                    if let Some(mut m) = original {
                        m.id = root;
                        m.out = false;
                        m.post = None;
                        m.sender = None;
                        m.forwarded = Some(ForwardLine {
                            link: None,
                            name: "Telegram Tips".into(),
                            author: None,
                            story: false,
                        });
                        messages.push(m.clone());
                        messages.push(MessageItem {
                            id: DISCUSSION_STARTED_ID,
                            text: String::new(),
                            service_names: Vec::new(),
                            service: Some("Discussion started".into()),
                            forwarded: None,
                            reply: None,
                            ..m
                        });
                    }
                    for (k, text) in ["Great post!", "Thanks for the tips", "Agreed with Bob"]
                        .iter()
                        .enumerate()
                    {
                        let out = k == 2;
                        let date = start + 2 * day + k as i32 * 600;
                        messages.push(MessageItem {
                            id: root + 1 + k as i32,
                            out,
                            text: text.to_string(),
                            media: None,
                            service_names: Vec::new(),
                            service: None,
                            edited: false,
                            sending: false,
                            read: out.then_some(true),
                            time: present::message_time(date),
                            date,
                            sender: (!out).then(|| ("Bob Smith".to_string(), color_index(2))),
                            author: demo_author(out),
                            forwarded: None,
                            original: None,
                            invert_media: false,
                            views_text: None,
                            via: None,
                            badge: None,
                            media_unread: false,
                            community: None,
                            gift: None,
                            card: None,
                            call: None,
                            pinned: false,
                            markup: None,
                            entities: Vec::new(),
                            forward_date: None,
                            edit_date: None,
                            perms: MessagePerms::default(),
                            post: None,
                            reply: (k == 2).then(|| ReplyLine {
                                peer: group,
                                msg_id: root + 1,
                                name: "Bob Smith".into(),
                                color: Some(color_index(2)),
                                text: "Great post!".into(),
                                quote: false,
                                image: None,
                                type_icon: None,
                                accent: 0,
                                custom: Vec::new(),
                                missing: false,
                                multiline: false,
                                peer_icon: None,
                                group: None,
                            }),
                            thread_root: Some(root),
                            media_view: None,
                            grouped_id: None,
                            reactions: None,
                        });
                    }
                    let _ = channel;
                    let _ = up_tx.send(Update::ThreadCount {
                        peer: group,
                        root,
                        count: 3,
                    });
                    let _ = up_tx.send(Update::History {
                        peer: group,
                        messages,
                        complete: true,
                        newer: false,
                        focus: None,
                        thread: Some(root),
                    });
                    continue;
                }
                Command::Leave(peer) => {
                    dialogs.retain(|d| d.peer != peer);
                    let _ = up_tx.send(Update::Dialogs {
                        folder: demo_folder,
                        list: dialogs
                            .iter()
                            .filter(|d| folder_of(demo_folder, d))
                            .cloned()
                            .collect(),
                    });
                    continue;
                }
                Command::SetPhoneHidden(hidden) => {
                    me.phone_hidden = hidden;
                    let _ = up_tx.send(Update::Me(me.clone()));
                    continue;
                }
                Command::ArchiveInMenu(in_menu) => {
                    archive_in_menu = in_menu;
                    let _ = up_tx.send(Update::Archive(Some(demo_archive_row(
                        &archived,
                        archive_in_menu,
                    ))));
                    continue;
                }
                // The demo's voice messages: a made-up text, piece by piece.
                Command::Transcribe { peer, msg_id, .. } => {
                    let tx = up_tx.clone();
                    std::thread::spawn(move || {
                        let words = "Hi! I'm on my way, I'll be there in about ten minutes. \
                                     Could you put the kettle on, please?";
                        let all: Vec<&str> = words.split(' ').collect();
                        for n in [5, 10] {
                            std::thread::sleep(Duration::from_millis(900));
                            let _ = tx.send(Update::Transcript {
                                peer,
                                msg_id,
                                state: TranscriptState::Partial(all[..n].join(" ")),
                            });
                        }
                        std::thread::sleep(Duration::from_millis(900));
                        let _ = tx.send(Update::Transcript {
                            peer,
                            msg_id,
                            state: TranscriptState::Done(words.into()),
                        });
                    });
                    continue;
                }
                Command::ReadContents { peer, .. } => {
                    if let Some(d) = dialogs.iter_mut().find(|d| d.peer == peer) {
                        d.unread_reactions = 0;
                    }
                    let _ = up_tx.send(Update::UnreadReactions {
                        peer,
                        ids: Vec::new(),
                    });
                    let _ = up_tx.send(Update::Dialogs {
                        folder: demo_folder,
                        list: dialogs
                            .iter()
                            .filter(|d| folder_of(demo_folder, d))
                            .cloned()
                            .collect(),
                    });
                    continue;
                }
                Command::SetMuted { peer, mute } => {
                    if let Some(d) = dialogs.iter_mut().find(|d| d.peer == peer) {
                        d.muted = mute;
                    }
                    let _ = up_tx.send(Update::Dialogs {
                        folder: demo_folder,
                        list: dialogs
                            .iter()
                            .filter(|d| folder_of(demo_folder, d))
                            .cloned()
                            .collect(),
                    });
                    continue;
                }
                // Alice's chat has two pinned messages (the bar's checks).
                Command::OpenChat(peer)
                    if dialogs
                        .iter()
                        .any(|d| d.peer == peer && d.name == "Alice Johnson") =>
                {
                    let list = history
                        .iter()
                        .filter(|m| !m.text.is_empty())
                        .take(2)
                        .map(|m| PinnedItem {
                            id: m.id,
                            text: m.text.lines().next().unwrap_or("").to_string(),
                            service: 0,
                            image: None,
                        })
                        .collect();
                    let _ = up_tx.send(Update::Pinned { peer, list });
                    // Its unseen reactions (the corner button, the badge).
                    let unread = dialogs
                        .iter()
                        .find(|d| d.peer == peer)
                        .is_some_and(|d| d.unread_reactions > 0);
                    let ids = history
                        .iter()
                        .filter(|m| unread && m.reactions.as_ref().is_some_and(|r| r.unread))
                        .map(|m| m.id)
                        .collect();
                    let _ = up_tx.send(Update::UnreadReactions { peer, ids });
                }
                Command::OpenChat(peer)
                    if dialogs
                        .iter()
                        .any(|d| d.peer == peer && d.name.starts_with("Daniel")) =>
                {
                    let wallpaper = Arc::new(crate::wallpaper::ChatWallpaper {
                        colors: vec![0x7fa381, 0xfff5c5, 0x336f55, 0xfbe37d],
                        rotation: 0,
                        intensity: 50,
                        pattern: Some(crate::wallpaper::DEFAULT_PATTERN.to_vec()),
                        picture: None,
                        blur: false,
                    });
                    let _ = up_tx.send(Update::Wallpaper {
                        peer,
                        wallpaper: Some(wallpaper),
                    });
                }
                Command::OpenChat(_)
                | Command::CloseChat
                | Command::SaveDraft { .. }
                | Command::Read { .. }
                | Command::WindowActive(_)
                | Command::ViewMessages { .. }
                | Command::ViewsLoaded { .. }
                | Command::ReadThread { .. }
                | Command::TranscriptDone { .. }
                | Command::LoadUserpic { .. }
                | Command::FetchCustomEmoji(_)
                | Command::FetchMedia(..)
                | Command::FetchDownload(_)
                | Command::FetchStream { .. }
                | Command::LoadVideoUserpic
                | Command::RefreshFileReference { .. }
                | Command::RefreshEmojiKeywords { .. }
                | Command::ToggleEmojiSet { .. } => {}
                Command::LoadEmojiSet(set) => {
                    let found = match demo_emoji_sets() {
                        Update::EmojiSets {
                            installed,
                            featured,
                        } => installed.into_iter().chain(featured).find(|s| match &set {
                            tdr_data::emoji_sets::SetRef::Id(id, _) => s.info.id == *id,
                            tdr_data::emoji_sets::SetRef::ShortName(n) => {
                                s.info.short_name.eq_ignore_ascii_case(n)
                            }
                        }),
                        _ => None,
                    };
                    let found = found.or_else(|| stickers::demo_set(&set));
                    let _ = up_tx.send(Update::EmojiSetLoaded { set, found });
                }
                Command::LoadEmojiSets => {
                    let _ = up_tx.send(demo_emoji_sets());
                }
                Command::LoadReactions => {
                    let list: Vec<tdr_data::reactions::Available> = [
                        "👍",
                        "👎",
                        "❤",
                        "🔥",
                        "🥰",
                        "👏",
                        "😁",
                        "🤔",
                        "🤯",
                        "😱",
                        "🤬",
                        "😢",
                        "🎉",
                        "🤩",
                        "🤮",
                        "💩",
                        "🙏",
                        "👌",
                        "🕊",
                        "🤡",
                        "🥱",
                        "🥴",
                        "😍",
                        "🐳",
                        "❤\u{200d}🔥",
                        "🌚",
                        "🌭",
                        "💯",
                        "🤣",
                        "⚡",
                        "🍌",
                        "🏆",
                        "💔",
                        "🤨",
                        "😐",
                        "🍓",
                        "🍾",
                        "💋",
                        "🖕",
                        "😈",
                        "😴",
                        "😭",
                        "🤓",
                        "👻",
                        "👨\u{200d}💻",
                        "👀",
                        "🎃",
                        "🙈",
                        "😇",
                        "😨",
                        "🤝",
                        "✍",
                        "🤗",
                        "🫡",
                        "🎅",
                        "🎄",
                        "☃",
                        "💅",
                        "🤪",
                        "🗿",
                        "🆒",
                        "💘",
                        "🙉",
                        "🦄",
                        "😘",
                        "💊",
                        "🙊",
                        "😎",
                        "👾",
                        "🤷\u{200d}♂",
                        "🤷",
                        "🤷\u{200d}♀",
                        "😡",
                        "😂",
                        "😮",
                    ]
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        // `TDR_DEMO_REACTIONS=anim`: the first ones get the demo
                        // animations as their select, appear and effect ones.
                        let doc = |k: usize| {
                            let anim = std::env::var("TDR_DEMO_REACTIONS").as_deref() == Ok("anim");
                            match demo_custom_emoji(
                                DEMO_CUSTOM_EMOJI[k % DEMO_CUSTOM_EMOJI.len()].0,
                            ) {
                                Some(Update::CustomEmoji { doc, .. }) if anim && i < 6 => Some(doc),
                                _ => None,
                            }
                        };
                        tdr_data::reactions::Available {
                            emoticon: (*e).to_string(),
                            title: String::new(),
                            premium: false,
                            inactive: false,
                            center: None,
                            select: doc(i),
                            appear: doc(i + 1),
                            activate: None,
                            effect: None,
                            around: doc(1),
                        }
                    })
                    .collect();
                    *REACTION_ORDER.lock().unwrap() =
                        list.iter().map(|r| r.emoticon.clone()).collect();
                    let top = [
                        "👍", "❤", "🔥", "🥰", "👏", "😁", "🤔", "🤯", "😱", "🎉", "🤩",
                    ]
                    .iter()
                    .map(|e| describe::ReactionKey::Emoji((*e).to_string()))
                    .collect();
                    // Saved Messages: the default tags and one of ours named.
                    let tags: Vec<describe::ReactionKey> = ["❤", "👍", "🔥", "🎉", "⭐", "👀"]
                        .iter()
                        .map(|e| describe::ReactionKey::Emoji((*e).to_string()))
                        .collect();
                    let my_tags = vec![tdr_data::reactions::SavedTag {
                        key: describe::ReactionKey::Emoji("❤".into()),
                        title: Some("Important".into()),
                        count: 3,
                    }];
                    let _ = up_tx.send(Update::AvailableReactions {
                        list,
                        top,
                        recent: Vec::new(),
                        tags,
                        my_tags,
                    });
                    continue;
                }
                Command::LoadSavedTags => {}
                Command::LoadPremium => {
                    let option =
                        |months, amount| (months, "USD".to_string(), amount, String::new());
                    let _ = up_tx.send(Update::PremiumOptions(tdr_data::premium::options_of(&[
                        option(24, 4799),
                        option(12, 2999),
                        option(1, 499),
                    ])));
                }
                Command::OpenPremiumBot(_) => {
                    let _ = up_tx.send(Update::Toast("Can't open the Premium bot now.".into()));
                }
                Command::ToggleReaction { peer, msg_id, key } => {
                    let current = demo_reacted
                        .get(&(peer.id, msg_id))
                        .cloned()
                        .unwrap_or_else(|| {
                            history
                                .iter()
                                .find(|m| m.id == msg_id)
                                .and_then(|m| demo_reactions(peer.id, m))
                        });
                    let toggled = if peer.id == 3 {
                        demo_toggle_tag(current, &key)
                    } else {
                        demo_toggle(current, &key, peer.id == 1)
                    };
                    demo_reacted.insert((peer.id, msg_id), toggled);
                }
                Command::LoadEmojiGroups => {
                    let group = |title: &str, icon: usize, emoticons: &[&str]| {
                        tdr_data::emoji_sets::EmojiGroup {
                            title: title.into(),
                            icon: DEMO_CUSTOM_EMOJI[icon].0,
                            emoticons: emoticons.iter().map(|e| (*e).to_string()).collect(),
                            premium: false,
                        }
                    };
                    let _ = up_tx.send(Update::EmojiGroups(vec![
                        group("Greetings", 0, &["👋", "🤝", "🙂"]),
                        group("Celebrate", 1, &["🎉", "🥳", "🎂"]),
                        group("Wow", 2, &["😮", "🤩", "💎"]),
                        group("Robots", 3, &["🤖", "👾"]),
                        // More than the pill holds: the strip scrolls and is cut.
                        group("Hearts", 1, &["❤", "💕"]),
                        group("Party", 0, &["🎉", "🎊"]),
                        group("Gems", 2, &["💎", "💍"]),
                        group("Aliens", 3, &["👽", "👾"]),
                        group("Hands", 0, &["👍", "👏"]),
                        group("Cakes", 1, &["🎂", "🍰"]),
                    ]));
                }
                Command::LoadCustomEmoji(ids) => {
                    for id in ids {
                        let _ = up_tx
                            .send(demo_custom_emoji(id).unwrap_or(Update::CustomEmojiFailed(id)));
                    }
                }
                // Every demo video plays the test pattern of `tdr-webm`'s tests;
                // Daniel's video "streams" for seven seconds first (the radial).
                Command::StreamVideo { loc, .. } => {
                    let bytes = include_bytes!("../../webm/tests/data/test.mp4").to_vec();
                    let slow = matches!(loc, tdr_data::media::FileLoc::Demo { id: 520, .. });
                    // (The radial repaints the window meanwhile.)
                    let file = if slow {
                        let file = crate::stream::StreamFile::new(bytes.len());
                        let later = file.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_secs(7));
                            later.put(0, &bytes);
                        });
                        file
                    } else {
                        crate::stream::StreamFile::complete(bytes)
                    };
                    let _ = up_tx.send(Update::VideoStream {
                        key: loc.key(),
                        file,
                    });
                }
                // A click downloads a small made-up file in nine seconds, into
                // the demo's own folder.
                Command::Download {
                    loc,
                    origin,
                    save_as,
                } => {
                    let key = loc.key();
                    let found = demo_sent
                        .get(&origin.0)
                        .unwrap_or(&history)
                        .iter()
                        .find(|m| m.id == origin.1);
                    let doc = match found.and_then(|m| m.media_view.as_deref()) {
                        Some(tdr_data::media::MediaView::Document { doc, .. }) => {
                            Some(Arc::new(doc.clone()))
                        }
                        _ => None,
                    };
                    let name = doc.as_ref().map_or("photo.jpg".to_string(), |d| {
                        crate::downloads::document_name(d, 1_700_000_000)
                    });
                    let item = crate::downloads::DownloadItem {
                        started: chrono::Utc::now().timestamp_millis(),
                        key: key.clone(),
                        path: save_as.unwrap_or_else(|| demo_downloads_folder().join(name)),
                        size: doc.as_ref().map_or(0, |d| d.size.max(0) as u64),
                        peer: origin.0,
                        msg_id: origin.1,
                        doc: doc.clone(),
                        message: found.cloned().map(Arc::new),
                    };
                    let (tx, list, cancelled) = (
                        up_tx.clone(),
                        demo_downloads.clone(),
                        demo_download_cancelled.clone(),
                    );
                    cancelled.lock().unwrap().remove(&key);
                    let photo = doc.is_none();
                    if !photo {
                        let _ = up_tx.send(Update::DownloadStarted(item.clone()));
                    }
                    std::thread::spawn(move || {
                        for step in 1..=30u64 {
                            if photo {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(300));
                            if cancelled.lock().unwrap().contains(&key) {
                                return;
                            }
                            let _ = tx.send(Update::MediaProgress {
                                key: key.clone(),
                                loaded: (item.size * step / 30) as usize,
                            });
                        }
                        if let Some(dir) = item.path.parent() {
                            let _ = std::fs::create_dir_all(dir);
                        }
                        let _ = std::fs::write(&item.path, b"A file of the demo.");
                        let _ = tx.send(Update::DocumentState {
                            key,
                            loaded: true,
                            path: Some(item.path.clone()),
                        });
                        if !photo {
                            list.lock().unwrap().insert(0, item.clone());
                            let _ = tx.send(Update::DownloadDone(item));
                        }
                    });
                }
                Command::CancelDownload(key) => {
                    demo_download_cancelled.lock().unwrap().insert(key.clone());
                    let _ = up_tx.send(Update::DownloadGone {
                        key: key.clone(),
                        failed: false,
                    });
                    let _ = up_tx.send(Update::DocumentState {
                        key,
                        loaded: false,
                        path: None,
                    });
                }
                Command::LoadDownloads => {
                    let list = demo_downloads.lock().unwrap().clone();
                    let _ = up_tx.send(Update::Downloads(list));
                }
                Command::DeleteDownloads(started) => {
                    let mut list = demo_downloads.lock().unwrap();
                    for item in list.iter().filter(|i| started.contains(&i.started)) {
                        let _ = std::fs::remove_file(&item.path);
                        let _ = up_tx.send(Update::DocumentState {
                            key: item.key.clone(),
                            loaded: false,
                            path: None,
                        });
                    }
                    list.retain(|i| !started.contains(&i.started));
                    let _ = up_tx.send(Update::Downloads(list.clone()));
                }
                // The demo's even files are downloaded, and so are those the
                // rules download by themselves.
                Command::LoadDocument { loc, autoload, .. } => {
                    let key = loc.key();
                    let odd =
                        matches!(loc, tdr_data::media::FileLoc::Demo { id, .. } if id % 2 == 1);
                    if autoload && odd {
                        // An odd file the rules download: on its way for seven
                        // seconds (the radial and the progress).
                        let _ = up_tx.send(Update::MediaProgress {
                            key: key.clone(),
                            loaded: 600 * 1024,
                        });
                        let tx = up_tx.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_secs(7));
                            let _ = tx.send(Update::DocumentState {
                                key,
                                loaded: true,
                                path: None,
                            });
                        });
                    } else {
                        let loaded = autoload || !odd;
                        let _ = up_tx.send(Update::DocumentState {
                            key,
                            loaded,
                            path: None,
                        });
                    }
                }
                Command::LoadMedia(loc, _) => {
                    let key = loc.key();
                    match loc {
                        tdr_data::media::FileLoc::Demo { id, w, h } => {
                            let (image, size) = demo_picture(id, w, h);
                            let _ = up_tx.send(Update::MediaImage { key, image, size });
                        }
                        tdr_data::media::FileLoc::Map { w, h, .. } => {
                            let (image, size) = demo_picture(640, w, h);
                            let _ = up_tx.send(Update::MediaImage { key, image, size });
                        }
                        _ => {
                            let _ = up_tx.send(Update::MediaFailed(key));
                        }
                    }
                }
                Command::LoadStatuses => {
                    let ids: Vec<i64> = DEMO_CUSTOM_EMOJI.iter().map(|e| e.0).collect();
                    let own = tdr_data::emoji_sets::StatusChoice::custom;
                    let _ = up_tx.send(Update::Statuses(tdr_data::emoji_sets::StatusLists {
                        colored: ids.iter().take(2).copied().collect(),
                        recent: ids.iter().rev().take(4).copied().collect(),
                        collectibles: ids.iter().skip(3).take(2).copied().map(own).collect(),
                        defaults: ids,
                    }));
                }
                Command::SetEmojiStatus { choice, .. } => {
                    me.badge = match choice {
                        Some(choice) => PeerBadge::Status {
                            id: choice.document(),
                            verified: false,
                        },
                        None => PeerBadge::Premium,
                    };
                    let _ = up_tx.send(Update::Me(me.clone()));
                }
                Command::LoadGiftBoxes => {
                    let ids = DEMO_CUSTOM_EMOJI.iter().map(|e| e.0).collect();
                    let boxes = tdr_data::gift_message::GiftBoxes::demo(ids);
                    let _ = up_tx.send(Update::GiftBoxes(boxes));
                }
                Command::LoadDice(_) | Command::ToggleTodo { .. } => {}
                Command::LoadGreetings => {
                    let _ = up_tx.send(Update::Greetings(vec![stickers::DEMO_STICKERS.start]));
                }
                Command::GiveawayInfo { .. } => {
                    let _ = up_tx.send(Update::GiveawayInfo(Some(card::GiveawayInfo {
                        title: "Giveaway ended",
                        plate: Some(("You didn't win a prize in this giveaway.".into(), false)),
                        text: vec![
                            "This giveaway was sponsored by the admins of **Telegram Tips**, who \
                             acquired **5,000 Stars** for its followers."
                                .into(),
                            "On **December 31**, Telegram automatically selected 100 random \
                             subscribers of **Telegram Tips** and other listed groups and channels."
                                .into(),
                        ],
                        cancelled: None,
                    })));
                }
                Command::LoadAnimatedEmoji => {
                    // The demo's animations stand for a few emoji.
                    let list = [("❤", 1usize), ("👋", 0)]
                        .iter()
                        .filter_map(|(e, k)| match demo_custom_emoji(DEMO_CUSTOM_EMOJI[*k].0) {
                            Some(Update::CustomEmoji { doc, .. }) => Some(((*e).to_string(), doc)),
                            _ => None,
                        })
                        .collect();
                    let _ = up_tx.send(Update::AnimatedEmoji(list));
                }
                Command::LoadOlder(_) if older_left > 0 => {
                    let first = history.first().map_or(1000, |m| m.id);
                    let first_date = history.first().map_or(start, |m| m.date);
                    let page: Vec<MessageItem> = (1..=20)
                        .rev()
                        .map(|k| {
                            let date = first_date - k * 3 * 3600;
                            MessageItem {
                                id: first - k,
                                out: k % 3 == 0,
                                text: format!("Older message #{}", older_left - 20 + k),
                                media: None,
                                service_names: Vec::new(),
                                service: None,
                                edited: false,
                                sending: false,
                                read: (k % 3 == 0).then_some(true),
                                time: present::message_time(date),
                                date,
                                sender: None,
                                author: demo_author(k % 3 == 0),
                                forwarded: None,
                                original: None,
                                invert_media: false,
                                views_text: None,
                                via: None,
                                badge: None,
                                media_unread: false,
                                community: None,
                                gift: None,
                                card: None,
                                call: None,
                                pinned: false,
                                markup: None,
                                entities: Vec::new(),
                                forward_date: None,
                                edit_date: None,
                                perms: MessagePerms::default(),
                                post: None,
                                reply: None,
                                thread_root: None,
                                media_view: None,
                                grouped_id: None,
                                reactions: None,
                            }
                        })
                        .collect();
                    older_left -= 20;
                    history.splice(0..0, page);
                }
                Command::LoadOlder(_) => {}
                // `TDR_DEMO_SEND_FAIL=1`: nothing is sent, as with a server error.
                Command::Send {
                    peer,
                    text,
                    entities,
                    typed,
                    ..
                } if std::env::var_os("TDR_DEMO_SEND_FAIL").is_some() => {
                    let _ = up_tx.send(Update::Toast("Not sent: demo".into()));
                    let _ = up_tx.send(Update::SendFailed {
                        peer,
                        text: Some(FailedText {
                            text,
                            entities,
                            typed,
                        }),
                    });
                }
                Command::DeleteDays { .. } => {}
                Command::Delete { peer, ids, .. } => {
                    let _ = up_tx.send(Update::Deleted {
                        peer,
                        ids: ids.clone(),
                    });
                    demo_deleted.extend(ids.into_iter().map(|id| (peer, id)));
                }
                Command::Edit {
                    peer,
                    id,
                    text,
                    entities,
                } => {
                    let new = message_text(&text, &describe_entities(&entities));
                    demo_edited.insert((peer, id), new);
                    let _ = up_tx.send(Update::Edited {
                        peer,
                        id,
                        error: None,
                    });
                }
                Command::Forward {
                    to, forward, toast, ..
                } => {
                    for id in &forward.ids {
                        let Some(m) = demo_sent
                            .get(&forward.from)
                            .and_then(|l| l.iter().find(|m| m.id == *id))
                        else {
                            continue;
                        };
                        next_id += 1;
                        let now = Local::now().timestamp() as i32;
                        let name = m.sender.as_ref().map(|(n, _)| n.clone());
                        let name = name.unwrap_or_else(|| {
                            if m.out { "Alex Morgan" } else { "Bob Smith" }.into()
                        });
                        demo_forwarded.push((
                            to,
                            MessageItem {
                                id: next_id,
                                out: true,
                                read: Some(false),
                                date: now,
                                time: present::message_time(now),
                                sender: None,
                                author: demo_author(true),
                                reply: None,
                                post: None,
                                edited: false,
                                pinned: false,
                                perms: MessagePerms {
                                    mine: true,
                                    ..Default::default()
                                },
                                grouped_id: m.grouped_id.map(|g| g + i64::from(next_id - id)),
                                // Our own from Saved Messages come without a name
                                // (`computeDropForwardedInfo`).
                                forwarded: (!forward.drop_author
                                    && (forward.from != PeerKey::user(3) || m.forwarded.is_some()))
                                .then(|| {
                                    m.forwarded.clone().unwrap_or(ForwardLine {
                                        link: None,
                                        name,
                                        author: Some(m.author.clone()),
                                        story: false,
                                    })
                                }),
                                text: match &m.media_view {
                                    Some(_) if forward.drop_captions => String::new(),
                                    _ => m.text.clone(),
                                },
                                ..m.clone()
                            },
                        ));
                    }
                    if let Some(text) = toast {
                        let _ = up_tx.send(Update::Toast(text));
                    }
                }
                Command::ForwardTargets => {
                    let mut list: Vec<DialogItem> = dialogs
                        .iter()
                        .filter(|d| d.compose == Compose::Field)
                        .cloned()
                        .collect();
                    if let Some(at) = list.iter().position(|d| d.peer == PeerKey::user(3)) {
                        list[..=at].rotate_right(1);
                    }
                    let some = list.iter().step_by(2).map(|d| d.peer).collect();
                    let _ = up_tx.send(Update::ForwardTargets {
                        list,
                        folders: HashMap::from([(1, some)]),
                    });
                    continue;
                }
                Command::Share { toast, .. } => {
                    let _ = up_tx.send(Update::Toast(toast));
                }
                Command::PostLink { id, .. } => {
                    let link = format!("https://t.me/telegramtips/{id}");
                    let _ = up_tx.send(Update::PostLink(link));
                }
                Command::ShareTopics(peer) => {
                    let _ = up_tx.send(Update::ShareTopics {
                        peer,
                        topics: demo_topics(),
                    });
                }
                Command::Send {
                    peer,
                    text,
                    entities,
                    reply_to,
                    ..
                } => {
                    next_id += 1;
                    let reply = reply_to.and_then(|r| {
                        let m = demo_sent.get(&peer)?.iter().find(|m| m.id == r.msg_id)?;
                        let quote = r.quote.is_some();
                        Some(ReplyLine {
                            peer,
                            msg_id: m.id,
                            name: if m.out { "Alex Morgan" } else { "Bob Smith" }.into(),
                            color: Some(m.author.color),
                            text: r.quote.map_or_else(|| m.text.clone(), |q| q.text),
                            quote,
                            image: None,
                            type_icon: None,
                            accent: 0,
                            custom: Vec::new(),
                            missing: false,
                            multiline: quote,
                            peer_icon: None,
                            group: None,
                        })
                    });
                    let mut item = local_echo(next_id, &text, &entities, demo_author(true), reply);
                    item.sending = false;
                    history.push(item);
                }
                // The demo's upload takes three seconds (the local copy's
                // radial), then the message comes.
                Command::SendRecorded {
                    peer,
                    media,
                    reply_to,
                    progress_key: Some(key),
                } => {
                    if demo_cancelled.remove(&key) {
                        continue;
                    }
                    play_recorded(&up_tx, &media, &Some(key.clone()));
                    let (tx, back) = (up_tx.clone(), self_cmd.clone());
                    std::thread::spawn(move || {
                        let size = media.file().0.len();
                        for step in 1..=10 {
                            std::thread::sleep(Duration::from_millis(300));
                            let _ = tx.send(Update::MediaProgress {
                                key: key.clone(),
                                loaded: size * step / 10,
                            });
                        }
                        if let Some(back) = back.upgrade() {
                            let _ = back.send(Command::SendUploaded {
                                peer,
                                media,
                                file: tdr_data::Uploaded::demo(),
                                reply_to,
                                progress_key: Some(key),
                            });
                        }
                    });
                }
                Command::Stickers(stickers::Request::Send(sending)) => {
                    next_id += 1;
                    let (caption, entities) = match &sending.what {
                        tdr_data::stickers::Outgoing::Document {
                            caption, entities, ..
                        } => (caption.as_str(), entities.as_slice()),
                        _ => ("", &[][..]),
                    };
                    let mut item = local_echo(next_id, caption, entities, demo_author(true), None);
                    item.sending = false;
                    item.media_view = Some(Arc::new(match &sending.view {
                        tdr_data::media::MediaView::Dice { emoji, .. } => {
                            tdr_data::media::MediaView::Dice {
                                emoji: emoji.clone(),
                                value: 1 + next_id % 6,
                            }
                        }
                        view => view.clone(),
                    }));
                    history.push(item);
                }
                Command::Stickers(request) => {
                    for answer in stickers::demo(request) {
                        let _ = up_tx.send(Update::Stickers(answer));
                    }
                    continue;
                }
                Command::SendRecorded { media, .. } => {
                    next_id += 1;
                    let mut item = local_echo(next_id, "", &[], demo_author(true), None);
                    item.sending = false;
                    item.media_view = Some(Arc::new(recorded_view(
                        900_000 + i64::from(next_id),
                        &media,
                    )));
                    history.push(item);
                }
                Command::SendUploaded {
                    peer,
                    media,
                    reply_to,
                    progress_key,
                    ..
                } => {
                    if !progress_key.is_some_and(|k| demo_cancelled.remove(&k))
                        && let Some(back) = self_cmd.upgrade()
                    {
                        let _ = back.send(Command::SendRecorded {
                            peer,
                            media,
                            reply_to,
                            progress_key: None,
                        });
                    }
                }
                Command::CancelUpload { key } => {
                    demo_cancelled.insert(key);
                }
                Command::RecordedFailed { peer } => {
                    let _ = up_tx.send(Update::SendFailed { peer, text: None });
                }
                Command::SendAction { .. } => {}
                Command::AiCompose { serial, request } => {
                    let tx = up_tx.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(1200));
                        let _ = tx.send(Update::AiComposed {
                            serial,
                            result: Ok(demo_ai_composed(&request)),
                        });
                    });
                }
                Command::AiTones => {
                    let _ = up_tx.send(Update::AiTones(demo_ai_tones(&demo_tones)));
                }
                Command::AiCreateTone {
                    title,
                    prompt,
                    emoji_id,
                    ..
                } => {
                    let tone = tdr_data::ai_compose::Tone {
                        id: 7000 + demo_tones.len() as i64,
                        access_hash: 1,
                        slug: title.to_lowercase(),
                        title,
                        emoji_id,
                        prompt,
                        creator: true,
                        ..Default::default()
                    };
                    demo_tones.push(tone.clone());
                    let _ = up_tx.send(Update::AiToneCreated(Ok(tone)));
                    let _ = up_tx.send(Update::AiTones(demo_ai_tones(&demo_tones)));
                }
                Command::AiRemoveTone(tone) => {
                    demo_tones.retain(|t| t.id != tone.id);
                    let _ = up_tx.send(Update::AiTones(demo_ai_tones(&demo_tones)));
                }
                Command::AiUpdateTone {
                    tone,
                    title,
                    prompt,
                    emoji_id,
                    display_author,
                } => {
                    // The demo has no user of its own to link to.
                    let _ = display_author;
                    let updated = tdr_data::ai_compose::Tone {
                        title,
                        prompt,
                        emoji_id,
                        ..tone
                    };
                    for t in &mut demo_tones {
                        if t.id == updated.id {
                            *t = updated.clone();
                        }
                    }
                    let _ = up_tx.send(Update::AiToneUpdated(Ok(updated)));
                    let _ = up_tx.send(Update::AiTones(demo_ai_tones(&demo_tones)));
                }
                Command::AiResolveTone(slug) => {
                    let found = demo_tones
                        .iter()
                        .find(|t| t.slug == slug)
                        .cloned()
                        .or_else(|| (slug == "pirate").then(demo_pirate_tone));
                    let tx = up_tx.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(400));
                        let _ = tx.send(Update::AiToneResolved {
                            slug,
                            result: Ok(found),
                        });
                    });
                }
                Command::AiToneExample { serial, num, .. } => {
                    let tx = up_tx.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(1500));
                        let _ = tx.send(Update::AiToneExample {
                            serial,
                            result: Ok(demo_pirate_example(num)),
                        });
                    });
                }
                Command::AiSaveTone(tone) => {
                    if !demo_tones.iter().any(|t| t.id == tone.id) {
                        demo_tones.push(tone.clone());
                    }
                    let _ = up_tx.send(Update::AiToneSaved(Ok(tone)));
                    let _ = up_tx.send(Update::AiTones(demo_ai_tones(&demo_tones)));
                }
            }
            // Replies: two of the first messages answer earlier ones.
            let n = count as usize;
            for (at, to) in [
                (n.saturating_sub(1), n.saturating_sub(4)),
                (n.saturating_sub(3), n.saturating_sub(6)),
            ] {
                if at < n && to < n && at != to && history[to].service.is_none() {
                    let target = history[to].clone();
                    let name = if target.out {
                        "Alex Morgan"
                    } else {
                        "Bob Smith"
                    };
                    history[at].reply = Some(ReplyLine {
                        peer: PeerKey::user(1),
                        msg_id: target.id,
                        name: name.into(),
                        color: Some(target.author.color),
                        text: target.text.lines().next().unwrap_or("").to_string(),
                        quote: false,
                        image: None,
                        type_icon: None,
                        accent: 0,
                        custom: Vec::new(),
                        missing: false,
                        multiline: false,
                        peer_icon: None,
                        group: None,
                    });
                }
            }
            for i in 0..9 {
                // Daniel's chat shows the media.
                let mut messages = if i + 1 == 7 {
                    demo_media_history(today(9, 0))
                } else {
                    history.clone()
                };
                if i + 1 == 1 && std::env::args().any(|a| a == "--gifts") {
                    let like = messages.iter().rev().find(|m| m.service.is_none()).cloned();
                    let last = messages.iter().map(|m| m.id).max().unwrap_or(0);
                    for (n, (text, card)) in gift_message::demo(last + 1, today(12, 0))
                        .into_iter()
                        .enumerate()
                    {
                        // Alice's name opens the profile and has an emoji.
                        let (own, other) = (PeerKey::user(1), "Alice Johnson\u{1f460}");
                        let name = marked(own, other);
                        let (text, service_names) = split_names(&text.replace("Alice", &name));
                        messages.extend(like.clone().map(|m| MessageItem {
                            service_names,
                            id: last + 1 + n as i32,
                            text: String::new(),
                            entities: Vec::new(),
                            media: None,
                            media_view: None,
                            grouped_id: None,
                            reply: None,
                            reactions: None,
                            service: Some(text),
                            gift: Some(Arc::new(card)),
                            ..m
                        }));
                    }
                }
                if i + 1 == 1
                    && std::env::args().any(|a| a == "--cards")
                    && let Some(like) = messages.iter().rev().find(|m| !m.out).cloned()
                {
                    let media = demo_media_history(today(9, 0));
                    let first = messages.iter().map(|m| m.id).max().unwrap_or(0) + 1;
                    messages.extend(demo_cards::messages(first, &like, &media));
                }
                if i + 1 == 1
                    && let Some(kind) = std::env::args()
                        .find_map(|a| Some(a.strip_prefix("--greeting=")?.to_string()))
                {
                    let author = demo_author(false);
                    messages = match kind.as_str() {
                        "bot" => vec![about::demo_bot(&author)],
                        n => about::demo_person(&author, "Alice", n.parse().unwrap_or(0)),
                    };
                }
                // Groups (Rust Developers, Weekend Hiking, Design Team) show sender names.
                if matches!(i + 1, 2 | 6 | 8) {
                    for m in messages
                        .iter_mut()
                        .filter(|m| !m.out && m.service.is_none())
                    {
                        m.sender = Some(("Bob Smith".into(), m.author.color));
                    }
                }
                if dialogs.get(i as usize).is_some_and(|d| d.is_replies) {
                    demo_as_replies(&mut messages);
                }
                // Saved Messages: incoming ones are forwards from Alice's chat, one
                // of them saved from Bob (a forward of a forward).
                if i + 1 == 3 {
                    for (k, m) in messages
                        .iter_mut()
                        .enumerate()
                        .filter(|(_, m)| !m.out && m.service.is_none())
                    {
                        m.original = Some((PeerKey::user(1), m.id));
                        m.author = demo_author(false);
                        m.sender = Some(("Bob Smith".into(), m.author.color));
                        if k % 2 == 0 {
                            m.forwarded = Some(ForwardLine {
                                link: None,
                                name: "Alice Johnson".into(),
                                author: Some(Author {
                                    key: Some(PeerKey::user(1)),
                                    initials: "AJ".into(),
                                    color: color_index(1),
                                    photo: None,
                                    verification: None,
                                    badge: PeerBadge::None,
                                }),
                                story: false,
                            });
                        }
                    }
                }
                // The channel (Telegram Tips): posts with views, a signature and
                // comments on some.
                if dialogs
                    .get(i as usize)
                    .is_some_and(|d| d.kind == ChatKind::Channel)
                {
                    let name = dialogs[i as usize].name.clone();
                    let color = dialogs[i as usize].color;
                    for (k, m) in messages
                        .iter_mut()
                        .enumerate()
                        .filter(|(_, m)| m.service.is_none())
                    {
                        m.out = false;
                        m.read = None;
                        m.sender = Some((name.clone(), color));
                        m.author = Author {
                            key: Some(PeerKey::user(i + 1)),
                            initials: initials(&name),
                            color,
                            photo: None,
                            verification: None,
                            badge: PeerBadge::None,
                        };
                        m.post = Some(Post {
                            views: Some(present::count_short([12, 987, 12_345, 1_234_567][k % 4])),
                            signature: (k % 5 == 1).then(|| "Alice".to_string()),
                            comments: match k % 3 {
                                0 => Some(present::comments_text(3)),
                                1 => Some(present::comments_text(0)),
                                _ => None,
                            },
                            repliers: if k % 3 == 0 {
                                vec![demo_author(false), demo_author(true)]
                            } else {
                                Vec::new()
                            },
                            discussion: Some(PeerKey::user(2)),
                            comments_small: (k % 3 == 0).then(|| "3".to_string()),
                        });
                    }
                    // The last post is an article, the one before three tracks.
                    let mut last = messages.iter_mut().rev().filter(|m| m.service.is_none());
                    let article = last.next();
                    let tracks = demo_media_history(today(9, 0));
                    let tracks = tracks
                        .into_iter()
                        .rev()
                        .filter(|m| m.grouped_id == Some(80));
                    for (m, track) in last.zip(tracks) {
                        (m.text, m.entities) = (String::new(), Vec::new());
                        (m.media, m.media_view) = (track.media, track.media_view);
                        m.grouped_id = Some(80);
                        m.reply = None;
                    }
                    if let Some(m) = article {
                        let has = |a: &str| std::env::args().any(|own| own == a);
                        let rtl = has("--article=rtl");
                        let flat = if rtl {
                            crate::demo_article::rtl()
                        } else if has("--article=math") {
                            crate::demo_article::formulas()
                        } else {
                            crate::demo_article::flat()
                        };
                        m.out = rtl;
                        let article_id = m.id;
                        if rtl {
                            m.post = None;
                        }
                        (m.text, m.entities) = message_text(&flat.text, &flat.entities);
                        (m.media, m.media_view) = (None, None);
                        if rtl {
                            for m in messages
                                .iter_mut()
                                .filter(|m| m.id % 2 == 0 && m.id != article_id)
                            {
                                m.text = "שלום, Alice! נפגש ב־18:30 ליד התחנה, ואז נלך אל \
                                          הנמל ונראה את הסירות.\nOne line in English."
                                    .into();
                                m.entities = Vec::new();
                            }
                        }
                    }
                }
                let peer = PeerKey::user(i + 1);
                messages.extend(
                    demo_forwarded
                        .iter()
                        .filter(|(p, _)| *p == peer)
                        .map(|(_, m)| m.clone()),
                );
                messages.sort_by_key(|m| m.id);
                messages.retain(|m| !demo_deleted.contains(&(peer, m.id)));
                let group = (dialogs.get(i as usize)).is_some_and(|d| d.kind == ChatKind::Group);
                if let Some(m) = (messages.iter_mut()).find(|m| group && m.service.is_some()) {
                    let card = community::demo_card(&dialogs, "Bob");
                    m.service = Some(card.text.iter().map(|(t, _)| t.as_str()).collect());
                    m.community = Some(card);
                }
                for m in &mut messages {
                    if let Some((text, entities)) = demo_edited.get(&(peer, m.id)) {
                        m.text = text.clone();
                        m.entities = entities.clone();
                        m.edited = true;
                    }
                    m.perms.mine |= m.out;
                    m.perms.editable = m.service.is_none()
                        && m.call.is_none()
                        && m.forwarded.is_none()
                        && editable_media(m.media_view.as_deref());
                    m.reactions = match demo_reacted.get(&(i + 1, m.id)) {
                        Some(r) => r.clone(),
                        None => demo_reactions(i + 1, m),
                    };
                }
                demo_sent.insert(peer, messages.clone());
                let _ = up_tx.send(Update::History {
                    peer,
                    messages,
                    complete: older_left == 0,
                    newer: false,
                    focus: focus
                        .filter(|(p, _)| *p == PeerKey::user(i + 1))
                        .map(|(_, id)| id),
                    thread: None,
                });
            }
            focus = None;
        }
    });
    (cmd_tx, up_rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_like_tdesktop() {
        assert_eq!(initials("Pavel Durov"), "PD");
        assert_eq!(initials("telegram"), "T");
        assert_eq!(initials("  "), "");
        assert_eq!(initials("Анна Иванова"), "АИ");
    }
}
