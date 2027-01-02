//! What the window is told. A new part has its own `Answer` in its own module and one line
//! here.

use super::*;

#[derive(Debug, Clone)]
pub enum Update {
    /// A poll's results, the end of a vote.
    Poll(polls::Answer),
    Player(player::Answer),
    Stickers(stickers::Answer),
    SendFiles(send_files::Answer),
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
    MediaView(media_view::Answer),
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
