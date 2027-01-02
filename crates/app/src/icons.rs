//! tdesktop's icons (`Telegram/Resources/icons`, vendored in `assets/tdesktop-icons`).
//!
//! They are grayscale masks in three scales; tdesktop tints them with a palette color at
//! draw time. GPUI draws images as they are, so a tinted copy is made once per
//! (icon, color, scale) and cached.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use gpui::{Div, RenderImage, Window, div, img, prelude::*, px};
use tdr_data::filters::FilterIcon;
use tdr_theme::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    // The profiles (`info.style`, `info_profile_top_bar.style`).
    InfoAddMember,
    InfoSearch,
    InfoMembers,
    InfoMediaPhoto,
    InfoMediaVideo,
    InfoMediaGif,
    InfoMediaFile,
    InfoMediaAudio,
    InfoMediaLink,
    InfoMediaVoice,
    InfoCommonGroups,
    InfoBlock,
    InfoReport,
    ProfileMessage,
    ProfileSetPhoto,
    ProfileAddStory,
    ProfileEditInfo,
    ProfileMute,
    ProfileUnmute,
    ProfileCall,
    ProfileGift,
    ProfileJoin,
    ProfileReport,
    ProfileLeave,
    ProfileLiveStream,
    ProfileMore,
    ProfileManage,
    // The Downloads bar and the media lists (`overview.style`).
    DialogsDownloads,
    FastToOriginal,
    PlaylistPlay,
    OverviewVideoPlay,
    HistoryAudioCancel,
    MediaFileEmpty,
    MediaPhotoEmpty,
    MediaVideoEmpty,
    MediaLinkEmpty,
    MediaAudioEmpty,
    MediaVoiceEmpty,
    DialogsMenu,
    DialogsPinned,
    NightMode,
    Send,
    DownArrow,
    /// The chat list's "scroll to top" arrow: `DownArrow` flipped (`dialogsToUpAbove`).
    UpArrow,
    DownCircle,
    DownShadow,
    /// Before a group's name in the chat list.
    ChatGroup,
    ChatForum,
    ChatChannel,
    ChatBot,
    /// The round "go to original" button of forwarded messages
    /// (`historyGoToOriginalIcon`).
    GoToOriginal,
    /// The round "share" button beside channel posts (`historyFastShareIcon`).
    FastShare,
    /// The eye before a post's view count (`historyViewsInIcon`).
    HistoryViews,
    /// The comments button of posts (`historyCommentsIn`, `historyCommentsOpenIn`).
    HistoryComments,
    /// `historyFastCommentsIcon`: the round comments button beside media
    /// without a bubble.
    FastComments,
    HistoryCommentsOpen,
    /// The channel's "Direct Messages" button (`historyDirectMessage`).
    MenuChatDiscuss,
    /// The archive's userpic (`dialogsArchiveUserpic`) and its menus' icons.
    ArchiveUserpic,
    /// The shield at the right of "Connecting..." (`connectingProxyOff`).
    ProxyOff,
    /// A checked menu item's check (`mediaPlayerMenuCheck`) and the phone's
    /// "Hide with Spoiler" (`menuIconSpoiler`).
    PlayerCheck,
    MenuSpoiler,
    /// The bar over the field while replying (`historyReplyIcon`) and its cross.
    InputReply,
    InputReplyQuote,
    InputEdit,
    InputForward,
    InputSave,
    BoxButtonClose,
    /// The chat's "⋮" menu (`fillHistoryActions`, `FillMuteMenu`).
    MenuInfo,
    MenuReport,
    MenuColors,
    MenuExport,
    MenuClear,
    MenuBoosts,
    MenuCreatePoll,
    MenuMute,
    MenuMuteFor,
    MenuSoundOff,
    MenuSoundSelect,
    MenuShareOff,
    MenuSharing,
    MenuArchiveOpen,
    MenuNewWindow,
    MenuCollapse,
    MenuExpand,
    MenuAsMessages,
    /// The sections of an open community in the narrow list.
    CommunityJoined,
    CommunityViewable,
    CommunityHidden,
    MenuToMainMenu,
    MenuFromMainMenu,
    MenuMarkRead,
    MenuMarkUnread,
    MenuArchive,
    MenuNews,
    /// `dialogsSearchTagArrow`, `postsSearchArrow`.
    MiniArrow,
    /// `dialogsSearchTagLocked`.
    MiniTagLock,
    MenuUnarchive,
    MenuBlock,
    MenuAddToFolder,
    MenuSearch,
    /// The chat header's back arrow (`infoTopBarBackIcon`).
    Back,
    /// The shadow at the edge of a chat sliding in (`slideShadow`), stretched.
    SlideShadow,
    /// Send state of the last message in the chat list: sent (✓), read (✓✓).
    DialogsSent,
    DialogsReceived,
    /// The same in an outgoing bubble.
    HistorySent,
    /// `historySendingIcon` (`dialogs/dialogs_sending`): not sent yet.
    HistorySending,
    HistoryReceived,
    /// In the top right corner of a block quote (`chat/mini_quote`).
    MiniQuote,
    MiniQuoteFlipped,
    /// In the top right corner of a code block (`chat/mini_copy`).
    MiniCopy,
    // Popup menu items (`menuIcon*`, `whenEdited`, `whenOriginal`).
    MenuReply,
    MenuEdit,
    MenuPin,
    MenuCopy,
    MenuForward,
    MenuDelete,
    MenuSelect,
    MenuInvite,
    MenuCalendar,
    /// The search field's calendar and "from" (`dialogsCalendar`,
    /// `dialogsSearchFrom`), the cross of "Search messages in"
    /// (`dialogsCancelSearchInPeer`), `menuIconChats`.
    DialogsCalendar,
    /// `dialogsAddStory`.
    DialogsAddStory,
    /// `menuIconCommunity`.
    MenuCommunity,
    DialogsSearchFrom,
    DialogsCancelSearch,
    MenuChats,
    /// `calendarNext`, `calendarPrevious` (flipped).
    CalendarDown,
    CalendarUp,
    MenuPayment,
    MenuEdited,
    MenuForwarded,
    MenuNotifications,
    /// A submenu's arrow (`defaultMenuArrow`).
    MenuSubmenuArrow,
    /// Folder icons (`Ui::FilterIcon`, `folders/folders_*`).
    Folder(FilterIcon),
    // The chat header (`topBarSearch`, `topBarCall`, `topBarInfo`, `menuToggleIcon`).
    TopBarSearch,
    TopBarCall,
    TopBarProfile,
    MenuDots,
    // The message field (`historyAttach`, `historyAttachEmoji`, the record button).
    InputAttach,
    /// `historyReplaceMedia`.
    InputReplace,
    InputSmile,
    InputRecord,
    // `historyAiComposeButton` (three layers) and `historyExpandComposeButton`: SVGs.
    AiLetters,
    /// The AI Editor's tabs and styles (`aiComposeTab*Icon`,
    /// `aiComposeAddStyleIcon`, `aiToneIconPreviewPlaceholder`).
    MenuEditStars,
    MenuEditStarsAdd,
    MenuSearchCheck,
    MenuZoomIn,
    MenuEarn,
    SettingsGift,
    SettingsEarn,
    MenuUnique,
    MenuPalette,
    MenuAllMedia,
    MenuStealthLocked,
    /// `giftBoxHiddenMark`.
    GiftHidden,
    InfoMediaStories,
    InfoStoriesArchive,
    ToastInfo,
    HiddenAuthor,
    /// `dialogsMyNotesUserpic`.
    MyNotes,
    MenuZoomOut,
    AiStyleTone,
    MenuStats,
    MenuShare,
    /// `menuIconShortcut`.
    MenuShortcut,
    /// `importantTooltipHide`'s cross (`calls/video_tooltip`).
    VideoTooltip,
    /// `aiComposeSendButton`'s round send arrow.
    InputSendRound,
    AiStar1,
    AiStar2,
    Expand,
    /// Transcription's microphone (`settingsIconDictation`), also the lock's
    /// resume icon (`historyRecordLockInput`).
    Dictation,
    /// The record bar's lock (`RecordBarLock`: `historyRecordLock*`), its
    /// round resume icon, the Play Once button (`historyRecordVoiceOnce*`)
    /// and the listen state's delete (`historyRecordDelete`).
    RecordLockTop,
    RecordLockTopShadow,
    RecordLockBottom,
    RecordLockBottomShadow,
    RecordLockArrow,
    RecordLockRound,
    VoiceOnceBg,
    VoiceOnceNumber,
    VoiceOnceInactive,
    RecordDelete,
    /// `menuIconDownload`.
    MenuDownload,
    /// The "›" after links like "Learn More" (`textMoreIconEmoji`).
    MoreArrow,
    /// `infoStarsUnderstood`'s hand.
    Understood,
    /// The rating (`level*`, `infoRating*`): a level's shape, by its place.
    Level(u8),
    LevelWarning,
    /// `levelNegativeBubble`.
    LevelWarningLarge,
    RatingCrown,
    RatingGifts,
    RatingUsers,
    RatingRefund,
    /// The small star and the small Gram sign of prices (`starIconEmojiSmall`,
    /// `starIconEmoji`, `tonIconEmoji`).
    MiniStar,
    /// `premiumRequiredIcon`, `directMessagesIcon`: of chats that can't be written to freely.
    ChatLocked,
    ChatMessages,
    PriceStar,
    PriceGram,
    /// `collectibleUsernamePattern`.
    UsernamePattern,
    /// `messagePrivacyLock`: a radio button that needs Premium.
    RightsLock,
    /// The info box's microphone (`settingsDictationArt`).
    RecordFilled,
    /// Telegram Premium's feature icons (`settingsPremiumIcon*`).
    SettingsChat,
    SettingsStickers,
    SettingsEmoji,
    SettingsPhoto,
    SettingsStories,
    PremiumChannelsOff,
    PremiumStatus,
    PremiumLike,
    PremiumPlay,
    PremiumSpeed,
    PremiumVoice,
    PremiumFiles,
    PremiumTranslations,
    PremiumLastSeen,
    PremiumPrivacy,
    PremiumMarket,
    PremiumEffects,
    PremiumDouble,
    PremiumTags,
    PremiumRich,
    PremiumChecklist,
    PremiumPeerColors,
    // `Window::ConnectionState`: the box's round ends and their shadow (the body
    // between them is drawn).
    ConnectingLeft,
    ConnectingRight,
    ConnectingLeftShadow,
    ConnectingRightShadow,
    // Stars, programs of mini apps and what a bot's profile has.
    MenuBot,
    Menu2svOff,
    MenuAntispam,
    MenuTransparent,
    MenuSimple,
    LinksCopy,
    SmallStar,
    TransferArrow,
    IntroDropdown,
    SettingsPlus,
    DeviceIos,
    DeviceAndroid,
    Fragment,
    FoldersChannels,
    MiniSubscribers,
    // The main menu (`menuIcon*`, `settingsIconAdd`) and the menu button's dot.
    MenuProfile,
    MenuGroups,
    MenuChannel,
    MenuUserHide,
    MenuCaptionHide,
    MenuCaptionShow,
    MenuReplace,
    MenuContacts,
    MenuPhone,
    MenuSaved,
    MenuSettings,
    SettingsAdd,
    DialogsMenuUnread,
    DialogsMenuUnreadDot,
    // The login screens.
    IntroQrPlane,
    IntroCountryDropdown,
    /// Turned over (`intro_country_dropdown-flip_vertical`).
    DropdownFlipped,
    BoxBack,
    /// `box_button_back-flip_horizontal`.
    BoxForward,
    // Settings (`menuIcon*`) and its top bar.
    MenuAddAccount,
    MenuLeave,
    MenuQrCode,
    MenuLock,
    MenuChatBubble,
    SettingsLanguage,
    /// `expand_arrow_small-flip_vertical`: points up.
    ExpandArrowSmall,
    /// `info/edit/expand_arrow_small` as drawn (pointing down).
    ExpandArrowSmallDown,
    TabsUndo,
    MenuShowInFolder,
    MenuManage,
    MenuUnmute,
    MenuPowerUsage,
    MenuTranslate,
    MenuShowInChat,
    InterfaceScale,
    MenuShop,
    MenuGiftPremium,
    MenuFaq,
    MenuEmojiObjects,
    EmojiRecent,
    EmojiSmile,
    EmojiNature,
    EmojiFood,
    EmojiActivities,
    EmojiTravel,
    EmojiLove,
    EmojiSearch,
    EmojiSkin,
    MenuCancel,
    MenuRestore,
    PremiumLock,
    /// `emojiEmpty`: the panel's search found nothing.
    EmojiEmpty,
    EmojiSettings,
    EmojiDelete,
    EmojiDeleteBg,
    StickersEmpty,
    SendMediaMore,
    MenuFavorite,
    MenuUnfavorite,
    MenuGif,
    MenuStickers,
    MenuAdd,
    MenuLink,
    /// `stripBubble`: the reaction strip's tail and its shadow.
    ReactionsBubble,
    ReactionsBubbleShadow,
    /// `stripExpandPanel`: the round under the strip's expand arrow, the arrow.
    ReactionsRoundBig,
    ReactionsExpandPanel,
    HistoryFilePlay,
    /// `dialogsMiniPlay`: over a video's mini picture in the chat list.
    DialogsMiniPlay,
    /// `dialogsMiniForward`, `dialogsMiniAudioIcon`, `dialogsMiniFileIcon`:
    /// before a forwarded / music / file message's preview.
    MiniForward,
    MiniAudio,
    MiniFile,
    /// `dialogsMiniInvoiceIcon` (`payments/payment_card-18x18`).
    MiniInvoice,
    /// `dialogsMiniPollIcon`.
    MiniPoll,
    /// `dialogsMiniGiftIcon`.
    MiniGift,
    /// `historyPinInIcon` / `Out`: a pinned message's mark before its time.
    HistoryPin,
    /// `historyTranscribeInIcon` / `Out` (`chat/voice_to_text`).
    Transcribe,
    /// `historyTranscribeInHide` / `Out` (`chat/voice_to_text_collapse`).
    TranscribeHide,
    /// `historyTranscribeLock` (`chat/mini_lock`).
    MiniLock,
    /// `historyUnreadReactions` corner button (`history_unread_reaction`).
    HistoryUnreadReaction,
    /// `dialogsUnreadReaction` (`dialogs_chatlist_reaction-18x18`).
    DialogsUnreadReaction,
    /// `starIconEmojiLarge` (`settings/premium/star`).
    StarLarge,
    /// `historyVideoDownload` (the corner status of a
    /// video not downloaded), `historyVideoMessageMute` (a video playing muted).
    VideoDownload,
    VideoMute,
    /// `topBarGroupCall`: start or join a video chat or live stream.
    TopBarGroupCall,
    /// `msgBotKb*Icon`: an inline button's kind at its top right.
    BotKbUrl,
    BotKbSwitch,
    BotKbPayment,
    BotKbWebview,
    BotKbCopy,
    /// `historyBotKeyboardShow` / `Hide`.
    BotKeyboardShow,
    BotKeyboardHide,
    /// `historyPinnedShowAll`, `menuIconUnpin`.
    PinnedShowAll,
    MenuUnpin,
    /// `EmptyUserpic::PaintRepliesMessages`: the Replies chat's userpic.
    RepliesUserpic,
    /// `historySilentToggle`: a channel's silent posts.
    InputSilent,
    /// A call in the chat (`HistoryView::Call`): the arrows, the call button.
    CallArrowIn,
    CallArrowOut,
    CallAnswer,
    CallCamera,
    /// `dialogsInaccessibleUserpic`: a deleted account's userpic.
    InaccessibleUserpic,
    /// `historyReplyChannel` / `Group` / `User`: before an external reply's name.
    ReplyChannel,
    ReplyGroup,
    ReplyUser,
    /// tdesktop's tray plane (`tray_monochrome.svg`): our settings section.
    TrayPlane,
    /// `youtubeIcon`: its background and its arrow.
    YoutubePlayBg,
    YoutubePlay,
    /// `videoIcon`: other video link previews.
    VideoPlayBg,
    VideoPlay,
    HistoryFileDocument,
    HistoryFileImage,
    HistoryFileCancel,
    HistoryAudioDownload,
    HistoryFileDownload,
    MapPoint,
    MapPointInner,
    PollChoiceRight,
    PollChoiceWrong,
    PollSelectCheck,
    PollAdd,
    QuizExplain,
    MenuRetractVote,
    MenuStopPoll,
    /// `defaultTabbedSearchBack`: out of a chosen emoji group.
    EmojiBack,
    SmallClose,
    MenuDiscussion,
    MenuNetwork,
    InfoClose,
    /// `dialogsVerifiedIcon` (two layers), `dialogsPremiumIcon`.
    VerifiedStar,
    VerifiedCheck,
    PremiumStar,
    /// `defaultCheckboxIcon`, `boxFieldSearchIcon`.
    CheckboxCheck,
    BoxSearch,
    // The start screen's cover (`introCoverLeft/Right`, the plane's four layers).
    IntroLeft,
    IntroRight,
    IntroPlaneTrace,
    IntroPlaneInner,
    IntroPlaneOuter,
    IntroPlaneTop,
}

