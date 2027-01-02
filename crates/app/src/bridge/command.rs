//! What the window asks of the data thread. A new part has its own `Request` in its own
//! module and one line here.

use super::*;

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
    /// What the player needs (`bridge::player`).
    Player(player::Request),
    /// The panel's stickers and GIFs.
    Stickers(stickers::Request),
    /// Files and media (`bridge::send_files`).
    SendFiles(send_files::Request),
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
        change: tdr_data::message_actions::MediaChange,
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
    MediaView(media_view::Request),
}

/// A download to the disk on its way to the data loop.
#[derive(Debug, Clone)]
pub struct DownloadJob {
    pub(super) loc: tdr_data::media::FileLoc,
    pub(super) origin: (PeerKey, i32),
    pub(super) save_as: Option<PathBuf>,
    pub(super) name: String,
    pub(super) row: MessageRow,
    pub(super) size: u64,
    /// Its file reference was refreshed once.
    pub(super) refreshed: bool,
}

/// The text of a message that was not sent.
#[derive(Debug, Clone)]
pub struct FailedText {
    pub text: String,
    pub entities: Vec<tdr_data::OutEntity>,
    pub typed: bool,
}
