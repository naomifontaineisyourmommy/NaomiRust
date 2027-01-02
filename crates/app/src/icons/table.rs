//! Every icon: its name in the code and its file in `assets/tdesktop-icons` (the path in
//! tdesktop's `Resources/icons` with `__` for `/`). A new icon is one line here; put it
//! beside the icons of the same part, not at the end.

use super::*;

icons! {
    // The profiles (`info.style`, `info_profile_top_bar.style`).
    InfoAddMember = png("info__info_add_member"),
    InfoSearch = png("info__info_search"),
    InfoMembers = png("info__info_members"),
    InfoMediaPhoto = png("info__info_media_photo"),
    InfoMediaVideo = png("info__info_media_video"),
    InfoMediaGif = png("info__info_media_gif"),
    InfoMediaFile = png("info__info_media_file"),
    InfoMediaAudio = png("info__info_media_audio"),
    InfoMediaLink = png("info__info_media_link"),
    InfoMediaVoice = png("info__info_media_voice"),
    InfoCommonGroups = png("info__info_common_groups"),
    InfoBlock = png("info__info_block"),
    InfoReport = png("info__info_report"),
    ProfileMessage = svg("profile__message", 23, 23),
    ProfileSetPhoto = svg("photo_editor__camera", 24, 24),
    ProfileAddStory = svg("profile__add_story", 23, 23),
    ProfileEditInfo = svg("profile__edit_info", 23, 23),
    ProfileMute = svg("profile__mute", 23, 23),
    ProfileUnmute = svg("profile__unmute", 23, 23),
    ProfileCall = svg("profile__call", 23, 23),
    ProfileGift = svg("profile__gift", 23, 23),
    ProfileJoin = svg("profile__join", 23, 23),
    ProfileReport = svg("profile__report", 23, 23),
    ProfileLeave = svg("profile__leave", 23, 23),
    ProfileLiveStream = svg("profile__live_stream", 23, 23),
    ProfileMore = png("profile__profile_more"),
    ProfileManage = png("profile__profile_manage"),
    // The media viewer (`media_view.style`).
    ViewerNext = png("mediaview__next"),
    ViewerNextShadow = png("mediaview__next_shadow"),
    // (Flipped.)
    ViewerPrev = png("mediaview__next"),
    ViewerPrevShadow = png("mediaview__next_shadow"),
    ViewerSave = png("mediaview__download"),
    ViewerRotate = png("mediaview__rotate"),
    ViewerSaved = png("mediaview__save_check"),
    ViewerShadowTop = png("mediaview__shadow_top"),
    ViewerShadowBottom = png("mediaview__shadow_bottom"),
    PlayerPlayBig = png("player__player_play_big"),
    PlayerPauseBig = png("player__player_pause_big"),
    PlayerFullscreen = png("player__player_fullscreen"),
    PlayerMinimize = png("player__player_minimize"),
    PlayerVolumeOff = png("player__player_volume_off"),
    PlayerVolumeSmall = png("player__player_volume_small"),
    PlayerVolumeOn = png("player__player_volume_on"),
    PlayerSettings = png("player__player_settings"),
    PlayerPip = png("player__player_pip"),
    PipPlay = png("player__player_pip_play"),
    PipPause = png("player__player_pip_pause"),
    PipClose = png("player__player_pip_close"),
    PipEnlarge = png("player__player_pip_enlarge"),
    Speed05 = png("player__speed__audiospeed_menu_0.5"),
    Speed10 = png("player__speed__audiospeed_menu_1.0"),
    Speed12 = png("player__speed__audiospeed_menu_1.2"),
    Speed15 = png("player__speed__audiospeed_menu_1.5"),
    Speed17 = png("player__speed__audiospeed_menu_1.7"),
    Speed20 = png("player__speed__audiospeed_menu_2.0"),
    ViewerMinimize = png("mediaview__title_viewer_button_minimize"),
    ViewerMinimizeShadow = png("mediaview__title_viewer_shadow_minimize"),
    ViewerMaximize = png("mediaview__title_viewer_button_maximize"),
    ViewerMaximizeShadow = png("mediaview__title_viewer_shadow_maximize"),
    ViewerRestore = png("mediaview__title_viewer_button_restore"),
    ViewerRestoreShadow = png("mediaview__title_viewer_shadow_restore"),
    ViewerClose = png("mediaview__title_viewer_button_close"),
    ViewerCloseShadow = png("mediaview__title_viewer_shadow_close"),
    // The Downloads bar and the media lists (`overview.style`).
    DialogsDownloads = png("dialogs__dialogs_downloads"),
    FastToOriginal = png("fast_to_original"),
    PlaylistPlay = png("player__playlist_play"),
    PlaylistPause = png("player__playlist_pause"),
    OverviewVideoPlay = png("overview_video_play"),
    HistoryAudioCancel = png("history_audio_cancel"),
    MediaFileEmpty = png("info__info_media_file_empty"),
    MediaPhotoEmpty = png("info__info_media_photo_empty"),
    MediaVideoEmpty = png("info__info_media_video_empty"),
    MediaLinkEmpty = png("info__info_media_link_empty"),
    MediaAudioEmpty = png("info__info_media_audio_empty"),
    MediaVoiceEmpty = png("info__info_media_voice_empty"),
    DialogsMenu = png("dialogs__dialogs_menu"),
    DialogsPinned = png("dialogs__dialogs_pinned"),
    NightMode = png("menu__night_mode"),
    Send = png("chat__input_send"),
    DownArrow = png("history_down_arrow"),
    /// The chat list's "scroll to top" arrow: `DownArrow` flipped (`dialogsToUpAbove`).
    UpArrow = png("history_down_arrow"),
    DownCircle = png("history_down_circle"),
    DownShadow = png("history_down_shadow"),
    /// Before a group's name in the chat list.
    ChatGroup = png("dialogs__dialogs_chat"),
    ChatForum = png("dialogs__dialogs_forum"),
    ChatChannel = png("dialogs__dialogs_channel"),
    ChatBot = png("dialogs__dialogs_bot"),
    /// The round "go to original" button of forwarded messages
    /// (`historyGoToOriginalIcon`).
    GoToOriginal = png("filled_go_to_message"),
    /// The round "share" button beside channel posts (`historyFastShareIcon`).
    FastShare = png("fast_share"),
    /// The eye before a post's view count (`historyViewsInIcon`).
    HistoryViews = png("history_views"),
    /// The comments button of posts (`historyCommentsIn`, `historyCommentsOpenIn`).
    HistoryComments = png("history_comments"),
    /// `historyFastCommentsIcon`: the round comments button beside media
    /// without a bubble.
    FastComments = png("fast_comments"),
    HistoryCommentsOpen = png("history_comments_open"),
    /// The channel's "Direct Messages" button (`historyDirectMessage`).
    MenuChatDiscuss = png("menu__chat_discuss"),
    /// The archive's userpic (`dialogsArchiveUserpic`) and its menus' icons.
    ArchiveUserpic = png("archive_userpic"),
    /// The shield at the right of "Connecting..." (`connectingProxyOff`).
    ProxyOff = png("proxy_off"),
    /// A checked menu item's check (`mediaPlayerMenuCheck`) and the phone's
    /// "Hide with Spoiler" (`menuIconSpoiler`).
    PlayerCheck = png("player__player_check"),
    // The player's bar (`media_player.style`) and its menus.
    PlayerRepeat = png("player__player_repeat"),
    PlayerRepeatOne = png("player__player_repeat_single"),
    PlayerOrder = png("player__player_order"),
    PlayerShuffle = png("player__player_shuffle"),
    PlayerSpeed = png("player__player_speed"),
    PlayerMiniOff = png("player__player_mini_off"),
    PlayerVolumeHalf = png("player__player_mini_half"),
    PlayerVolumeFull = png("player__player_mini_full"),
    PlayerNext = png("player__player_forward"),
    PlayerPrevious = png("player__player_backward"),
    PlayerClose = png("player__panel_close"),
    PlayerSpeedSlow = png("player__speed__audiospeed_menu_0.5"),
    PlayerSpeedNormal = png("player__speed__audiospeed_menu_1.0"),
    PlayerSpeedMedium = png("player__speed__audiospeed_menu_1.2"),
    PlayerSpeedFast = png("player__speed__audiospeed_menu_1.5"),
    PlayerSpeedVeryFast = png("player__speed__audiospeed_menu_1.7"),
    PlayerSpeedSuperFast = png("player__speed__audiospeed_menu_2.0"),
    MenuSpoiler = png("menu__spoiler_on"),
    /// The bar over the field while replying (`historyReplyIcon`) and its cross.
    InputReply = png("chat__input_reply_settings"),
    InputReplyQuote = png("chat__input_reply_quote"),
    InputEdit = png("chat__input_edit"),
    InputForward = png("chat__input_forward"),
    InputSave = png("chat__input_save"),
    BoxButtonClose = png("box_button_close"),
    /// The chat's "⋮" menu (`fillHistoryActions`, `FillMuteMenu`).
    MenuInfo = png("menu__info"),
    MenuReport = png("menu__report"),
    MenuColors = png("menu__colors"),
    MenuExport = png("menu__export"),
    MenuClear = png("menu__clear"),
    MenuBoosts = png("menu__boosts"),
    MenuCreatePoll = png("menu__create_poll"),
    MenuMute = png("menu__mute"),
    MenuAbove = png("menu__link_above"),
    MenuBelow = png("menu__link_below"),
    MenuMuteFor = png("menu__mute_for"),
    MenuSoundOff = png("menu__sound_disable"),
    MenuSoundSelect = png("menu__sound_select"),
    MenuShareOff = svg("menu__share_off", 24, 24),
    MenuSharing = png("menu__share2"),
    MenuArchiveOpen = png("menu__archive_open"),
    MenuNewWindow = png("menu__new_window"),
    MenuCollapse = png("menu__collapse"),
    MenuExpand = png("menu__expand"),
    MenuAsMessages = png("menu__mode_messages"),
    /// The sections of an open community in the narrow list.
    CommunityJoined = png("folders__folder_existing_chats"),
    CommunityViewable = svg("poll__filled__filled_poll_view", 22, 22),
    CommunityHidden = svg("community__requests_hidden", 22, 22),
    MenuToMainMenu = png("menu__move_to_menu"),
    MenuFromMainMenu = png("menu__move_from_menu"),
    MenuMarkRead = png("menu__read"),
    MenuMarkUnread = png("menu__unread"),
    MenuArchive = png("menu__archive"),
    MenuNews = svg("menu__news", 24, 24),
    /// `dialogsSearchTagArrow`, `postsSearchArrow`.
    MiniArrow = png("dialogs__mini_arrow"),
    /// `dialogsSearchTagLocked`.
    MiniTagLock = png("dialogs__mini_tag_lock"),
    MenuUnarchive = png("menu__unarchive"),
    MenuBlock = png("menu__block"),
    MenuAddToFolder = png("menu__add_to_folder"),
    MenuSearch = png("menu__search"),
    /// The chat header's back arrow (`infoTopBarBackIcon`).
    Back = png("info__info_back"),
    /// The shadow at the edge of a chat sliding in (`slideShadow`), stretched.
    SlideShadow = png("slide_shadow"),
    /// Send state of the last message in the chat list: sent (✓), read (✓✓).
    DialogsSent = png("dialogs__dialogs_sent"),
    DialogsReceived = png("dialogs__dialogs_received"),
    /// The same in an outgoing bubble.
    HistorySent = png("history_sent"),
    /// `historySendingIcon` (`dialogs/dialogs_sending`): not sent yet.
    HistorySending = png("dialogs__dialogs_sending"),
    HistoryReceived = png("history_received"),
    /// In the top right corner of a block quote (`chat/mini_quote`).
    MiniQuote = png("chat__mini_quote"),
    MiniQuoteFlipped = png("chat__mini_quote"),
    /// In the top right corner of a code block (`chat/mini_copy`).
    MiniCopy = png("chat__mini_copy"),
    // Popup menu items (`menuIcon*`, `whenEdited`, `whenOriginal`).
    MenuReply = png("menu__reply"),
    MenuEdit = png("menu__edit"),
    MenuPin = png("menu__pin"),
    MenuCopy = png("menu__copy"),
    MenuForward = png("menu__forward"),
    MenuDelete = png("menu__delete"),
    MenuSelect = png("menu__select"),
    MenuInvite = png("menu__invite"),
    MenuCalendar = png("menu__calendar"),
    /// The search field's calendar and "from" (`dialogsCalendar`,
    /// `dialogsSearchFrom`), the cross of "Search messages in"
    /// (`dialogsCancelSearchInPeer`), `menuIconChats`.
    DialogsCalendar = png("dialogs__dialogs_calendar"),
    /// `dialogsAddStory`.
    DialogsAddStory = svg("profile__add_story", 18, 18),
    /// `menuIconCommunity`.
    MenuCommunity = svg("menu__community", 24, 24),
    // The chat header (`topBarSearch`, `topBarCall`, `topBarInfo`, `menuToggleIcon`).
    TopBarSearch = png("top_bar_search"),
    TopBarCall = png("top_bar_call"),
    TopBarProfile = png("top_bar_profile"),
    MenuDots = png("title_menu_dots"),
    // The message field (`historyAttach`, `historyAttachEmoji`, the record button).
    InputAttach = png("chat__input_attach"),
    /// `historyReplaceMedia`.
    InputReplace = png("chat__input_replace"),
    InputSmile = png("chat__input_smile_face"),
    InputRecord = png("chat__input_record"),
    // `historyAiComposeButton` (three layers) and `historyExpandComposeButton`: SVGs.
    AiLetters = svg("chat__ai_letters", 20, 20),
    /// The AI Editor's tabs and styles (`aiComposeTab*Icon`,
    /// `aiComposeAddStyleIcon`, `aiToneIconPreviewPlaceholder`).
    MenuEditStars = svg("menu__edit_stars", 24, 24),
    MenuEditStarsAdd = svg("menu__edit_stars_add", 24, 24),
    MenuSearchCheck = svg("menu__search_check", 24, 24),
    MenuZoomIn = svg("menu__zoom_in", 24, 24),
    MenuEarn = png("menu__earn"),
    SettingsGift = png("settings__gift"),
    SettingsEarn = png("settings__earn"),
    MenuUnique = png("menu__unique"),
    MenuPalette = png("menu__palette"),
    MenuAllMedia = png("menu__all_media"),
    MenuStealthLocked = png("menu__stealth_locked"),
    /// `giftBoxHiddenMark`.
    GiftHidden = png("chat__mini_gift_hidden"),
    InfoMediaStories = png("info__info_media_stories"),
    InfoStoriesArchive = png("info__info_stories_archive"),
    ToastInfo = png("toast__info"),
    HiddenAuthor = png("dialogs__avatar_hidden"),
    /// `dialogsMyNotesUserpic`.
    MyNotes = png("dialogs__avatar_notes"),
    MenuZoomOut = svg("menu__zoom_out", 24, 24),
    AiStyleTone = svg("chat__ai_style_tone", 48, 48),
    MenuStats = png("menu__stats"),
    MenuShare = png("menu__share"),
    /// `menuIconShortcut`.
    MenuShortcut = png("menu__shortcut"),
    /// `importantTooltipHide`'s cross (`calls/video_tooltip`).
    VideoTooltip = png("calls__video_tooltip"),
    /// `aiComposeSendButton`'s round send arrow.
    InputSendRound = png("chat__input_send_round"),
    AiStar1 = svg("chat__ai_star1", 20, 20),
    AiStar2 = svg("chat__ai_star2", 20, 20),
    Expand = svg("menu__rich__expand", 20, 20),
    /// Transcription's microphone (`settingsIconDictation`), also the lock's
    /// resume icon (`historyRecordLockInput`).
    Dictation = png("voice_lock__input_mic_s"),
    /// The record bar's lock (`RecordBarLock`: `historyRecordLock*`), its
    /// round resume icon, the Play Once button (`historyRecordVoiceOnce*`)
    /// and the listen state's delete (`historyRecordDelete`).
    RecordLockTop = png("voice_lock__record_lock_top"),
    RecordLockTopShadow = png("voice_lock__record_lock_top_shadow"),
    RecordLockBottom = png("voice_lock__record_lock_bottom"),
    RecordLockBottomShadow = png("voice_lock__record_lock_bottom_shadow"),
    RecordLockArrow = png("voice_lock__voice_arrow"),
    RecordLockRound = png("voice_lock__input_round_s"),
    VoiceOnceBg = png("voice_lock__audio_once_bg"),
    VoiceOnceNumber = png("voice_lock__audio_once_number"),
    VoiceOnceInactive = png("chat__audio_once"),
    RecordDelete = png("voice_lock__recorded_delete"),
    /// `menuIconDownload`.
    MenuDownload = png("menu__download"),
    /// The "›" after links like "Learn More" (`textMoreIconEmoji`).
    MoreArrow = png("dialogs__dialogs_topic_arrow"),
    /// `infoStarsUnderstood`'s hand.
    Understood = svg("limits__filled_understood", 20, 20),
    LevelWarning = svg("levels__level_warning", 18, 18),
    /// `levelNegativeBubble`.
    LevelWarningLarge = svg("levels__level_warning", 28, 28),
    RatingCrown = svg("limits__filled_rating_crown", 24, 24),
    RatingGifts = svg("menu__rating_gifts", 24, 24),
    RatingUsers = svg("menu__users_stars", 24, 24),
    RatingRefund = svg("menu__rating_refund", 24, 24),
    /// The small star and the small Gram sign of prices (`starIconEmojiSmall`,
    /// `starIconEmoji`, `tonIconEmoji`).
    MiniStar = png("chat__mini_stars"),
    /// `premiumRequiredIcon`, `directMessagesIcon`: of chats that can't be written to freely.
    ChatLocked = png("chat__large_lockedchat"),
    ChatMessages = png("chat__large_messages"),
    PriceStar = png("payments__premium_emoji"),
    PriceGram = svg("chat__mini_ton_bold", 16, 16),
    /// `collectibleUsernamePattern`.
    UsernamePattern = svg("wallet__username_pattern", 364, 200),
    /// `messagePrivacyLock`: a radio button that needs Premium.
    RightsLock = png("info__info_rights_lock"),
    /// The info box's microphone (`settingsDictationArt`).
    RecordFilled = png("chat__input_record_filled"),
    /// Telegram Premium's feature icons (`settingsPremiumIcon*`).
    SettingsChat = png("settings__chat"),
    SettingsStickers = png("settings__stickers"),
    SettingsEmoji = png("settings__emoji"),
    SettingsPhoto = png("settings__photo"),
    SettingsStories = png("settings__stories"),
    PremiumChannelsOff = png("settings__premium__channels_off"),
    PremiumStatus = png("settings__premium__status"),
    PremiumLike = png("settings__premium__like"),
    PremiumPlay = png("settings__premium__play"),
    PremiumSpeed = png("settings__premium__speed"),
    PremiumVoice = png("settings__premium__voice"),
    PremiumFiles = png("settings__premium__files"),
    PremiumTranslations = png("settings__premium__translations"),
    PremiumLastSeen = png("settings__premium__lastseen"),
    PremiumPrivacy = png("settings__premium__privacy"),
    PremiumMarket = png("settings__premium__market"),
    PremiumEffects = png("settings__premium__effects"),
    PremiumDouble = png("settings__premium__double"),
    PremiumTags = png("settings__premium__tags"),
    PremiumRich = svg("settings__premium__rich", 24, 24),
    PremiumChecklist = svg("settings__premium__checklist", 24, 24),
    PremiumPeerColors = svg("settings__premium__peer_colors", 24, 24),
    // `Window::ConnectionState`: the box's round ends and their shadow (the body
    // between them is drawn).
    ConnectingLeft = png("connecting_left"),
    ConnectingRight = png("connecting_right"),
    ConnectingLeftShadow = png("connecting_left_shadow"),
    ConnectingRightShadow = png("connecting_right_shadow"),
    // Stars, programs of mini apps and what a bot's profile has.
    MenuBot = png("menu__bot"),
    Menu2svOff = png("menu__2sv_off"),
    MenuAntispam = png("menu__antispam"),
    MenuTransparent = png("menu__affiliate_transparent"),
    MenuSimple = png("menu__affiliate_simple"),
    LinksCopy = png("info__edit__links_copy"),
    SmallStar = png("payments__small_star"),
    TransferArrow = png("mediaview__next"),
    IntroDropdown = png("intro_country_dropdown"),
    SettingsPlus = png("settings__plus"),
    DeviceIos = png("settings__devices__device_phone_ios"),
    DeviceAndroid = png("settings__devices__device_phone_android"),
    Fragment = png("fragment"),
    FoldersChannels = png("folders__folders_channels"),
    MiniSubscribers = png("chat__mini_subscribers"),
    // The main menu (`menuIcon*`, `settingsIconAdd`) and the menu button's dot.
    MenuProfile = png("menu__profile"),
    MenuGroups = png("menu__groups"),
    MenuChannel = png("menu__channel"),
    MenuUserHide = png("menu__name_hide"),
    MenuCaptionHide = png("menu__caption_hide"),
    MenuCaptionShow = png("menu__caption_show"),
    MenuReplace = png("chat__input_replace"),
    MenuContacts = png("menu__name_show"),
    MenuPhone = png("menu__phone"),
    MenuSaved = png("menu__saved_messages"),
    MenuSettings = png("menu__settings"),
    SettingsAdd = png("settings__add"),
    DialogsMenuUnread = png("dialogs__dialogs_menu_unread"),
    DialogsMenuUnreadDot = png("dialogs__dialogs_menu_unread_dot"),
    // The login screens.
    IntroQrPlane = png("intro_qr_plane"),
    IntroCountryDropdown = png("intro_country_dropdown"),
    /// Turned over (`intro_country_dropdown-flip_vertical`).
    DropdownFlipped = png("intro_country_dropdown"),
    BoxBack = png("box_button_back"),
    /// `box_button_back-flip_horizontal`.
    BoxForward = png("box_button_back"),
    // Settings (`menuIcon*`) and its top bar.
    MenuAddAccount = png("menu__add_account"),
    MenuLeave = png("menu__leave"),
    MenuQrCode = png("menu__qr_code"),
    MenuLock = png("menu__lock"),
    MenuChatBubble = png("menu__chat_bubble"),
    SettingsLanguage = png("settings__language"),
    /// `expand_arrow_small-flip_vertical`: points up.
    ExpandArrowSmall = png("info_edit__expand_arrow_small"),
    /// `info/edit/expand_arrow_small` as drawn (pointing down).
    ExpandArrowSmallDown = png("info_edit__expand_arrow_small"),
    TabsUndo = svg("menu__tabs_undo", 24, 24),
    MenuShowInFolder = png("menu__show_in_folder"),
    MenuManage = png("menu__manage"),
    MenuUnmute = png("menu__unmute"),
    MenuPowerUsage = png("menu__power_usage"),
    MenuTranslate = png("menu__translate"),
    MenuShowInChat = png("menu__show_in_chat"),
    InterfaceScale = png("settings__interface_scale"),
    MenuShop = png("menu__shop"),
    MenuGiftPremium = png("menu__gift_premium"),
    MenuFaq = png("menu__faq"),
    MenuEmojiObjects = png("emoji__emoji_objects"),
    EmojiRecent = png("emoji__emoji_recent"),
    EmojiSmile = png("emoji__emoji_smile"),
    EmojiNature = png("emoji__emoji_nature"),
    EmojiFood = png("emoji__emoji_food"),
    EmojiActivities = png("emoji__emoji_activities"),
    EmojiTravel = png("emoji__emoji_travel"),
    EmojiLove = png("emoji__emoji_love"),
    EmojiSearch = png("emoji__emoji_search_input"),
    EmojiSkin = png("emoji__emoji_skin"),
    MenuCancel = png("menu__cancel"),
    MenuRestore = png("menu__restore"),
    PremiumLock = png("emoji__premium_lock"),
    /// `emojiEmpty`: the panel's search found nothing.
    EmojiEmpty = png("emoji_empty"),
    EmojiSettings = png("emoji__emoji_settings"),
    EmojiDelete = png("emoji__emoji_delete"),
    EmojiDeleteBg = png("emoji__emoji_delete_bg"),
    StickersEmpty = png("stickers_empty"),
    SendMediaMore = svg("send_media__send_media_more", 24, 24),
    SendMediaCross = svg("send_media__send_media_cross", 24, 24),
    MenuQualityHd = svg("menu__quality_hd", 24, 24),
    MenuFavorite = png("menu__favorite"),
    MenuUnfavorite = png("menu__unfavorite"),
    MenuGif = png("menu__gif"),
    MenuStickers = png("menu__stickers"),
    MenuAdd = png("menu__add"),
    MenuLink = png("menu__link"),
    /// `stripBubble`: the reaction strip's tail and its shadow.
    ReactionsBubble = png("chat__reactions_bubble"),
    ReactionsBubbleShadow = png("chat__reactions_bubble_shadow"),
    /// `stripExpandPanel`: the round under the strip's expand arrow, the arrow.
    ReactionsRoundBig = png("chat__reactions_round_big"),
    ReactionsExpandPanel = png("chat__reactions_expand_panel"),
    HistoryFilePlay = png("history_file_play"),
    HistoryFilePause = png("history_file_pause"),
    /// `historyVoiceMessageInTTL`: on the button of a message to be played once.
    VoiceOnceBadge = png("chat__mini_media_once"),
    /// `dialogsMiniPlay`: over a video's mini picture in the chat list.
    DialogsMiniPlay = png("dialogs__dialogs_mini_play"),
    /// `dialogsMiniForward`, `dialogsMiniAudioIcon`, `dialogsMiniFileIcon`:
    /// before a forwarded / music / file message's preview.
    MiniForward = png("mini_forward"),
    MiniAudio = svg("menu__rich__audio", 18, 18),
    MiniFile = svg("local_storage__documents", 18, 18),
    DragMedia = svg("local_storage__photos", 64, 64),
    DragFiles = svg("local_storage__documents", 64, 64),
    /// `dialogsMiniInvoiceIcon` (`payments/payment_card-18x18`).
    MiniInvoice = sized("payments__payment_card", 18, 18),
    /// `dialogsMiniPollIcon`.
    MiniPoll = svg("dialogs__dialogs_chatlist_poll", 18, 18),
    /// `dialogsMiniGiftIcon`.
    MiniGift = svg("profile__gift", 18, 18),
    /// `historyPinInIcon` / `Out`: a pinned message's mark before its time.
    HistoryPin = png("history_pin"),
    /// `historyTranscribeInIcon` / `Out` (`chat/voice_to_text`).
    Transcribe = png("chat__voice_to_text"),
    /// `historyTranscribeInHide` / `Out` (`chat/voice_to_text_collapse`).
    TranscribeHide = png("chat__voice_to_text_collapse"),
    /// `historyTranscribeLock` (`chat/mini_lock`).
    MiniLock = png("chat__mini_lock"),
    /// `historyUnreadReactions` corner button (`history_unread_reaction`).
    HistoryUnreadReaction = png("history_unread_reaction"),
    /// `dialogsUnreadReaction` (`dialogs_chatlist_reaction-18x18`).
    DialogsUnreadReaction = svg("dialogs__dialogs_chatlist_reaction", 18, 18),
    /// `starIconEmojiLarge` (`settings/premium/star`).
    StarLarge = png("settings__premium__star"),
    /// `historyVideoDownload` (the corner status of a
    /// video not downloaded), `historyVideoMessageMute` (a video playing muted).
    VideoDownload = png("player__playlist_download"),
    VideoMute = png("volume_mute"),
    /// `topBarGroupCall`: start or join a video chat or live stream.
    TopBarGroupCall = png("top_bar_group_call"),
    /// `msgBotKb*Icon`: an inline button's kind at its top right.
    BotKbUrl = png("inline_button_url"),
    BotKbSwitch = png("inline_button_switch"),
    BotKbPayment = png("inline_button_card"),
    BotKbWebview = png("inline_button_web"),
    BotKbCopy = png("inline_button_copy"),
    /// `historyBotKeyboardShow` / `Hide`.
    BotKeyboardShow = png("chat__input_bot_keyboard"),
    BotKeyboardHide = png("chat__input_bot_keyboard_hide"),
    /// `historyPinnedShowAll`, `menuIconUnpin`.
    PinnedShowAll = png("pinned_show_all"),
    MenuUnpin = png("menu__unpin"),
    /// `EmptyUserpic::PaintRepliesMessages`: the Replies chat's userpic.
    RepliesUserpic = png("replies_userpic"),
    /// `historySilentToggle`: a channel's silent posts.
    InputSilent = png("chat__input_silent"),
    /// A call in the chat (`HistoryView::Call`): the arrows, the call button.
    CallArrowIn = png("calls__call_arrow_in"),
    CallArrowOut = png("calls__call_arrow_out"),
    CallAnswer = png("calls__call_answer"),
    CallCamera = png("calls__call_camera_active"),
    /// `dialogsInaccessibleUserpic`: a deleted account's userpic.
    InaccessibleUserpic = png("dialogs__inaccessible_userpic"),
    /// `historyReplyChannel` / `Group` / `User`: before an external reply's name.
    ReplyChannel = png("chat__reply_type_channel"),
    ReplyGroup = png("chat__reply_type_group"),
    ReplyUser = png("chat__reply_type_user"),
    /// tdesktop's tray plane (`tray_monochrome.svg`): our settings section.
    TrayPlane = svg("tray_monochrome", 20, 20),
    /// `youtubeIcon`: its background and its arrow.
    YoutubePlayBg = png("media_youtube_play_bg"),
    YoutubePlay = png("media_youtube_play"),
    /// `videoIcon`: other video link previews.
    VideoPlayBg = png("media_video_play_bg"),
    VideoPlay = png("media_video_play"),
    HistoryFileDocument = png("history_file_document"),
    HistoryFileImage = png("history_file_image"),
    HistoryFileCancel = png("history_file_cancel"),
    HistoryAudioDownload = png("history_audio_download"),
    HistoryFileDownload = png("history_file_download"),
    MapPoint = png("map_point"),
    MapPointInner = png("map_point_inner"),
    PollChoiceRight = png("poll_choice_right"),
    PollChoiceWrong = png("poll_choice_wrong"),
    PollSelectCheck = png("poll_select_check"),
    PollAdd = svg("poll__general__outline_poll_add", 18, 18),
    QuizExplain = png("quiz_explain"),
    MenuRetractVote = png("menu__retract_vote"),
    MenuStopPoll = png("menu__remove"),
    /// `defaultTabbedSearchBack`: out of a chosen emoji group.
    EmojiBack = png("emoji__emoji_back"),
    SmallClose = png("simple_close"),
    MenuDiscussion = png("menu__discussion"),
    MenuNetwork = png("menu__network"),
    InfoClose = png("info__info_close"),
    /// `dialogsVerifiedIcon` (two layers), `dialogsPremiumIcon`.
    VerifiedStar = png("dialogs__dialogs_verified_star"),
    VerifiedCheck = png("dialogs__dialogs_verified_check"),
    PremiumStar = png("dialogs__dialogs_premium"),
    /// `defaultCheckboxIcon`, `boxFieldSearchIcon`.
    CheckboxCheck = png("default_checkbox_check"),
    BoxSearch = png("box_search"),
    // The start screen's cover (`introCoverLeft/Right`, the plane's four layers).
    IntroLeft = png("intro_left"),
    IntroRight = png("intro_right"),
    IntroPlaneTrace = png("intro_plane_trace"),
    IntroPlaneInner = png("intro_plane_inner"),
    IntroPlaneOuter = png("intro_plane_outer"),
    IntroPlaneTop = png("intro_plane_top"),
    DialogsSearchFrom = png("dialogs__dialogs_search_from"),
    DialogsCancelSearch = png("dialogs__dialogs_cancel_search"),
    MenuChats = png("menu__chats"),
    CalendarDown = png("calendar_down"),
    CalendarUp = png("calendar_down"),
    MenuPayment = png("payments__payment_card"),
    MenuEdited = png("menu__edited_status"),
    MenuForwarded = png("menu__forwarded_status"),
    MenuNotifications = png("menu__info_notifications"),
    MenuSubmenuArrow = png("menu__submenu_arrow"),
}