/// Where an icon's mask comes from.
enum Source {
    /// Grayscale masks @1x, @2x, @3x.
    Png([&'static [u8]; 3]),
    /// A vector icon drawn at this style size (`name-WxH` in tdesktop's styles).
    Svg(&'static [u8], u32, u32),
    /// Masks drawn at another style size (`name-WxH` of a PNG).
    PngSized([&'static [u8]; 3], u32, u32),
}

macro_rules! icon_bytes {
    ($name:literal) => {
        [
            include_bytes!(concat!("../../../assets/tdesktop-icons/", $name, ".png")).as_slice(),
            include_bytes!(concat!("../../../assets/tdesktop-icons/", $name, "@2x.png")).as_slice(),
            include_bytes!(concat!("../../../assets/tdesktop-icons/", $name, "@3x.png")).as_slice(),
        ]
    };
}

macro_rules! svg_bytes {
    ($name:literal, $w:literal, $h:literal) => {
        Source::Svg(
            include_bytes!(concat!("../../../assets/tdesktop-icons/", $name, ".svg")).as_slice(),
            $w,
            $h,
        )
    };
}

fn folder_files(icon: FilterIcon) -> [&'static [u8]; 3] {
    use FilterIcon as F;
    match icon {
        F::Cat => icon_bytes!("folders__folders_cat"),
        F::Book => icon_bytes!("folders__folders_book"),
        F::Money => icon_bytes!("folders__folders_money"),
        F::Game => icon_bytes!("folders__folders_game"),
        F::Light => icon_bytes!("folders__folders_light"),
        F::Like => icon_bytes!("folders__folders_like"),
        F::Note => icon_bytes!("folders__folders_note"),
        F::Palette => icon_bytes!("folders__folders_palette"),
        F::Travel => icon_bytes!("folders__folders_travel"),
        F::Sport => icon_bytes!("folders__folders_sport"),
        F::Favorite => icon_bytes!("folders__folders_favorite"),
        F::Study => icon_bytes!("folders__folders_study"),
        F::Airplane => icon_bytes!("folders__folders_airplane"),
        F::Private => icon_bytes!("folders__folders_private"),
        F::Groups => icon_bytes!("folders__folders_group"),
        F::All => icon_bytes!("folders__folders_all"),
        F::Unread => icon_bytes!("folders__folders_unread"),
        F::Bots => icon_bytes!("folders__folders_bots"),
        F::Crown => icon_bytes!("folders__folders_crown"),
        F::Flower => icon_bytes!("folders__folders_flower"),
        F::Home => icon_bytes!("folders__folders_home"),
        F::Love => icon_bytes!("folders__folders_love"),
        F::Mask => icon_bytes!("folders__folders_mask"),
        F::Party => icon_bytes!("folders__folders_party"),
        F::Trade => icon_bytes!("folders__folders_trade"),
        F::Work => icon_bytes!("folders__folders_work"),
        F::Unmuted => icon_bytes!("folders__folders_unmuted"),
        F::Channels => icon_bytes!("folders__folders_channels"),
        F::Custom => icon_bytes!("folders__folders_custom"),
        F::Setup => icon_bytes!("folders__folders_setup"),
        F::Edit => icon_bytes!("folders__folders_edit"),
    }
}

impl Icon {
    fn source(self) -> Source {
        match self {
            Icon::Folder(f) => Source::Png(folder_files(f)),
            Icon::InfoAddMember => Source::Png(icon_bytes!("info__info_add_member")),
            Icon::InfoSearch => Source::Png(icon_bytes!("info__info_search")),
            Icon::InfoMembers => Source::Png(icon_bytes!("info__info_members")),
            Icon::InfoMediaPhoto => Source::Png(icon_bytes!("info__info_media_photo")),
            Icon::InfoMediaVideo => Source::Png(icon_bytes!("info__info_media_video")),
            Icon::InfoMediaGif => Source::Png(icon_bytes!("info__info_media_gif")),
            Icon::InfoMediaFile => Source::Png(icon_bytes!("info__info_media_file")),
            Icon::InfoMediaAudio => Source::Png(icon_bytes!("info__info_media_audio")),
            Icon::InfoMediaLink => Source::Png(icon_bytes!("info__info_media_link")),
            Icon::InfoMediaVoice => Source::Png(icon_bytes!("info__info_media_voice")),
            Icon::InfoCommonGroups => Source::Png(icon_bytes!("info__info_common_groups")),
            Icon::InfoBlock => Source::Png(icon_bytes!("info__info_block")),
            Icon::InfoReport => Source::Png(icon_bytes!("info__info_report")),
            Icon::ProfileMore => Source::Png(icon_bytes!("profile__profile_more")),
            Icon::ProfileManage => Source::Png(icon_bytes!("profile__profile_manage")),
            Icon::ProfileMessage => svg_bytes!("profile__message", 23, 23),
            Icon::ProfileSetPhoto => svg_bytes!("photo_editor__camera", 24, 24),
            Icon::ProfileAddStory => svg_bytes!("profile__add_story", 23, 23),
            Icon::ProfileEditInfo => svg_bytes!("profile__edit_info", 23, 23),
            Icon::ProfileMute => svg_bytes!("profile__mute", 23, 23),
            Icon::ProfileUnmute => svg_bytes!("profile__unmute", 23, 23),
            Icon::ProfileCall => svg_bytes!("profile__call", 23, 23),
            Icon::ProfileGift => svg_bytes!("profile__gift", 23, 23),
            Icon::ProfileJoin => svg_bytes!("profile__join", 23, 23),
            Icon::ProfileReport => svg_bytes!("profile__report", 23, 23),
            Icon::ProfileLeave => svg_bytes!("profile__leave", 23, 23),
            Icon::ProfileLiveStream => svg_bytes!("profile__live_stream", 23, 23),
            Icon::TopBarSearch => Source::Png(icon_bytes!("top_bar_search")),
            Icon::TopBarCall => Source::Png(icon_bytes!("top_bar_call")),
            Icon::TopBarProfile => Source::Png(icon_bytes!("top_bar_profile")),
            Icon::MenuDots => Source::Png(icon_bytes!("title_menu_dots")),
            Icon::InputAttach => Source::Png(icon_bytes!("chat__input_attach")),
            Icon::InputReplace => Source::Png(icon_bytes!("chat__input_replace")),
            Icon::InputSmile => Source::Png(icon_bytes!("chat__input_smile_face")),
            Icon::InputRecord => Source::Png(icon_bytes!("chat__input_record")),
            Icon::AiLetters => svg_bytes!("chat__ai_letters", 20, 20),
            Icon::MenuEditStars => svg_bytes!("menu__edit_stars", 24, 24),
            Icon::MenuEditStarsAdd => svg_bytes!("menu__edit_stars_add", 24, 24),
            Icon::MenuSearchCheck => svg_bytes!("menu__search_check", 24, 24),
            Icon::MenuEarn => Source::Png(icon_bytes!("menu__earn")),
            Icon::SettingsGift => Source::Png(icon_bytes!("settings__gift")),
            Icon::SettingsEarn => Source::Png(icon_bytes!("settings__earn")),
            Icon::MenuUnique => Source::Png(icon_bytes!("menu__unique")),
            Icon::MenuPalette => Source::Png(icon_bytes!("menu__palette")),
            Icon::MenuAllMedia => Source::Png(icon_bytes!("menu__all_media")),
            Icon::MenuStealthLocked => Source::Png(icon_bytes!("menu__stealth_locked")),
            Icon::GiftHidden => Source::Png(icon_bytes!("chat__mini_gift_hidden")),
            Icon::InfoMediaStories => Source::Png(icon_bytes!("info__info_media_stories")),
            Icon::MyNotes => Source::Png(icon_bytes!("dialogs__avatar_notes")),
            Icon::HiddenAuthor => Source::Png(icon_bytes!("dialogs__avatar_hidden")),
            Icon::ToastInfo => Source::Png(icon_bytes!("toast__info")),
            Icon::InfoStoriesArchive => Source::Png(icon_bytes!("info__info_stories_archive")),
            Icon::MenuZoomIn => svg_bytes!("menu__zoom_in", 24, 24),
            Icon::MenuZoomOut => svg_bytes!("menu__zoom_out", 24, 24),
            Icon::AiStyleTone => svg_bytes!("chat__ai_style_tone", 48, 48),
            Icon::MenuStats => Source::Png(icon_bytes!("menu__stats")),
            Icon::MenuShare => Source::Png(icon_bytes!("menu__share")),
            Icon::MenuShortcut => Source::Png(icon_bytes!("menu__shortcut")),
            Icon::VideoTooltip => Source::Png(icon_bytes!("calls__video_tooltip")),
            Icon::InputSendRound => Source::Png(icon_bytes!("chat__input_send_round")),
            Icon::MenuSharing => Source::Png(icon_bytes!("menu__share2")),
            Icon::MenuShareOff => svg_bytes!("menu__share_off", 24, 24),
            Icon::AiStar1 => svg_bytes!("chat__ai_star1", 20, 20),
            Icon::AiStar2 => svg_bytes!("chat__ai_star2", 20, 20),
            Icon::Expand => svg_bytes!("menu__rich__expand", 20, 20),
            Icon::Dictation => Source::Png(icon_bytes!("voice_lock__input_mic_s")),
            Icon::RecordLockTop => Source::Png(icon_bytes!("voice_lock__record_lock_top")),
            Icon::RecordLockTopShadow => {
                Source::Png(icon_bytes!("voice_lock__record_lock_top_shadow"))
            }
            Icon::RecordLockBottom => Source::Png(icon_bytes!("voice_lock__record_lock_bottom")),
            Icon::RecordLockBottomShadow => {
                Source::Png(icon_bytes!("voice_lock__record_lock_bottom_shadow"))
            }
            Icon::RecordLockArrow => Source::Png(icon_bytes!("voice_lock__voice_arrow")),
            Icon::RecordLockRound => Source::Png(icon_bytes!("voice_lock__input_round_s")),
            Icon::VoiceOnceBg => Source::Png(icon_bytes!("voice_lock__audio_once_bg")),
            Icon::VoiceOnceNumber => Source::Png(icon_bytes!("voice_lock__audio_once_number")),
            Icon::VoiceOnceInactive => Source::Png(icon_bytes!("chat__audio_once")),
            Icon::RecordDelete => Source::Png(icon_bytes!("voice_lock__recorded_delete")),
            Icon::MenuDownload => Source::Png(icon_bytes!("menu__download")),
            Icon::DialogsDownloads => Source::Png(icon_bytes!("dialogs__dialogs_downloads")),
            Icon::FastToOriginal => Source::Png(icon_bytes!("fast_to_original")),
            Icon::PlaylistPlay => Source::Png(icon_bytes!("player__playlist_play")),
            Icon::OverviewVideoPlay => Source::Png(icon_bytes!("overview_video_play")),
            Icon::HistoryAudioCancel => Source::Png(icon_bytes!("history_audio_cancel")),
            Icon::MediaFileEmpty => Source::Png(icon_bytes!("info__info_media_file_empty")),
            Icon::MediaPhotoEmpty => Source::Png(icon_bytes!("info__info_media_photo_empty")),
            Icon::MediaVideoEmpty => Source::Png(icon_bytes!("info__info_media_video_empty")),
            Icon::MediaLinkEmpty => Source::Png(icon_bytes!("info__info_media_link_empty")),
            Icon::MediaAudioEmpty => Source::Png(icon_bytes!("info__info_media_audio_empty")),
            Icon::MediaVoiceEmpty => Source::Png(icon_bytes!("info__info_media_voice_empty")),
            Icon::MoreArrow => Source::Png(icon_bytes!("dialogs__dialogs_topic_arrow")),
            Icon::Level(shape) => match shape {
                1 => svg_bytes!("levels__level1_inner", 26, 26),
                2 => svg_bytes!("levels__level2_inner", 26, 26),
                3 => svg_bytes!("levels__level3_inner", 26, 26),
                4 => svg_bytes!("levels__level4_inner", 26, 26),
                5 => svg_bytes!("levels__level5_inner", 26, 26),
                6 => svg_bytes!("levels__level6_inner", 26, 26),
                7 => svg_bytes!("levels__level7_inner", 26, 26),
                8 => svg_bytes!("levels__level8_inner", 26, 26),
                9 => svg_bytes!("levels__level9_inner", 26, 26),
                10 => svg_bytes!("levels__level10_inner", 26, 26),
                11 => svg_bytes!("levels__level20_inner", 26, 26),
                12 => svg_bytes!("levels__level30_inner", 26, 26),
                13 => svg_bytes!("levels__level40_inner", 26, 26),
                14 => svg_bytes!("levels__level50_inner", 26, 26),
                15 => svg_bytes!("levels__level60_inner", 26, 26),
                16 => svg_bytes!("levels__level70_inner", 26, 26),
                17 => svg_bytes!("levels__level80_inner", 26, 26),
                _ => svg_bytes!("levels__level90_inner", 26, 26),
            },
            Icon::LevelWarning => svg_bytes!("levels__level_warning", 18, 18),
            Icon::LevelWarningLarge => svg_bytes!("levels__level_warning", 28, 28),
            Icon::RatingCrown => svg_bytes!("limits__filled_rating_crown", 24, 24),
            Icon::RatingGifts => svg_bytes!("menu__rating_gifts", 24, 24),
            Icon::RatingUsers => svg_bytes!("menu__users_stars", 24, 24),
            Icon::RatingRefund => svg_bytes!("menu__rating_refund", 24, 24),
            Icon::MiniStar => Source::Png(icon_bytes!("chat__mini_stars")),
            Icon::ChatLocked => Source::Png(icon_bytes!("chat__large_lockedchat")),
            Icon::ChatMessages => Source::Png(icon_bytes!("chat__large_messages")),
            Icon::PriceStar => Source::Png(icon_bytes!("payments__premium_emoji")),
            Icon::PriceGram => svg_bytes!("chat__mini_ton_bold", 16, 16),
            Icon::UsernamePattern => svg_bytes!("wallet__username_pattern", 364, 200),
            Icon::Understood => svg_bytes!("limits__filled_understood", 20, 20),
            Icon::RightsLock => Source::Png(icon_bytes!("info__info_rights_lock")),
            Icon::RecordFilled => Source::Png(icon_bytes!("chat__input_record_filled")),
            Icon::SettingsChat => Source::Png(icon_bytes!("settings__chat")),
            Icon::SettingsStickers => Source::Png(icon_bytes!("settings__stickers")),
            Icon::SettingsEmoji => Source::Png(icon_bytes!("settings__emoji")),
            Icon::SettingsPhoto => Source::Png(icon_bytes!("settings__photo")),
            Icon::SettingsStories => Source::Png(icon_bytes!("settings__stories")),
            Icon::PremiumChannelsOff => Source::Png(icon_bytes!("settings__premium__channels_off")),
            Icon::PremiumStatus => Source::Png(icon_bytes!("settings__premium__status")),
            Icon::PremiumLike => Source::Png(icon_bytes!("settings__premium__like")),
            Icon::PremiumPlay => Source::Png(icon_bytes!("settings__premium__play")),
            Icon::PremiumSpeed => Source::Png(icon_bytes!("settings__premium__speed")),
            Icon::PremiumVoice => Source::Png(icon_bytes!("settings__premium__voice")),
            Icon::PremiumFiles => Source::Png(icon_bytes!("settings__premium__files")),
            Icon::PremiumTranslations => {
                Source::Png(icon_bytes!("settings__premium__translations"))
            }
            Icon::PremiumLastSeen => Source::Png(icon_bytes!("settings__premium__lastseen")),
            Icon::PremiumPrivacy => Source::Png(icon_bytes!("settings__premium__privacy")),
            Icon::PremiumMarket => Source::Png(icon_bytes!("settings__premium__market")),
            Icon::PremiumEffects => Source::Png(icon_bytes!("settings__premium__effects")),
            Icon::PremiumDouble => Source::Png(icon_bytes!("settings__premium__double")),
            Icon::PremiumTags => Source::Png(icon_bytes!("settings__premium__tags")),
            Icon::PremiumRich => svg_bytes!("settings__premium__rich", 24, 24),
            Icon::PremiumChecklist => svg_bytes!("settings__premium__checklist", 24, 24),
            Icon::PremiumPeerColors => svg_bytes!("settings__premium__peer_colors", 24, 24),
            Icon::ConnectingLeft => Source::Png(icon_bytes!("connecting_left")),
            Icon::ConnectingRight => Source::Png(icon_bytes!("connecting_right")),
            Icon::ConnectingLeftShadow => Source::Png(icon_bytes!("connecting_left_shadow")),
            Icon::ConnectingRightShadow => Source::Png(icon_bytes!("connecting_right_shadow")),
            Icon::MenuBot => Source::Png(icon_bytes!("menu__bot")),
            Icon::Menu2svOff => Source::Png(icon_bytes!("menu__2sv_off")),
            Icon::MenuAntispam => Source::Png(icon_bytes!("menu__antispam")),
            Icon::MenuTransparent => Source::Png(icon_bytes!("menu__affiliate_transparent")),
            Icon::MenuSimple => Source::Png(icon_bytes!("menu__affiliate_simple")),
            Icon::LinksCopy => Source::Png(icon_bytes!("info__edit__links_copy")),
            Icon::SmallStar => Source::Png(icon_bytes!("payments__small_star")),
            Icon::TransferArrow => Source::Png(icon_bytes!("mediaview__next")),
            Icon::IntroDropdown => Source::Png(icon_bytes!("intro_country_dropdown")),
            Icon::SettingsPlus => Source::Png(icon_bytes!("settings__plus")),
            Icon::DeviceIos => Source::Png(icon_bytes!("settings__devices__device_phone_ios")),
            Icon::DeviceAndroid => {
                Source::Png(icon_bytes!("settings__devices__device_phone_android"))
            }
            Icon::Fragment => Source::Png(icon_bytes!("fragment")),
            Icon::FoldersChannels => Source::Png(icon_bytes!("folders__folders_channels")),
            Icon::MiniSubscribers => Source::Png(icon_bytes!("chat__mini_subscribers")),
            Icon::MenuProfile => Source::Png(icon_bytes!("menu__profile")),
            Icon::MenuGroups => Source::Png(icon_bytes!("menu__groups")),
            Icon::MenuChannel => Source::Png(icon_bytes!("menu__channel")),
            Icon::MenuUserHide => Source::Png(icon_bytes!("menu__name_hide")),
            Icon::MenuCaptionHide => Source::Png(icon_bytes!("menu__caption_hide")),
            Icon::MenuCaptionShow => Source::Png(icon_bytes!("menu__caption_show")),
            Icon::MenuReplace => Source::Png(icon_bytes!("chat__input_replace")),
            Icon::MenuContacts => Source::Png(icon_bytes!("menu__name_show")),
            Icon::MenuPhone => Source::Png(icon_bytes!("menu__phone")),
            Icon::MenuSaved => Source::Png(icon_bytes!("menu__saved_messages")),
            Icon::MenuSettings => Source::Png(icon_bytes!("menu__settings")),
            Icon::SettingsAdd => Source::Png(icon_bytes!("settings__add")),
            Icon::DialogsMenuUnread => Source::Png(icon_bytes!("dialogs__dialogs_menu_unread")),
            Icon::DialogsMenuUnreadDot => {
                Source::Png(icon_bytes!("dialogs__dialogs_menu_unread_dot"))
            }
            Icon::IntroQrPlane => Source::Png(icon_bytes!("intro_qr_plane")),
            Icon::IntroCountryDropdown | Icon::DropdownFlipped => {
                Source::Png(icon_bytes!("intro_country_dropdown"))
            }
            Icon::BoxBack | Icon::BoxForward => Source::Png(icon_bytes!("box_button_back")),
            Icon::MenuAddAccount => Source::Png(icon_bytes!("menu__add_account")),
            Icon::MenuLeave => Source::Png(icon_bytes!("menu__leave")),
            Icon::MenuQrCode => Source::Png(icon_bytes!("menu__qr_code")),
            Icon::MenuLock => Source::Png(icon_bytes!("menu__lock")),
            Icon::MenuChatBubble => Source::Png(icon_bytes!("menu__chat_bubble")),
            Icon::SettingsLanguage => Source::Png(icon_bytes!("settings__language")),
            Icon::ExpandArrowSmall | Icon::ExpandArrowSmallDown => {
                Source::Png(icon_bytes!("info_edit__expand_arrow_small"))
            }
            Icon::TabsUndo => svg_bytes!("menu__tabs_undo", 24, 24),
            Icon::MenuShowInFolder => Source::Png(icon_bytes!("menu__show_in_folder")),
            Icon::MenuManage => Source::Png(icon_bytes!("menu__manage")),
            Icon::MenuUnmute => Source::Png(icon_bytes!("menu__unmute")),
            Icon::MenuPowerUsage => Source::Png(icon_bytes!("menu__power_usage")),
            Icon::MenuTranslate => Source::Png(icon_bytes!("menu__translate")),
            Icon::MenuShowInChat => Source::Png(icon_bytes!("menu__show_in_chat")),
            Icon::InterfaceScale => Source::Png(icon_bytes!("settings__interface_scale")),
            Icon::MenuShop => Source::Png(icon_bytes!("menu__shop")),
            Icon::MenuGiftPremium => Source::Png(icon_bytes!("menu__gift_premium")),
            Icon::MenuFaq => Source::Png(icon_bytes!("menu__faq")),
            Icon::MenuArchiveOpen => Source::Png(icon_bytes!("menu__archive_open")),
            Icon::MenuNewWindow => Source::Png(icon_bytes!("menu__new_window")),
            Icon::MenuCollapse => Source::Png(icon_bytes!("menu__collapse")),
            Icon::MenuExpand => Source::Png(icon_bytes!("menu__expand")),
            Icon::MenuAsMessages => Source::Png(icon_bytes!("menu__mode_messages")),
            Icon::CommunityJoined => Source::Png(icon_bytes!("folders__folder_existing_chats")),
            Icon::CommunityViewable => svg_bytes!("poll__filled__filled_poll_view", 22, 22),
            Icon::CommunityHidden => svg_bytes!("community__requests_hidden", 22, 22),
            Icon::MenuToMainMenu => Source::Png(icon_bytes!("menu__move_to_menu")),
            Icon::MenuFromMainMenu => Source::Png(icon_bytes!("menu__move_from_menu")),
            Icon::MenuMarkRead => Source::Png(icon_bytes!("menu__read")),
            Icon::MenuMarkUnread => Source::Png(icon_bytes!("menu__unread")),
            Icon::MenuNews => svg_bytes!("menu__news", 24, 24),
            Icon::MiniArrow => Source::Png(icon_bytes!("dialogs__mini_arrow")),
            Icon::MiniTagLock => Source::Png(icon_bytes!("dialogs__mini_tag_lock")),
            Icon::MenuArchive => Source::Png(icon_bytes!("menu__archive")),
            Icon::MenuUnarchive => Source::Png(icon_bytes!("menu__unarchive")),
            Icon::MenuBlock => Source::Png(icon_bytes!("menu__block")),
            Icon::MenuAddToFolder => Source::Png(icon_bytes!("menu__add_to_folder")),
            Icon::MenuSearch => Source::Png(icon_bytes!("menu__search")),
            Icon::MenuEmojiObjects => Source::Png(icon_bytes!("emoji__emoji_objects")),
            Icon::EmojiRecent => Source::Png(icon_bytes!("emoji__emoji_recent")),
            Icon::EmojiSmile => Source::Png(icon_bytes!("emoji__emoji_smile")),
            Icon::EmojiNature => Source::Png(icon_bytes!("emoji__emoji_nature")),
            Icon::EmojiFood => Source::Png(icon_bytes!("emoji__emoji_food")),
            Icon::EmojiActivities => Source::Png(icon_bytes!("emoji__emoji_activities")),
            Icon::EmojiTravel => Source::Png(icon_bytes!("emoji__emoji_travel")),
            Icon::EmojiLove => Source::Png(icon_bytes!("emoji__emoji_love")),
            Icon::EmojiSearch => Source::Png(icon_bytes!("emoji__emoji_search_input")),
            Icon::EmojiSkin => Source::Png(icon_bytes!("emoji__emoji_skin")),
            Icon::MenuCancel => Source::Png(icon_bytes!("menu__cancel")),
            Icon::MenuRestore => Source::Png(icon_bytes!("menu__restore")),
            Icon::PremiumLock => Source::Png(icon_bytes!("emoji__premium_lock")),
            Icon::EmojiEmpty => Source::Png(icon_bytes!("emoji_empty")),
            Icon::EmojiSettings => Source::Png(icon_bytes!("emoji__emoji_settings")),
            Icon::EmojiDelete => Source::Png(icon_bytes!("emoji__emoji_delete")),
            Icon::EmojiDeleteBg => Source::Png(icon_bytes!("emoji__emoji_delete_bg")),
            Icon::StickersEmpty => Source::Png(icon_bytes!("stickers_empty")),
            Icon::SendMediaMore => svg_bytes!("send_media__send_media_more", 24, 24),
            Icon::MenuFavorite => Source::Png(icon_bytes!("menu__favorite")),
            Icon::MenuUnfavorite => Source::Png(icon_bytes!("menu__unfavorite")),
            Icon::MenuGif => Source::Png(icon_bytes!("menu__gif")),
            Icon::MenuStickers => Source::Png(icon_bytes!("menu__stickers")),
            Icon::MenuAdd => Source::Png(icon_bytes!("menu__add")),
            Icon::MenuLink => Source::Png(icon_bytes!("menu__link")),
            Icon::ReactionsBubble => Source::Png(icon_bytes!("chat__reactions_bubble")),
            Icon::ReactionsBubbleShadow => {
                Source::Png(icon_bytes!("chat__reactions_bubble_shadow"))
            }
            Icon::ReactionsRoundBig => Source::Png(icon_bytes!("chat__reactions_round_big")),
            Icon::ReactionsExpandPanel => Source::Png(icon_bytes!("chat__reactions_expand_panel")),
            Icon::HistoryFilePlay => Source::Png(icon_bytes!("history_file_play")),
            Icon::DialogsMiniPlay => Source::Png(icon_bytes!("dialogs__dialogs_mini_play")),
            Icon::MiniForward => Source::Png(icon_bytes!("mini_forward")),
            Icon::TrayPlane => svg_bytes!("tray_monochrome", 20, 20),
            Icon::InaccessibleUserpic => Source::Png(icon_bytes!("dialogs__inaccessible_userpic")),
            Icon::VideoDownload => Source::Png(icon_bytes!("player__playlist_download")),
            Icon::TopBarGroupCall => Source::Png(icon_bytes!("top_bar_group_call")),
            Icon::InputSilent => Source::Png(icon_bytes!("chat__input_silent")),
            Icon::RepliesUserpic => Source::Png(icon_bytes!("replies_userpic")),
            Icon::PinnedShowAll => Source::Png(icon_bytes!("pinned_show_all")),
            Icon::BotKbUrl => Source::Png(icon_bytes!("inline_button_url")),
            Icon::BotKbSwitch => Source::Png(icon_bytes!("inline_button_switch")),
            Icon::BotKbPayment => Source::Png(icon_bytes!("inline_button_card")),
            Icon::BotKbWebview => Source::Png(icon_bytes!("inline_button_web")),
            Icon::BotKbCopy => Source::Png(icon_bytes!("inline_button_copy")),
            Icon::BotKeyboardShow => Source::Png(icon_bytes!("chat__input_bot_keyboard")),
            Icon::BotKeyboardHide => Source::Png(icon_bytes!("chat__input_bot_keyboard_hide")),
            Icon::MenuUnpin => Source::Png(icon_bytes!("menu__unpin")),
            Icon::CallArrowIn => Source::Png(icon_bytes!("calls__call_arrow_in")),
            Icon::CallArrowOut => Source::Png(icon_bytes!("calls__call_arrow_out")),
            Icon::CallAnswer => Source::Png(icon_bytes!("calls__call_answer")),
            Icon::CallCamera => Source::Png(icon_bytes!("calls__call_camera_active")),
            Icon::VideoMute => Source::Png(icon_bytes!("volume_mute")),
            Icon::ReplyChannel => Source::Png(icon_bytes!("chat__reply_type_channel")),
            Icon::ReplyGroup => Source::Png(icon_bytes!("chat__reply_type_group")),
            Icon::ReplyUser => Source::Png(icon_bytes!("chat__reply_type_user")),
            Icon::MiniAudio => svg_bytes!("menu__rich__audio", 18, 18),
            Icon::MiniFile => svg_bytes!("local_storage__documents", 18, 18),
            Icon::MiniGift => svg_bytes!("profile__gift", 18, 18),
            Icon::MiniPoll => svg_bytes!("dialogs__dialogs_chatlist_poll", 18, 18),
            Icon::MiniInvoice => Source::PngSized(icon_bytes!("payments__payment_card"), 18, 18),
            Icon::HistoryPin => Source::Png(icon_bytes!("history_pin")),
            Icon::Transcribe => Source::Png(icon_bytes!("chat__voice_to_text")),
            Icon::TranscribeHide => Source::Png(icon_bytes!("chat__voice_to_text_collapse")),
            Icon::MiniLock => Source::Png(icon_bytes!("chat__mini_lock")),
            Icon::HistoryUnreadReaction => Source::Png(icon_bytes!("history_unread_reaction")),
            Icon::DialogsAddStory => svg_bytes!("profile__add_story", 18, 18),
            Icon::MenuCommunity => svg_bytes!("menu__community", 24, 24),
            Icon::DialogsUnreadReaction => svg_bytes!("dialogs__dialogs_chatlist_reaction", 18, 18),
            Icon::StarLarge => Source::Png(icon_bytes!("settings__premium__star")),
            Icon::YoutubePlayBg => Source::Png(icon_bytes!("media_youtube_play_bg")),
            Icon::YoutubePlay => Source::Png(icon_bytes!("media_youtube_play")),
            Icon::VideoPlayBg => Source::Png(icon_bytes!("media_video_play_bg")),
            Icon::VideoPlay => Source::Png(icon_bytes!("media_video_play")),
            Icon::HistoryFileDocument => Source::Png(icon_bytes!("history_file_document")),
            Icon::HistoryFileImage => Source::Png(icon_bytes!("history_file_image")),
            Icon::HistoryFileCancel => Source::Png(icon_bytes!("history_file_cancel")),
            Icon::HistoryAudioDownload => Source::Png(icon_bytes!("history_audio_download")),
            Icon::HistoryFileDownload => Source::Png(icon_bytes!("history_file_download")),
            Icon::MapPoint => Source::Png(icon_bytes!("map_point")),
            Icon::MapPointInner => Source::Png(icon_bytes!("map_point_inner")),
            Icon::PollChoiceRight => Source::Png(icon_bytes!("poll_choice_right")),
            Icon::PollChoiceWrong => Source::Png(icon_bytes!("poll_choice_wrong")),
            Icon::PollSelectCheck => Source::Png(icon_bytes!("poll_select_check")),
            Icon::PollAdd => svg_bytes!("poll__general__outline_poll_add", 18, 18),
            Icon::QuizExplain => Source::Png(icon_bytes!("quiz_explain")),
            Icon::MenuRetractVote => Source::Png(icon_bytes!("menu__retract_vote")),
            Icon::MenuStopPoll => Source::Png(icon_bytes!("menu__remove")),
            Icon::EmojiBack => Source::Png(icon_bytes!("emoji__emoji_back")),
            Icon::SmallClose => Source::Png(icon_bytes!("simple_close")),
            Icon::MenuDiscussion => Source::Png(icon_bytes!("menu__discussion")),
            Icon::InfoClose => Source::Png(icon_bytes!("info__info_close")),
            Icon::MenuNetwork => Source::Png(icon_bytes!("menu__network")),
            Icon::CheckboxCheck => Source::Png(icon_bytes!("default_checkbox_check")),
            Icon::BoxSearch => Source::Png(icon_bytes!("box_search")),
            Icon::VerifiedStar => Source::Png(icon_bytes!("dialogs__dialogs_verified_star")),
            Icon::VerifiedCheck => Source::Png(icon_bytes!("dialogs__dialogs_verified_check")),
            Icon::PremiumStar => Source::Png(icon_bytes!("dialogs__dialogs_premium")),
            Icon::IntroLeft => Source::Png(icon_bytes!("intro_left")),
            Icon::IntroRight => Source::Png(icon_bytes!("intro_right")),
            Icon::IntroPlaneTrace => Source::Png(icon_bytes!("intro_plane_trace")),
            Icon::IntroPlaneInner => Source::Png(icon_bytes!("intro_plane_inner")),
            Icon::IntroPlaneOuter => Source::Png(icon_bytes!("intro_plane_outer")),
            Icon::IntroPlaneTop => Source::Png(icon_bytes!("intro_plane_top")),
            other => Source::Png(other.files()),
        }
    }

    fn files(self) -> [&'static [u8]; 3] {
        match self {
            Icon::DialogsMenu => icon_bytes!("dialogs__dialogs_menu"),
            Icon::DialogsPinned => icon_bytes!("dialogs__dialogs_pinned"),
            Icon::NightMode => icon_bytes!("menu__night_mode"),
            Icon::Send => icon_bytes!("chat__input_send"),
            Icon::DownArrow | Icon::UpArrow => icon_bytes!("history_down_arrow"),
            Icon::DownCircle => icon_bytes!("history_down_circle"),
            Icon::DownShadow => icon_bytes!("history_down_shadow"),
            Icon::ChatGroup => icon_bytes!("dialogs__dialogs_chat"),
            Icon::ChatForum => icon_bytes!("dialogs__dialogs_forum"),
            Icon::ChatChannel => icon_bytes!("dialogs__dialogs_channel"),
            Icon::ChatBot => icon_bytes!("dialogs__dialogs_bot"),
            Icon::DialogsSent => icon_bytes!("dialogs__dialogs_sent"),
            Icon::DialogsReceived => icon_bytes!("dialogs__dialogs_received"),
            Icon::HistorySent => icon_bytes!("history_sent"),
            Icon::HistorySending => icon_bytes!("dialogs__dialogs_sending"),
            Icon::HistoryReceived => icon_bytes!("history_received"),
            Icon::GoToOriginal => icon_bytes!("filled_go_to_message"),
            Icon::FastShare => icon_bytes!("fast_share"),
            Icon::FastComments => icon_bytes!("fast_comments"),
            Icon::HistoryViews => icon_bytes!("history_views"),
            Icon::HistoryComments => icon_bytes!("history_comments"),
            Icon::HistoryCommentsOpen => icon_bytes!("history_comments_open"),
            Icon::MenuChatDiscuss => icon_bytes!("menu__chat_discuss"),
            Icon::ArchiveUserpic => icon_bytes!("archive_userpic"),
            Icon::ProxyOff => icon_bytes!("proxy_off"),
            Icon::PlayerCheck => icon_bytes!("player__player_check"),
            Icon::InputReply => icon_bytes!("chat__input_reply_settings"),
            Icon::InputReplyQuote => icon_bytes!("chat__input_reply_quote"),
            Icon::InputEdit => icon_bytes!("chat__input_edit"),
            Icon::InputForward => icon_bytes!("chat__input_forward"),
            Icon::InputSave => icon_bytes!("chat__input_save"),
            Icon::BoxButtonClose => icon_bytes!("box_button_close"),
            Icon::MenuInfo => icon_bytes!("menu__info"),
            Icon::MenuReport => icon_bytes!("menu__report"),
            Icon::MenuColors => icon_bytes!("menu__colors"),
            Icon::MenuExport => icon_bytes!("menu__export"),
            Icon::MenuClear => icon_bytes!("menu__clear"),
            Icon::MenuBoosts => icon_bytes!("menu__boosts"),
            Icon::MenuCreatePoll => icon_bytes!("menu__create_poll"),
            Icon::MenuMute => icon_bytes!("menu__mute"),
            Icon::MenuMuteFor => icon_bytes!("menu__mute_for"),
            Icon::MenuSoundOff => icon_bytes!("menu__sound_disable"),
            Icon::MenuSoundSelect => icon_bytes!("menu__sound_select"),
            Icon::MenuSpoiler => icon_bytes!("menu__spoiler_on"),
            Icon::Back => icon_bytes!("info__info_back"),
            Icon::SlideShadow => icon_bytes!("slide_shadow"),
            Icon::MiniQuote | Icon::MiniQuoteFlipped => icon_bytes!("chat__mini_quote"),
            Icon::MiniCopy => icon_bytes!("chat__mini_copy"),
            Icon::MenuReply => icon_bytes!("menu__reply"),
            Icon::MenuEdit => icon_bytes!("menu__edit"),
            Icon::MenuPin => icon_bytes!("menu__pin"),
            Icon::MenuCopy => icon_bytes!("menu__copy"),
            Icon::MenuForward => icon_bytes!("menu__forward"),
            Icon::MenuDelete => icon_bytes!("menu__delete"),
            Icon::MenuSelect => icon_bytes!("menu__select"),
            Icon::MenuInvite => icon_bytes!("menu__invite"),
            Icon::MenuCalendar => icon_bytes!("menu__calendar"),
            Icon::DialogsCalendar => icon_bytes!("dialogs__dialogs_calendar"),
            Icon::DialogsSearchFrom => icon_bytes!("dialogs__dialogs_search_from"),
            Icon::DialogsCancelSearch => icon_bytes!("dialogs__dialogs_cancel_search"),
            Icon::MenuChats => icon_bytes!("menu__chats"),
            Icon::CalendarDown | Icon::CalendarUp => icon_bytes!("calendar_down"),
            Icon::MenuPayment => icon_bytes!("payments__payment_card"),
            Icon::MenuEdited => icon_bytes!("menu__edited_status"),
            Icon::MenuForwarded => icon_bytes!("menu__forwarded_status"),
            Icon::MenuNotifications => icon_bytes!("menu__info_notifications"),
            Icon::MenuSubmenuArrow => icon_bytes!("menu__submenu_arrow"),
            _ => unreachable!("icons with their own source"),
        }
    }
}

struct Tinted {
    image: Arc<RenderImage>,
    /// Device pixels of the icon itself (tdesktop's `ConvertScale` of the @1x size).
    width: f32,
    height: f32,
}

/// (icon, color, scale factor bits) -> tinted image.
type Cache = HashMap<(Icon, u32, u32), Arc<Tinted>>;

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);
static BASE_SIZES: LazyLock<Mutex<HashMap<Icon, (u32, u32)>>> = LazyLock::new(Default::default);

/// The mask to scale from: the smallest at least as large as the device pixels
/// (tdesktop takes @2x for 125 % and scales it down).
fn scale_index(scale_factor: f32) -> usize {
    if scale_factor > 2. {
        2
    } else if scale_factor > 1. {
        1
    } else {
        0
    }
}

/// Transparent border around every tinted mask, in device pixels. GPUI keeps images in
/// a texture atlas and samples them with linear filtering: an icon touching its edge
/// can pick up a line of its atlas neighbour.
const PAD: u32 = 2;

fn decode(bytes: &[u8]) -> image::RgbaImage {
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .expect("bundled icon")
        .to_rgba8()
}

/// A vector icon as a mask like the PNG ones (coverage in every channel), drawn to
/// `width` x `height` device pixels.
fn render_svg(svg: &[u8], width: u32, height: u32) -> image::RgbaImage {
    let mut out = image::RgbaImage::new(width.max(1), height.max(1));
    let Ok(tree) = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()) else {
        return out;
    };
    let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(width.max(1), height.max(1)) else {
        return out;
    };
    let size = tree.size();
    let transform = resvg::tiny_skia::Transform::from_scale(
        width as f32 / size.width(),
        height as f32 / size.height(),
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    for (px, src) in out.pixels_mut().zip(pixmap.pixels()) {
        let a = src.alpha();
        *px = image::Rgba([a, a, a, 255]);
    }
    out
}

/// The @1x size (tdesktop's style size of the icon).
fn base_size(icon: Icon) -> (u32, u32) {
    if let Some(size) = BASE_SIZES.lock().unwrap().get(&icon) {
        return *size;
    }
    let size = match icon.source() {
        Source::Png(files) => {
            let base = decode(files[0]);
            (base.width(), base.height())
        }
        Source::Svg(_, w, h) | Source::PngSized(_, w, h) => (w, h),
    };
    BASE_SIZES.lock().unwrap().insert(icon, size);
    size
}

/// The icon's style size (100 % pixels).
pub fn style_size(icon: Icon) -> (f32, f32) {
    let (w, h) = base_size(icon);
    (w as f32, h as f32)
}

/// The icon's height in logical pixels at the current scale.
pub fn icon_height(icon: Icon, _window: &Window) -> f32 {
    crate::scale::lg(base_size(icon).1 as f32)
}

/// The icon's width in logical pixels at the current scale.
pub fn icon_width(icon: Icon, _window: &Window) -> f32 {
    crate::scale::lg(base_size(icon).0 as f32)
}

fn tinted(icon: Icon, color: Color, scale_factor: f32) -> Arc<Tinted> {
    let key = (icon, color.rgba(), scale_factor.to_bits());
    if let Some(t) = CACHE.lock().unwrap().get(&key) {
        return t.clone();
    }
    let (base_w, base_h) = base_size(icon);
    // Exactly the device pixels tdesktop gives the icon, drawn 1:1.
    let width = crate::scale::device(base_w as f32).max(1.);
    let height = crate::scale::device(base_h as f32).max(1.);
    let mut mask = match icon.source() {
        Source::Png(files) | Source::PngSized(files, ..) => {
            decode(files[scale_index(scale_factor)])
        }
        Source::Svg(svg, _, _) => render_svg(svg, width as u32, height as u32),
    };
    if mask.width() != width as u32 || mask.height() != height as u32 {
        mask = image::imageops::resize(
            &mask,
            width as u32,
            height as u32,
            image::imageops::FilterType::Triangle,
        );
    }
    if matches!(
        icon,
        Icon::UpArrow | Icon::ExpandArrowSmall | Icon::CalendarUp | Icon::DropdownFlipped
    ) {
        image::imageops::flip_vertical_in_place(&mut mask);
    }
    if matches!(icon, Icon::MiniQuoteFlipped | Icon::BoxForward) {
        image::imageops::flip_horizontal_in_place(&mut mask);
    }
    let rgba = color.rgba();
    let (r, g, b, a) = (
        (rgba >> 24) as u8,
        (rgba >> 16) as u8,
        (rgba >> 8) as u8,
        rgba as u8,
    );
    // The masks are opaque grayscale: the gray level is the coverage (tdesktop's
    // `colorizeImage` reads the low byte). GPUI expects BGRA.
    let mut padded = image::RgbaImage::new(mask.width() + 2 * PAD, mask.height() + 2 * PAD);
    for (x, y, px) in mask.enumerate_pixels() {
        let alpha = (px[2] as u16 * a as u16 / 255) as u8;
        padded.put_pixel(x + PAD, y + PAD, image::Rgba([b, g, r, alpha]));
    }
    let frame = image::Frame::new(padded);
    let tinted = Arc::new(Tinted {
        image: Arc::new(RenderImage::new(smallvec::smallvec![frame])),
        width,
        height,
    });
    CACHE.lock().unwrap().insert(key, tinted.clone());
    tinted
}

/// The tinted icon for painting by hand: the image, the icon's logical width and
/// height, and the transparent border around it (logical pixels).
pub fn tinted_image(
    icon: Icon,
    color: Color,
    scale_factor: f32,
) -> Option<(Arc<RenderImage>, f32, f32, f32)> {
    let t = tinted(icon, color, scale_factor);
    Some((
        t.image.clone(),
        t.width / scale_factor,
        t.height / scale_factor,
        PAD as f32 / scale_factor,
    ))
}

/// The tinted icon for drawing into another image, at `scale_factor`.
pub fn tinted_pixmap(icon: Icon, color: Color, scale_factor: f32) -> resvg::tiny_skia::Pixmap {
    use resvg::tiny_skia::{ColorU8, Pixmap};
    let t = tinted(icon, color, scale_factor);
    let size = t.image.size(0);
    let (w, h) = (size.width.0 as u32, size.height.0 as u32);
    let mut out = Pixmap::new(w.max(1), h.max(1)).expect("an icon's size");
    let bytes = t.image.as_bytes(0).unwrap_or_default();
    for (to, px) in out.pixels_mut().iter_mut().zip(bytes.as_chunks::<4>().0) {
        *to = ColorU8::from_rgba(px[2], px[1], px[0], px[3]).premultiply();
    }
    out
}

/// The icon tinted with `color`, at tdesktop's size for the current scale: a box
/// exactly the icon's size, the image's transparent border hanging outside it.
pub fn icon(icon: Icon, color: Color, window: &Window) -> Div {
    let scale = window.scale_factor();
    let t = tinted(icon, color, scale);
    let pad = PAD as f32 / scale;
    div()
        .flex_none()
        .relative()
        .w(px(t.width / scale))
        .h(px(t.height / scale))
        .child(
            img(t.image.clone())
                .absolute()
                .left(px(-pad))
                .top(px(-pad))
                .w(px(t.width / scale + 2. * pad))
                .h(px(t.height / scale + 2. * pad)),
        )
}

/// The bubble tail (`bubble_tail`, 6 x 10 style px) as an outline in style pixels,
/// traced from the @3x mask: drawn as a path it is antialiased like the bubble it
/// joins at any (fractional) scroll position, where an image would snap to pixels
/// and sometimes stand a pixel off.
pub fn bubble_tail_outline() -> &'static [(f32, f32)] {
    static OUTLINE: LazyLock<Vec<(f32, f32)>> = LazyLock::new(|| {
        let mask = decode(include_bytes!(
            "../../../assets/tdesktop-icons/bubble_tail@3x.png"
        ));
        let (w, h) = (mask.width() as f32, mask.height() as f32);
        let scale = 3.;
        // The shape fills each row from its left edge to the right side: the row's
        // coverage gives where that edge is.
        let left = |y: u32| {
            let covered: f32 = (0..mask.width())
                .map(|x| mask.get_pixel(x, y)[2] as f32 / 255.)
                .sum();
            (w - covered) / scale
        };
        let mut points = vec![(w / scale, 0.), (w / scale, h / scale)];
        points.push((left(mask.height() - 1), h / scale));
        for y in (0..mask.height()).rev() {
            points.push((left(y), (y as f32 + 0.5) / scale));
        }
        points.push((left(0), 0.));
        points
    });
    &OUTLINE
}

/// An icon stretched over its parent's height (the 1 px tall `slide_shadow`).
pub fn stretched(icon: Icon, color: Color, window: &Window) -> gpui::Img {
    let scale = window.scale_factor();
    let t = tinted(icon, color, scale);
    img(t.image.clone())
        .w(px(t.width / scale))
        .h_full()
        .object_fit(gpui::ObjectFit::Fill)
}

/// An icon scaled to its parent's size.
pub fn fitted(icon: Icon, color: Color, window: &Window) -> gpui::Img {
    img(tinted(icon, color, window.scale_factor()).image.clone())
        .size_full()
        .object_fit(gpui::ObjectFit::Contain)
}

/// `settings/star.svg` filled with a gradient from the bottom left to the top right
/// (`Ui::Premium::ColorizedSvg`): Telegram Premium's star (`ButtonGradientStops`),
/// or the Stars' one (`CreditsIconGradientStops`). `size` is in style pixels.
pub fn premium_star(colors: &[(f32, Color)], size: f32, window: &Window) -> Div {
    let scale = window.scale_factor();
    let (image, side, pad) = premium_star_image(colors, size, scale);
    div().flex_none().relative().size(px(side)).child(
        img(image)
            .absolute()
            .left(px(-pad))
            .top(px(-pad))
            .size(px(side + 2. * pad)),
    )
}

/// [`premium_star`]'s image: the image, the star's logical side and the
/// transparent border around it (logical pixels).
pub fn premium_star_image(
    colors: &[(f32, Color)],
    size: f32,
    scale: f32,
) -> (Arc<RenderImage>, f32, f32) {
    type Stars = HashMap<(u32, Vec<u32>), Arc<RenderImage>>;
    static CACHE: LazyLock<Mutex<Stars>> = LazyLock::new(Default::default);
    let device = crate::scale::device(size).max(1.);
    let key = (
        device.to_bits(),
        colors.iter().map(|(_, c)| c.rgba()).collect::<Vec<_>>(),
    );
    let cached = CACHE.lock().unwrap().get(&key).cloned();
    let image = cached.unwrap_or_else(|| {
        let svg = std::str::from_utf8(include_bytes!(
            "../../../assets/tdesktop-icons/settings__star.svg"
        ))
        .unwrap_or_default();
        let stops: String = colors
            .iter()
            .map(|(at, c)| format!("<stop offset='{at}' stop-color='#{:06x}'/>", c.rgba() >> 8))
            .collect();
        let gradient = format!(
            "<linearGradient id='Gradient2' x1='0' x2='1' y1='1' y2='0'>{stops}</linearGradient>"
        );
        // The fill first: the gradient may have "#ffffff" of its own.
        let svg = svg
            .replace("#fff", "url(#Gradient2)")
            .replace("gradientPlaceholder", &gradient);
        let n = device as u32;
        let mut out = image::RgbaImage::new(n + 2 * PAD, n + 2 * PAD);
        if let (Ok(tree), Some(mut pixmap)) = (
            resvg::usvg::Tree::from_data(svg.as_bytes(), &resvg::usvg::Options::default()),
            resvg::tiny_skia::Pixmap::new(n, n),
        ) {
            let size = tree.size();
            let transform = resvg::tiny_skia::Transform::from_scale(
                n as f32 / size.width(),
                n as f32 / size.height(),
            );
            resvg::render(&tree, transform, &mut pixmap.as_mut());
            for (i, px) in pixmap.pixels().iter().enumerate() {
                let c = px.demultiply();
                let (x, y) = (i as u32 % n, i as u32 / n);
                // GPUI expects BGRA.
                out.put_pixel(
                    x + PAD,
                    y + PAD,
                    image::Rgba([c.blue(), c.green(), c.red(), c.alpha()]),
                );
            }
        }
        let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            out
        )]));
        CACHE.lock().unwrap().insert(key, image.clone());
        image
    });
    (image, device / scale, PAD as f32 / scale)
}

/// `GenerateStars`: `count` Stars one behind another with a gap between them,
/// `height` logical pixels high. The image and its logical width.
pub fn star_pile(
    count: usize,
    height: f32,
    (from, to, stroke): (Color, Color, Color),
    scale: f32,
) -> (Arc<RenderImage>, f32) {
    use resvg::tiny_skia::{BlendMode, Pixmap, PixmapPaint, Transform};
    type Piles = HashMap<(usize, u32, u32), Arc<RenderImage>>;
    static CACHE: LazyLock<Mutex<Piles>> = LazyLock::new(Default::default);
    /// `kOutlineWidth`, `kStrokeWidth`, `kShift` (device pixels).
    const OUTLINE: f32 = 0.6;
    const STROKE: f32 = 3.;
    const SHIFT: u32 = 3;
    let h = (height * scale).round().max(1.) as u32;
    let count = count.max(1);
    let w = h + SHIFT * (count as u32 - 1);
    let key = (count, h, from.rgba());
    let cached = CACHE.lock().unwrap().get(&key).cloned();
    let image = cached.unwrap_or_else(|| {
        let hex = |c: Color| format!("#{:06x}", c.rgba() >> 8);
        let gradient = format!(
            "<linearGradient id='Gradient2' x1='0' x2='1' y1='1' y2='0'>\
             <stop offset='0' stop-color='{}'/><stop offset='1' stop-color='{}'/>\
             </linearGradient>",
            hex(from),
            hex(to)
        );
        let svg = include_str!("../../../assets/tdesktop-icons/settings__star.svg")
            .replace("#fff", "url(#Gradient2)")
            .replace("gradientPlaceholder", &gradient)
            .replace("stroke=\"none\"", &format!("stroke=\"{}\"", hex(stroke)))
            .replace("stroke-width=\"1\"", &format!("stroke-width=\"{STROKE}\""));
        let side = h as f32 - 2. * OUTLINE;
        // A star in a square of the pile's height, moved by parts of a pixel.
        let star = |dx: f32, dy: f32| {
            let mut out = Pixmap::new(h, h)?;
            let options = resvg::usvg::Options::default();
            let tree = resvg::usvg::Tree::from_str(&svg, &options).ok()?;
            let (vw, vh) = (tree.size().width(), tree.size().height());
            let at = Transform::from_translate(OUTLINE + dx, OUTLINE + dy)
                .pre_scale(side / (vw + 2. * STROKE), side / (vh + 2. * STROKE))
                .pre_translate(STROKE, STROKE);
            resvg::render(&tree, at, &mut out.as_mut());
            Some(out)
        };
        let mut cut = Vec::new();
        if count > 1 {
            for dx in [-OUTLINE, 0., OUTLINE] {
                for dy in [-OUTLINE, 0., OUTLINE] {
                    cut.extend(star(dx, dy));
                }
            }
        }
        let mut out = Pixmap::new(w, h);
        if let (Some(out), Some(star)) = (&mut out, star(0., 0.)) {
            let clear = PixmapPaint {
                blend_mode: BlendMode::DestinationOut,
                ..PixmapPaint::default()
            };
            for i in (0..count as u32).rev() {
                let x = (i * SHIFT) as i32;
                let at = Transform::identity();
                for hole in &cut {
                    out.draw_pixmap(x, 0, hole.as_ref(), &clear, at, None);
                }
                out.draw_pixmap(x, 0, star.as_ref(), &PixmapPaint::default(), at, None);
            }
        }
        let mut bitmap = image::RgbaImage::new(w, h);
        if let Some(out) = out {
            for (to, px) in bitmap.pixels_mut().zip(out.pixels()) {
                let c = px.demultiply();
                // GPUI expects BGRA.
                *to = image::Rgba([c.blue(), c.green(), c.red(), c.alpha()]);
            }
        }
        let frame = image::Frame::new(bitmap);
        let image = Arc::new(RenderImage::new(smallvec::smallvec![frame]));
        CACHE.lock().unwrap().insert(key, image.clone());
        image
    });
    (image, w as f32 / scale)
}

/// A forum topic's icon (`ForumTopicIconFrame`): the colored bubble of its
/// `icon_color` (`ForumTopicIcons`, gray for others) with the title's first letter
/// in white bold, or the "General" topic's "#" in `general_color`.
pub fn topic_icon(
    color_id: i32,
    general: bool,
    title: &str,
    size: f32,
    general_color: Color,
    window: &Window,
) -> gpui::AnyElement {
    let scale = window.scale_factor();
    let device = (crate::scale::lg(size) * scale).round().max(1.);
    let name = if general {
        "general"
    } else {
        match color_id {
            0x6FB9F0 => "blue",
            0xFFD67E => "yellow",
            0xCB86DB => "violet",
            0x8EEE98 => "green",
            0xFF93B2 => "rose",
            0xFB6F5F => "red",
            _ => "gray",
        }
    };
    let tint = general.then(|| general_color.rgba());
    /// (icon, device size, tint) -> image.
    type TopicIcons = HashMap<(&'static str, u32, Option<u32>), Arc<RenderImage>>;
    static CACHE: LazyLock<Mutex<TopicIcons>> = LazyLock::new(Default::default);
    let key = (name, device.to_bits(), tint);
    let cached = CACHE.lock().unwrap().get(&key).cloned();
    let image = cached.unwrap_or_else(|| {
        let svg: &[u8] = match name {
            "general" => include_bytes!("../../../assets/tdesktop-art/topic_icons__general.svg"),
            "blue" => include_bytes!("../../../assets/tdesktop-art/topic_icons__blue.svg"),
            "yellow" => include_bytes!("../../../assets/tdesktop-art/topic_icons__yellow.svg"),
            "violet" => include_bytes!("../../../assets/tdesktop-art/topic_icons__violet.svg"),
            "green" => include_bytes!("../../../assets/tdesktop-art/topic_icons__green.svg"),
            "rose" => include_bytes!("../../../assets/tdesktop-art/topic_icons__rose.svg"),
            "red" => include_bytes!("../../../assets/tdesktop-art/topic_icons__red.svg"),
            _ => include_bytes!("../../../assets/tdesktop-art/topic_icons__gray.svg"),
        };
        let n = device as u32;
        let mut out = image::RgbaImage::new(n + 2 * PAD, n + 2 * PAD);
        if let (Ok(tree), Some(mut pixmap)) = (
            resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()),
            resvg::tiny_skia::Pixmap::new(n, n),
        ) {
            let size = tree.size();
            let transform = resvg::tiny_skia::Transform::from_scale(
                n as f32 / size.width(),
                n as f32 / size.height(),
            );
            resvg::render(&tree, transform, &mut pixmap.as_mut());
            for (i, px) in pixmap.pixels().iter().enumerate() {
                let c = px.demultiply();
                let (x, y) = (i as u32 % n, i as u32 / n);
                // `style::colorizeImage` for "General": its shape in the color.
                let (r, g, b, a) = match tint {
                    Some(t) => (
                        (t >> 24) as u8,
                        (t >> 16) as u8,
                        (t >> 8) as u8,
                        ((c.alpha() as u32 * (t & 0xff)) / 255) as u8,
                    ),
                    None => (c.red(), c.green(), c.blue(), c.alpha()),
                };
                // GPUI expects BGRA.
                out.put_pixel(x + PAD, y + PAD, image::Rgba([b, g, r, a]));
            }
        }
        let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            out
        )]));
        CACHE.lock().unwrap().insert(key, image.clone());
        image
    });
    let pad = PAD as f32 / scale;
    let side = device / scale;
    // `ExtractNonEmojiLetter`: the first letter or digit.
    let letter = (!general)
        .then(|| title.chars().find(|c| c.is_alphanumeric()))
        .flatten()
        .map(|c| c.to_uppercase().to_string());
    // `normal-`, `default-`, `large-`, `infoForumTopicIcon`.
    let (font, top) = match size {
        ..20. => (10., 2.),
        20. ..24. => (11., 2.),
        24. ..30. => (13., 3.),
        _ => (15., 4.),
    };
    let font = crate::scale::font(font);
    div()
        .flex_none()
        .relative()
        .size(px(side))
        .child(
            img(image)
                .absolute()
                .left(px(-pad))
                .top(px(-pad))
                .size(px(side + 2. * pad)),
        )
        .children(letter.map(|l| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(crate::scale::lg(top)))
                .flex()
                .justify_center()
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(gpui::white())
                .child(l)
        }))
        .into_any_element()
}

/// tdesktop's logo without margins (`Window::LogoNoMargin`, `art/logo_256_no_margin`):
/// the userpic of "Telegram" while it has no photo of its own.
pub fn telegram_logo() -> Arc<RenderImage> {
    static LOGO: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
        let mut image = image::load_from_memory_with_format(
            include_bytes!("../../../assets/tdesktop-art/logo_256_no_margin.png"),
            image::ImageFormat::Png,
        )
        .expect("bundled logo")
        .to_rgba8();
        // GPUI expects BGRA.
        for px in image.pixels_mut() {
            px.0.swap(0, 2);
        }
        Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            image
        )]))
    });
    LOGO.clone()
}

/// The bubble tail filled with `rgba` (0xRRGGBBAA) at `w` x `h` device pixels,
/// mirrored for the right side, with a transparent border of one pixel. An image,
/// not a path: GPUI draws every batch of paths through a window-sized 4x MSAA
/// texture (cleared and resolved each time), which on a weak GPU made every frame
/// cost tens of milliseconds with a tail per message.
pub fn bubble_tail_image(right: bool, rgba: u32, w: u32, h: u32) -> Arc<RenderImage> {
    use resvg::tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};
    type Tails = HashMap<(bool, u32, u32, u32), Arc<RenderImage>>;
    static TAILS: LazyLock<Mutex<Tails>> = LazyLock::new(Default::default);
    let key = (right, rgba, w, h);
    if let Some(image) = TAILS.lock().unwrap().get(&key) {
        return image.clone();
    }
    let (w, h) = (w.max(1), h.max(1));
    let mut pixmap = Pixmap::new(w + 2 * PAD, h + 2 * PAD).expect("tail pixmap");
    let (sx, sy) = (w as f32 / 6., h as f32 / 10.);
    let mut pb = PathBuilder::new();
    for (k, &(x, y)) in bubble_tail_outline().iter().enumerate() {
        let x = if right { 6. - x } else { x };
        let (px, py) = (PAD as f32 + x * sx, PAD as f32 + y * sy);
        if k == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    pb.close();
    if let Some(path) = pb.finish() {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color_rgba8(
            (rgba >> 24) as u8,
            (rgba >> 16) as u8,
            (rgba >> 8) as u8,
            rgba as u8,
        );
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let mut out = image::RgbaImage::new(pixmap.width(), pixmap.height());
    for (i, p) in pixmap.pixels().iter().enumerate() {
        let c = p.demultiply();
        let (x, y) = (i as u32 % pixmap.width(), i as u32 / pixmap.width());
        // GPUI expects BGRA.
        out.put_pixel(x, y, image::Rgba([c.blue(), c.green(), c.red(), c.alpha()]));
    }
    let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        out
    )]));
    TAILS.lock().unwrap().insert(key, image.clone());
    image
}

/// The transparent border of [`bubble_tail_image`], device pixels.
pub const TAIL_PAD: u32 = PAD;

/// The right edge of a pill `h` device pixels high over an `outer` background
/// (`SearchWithGroups::ensureRounding`'s `_rounding`, its right half): `outer`
/// outside the half circle, transparent inside. Painted over the pill's
/// content, it rounds what a rectangular clip leaves square. Returns the image
/// and its transparent border (device pixels).
pub fn round_edge_image(outer: gpui::Rgba, h: u32) -> (Arc<RenderImage>, u32) {
    use resvg::tiny_skia::{BlendMode, Paint, PathBuilder, Pixmap, Rect, Transform};
    type Edges = HashMap<(u32, u32), Arc<RenderImage>>;
    static EDGES: LazyLock<Mutex<Edges>> = LazyLock::new(Default::default);
    let to = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let rgba = u32::from_be_bytes([to(outer.r), to(outer.g), to(outer.b), to(outer.a)]);
    let key = (rgba, h);
    if let Some(image) = EDGES.lock().unwrap().get(&key) {
        return (image.clone(), PAD);
    }
    let h = h.max(2);
    let half = h / 2;
    // `_rounding` is `h + 4` wide: the half shown starts `half` from its right.
    let full_w = h + 4;
    let left = (full_w - half) as f32;
    let mut pixmap = Pixmap::new(half + 2 * PAD, h + 2 * PAD).expect("edge pixmap");
    let mut paint = Paint::default();
    paint.set_color_rgba8(to(outer.r), to(outer.g), to(outer.b), to(outer.a));
    if let Some(rect) = Rect::from_xywh(PAD as f32, PAD as f32, half as f32, h as f32) {
        pixmap.fill_rect(rect, &paint, Transform::identity(), None);
    }
    let radius = h as f32 / 2.;
    let mut pb = PathBuilder::new();
    if let Some(rect) = Rect::from_xywh(PAD as f32 - left, PAD as f32, full_w as f32, h as f32) {
        // A rounded rectangle: two half circles joined by straight sides.
        let (l, t, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
        let k = 0.552_284_8 * radius;
        pb.move_to(l + radius, t);
        pb.line_to(r - radius, t);
        pb.cubic_to(r - radius + k, t, r, t + radius - k, r, t + radius);
        pb.cubic_to(r, b - radius + k, r - radius + k, b, r - radius, b);
        pb.line_to(l + radius, b);
        pb.cubic_to(l + radius - k, b, l, b - radius + k, l, b - radius);
        pb.cubic_to(l, t + radius - k, l + radius - k, t, l + radius, t);
        pb.close();
    }
    if let Some(path) = pb.finish() {
        let clear = Paint {
            anti_alias: true,
            blend_mode: BlendMode::Clear,
            ..Paint::default()
        };
        pixmap.fill_path(
            &path,
            &clear,
            resvg::tiny_skia::FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let image = crate::vector::to_image(&pixmap);
    EDGES.lock().unwrap().insert(key, image.clone());
    (image, PAD)
}

/// `InlineList::PrepareTagBg` cut in two (`paintSingleBg`): a Saved Messages
/// tag's shape `w` x `h` device pixels in `rgba` (`PaintTagShape`: filled and
/// stroked `right_radius * 2` wide with round joins, so the corners are round;
/// the arrow `arrow` deep at the right), its dot `dot` wide a hole at 0.6 of
/// the color, `dot_skip` from the right. Returns its `left` columns and the
/// rest (the middle is a plain fill). No transparent border: the halves meet.
#[allow(clippy::too_many_arguments)]
pub fn tag_shape_images(
    rgba: u32,
    (w, h): (u32, u32),
    left: u32,
    (left_radius, right_radius, arrow): (f32, f32, f32),
    (dot, dot_skip): (f32, f32),
) -> (Arc<RenderImage>, Arc<RenderImage>) {
    use resvg::tiny_skia::{
        BlendMode, FillRule, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
    };
    type Tags = HashMap<(u32, u32, u32, u32), (Arc<RenderImage>, Arc<RenderImage>)>;
    static TAGS: LazyLock<Mutex<Tags>> = LazyLock::new(Default::default);
    let key = (rgba, w, h, left);
    if let Some(images) = TAGS.lock().unwrap().get(&key) {
        return images.clone();
    }
    let (w, h) = (w.max(2), h.max(2));
    let left = left.clamp(1, w - 1);
    let mut pixmap = Pixmap::new(w, h).expect("tag pixmap");
    let color = |alpha: f32| {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color_rgba8(
            (rgba >> 24) as u8,
            (rgba >> 16) as u8,
            (rgba >> 8) as u8,
            ((rgba & 0xff) as f32 * alpha).round() as u8,
        );
        paint
    };
    let rr = right_radius;
    let radius = left_radius - rr;
    let (x, y) = (rr, rr);
    let (right, bottom) = (w as f32 - rr, h as f32 - rr);
    let mut pb = PathBuilder::new();
    pb.move_to(x + radius, y);
    pb.line_to(right - arrow, y);
    pb.line_to(right, (y + bottom) / 2.);
    pb.line_to(right - arrow, bottom);
    pb.line_to(x + radius, bottom);
    pb.quad_to(x, bottom, x, bottom - radius);
    pb.line_to(x, y + radius);
    pb.quad_to(x, y, x + radius, y);
    pb.close();
    if let Some(path) = pb.finish() {
        let paint = color(1.);
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        let stroke = Stroke {
            width: rr * 2.,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
    // The dot: the color at 0.6 in place of the shape (`CompositionMode_Source`).
    let cx = right - dot_skip - dot / 2.;
    let cy = h as f32 / 2.;
    if let Some(circle) = PathBuilder::from_circle(cx, cy, dot / 2.) {
        let mut paint = color(0.6);
        paint.blend_mode = BlendMode::Source;
        pixmap.fill_path(
            &circle,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let cut = |from: u32, to: u32| {
        let mut out = image::RgbaImage::new(to - from, h);
        for yy in 0..h {
            for xx in from..to {
                let p = pixmap.pixel(xx, yy).unwrap().demultiply();
                // GPUI expects BGRA.
                out.put_pixel(
                    xx - from,
                    yy,
                    image::Rgba([p.blue(), p.green(), p.red(), p.alpha()]),
                );
            }
        }
        Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            out
        )]))
    };
    let images = (cut(0, left), cut(left, w));
    TAGS.lock().unwrap().insert(key, images.clone());
    images
}

/// `Ui::CreateTopBgGradient`: `center` in the middle, `edge` from half the
/// height on; `w` x `h` device pixels. The last one is kept.
pub fn radial_image(w: u32, h: u32, center: gpui::Rgba, edge: gpui::Rgba) -> Arc<RenderImage> {
    type Key = (u32, u32, u32, u32);
    static LAST: Mutex<Option<(Key, Arc<RenderImage>)>> = Mutex::new(None);
    let (w, h) = (w.max(1), h.max(1));
    let key = (w, h, u32::from(center), u32::from(edge));
    let mut last = LAST.lock().unwrap();
    if let Some((_, image)) = last.as_ref().filter(|(k, _)| *k == key) {
        return image.clone();
    }
    let (cx, cy) = (w as f32 / 2., h as f32 / 2.);
    let out = image::RgbaImage::from_fn(w, h, |x, y| {
        let away = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) / cy;
        let t = away.min(1.);
        let mix = |a: f32, b: f32| ((a + (b - a) * t) * 255.).round() as u8;
        // GPUI expects BGRA.
        image::Rgba([
            mix(center.b, edge.b),
            mix(center.g, edge.g),
            mix(center.r, edge.r),
            255,
        ])
    });
    let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        out
    )]));
    *last = Some((key, image.clone()));
    image
}

/// `Ui::CreateTopBgGradient` with its middle `shift` device pixels higher: a
/// profile's header. A few are kept (the layer and the column have their own).
pub fn glow_image(
    w: u32,
    h: u32,
    shift: f32,
    center: gpui::Rgba,
    edge: gpui::Rgba,
) -> Arc<RenderImage> {
    type Key = (u32, u32, u32, u32, u32);
    static KEPT: Mutex<Vec<(Key, Arc<RenderImage>)>> = Mutex::new(Vec::new());
    let (w, h) = (w.max(1), h.max(1));
    let key = (w, h, shift.to_bits(), u32::from(center), u32::from(edge));
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, image)) = kept.iter().find(|(k, _)| *k == key) {
        return image.clone();
    }
    let (cx, cy) = (w as f32 / 2., h as f32 / 2. - shift);
    let radius = h as f32 / 2.;
    let out = image::RgbaImage::from_fn(w, h, |x, y| {
        let away = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) / radius;
        let t = away.min(1.);
        let mix = |a: f32, b: f32| ((a + (b - a) * t) * 255.).round() as u8;
        // GPUI expects BGRA.
        image::Rgba([
            mix(center.b, edge.b),
            mix(center.g, edge.g),
            mix(center.r, edge.r),
            255,
        ])
    });
    let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        out
    )]));
    if kept.len() >= 4 {
        kept.remove(0);
    }
    kept.push((key, image.clone()));
    image
}

/// A linear gradient from `start` to `end` (fractions of the size) through
/// `stops`, `w` x `h` device pixels (`QLinearGradient` fills: the Premium
/// cover and its subscribe button). The last few are kept.
pub fn gradient_image(
    w: u32,
    h: u32,
    start: (f32, f32),
    end: (f32, f32),
    stops: &[(f32, Color)],
) -> Arc<RenderImage> {
    type Key = (u32, u32, [u32; 4], Vec<(u32, u32)>);
    type Cache = Vec<(Key, Arc<RenderImage>)>;
    static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);
    let (w, h) = (w.max(1), h.max(1));
    let key: Key = (
        w,
        h,
        [
            start.0.to_bits(),
            start.1.to_bits(),
            end.0.to_bits(),
            end.1.to_bits(),
        ],
        stops
            .iter()
            .map(|(at, c)| (at.to_bits(), c.rgba()))
            .collect(),
    );
    if let Some((_, image)) = CACHE.lock().unwrap().iter().find(|(k, _)| *k == key) {
        return image.clone();
    }
    let mut out = image::RgbaImage::new(w, h);
    if let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(w, h) {
        let color = |c: Color| {
            let v = c.rgba();
            resvg::tiny_skia::Color::from_rgba8(
                (v >> 24) as u8,
                (v >> 16) as u8,
                (v >> 8) as u8,
                v as u8,
            )
        };
        let shader = resvg::tiny_skia::LinearGradient::new(
            resvg::tiny_skia::Point::from_xy(start.0 * w as f32, start.1 * h as f32),
            resvg::tiny_skia::Point::from_xy(end.0 * w as f32, end.1 * h as f32),
            stops
                .iter()
                .map(|(at, c)| resvg::tiny_skia::GradientStop::new(*at, color(*c)))
                .collect(),
            resvg::tiny_skia::SpreadMode::Pad,
            resvg::tiny_skia::Transform::identity(),
        );
        if let Some(shader) = shader {
            let paint = resvg::tiny_skia::Paint {
                shader,
                ..Default::default()
            };
            pixmap.fill_rect(
                resvg::tiny_skia::Rect::from_xywh(0., 0., w as f32, h as f32).unwrap(),
                &paint,
                resvg::tiny_skia::Transform::identity(),
                None,
            );
        }
        for (i, px) in pixmap.pixels().iter().enumerate() {
            let c = px.demultiply();
            // GPUI expects BGRA.
            out.put_pixel(
                i as u32 % w,
                i as u32 / w,
                image::Rgba([c.blue(), c.green(), c.red(), c.alpha()]),
            );
        }
    }
    let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        out
    )]));
    let mut cache = CACHE.lock().unwrap();
    if cache.len() >= 8 {
        cache.remove(0);
    }
    cache.push((key, image.clone()));
    image
}
