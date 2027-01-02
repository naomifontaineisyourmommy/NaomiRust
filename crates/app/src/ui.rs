//! The main window: custom title bar, chat list on the left, the open chat on the right.
//!
//! Sizes follow tdesktop's styles (`dialogs.style`, `ui/chat/chat.style`,
//! `chat_helpers.style`, `window/window.style`, `lib_ui/ui/widgets/widgets.style`),
//! colors come from its palette (`tdr-theme`), icons from its resources (`icons`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, Entity, FocusHandle, Focusable, FontWeight, ListAlignment, ListOffset,
    ListState, MouseButton, Pixels, RenderImage, Rgba, SharedString, TextRun, WeakEntity, Window,
    WindowControlArea, canvas, div, font, img, linear_color_stop, linear_gradient, list, point,
    prelude::*, rgba,
};
use tdr_data::describe::PeerKind as ChatKind;
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::{Color, Palette};
use tokio::sync::mpsc;

use crate::bridge::{Command, DialogItem, FolderItem, MessageItem, Update};
use crate::icons::{Icon, icon, icon_width};
use crate::one_line::one_line;
use crate::placement::{COLUMN_MIN_LEFT, COLUMN_MIN_MAIN, Columns};
use crate::present;
use crate::scale::{self, dpx, lg, px};
use crate::text_input::{EmptyArrow, FieldMenu, Submit, TagSpan, TextInput};

pub(crate) use chrome::paint_radial;

mod ai_compose;
mod archive;
pub(crate) mod article;
mod autoscroll;
mod background;
mod bot_commands;
mod bot_keyboard;
mod calls_settings;
mod cards;
mod chat_row;
mod chat_rows;
mod chat_switch;
mod chrome;
mod columns;
mod community;
mod corner_reaction;
mod country_box;
mod dates;
mod devices;
mod dictation;
mod dictation_header;
mod dissolve;
mod downloads;
mod drafts;
mod emoji_panel;
mod emoji_preview;
mod emoji_set_box;
mod emoji_suggest_box;
mod focus;
mod forward_options;
mod gif_caption_box;
mod gifs_panel;
mod gift_card;
mod history_list;
mod important_tooltip;
mod info;
mod interface_scale;
mod kira;
mod layers;
mod live_effects;
mod live_text;
mod main_menu;
mod media;
mod media_flight;
mod media_list;
mod media_view;
mod menus;
mod message;
mod message_actions;
mod message_text;
mod names;
mod navigation;
mod panel_search;
mod panel_send;
mod pinned_bar;
mod player;
mod polls;
mod premium;
mod premium_fx;
mod reactions;
mod reactions_panel;
mod record_bar;
mod reply;
mod reply_box;
mod scrolling;
mod search;
mod search_in;
mod selection;
mod send_action;
mod send_as_box;
mod send_effects;
mod send_files;
mod send_flight;
mod settings;
mod share_box;
mod skeleton;
mod star_chart;
mod star_examples;
mod star_ref;
mod stars;
mod status_panel;
mod stickers_panel;
mod stories;
mod threads;
mod todo;
mod top_bars;
mod transcripts;
mod updates;
mod userpic;
mod userpics;
mod window;

use background::*;
use chat_row::*;
use history_list::*;
use message::*;
use names::*;
pub(crate) use navigation::*;
use reply::*;
use scrolling::*;
use userpic::*;

pub(crate) use ai_compose::AiLayer;
pub(crate) use ai_compose::tones::ToneAct;
pub(crate) use archive::ArchiveAct;
pub(crate) use community::{CommunityAct, CommunityLayer};
pub(crate) use dictation::SpeechLayer;
pub(crate) use downloads::{DownloadAct, DownloadsLayer};
pub(crate) use emoji_panel::{EmojiAct, EmojiLayer};
pub(crate) use info::gift_box::GiftLayer;
pub(crate) use info::{ListAct, Place};
pub(crate) use info::{ProfileAct, ProfileLayer};
pub(crate) use live_text::LiveAct;
pub(crate) use media::format_duration;
pub(crate) use media_list::{ListId, RowAct};
pub(crate) use media_view::ViewAct;
pub(crate) use menus::{ChatAct, FieldAct};
pub(crate) use message_actions::{MessageAct, MessageLayer};
pub(crate) use player::PlayerLayer;
pub(crate) use polls::{PollAct, PollLayer};
pub(crate) use search::SearchAct;
pub(crate) use search_in::SearchLayer;
pub(crate) use send_files::{KeptUploads, SendFilesAct, SendFilesLayer};
pub(crate) use settings::SettingsAct;
pub(crate) use star_ref::StarRefAct;
pub(crate) use star_ref::StarRefLayer;
pub(crate) use stars::StarsLayer;

gpui::actions!(main_view, [Escape, SearchHere]);

/// Window-wide keys (the text field's own keys are in `text_input::bind_keys`).
/// Ctrl+C anywhere copies selected message text; in the text field it copies the
/// field's selection, or bubbles up here when the field has none.
pub fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        gpui::KeyBinding::new("escape", Escape, None),
        gpui::KeyBinding::new("secondary-f", SearchHere, None),
        gpui::KeyBinding::new("secondary-c", crate::text_input::Copy, None),
    ]);
}

// widgets.style: windowTitleHeight, windowTitleButtonWidth
pub(crate) const TITLE_HEIGHT: f32 = 24.;
const TITLE_BUTTON_WIDTH: f32 = 36.;
// dialogs.style: defaultDialogRow
const DIALOG_ROW_HEIGHT: f32 = 62.;
const DIALOG_PHOTO: f32 = 46.;
const DIALOG_PADDING_X: f32 = 10.;
const DIALOG_PADDING_Y: f32 = 8.;
const TOP_BAR_HEIGHT: f32 = 54.;
// dialogs.style: dialogsChatTypeSkip, dialogsUnread*
const CHAT_TYPE_SKIP: f32 = 3.;
/// `emojiSize`: the third-party verification icon's square.
const VERIFICATION_SIZE: f32 = 18.;
const UNREAD_HEIGHT: f32 = 19.;
const UNREAD_PADDING: f32 = 5.;
// window.style: adaptiveChatWideWidth
const CHAT_WIDE_WIDTH: f32 = 880.;
// chat.style: historyResizeWidth (the column edge you drag)
const RESIZE_WIDTH: f32 = 6.;
// chat.style
const MSG_MAX_WIDTH: f32 = 430.;
const MSG_PADDING_X: f32 = 11.;
const MSG_PADDING_Y: f32 = 8.;
const MSG_RADIUS_LARGE: f32 = 16.; // bubbleRadiusLarge
const MSG_RADIUS_SMALL: f32 = 6.; // bubbleRadiusSmall = roundRadiusLarge
const MSG_MARGIN_TOP: f32 = 6.;
const MSG_MARGIN_TOP_ATTACHED: f32 = 0.;
const MSG_SIDE: f32 = 16.;
const MSG_MARGIN_FAR: f32 = 56.;
const MSG_PHOTO_SIZE: f32 = 33.;
const MSG_PHOTO_SKIP: f32 = 40.;
/// A wide chat lays everything out in a column this wide at its left edge
/// (`HistoryView::WideChatWidth`: msgMaxWidth + 2 msgPhotoSkip + 2 msgMargin.left).
const WIDE_CHAT_COLUMN: f32 = MSG_MAX_WIDTH + 2. * MSG_PHOTO_SKIP + 2. * MSG_SIDE;
// msgServicePadding, msgServiceMargin
const SERVICE_PADDING_X: f32 = 12.;
const SERVICE_PADDING_TOP: f32 = 3.;
const SERVICE_PADDING_BOTTOM: f32 = 4.;
const SERVICE_MARGIN_TOP: f32 = 10.;
const SERVICE_MARGIN_BOTTOM: f32 = 2.;
/// `msgServiceMargin`'s sides.
const SERVICE_MARGIN_X: f32 = 10.;
// historyUnreadBarHeight, historyUnreadBarMargin
const UNREAD_BAR_HEIGHT: f32 = 32.;
const UNREAD_BAR_MARGIN: f32 = 8.;
// chat.style: msgDateSpace, msgDateDelta, historySendStateSpace,
// historySendStatePosition, msgShadow
const MSG_DATE_SPACE: f32 = 12.;
const MSG_DATE_DELTA_X: f32 = 2.;
const MSG_DATE_DELTA_Y: f32 = 5.;
const SEND_STATE_SPACE: f32 = 24.;
const SEND_STATE_X: f32 = -17.;
const SEND_STATE_Y: f32 = -19.;
const MSG_SHADOW: f32 = 2.;
const MSG_MARGIN_BOTTOM: f32 = 2.;
/// `historyPaddingBottom`.
const LIST_PADDING: f32 = 8.;
/// Messages of one author closer than this are drawn as a group
/// (tdesktop: `kAttachMessageToPreviousSecondsDelta`).
const ATTACH_SECONDS: i32 = 900;
// chat_helpers.style: historyToDown*
const TO_DOWN_WIDTH: f32 = 52.;
const TO_DOWN_HEIGHT: f32 = 62.;
const TO_DOWN_RIGHT: f32 = 12.;
const TO_DOWN_BOTTOM: f32 = 10.;
const TO_DOWN_ICON_TOP: f32 = 10.;
const TO_DOWN_SHOWN_AFTER: f32 = 480.;
/// `historyToDownBadgeSize`.
const TO_DOWN_BADGE_SIZE: f32 = 22.;
/// The chat list's "scroll to top" button sits this far above the list's bottom
/// (`connectingMargin.top`).
const TO_UP_BOTTOM: f32 = 2.;
// ScrollArea styles: deltax/deltat/deltab and minHeight are shared; width and round
// differ (`historyScroll` in the chat, `defaultScrollArea` in the chat list).
const SCROLL_DELTA: f32 = 3.;
const SCROLL_MIN_BAR: f32 = 20.;
const SCROLL_HIDE_AFTER: Duration = Duration::from_millis(1000);
// basic.style: fsize
const FONT_SIZE: f32 = 13.;
/// `msgDateFont` and `dialogsDateFont`: font(13px).
const DATE_FONT_SIZE: f32 = 13.;
/// `dialogsUnreadFont`: font(12px bold).
const UNREAD_FONT_SIZE: f32 = 12.;
// dialogs.style: defaultDialogRow nameLeft / nameTop / textTop, dialogsDateSkip,
// dialogsSendStateSkip, dialogsUnreadPadding
const DIALOG_NAME_LEFT: f32 = 68.;
const DIALOG_NAME_TOP: f32 = 10.;
const DIALOG_TEXT_TOP: f32 = 34.;
const DIALOG_DATE_SKIP: f32 = 5.;
const DIALOG_SEND_STATE_SKIP: f32 = 20.;
const FONT_FAMILY: &str = "Open Sans";
/// Ask for older messages when the top of the list is this close (in items).
const LOAD_OLDER_THRESHOLD: usize = 3;

fn c(color: Color) -> Rgba {
    rgba(color.rgba())
}

/// Width of the longest line of `text` when laid out without wrapping.
pub(crate) fn text_width(window: &Window, text: &str, size: f32, weight: FontWeight) -> f32 {
    let mut f = font(FONT_FAMILY);
    f.weight = weight;
    text.split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let run = TextRun {
                len: line.len(),
                font: f.clone(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            f32::from(
                window
                    .text_system()
                    .layout_line(line, px(size), &[run], None)
                    .width,
            )
        })
        .fold(0., f32::max)
}

/// [`text_width`] with emoji as the images they are drawn as (`emoji::shape_text`).
pub(crate) fn text_width_emoji(window: &Window, text: &str, size: f32, weight: FontWeight) -> f32 {
    let mut f = font(FONT_FAMILY);
    f.weight = weight;
    let emoji = crate::emoji::find_all(text);
    if emoji.is_empty() {
        return text_width(window, text, size, weight);
    }
    let run = TextRun {
        len: text.len(),
        font: f,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let (display, runs) = crate::emoji::shape_text(text, 0, &emoji, vec![run], px(size));
    f32::from(
        window
            .text_system()
            .shape_line(display.into(), px(size), &runs, None)
            .width,
    )
}

// chat.style: historyFastShareSize (topPeersSelectorUserpicSize), historyFastShareLeft,
// historyFastShareBottom
/// `historyViewsWidth`, `historyViewsSpace`, `historyViewsTop`: the eye of a post's
/// views (its top from the date line's bottom).
const VIEWS_WIDTH: f32 = 20.;
/// `historyUnreadThingsSkip`: between the corner buttons.
const UNREAD_THINGS_SKIP: f32 = 4.;
/// `historyPinWidth`, `historyPinTop`.
const PIN_WIDTH: f32 = 24.;
const PIN_TOP: f32 = -18.;
const VIEWS_SPACE: f32 = 8.;
const VIEWS_TOP: f32 = -15.;
/// `historyCommentsButtonHeight`, `historyCommentsSkipLeft/Text/Right`.
const COMMENTS_HEIGHT: f32 = 40.;
const COMMENTS_SKIP_LEFT: f32 = 9.;
const COMMENTS_SKIP_TEXT: f32 = 10.;
const COMMENTS_SKIP_RIGHT: f32 = 8.;
const FAST_SHARE_SIZE: f32 = 31.;
const FAST_SHARE_LEFT: f32 = 13.;
const FAST_SHARE_BOTTOM: f32 = 5.;
/// The sender's userpic in "Forwarded from" (a userpic emoji with
/// `fwdTextUserpicPadding`: 1 px above, 3 px after it).
const FWD_USERPIC: f32 = 17.;
const FWD_USERPIC_SKIP: f32 = 3.;
// basic.style: activeFadeInDuration, activeFadeOutDuration (a jumped-to message)
const HIGHLIGHT_IN: Duration = Duration::from_millis(500);
const HIGHLIGHT_OUT: Duration = Duration::from_millis(3000);
/// `fadeWrapDuration`: the highlight gathers into the found words.
const HIGHLIGHT_COLLAPSE: Duration = Duration::from_millis(200);

/// `historyTopBarBack`: 52 px wide, the arrow at `infoTopBarBack`'s 11 px.
const BACK_WIDTH: f32 = 52.;
const BACK_ICON_LEFT: f32 = 11.;

fn ease_out_circ(t: f32) -> f32 {
    (1. - (t - 1.) * (t - 1.)).max(0.).sqrt()
}

/// `msgMinWidth`.
const MSG_MIN_WIDTH: f32 = 160.;
/// `kMaxForwardedBarLines`.
const MAX_FORWARDED_LINES: usize = 4;
/// `emojiSize`.
const EMOJI_SIZE: f32 = 18.;
/// `historyReplyPreview`.
const REPLY_PREVIEW: f32 = media::REPLY_PREVIEW;
/// `msgReplyPadding.left`: the gap between unwrapped media and its info.
const MSG_REPLY_PADDING_LEFT: f32 = 6.;
/// `maxSignatureSize`: a post author's name and the time at most this wide.
const MAX_SIGNATURE_SIZE: f32 = 144.;
/// `msgTagBadgePadding`'s sides.
const TAG_BADGE_PADDING_X: f32 = 5.;
/// `msgReplyPadding.right`, `.top`.
const MSG_REPLY_PADDING_RIGHT: f32 = 11.;
const MSG_REPLY_PADDING_TOP: f32 = 6.;
/// `historyReplyHeight`, `historyReplySkip`, `historyReplyIconPosition`,
/// `msgReplyPadding.top`: the bar over the field.
const REPLY_BAR_HEIGHT: f32 = 49.;
/// `historyReplyPreview` and `msgReplyBarSkip`: the message's picture there.
const REPLY_BAR_PREVIEW: f32 = 32.;
const REPLY_BAR_PREVIEW_SKIP: f32 = 10.;
const REPLY_BAR_SKIP: f32 = 53.;
const REPLY_BAR_ICON: (f32, f32) = (7., 7.);
const REPLY_BAR_TEXT_TOP: f32 = 6.;

/// `windowMinWidth`: the folder column shows from this plus its own width
/// (`enoughSpaceForFilters`), else the folders are tabs over the chat list.
const WINDOW_MIN_WIDTH: f32 = 380.;
/// `titleUnreadCounterTop`: the unread count over the back arrow in one column.
const BACK_UNREAD_TOP: f32 = 6.;

/// What a message list is drawn from: the open chat or a set-aside one.
#[derive(Clone, Copy)]
struct PaneRef<'a> {
    peer: Option<PeerKey>,
    messages: &'a [MessageItem],
    unread_bar: Option<i32>,
    /// The jumped-to message and its highlight's opacity.
    highlight: Option<(i32, f32)>,
    /// Clicks act (the open chat); a sliding copy only shows.
    live: bool,
    /// A page of a profile, its messages take reactions and open profiles.
    page: Option<info::Place>,
    /// The thread shown (its replies to the root show no reply box).
    thread_root: Option<i32>,
}

fn sine_in_out(t: f32) -> f32 {
    -((std::f32::consts::PI * t).cos() - 1.) / 2.
}

fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// One overlay scrollbar (tdesktop's `ScrollArea`): shown while scrolling and on hover.
#[derive(Default)]
/// A value moving linearly to its target (`Ui::Animations::Simple` with the default
/// linear transition).
#[derive(Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    start: Option<Instant>,
    duration: Duration,
}

impl Fade {
    fn new(value: f32, duration: Duration) -> Self {
        Self {
            from: value,
            to: value,
            start: None,
            duration,
        }
    }

    fn value(&self) -> f32 {
        match self.start {
            Some(start) if start.elapsed() < self.duration => {
                let t = start.elapsed().as_secs_f32() / self.duration.as_secs_f32();
                self.from + (self.to - self.from) * t
            }
            _ => self.to,
        }
    }

    fn animating(&self) -> bool {
        self.start.is_some_and(|s| s.elapsed() < self.duration)
    }

    fn set(&mut self, to: f32) {
        if self.to != to {
            self.from = self.value();
            self.to = to;
            self.start = Some(Instant::now());
        }
    }
}

/// `historyToDownDuration`: the round buttons slide in and out.
const TO_DOWN_DURATION: Duration = Duration::from_millis(150);

/// `anim::color`: a mix of two colors, then faded by `opacity`.
fn mix(a: Rgba, b: Rgba, t: f32, opacity: f32) -> Rgba {
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: (a.a + (b.a - a.a) * t) * opacity,
    }
}

pub struct MainView {
    dark: bool,
    dialogs: Vec<DialogItem>,
    dialogs_scroll: gpui::ScrollHandle,
    scale_ui: interface_scale::ScaleUi,
    selected: Option<PeerKey>,
    messages: Vec<MessageItem>,
    messages_state: ListState,
    history_complete: bool,
    loading_older: bool,
    /// Keep the newest message in view (true until the user scrolls up, and again once
    /// they scroll back to the bottom).
    stick_to_bottom: bool,
    /// New messages at the bottom slide in (`HistoryWidget::startItemRevealAnimations`).
    item_reveal: Option<ItemReveal>,
    /// When the shown chat list came after placeholders (it fades in), and
    /// since when they are shown.
    list_appear: Option<Instant>,
    list_wait: Instant,
    /// The sent text flying from the field into its bubble.
    send_flight: Option<send_flight::SendFlight>,
    /// A sticker or a GIF on its way from the panel; where the next one starts.
    media_flight: Option<media_flight::MediaFlight>,
    flight_from: Option<gpui::Bounds<Pixels>>,
    /// Voice messages' texts asked for in this session.
    transcripts: HashMap<(PeerKey, i32), transcripts::Transcript>,
    /// Until when the week's free server transcriptions are used up, when
    /// that is known (the button's lock).
    trials_over: Option<i64>,
    /// Natural heights of the messages coming in (measured in their slots).
    reveal_heights: std::rc::Rc<std::cell::RefCell<HashMap<i32, f32>>>,
    dissolve: dissolve::Dissolve,
    /// Our messages shown before the server has them (local ids below 0)
    /// and when they were sent.
    pending_sends: Vec<(PeerKey, MessageItem, Instant)>,
    next_local_id: i32,
    /// Set while the flying copy is drawn: where its text goes.
    flight_text_at: std::cell::RefCell<Option<send_flight::TextAt>>,
    /// Whom we may post as per chat, and whom we do (`Main::SendAsPeers`).
    send_as: HashMap<PeerKey, (Vec<crate::bridge::SendAsItem>, PeerKey)>,
    /// Pinned messages per chat (`pinned_bar`), and the newest pin each chat's
    /// bar was hidden at.
    pinned: HashMap<PeerKey, pinned_bar::Pinned>,
    pinned_hidden: HashMap<PeerKey, i32>,
    /// The pin box's checkbox ("Also pin for", "Notify all members").
    pin_option: bool,
    /// Loaded messages with unseen reactions per chat, oldest first.
    unread_reactions: HashMap<PeerKey, Vec<i32>>,
    /// Those already reported as seen (`markContentsRead`).
    reactions_seen: HashSet<(PeerKey, i32)>,
    reactions_button_shown: Fade,
    /// Where the reactions button goes while it hides.
    reactions_button_last: Option<i32>,
    /// The animated scroll to a message (the pinned bar's click).
    item_scroll: Option<pinned_bar::ItemScroll>,
    /// The reply keyboard hidden by its button (the keyboard's message).
    bot_keyboard_hidden: HashMap<PeerKey, i32>,
    history_bar: Scrollbar,
    dialogs_bar: Scrollbar,
    settings_bar: Scrollbar,
    emoji_bar: Scrollbar,
    status_bar: Scrollbar,
    /// The emoji panel or the docked selector.
    emoji_panel: emoji_panel::EmojiPanel,
    stickers: stickers_panel::StickersPanel,
    gifs: gifs_panel::GifsPanel,
    effects: send_effects::Effects,
    /// What the panel's open menu is for.
    panel_menu: Option<panel_send::PanelMenu>,
    gif_caption: Option<gif_caption_box::GifCaption>,
    send_files: send_files::SendFilesUi,
    /// The open emoji set box.
    emoji_set_box: Option<emoji_set_box::SetBox>,
    /// The held custom emoji's large preview.
    emoji_preview: emoji_preview::EmojiPreview,
    reactions_ui: reactions::ReactionsUi,
    premium_ui: premium::PremiumUi,
    reaction_fx: reactions::ReactionFx,
    corner_ui: corner_reaction::CornerUi,
    media_ui: media::MediaUi,
    /// Emoji suggestions over the message field (shared with it).
    emoji_suggest: std::rc::Rc<std::cell::RefCell<crate::emoji_suggest::Suggest>>,
    /// Custom emoji need Premium in the open chat (the field's paste reads it).
    custom_locked: std::rc::Rc<std::cell::Cell<bool>>,
    /// The set the "Remove" box asks about.
    /// The last: a set of stickers.
    emoji_set_removing: Option<(tdr_data::emoji_sets::SetRef, String, bool)>,
    /// The chat list's share of the window (tdesktop's dialogs width ratios).
    columns: Columns,
    columns_path: Option<PathBuf>,
    column_drag: Option<ColumnDrag>,
    row_press: Option<RowPress>,
    pin_drag: Option<PinDrag>,
    /// A wide table of an article moved by its bar.
    table_drag: Option<article::TableDrag>,
    /// Rows sliding into place after a reorder: offset at the start, start time.
    row_shifts: HashMap<PeerKey, (f32, Instant)>,
    /// The order just set by a drag, kept on incoming lists until they have it.
    pinned_override: Option<(Vec<PeerKey>, Instant)>,
    /// A drag ended with this mouse release: the click it makes must not open a chat.
    suppress_open: bool,
    scroll_anim: Option<ScrollAnim>,
    /// The list length when more chats were last asked for.
    more_dialogs_requested: usize,
    /// The archive's row (`None`: empty), whether it is open, its slide, and where
    /// the chat list was when it opened.
    archive: Option<crate::bridge::ArchiveInfo>,
    focus_ui: focus::FocusUi,
    /// The rows with userpics, as painted this frame.
    userpic_slots: std::rc::Rc<std::cell::RefCell<Vec<userpics::UserpicSlot>>>,
    /// Who is typing, by chat and thread (0 outside of threads).
    send_actions: HashMap<(PeerKey, i32), send_action::SendActions>,
    archive_open: bool,
    /// The community whose chats the list shows, and its item.
    community_open: Option<PeerKey>,
    community_title: Option<DialogItem>,
    communities: HashMap<PeerKey, crate::bridge::community::CommunityView>,
    /// "Do you want to join ...?" is about it.
    community_join: Option<DialogItem>,
    archive_slide: Option<archive::ArchiveSlide>,
    archive_row_slide: Option<archive::RowSlide>,
    /// Where the open chat's messages stand this frame (`ui/dates.rs`).
    date_slots: std::rc::Rc<RefCell<Vec<dates::DateSlot>>>,
    main_list_offset: f32,
    /// The main menu's "Night Mode" row is under the mouse.
    /// Header data of opened chats that are not in the loaded chat list.
    extra_chats: HashMap<PeerKey, DialogItem>,
    downloads_ui: downloads::DownloadsUi,
    search_ui: search::SearchUi,
    stories_ui: stories::StoriesUi,
    bot_commands: bot_commands::BotCommands,
    search_bar: Scrollbar,
    share_bar: Scrollbar,
    info_bar: Scrollbar,
    info: info::InfoUi,
    polls: polls::PollsUi,
    player: player::PlayerUi,
    gift_cards: gift_card::GiftCards,
    media_view: media_view::MediaViewUi,
    stars: stars::StarsUi,
    star_ref: star_ref::StarRefUi,
    cards: cards::Cards,
    status: status_panel::StatusUi,
    /// The userpic beside the messages the mouse went down on.
    userpic_pressed: Option<PeerKey>,
    /// The middle button's scrolling.
    autoscroll: Option<autoscroll::Autoscroll>,
    autoscroll_serial: u64,
    /// "Also delete for ..." in the calendar's "Clear history".
    clear_revoke: bool,
    /// Ctrl+Tab.
    chat_switch: Option<chat_switch::ChatSwitch>,
    /// The chat and the thread in it that were open at the last frame.
    last_opened: Option<(PeerKey, Option<Option<i32>>)>,
    _chat_switch_keys: gpui::Subscription,
    /// The window this view was last drawn in.
    window_handle: Option<gpui::AnyWindowHandle>,
    /// Show this chat's row once the chat list has it (it joins it when opened).
    reveal_pending: Option<PeerKey>,
    /// Chats left this session with their place, as tdesktop keeps every history's
    /// `scrollTopItem`: opened again, a chat shows where it was. A chat left at its
    /// bottom is not kept (`forgetScrollState`): it opens as usual.
    remembered: HashMap<PeerKey, SavedPane>,
    /// Chats to go back to (`showBackFromStack`), the last on top.
    back_stack: Vec<SavedPane>,
    slide: Option<Slide>,
    /// The open chat shows a window around an older message: newer ones load at its
    /// bottom.
    newer_available: bool,
    loading_newer: bool,
    /// Show this message when the history arrives, and the highlighted one.
    /// What a message opened from the search was found by.
    highlight_query: Option<(i32, String)>,
    pending_focus: Option<i32>,
    highlight: Option<(i32, Instant)>,
    /// Center this list item once it is laid out.
    center_on: Option<usize>,
    /// The day wallpaper for a chat area of this many device pixels.
    day_background: Option<((u32, u32), Arc<RenderImage>)>,
    day_background_busy: bool,
    /// Chats' own backgrounds, and the open one's image at its size.
    chat_wallpapers: HashMap<PeerKey, Option<Arc<crate::wallpaper::ChatWallpaper>>>,
    /// Drawn chat backgrounds (the last few chats): for its size, of its
    /// wallpaper.
    chat_wallpaper_images: Vec<ChatBackgroundImage>,
    chat_wallpaper_busy: bool,
    /// This view, for handlers made where no `Context` is at hand (media).
    pub(super) me: gpui::WeakEntity<MainView>,
    /// Opening a chat with unread messages: its `read_inbox_max_id`, until the history
    /// arrives and the view is placed at the first unread message.
    unread_target: Option<i32>,
    /// The "Unread messages" bar goes above this message (while the chat is open).
    unread_bar: Option<i32>,
    /// The newest message id already reported as read.
    read_till: i32,
    /// The same in an open thread: (chat, root, message id).
    thread_read: Option<(PeerKey, i32, i32)>,
    window_active: bool,
    /// What the data thread was told of the window (online status).
    sent_active: Option<bool>,
    /// Posts counted as viewed in this session (`ViewsManager::_incremented`).
    viewed: HashSet<(PeerKey, i32)>,
    /// The history's scroll offset at the last frame: a wheel event tells
    /// its direction against it.
    scan_offset: f32,
    /// Member counts from full chat info ("906 members").
    members: HashMap<PeerKey, String>,
    /// Userpics by peer: photo id, file, and the decoded image while it is shown.
    userpics: HashMap<PeerKey, Userpic>,
    /// Photos already asked for.
    userpic_requests: RefCell<HashSet<i64>>,
    /// Draft edits made here or pushed from the server since the chat list was last
    /// loaded (`None`: cleared). They win over the list's own `DialogItem::draft`,
    /// which may lag behind the data thread.
    drafts: HashMap<PeerKey, Option<String>>,
    /// The formatting of a chat's unsent text, while that text stays the same (drafts
    /// keep plain text for now).
    draft_tags: HashMap<PeerKey, (String, Vec<TagSpan>)>,
    /// The text the input field had at the last check (to notice typing).
    input_text: String,
    /// Bumped on every edit: pending draft-save timers check it.
    draft_generation: u64,
    /// The first unsaved edit (tdesktop's `_saveDraftStart`).
    draft_dirty_since: Option<Instant>,
    /// The main menu, Settings and boxes over the window (`LayerStackWidget`).
    layers: layers::Layers,
    /// The login's country list, while open.
    country_box: Option<country_box::CountryBox>,
    /// "Local transcription languages" while open.
    /// The Transcription box (`ui/dictation.rs`).
    dictation: dictation::DictationUi,
    /// The AI Editor, the account's writing styles.
    ai: ai_compose::AiUi,
    /// The window's width at the last frame (the layout follows it).
    window_w: f32,
    /// The last chat list of each folder: a folder opens at once with it.
    folder_lists: HashMap<i32, Vec<DialogItem>>,
    column_slide: Option<ColumnSlide>,
    /// The folder tabs (`ChatsFiltersTabs`): the bar's move to the chosen tab, the
    /// tab chosen before the switch happens, the bar's range at the last frame.
    tabs_anim: Option<(Instant, f32, f32)>,
    tabs_chosen: Option<i32>,
    folder_slide: Option<FolderSlide>,
    /// When the main menu's accounts were last shown or hidden.
    menu_accounts_toggled: Option<Instant>,
    tabs_bar: std::cell::Cell<(f32, f32)>,
    /// The caption button under the mouse.
    title_hovered: Option<&'static str>,
    /// The "scroll down" / "scroll to top" button under the mouse.
    jump_hovered: Option<&'static str>,
    /// How far the round buttons have slid in (`CornerButton::animation`).
    to_down_shown: Fade,
    to_up_shown: Fade,
    /// The floating date's opacity (`_scrollDateOpacity`).
    scroll_date: Fade,
    input: Entity<TextInput>,
    /// The chat search field over the chat list.
    search: Entity<TextInput>,
    /// The accounts: their rows in the menu, switching, adding.
    accounts: Entity<crate::accounts::Accounts>,
    /// The login screens (no account yet, or "Add Account"), with the id the new
    /// account gets.
    intro: Option<(Entity<crate::intro::IntroView>, u32)>,
    /// A thread of the open chat shown instead of its history (comments, a topic).
    thread: Option<threads::ThreadView>,
    /// An open forum: its topics beside the narrowed chat list.
    forum: Option<threads::ForumView>,
    /// A closed forum's topics sliding out, and how far they were shown.
    forum_hiding: Option<(threads::ForumView, Instant, f32)>,
    /// Set while rows are drawn another way than the list's own.
    rows_view: std::cell::Cell<Option<chat_rows::RowsView>>,
    /// The message each chat's field replies to (`FullReplyTo` of the draft).
    reply_to: HashMap<PeerKey, ReplyDraft>,
    /// Messages selected with the mouse (`ui/selection.rs`).
    select: selection::Selection,
    /// The delete box, "Forward to…", the messages waiting over the fields and
    /// the message being edited (`ui/message_actions.rs`).
    deleting: Option<message_actions::Deleting>,
    forward_box: Option<message_actions::ForwardBox>,
    /// "Share to".
    share_box: Option<share_box::ShareBox>,
    /// The bar of a box's tabs.
    box_tabs: std::cell::Cell<chrome::BoxTabs>,
    forwarding: HashMap<PeerKey, forward_options::Forwarding>,
    forward_options: Option<forward_options::ForwardOptionsBox>,
    editing: Option<message_actions::Editing>,
    /// Edits the server has not answered yet, as they were in the field.
    edits_sent: Vec<(message_actions::Editing, String, Vec<TagSpan>)>,
    /// The login screens sliding in over the account or out under it, with the
    /// leaving login view while it goes.
    pub(crate) intro_slide: Option<IntroSlide>,
    /// The folder column (empty: the account has no folders) and the open folder.
    folders: Vec<FolderItem>,
    active_folder: i32,
    /// The home DC's connection and the "Connecting..." box.
    connection: chrome::Connection,
    /// The icon button under the mouse, and press ripples of buttons.
    button_hovered: Option<SharedString>,
    /// "Speakers and Camera"'s devices (`ui/devices.rs`).
    devices: devices::DevicesUi,
    button_ripples: Vec<chrome::ButtonRipple>,
    /// The button the mouse went down on last.
    pressed_button: Option<SharedString>,
    /// Inline bot buttons waiting for the bot's answer (chat, message, row,
    /// column), since when (`ReplyKeyboard`'s `requestId`).
    bot_loading: HashMap<(PeerKey, i32, usize, usize), Instant>,
    /// Where bot buttons were laid out: a press's ripple starts at its point.
    bot_button_bounds: std::rc::Rc<RefCell<HashMap<SharedString, gpui::Bounds<Pixels>>>>,
    /// What the send button shows (send: the field has text) and since when.
    send_switch: (bool, Instant),
    fatal: Option<String>,
    commands: mpsc::UnboundedSender<Command>,
    /// Recording voice messages (`ui/record_bar.rs`).
    record: record_bar::RecordUi,
    focus: FocusHandle,
    /// Font with the Windows caption-button glyphs.
    icon_font: SharedString,
    first_list_frame_logged: bool,
    /// Message texts: layouts, selection, clicks, toasts.
    text_ui: message_text::TextUi,
    /// Demo/screenshot helper: open the chat at this list index once the list arrives.
    pub open_on_start: Option<usize>,
}

/// The message field's margin.
const FIELD_MARGIN: f32 = crate::text_input::MARGIN;

impl MainView {
    /// The view of one account: `commands` go to its data thread; its updates come
    /// through `accounts` ([`Self::apply`]).
    pub fn new(
        commands: mpsc::UnboundedSender<Command>,
        accounts: Entity<crate::accounts::Accounts>,
        dark: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&accounts, |_, _, cx| cx.notify()).detach();
        let palette = tdr_theme::palette(dark);
        let input = cx.new(|cx| TextInput::new("Write a message…", palette, cx));
        let emoji_suggest = std::rc::Rc::new(std::cell::RefCell::new(
            crate::emoji_suggest::Suggest::default(),
        ));
        let custom_locked = std::rc::Rc::new(std::cell::Cell::new(true));
        input.update(cx, |i, _| {
            i.enable_emoji_helpers(emoji_suggest.clone(), custom_locked.clone());
            i.enable_spelling();
        });
        if let Some(dir) = accounts
            .read(cx)
            .emoji_settings_path()
            .and_then(|p| p.parent().map(|d| d.join("emoji-keywords")))
        {
            crate::emoji_suggest::load_keywords(dir);
        }
        let search = cx.new(|cx| {
            let mut field = TextInput::new("Search", palette, cx);
            field.set_single_line(true);
            field
        });
        cx.observe(&search, |this: &mut Self, _, cx| {
            this.search_text_changed(cx);
            cx.notify();
        })
        .detach();
        // Custom emoji animations and loads repaint the window when their next frame
        // is due (at most `FRAME_MS` apart), instead of on every vsync.
        cx.spawn(async move |this, cx| {
            loop {
                let wait = match crate::repaint::due() {
                    Some(due) => due.saturating_duration_since(Instant::now()),
                    None => Duration::from_millis(50),
                };
                cx.background_executor()
                    .timer(wait.max(Duration::from_millis(4)))
                    .await;
                if crate::repaint::due().is_some_and(|d| d <= Instant::now())
                    && this.update(cx, |_, cx| cx.notify()).is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.observe(&input, |this: &mut Self, _, cx| this.input_changed(cx))
            .detach();
        Self::take_pasted_files(&input, cx);
        cx.subscribe(&input, |this: &mut Self, _, FieldMenu(at), cx| {
            this.open_field_menu(*at, cx);
        })
        .detach();
        cx.subscribe(&input, |this: &mut Self, _, EmptyArrow(by), cx| {
            this.empty_field_arrow(*by, cx);
        })
        .detach();
        cx.subscribe(
            &input,
            |this: &mut Self,
             _,
             Submit {
                 text,
                 tags,
                 languages,
             },
             cx| {
                if this.editing.is_some() {
                    this.save_editing(text, tags, languages, cx);
                    return;
                }
                if let Some(peer) = this.selected {
                    // `PrepareTextSending`: the text flies from where it was.
                    this.send_flight = this
                        .input
                        .read(cx)
                        .text_frame()
                        .filter(|_| !crate::profile::off("reveal"))
                        .map(|(from, width)| {
                            send_flight::SendFlight::new(text.clone(), from, width)
                        });
                    // Sending clears the draft (the data thread clears the stored one).
                    this.drafts.insert(peer, None);
                    this.draft_tags.remove(&peer);
                    this.input_text.clear();
                    this.draft_dirty_since = None;
                    this.draft_generation += 1;
                    this.stick_to_bottom = true;
                    // tdesktop drops the bar once you write.
                    this.unread_bar = None;
                    // Sending shows the end of the history (`HistoryWidget::send` scrolls
                    // to the bottom), so the new message is in view when it comes.
                    this.messages_state.scroll_to(ListOffset {
                        item_ix: this.messages.len(),
                        offset_in_item: px(0.),
                    });
                    if let Some(emoji) = tdr_data::stickers::dice(text).filter(|_| tags.is_empty())
                    {
                        this.send_flight = None;
                        this.send_dice(emoji.to_string(), true);
                        this.send_forwards(peer);
                        cx.notify();
                        return;
                    }
                    // In a thread every message replies to its root, or under it.
                    let root = this.thread.as_ref().and_then(|t| t.root);
                    let draft = this.reply_line_for_echo(peer);
                    let reply_to = match (this.reply_to.remove(&peer), root) {
                        (Some(r), root) => Some(tdr_data::OutReply {
                            msg_id: r.msg_id,
                            top_id: root,
                            quote: r.quote,
                        }),
                        (None, Some(root)) => Some(tdr_data::OutReply {
                            msg_id: root,
                            top_id: Some(root),
                            quote: None,
                        }),
                        (None, None) => None,
                    };
                    let entities = crate::text_input::out_entities_with(text, tags, languages);
                    // `HistoryWidget::send`: the message is in the history at
                    // once (a local id, the clock), the server's copy replaces it.
                    if this.thread.is_none() && !this.newer_available {
                        this.echo_sent(peer, text, &entities, draft);
                    }
                    let _ = this.commands.send(Command::Send {
                        peer,
                        text: text.clone(),
                        entities,
                        reply_to,
                        typed: true,
                    });
                    this.send_forwards(peer);
                }
                cx.notify();
            },
        )
        .detach();
        cx.subscribe(
            &input,
            |this: &mut Self, _, _: &crate::text_input::SubmitEmpty, cx| {
                if this.editing.is_some() {
                    this.save_editing("", &[], &[], cx);
                } else if let Some(peer) = this.selected {
                    this.send_forwards(peer);
                }
                cx.notify();
            },
        )
        .detach();

        // "last seen 5 minutes ago" moves on with the clock.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(15))
                    .await;
                // Also takes online dots off when their time is up.
                let alive = this.update(cx, |_, cx| cx.notify());
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        let messages_state = Self::new_messages_state(cx);

        let fonts = cx.text_system().all_font_names();
        let icon_font = ["Segoe Fluent Icons", "Segoe MDL2 Assets"]
            .into_iter()
            .find(|f| fonts.iter().any(|n| n == f))
            .unwrap_or("Segoe MDL2 Assets");

        let mut layers = layers::Layers::default();
        // `--demo --about`: the About box at once (screenshots).
        if accounts.read(cx).is_demo() && std::env::args().any(|a| a == "--about") {
            layers.show_layer(layers::LayerBox::About);
        }
        // `--demo --settings[=naomi|calls|premium|stars]`: Settings at once (that
        // page too); `--transcription`: the Transcription box.
        if accounts.read(cx).is_demo()
            && let Some(arg) = std::env::args().find(|a| a.starts_with("--settings"))
        {
            layers.show_special(layers::Special::Settings);
            let page = match arg.as_str() {
                "--settings=naomi" => Some(layers::Page::Naomi),
                "--settings=calls" => Some(layers::Page::Calls),
                "--settings=premium" => Some(layers::Page::Premium),
                "--settings=stars" => Some(layers::Page::Stars),
                _ => None,
            };
            layers.pages.borrow_mut().extend(page);
            let _ = commands.send(Command::LoadPremium);
        }
        if accounts.read(cx).is_demo() && std::env::args().any(|a| a == "--transcription") {
            layers.show_layer(layers::LayerBox::Speech(SpeechLayer::Transcription));
        }

        Self {
            dark,
            dialogs: Vec::new(),
            dialogs_scroll: gpui::ScrollHandle::new(),
            scale_ui: Default::default(),
            selected: None,
            messages: Vec::new(),
            messages_state,
            history_complete: false,
            loading_older: false,
            stick_to_bottom: true,
            item_reveal: None,
            send_flight: None,
            media_flight: None,
            flight_from: None,
            transcripts: HashMap::new(),
            trials_over: None,
            reveal_heights: Default::default(),
            dissolve: Default::default(),
            pending_sends: Vec::new(),
            next_local_id: -1,
            list_appear: None,
            list_wait: Instant::now(),
            flight_text_at: Default::default(),
            send_as: HashMap::new(),
            pinned: HashMap::new(),
            pinned_hidden: HashMap::new(),
            pin_option: false,
            unread_reactions: HashMap::new(),
            reactions_seen: HashSet::new(),
            reactions_button_shown: Fade::new(0., TO_DOWN_DURATION),
            reactions_button_last: None,
            item_scroll: None,
            bot_keyboard_hidden: HashMap::new(),
            history_bar: Scrollbar::default(),
            dialogs_bar: Scrollbar::default(),
            settings_bar: Scrollbar::default(),
            emoji_bar: Scrollbar::default(),
            status_bar: Scrollbar::default(),
            emoji_panel: emoji_panel::EmojiPanel::new(accounts.read(cx).emoji_settings_path()),
            stickers: stickers_panel::StickersPanel::new(),
            gifs: gifs_panel::GifsPanel::new(),
            effects: send_effects::Effects::default(),
            panel_menu: None,
            gif_caption: None,
            send_files: Default::default(),
            emoji_set_box: None,
            emoji_suggest,
            custom_locked,
            emoji_preview: Default::default(),
            reactions_ui: Default::default(),
            premium_ui: Default::default(),
            reaction_fx: Default::default(),
            corner_ui: Default::default(),
            media_ui: Default::default(),
            emoji_set_removing: None,
            columns: Columns::default(),
            columns_path: None,
            column_drag: None,
            row_press: None,
            pin_drag: None,
            table_drag: None,
            row_shifts: HashMap::new(),
            pinned_override: None,
            suppress_open: false,
            scroll_anim: None,
            more_dialogs_requested: 0,
            archive: None,
            focus_ui: Default::default(),
            userpic_slots: Default::default(),
            send_actions: HashMap::new(),
            archive_open: false,
            community_open: None,
            community_title: None,
            communities: HashMap::new(),
            community_join: None,
            archive_slide: None,
            archive_row_slide: None,
            date_slots: Default::default(),
            main_list_offset: 0.,
            extra_chats: HashMap::new(),
            downloads_ui: Default::default(),
            search_ui: Default::default(),
            stories_ui: Default::default(),
            bot_commands: Default::default(),
            search_bar: Default::default(),
            share_bar: Default::default(),
            info_bar: Default::default(),
            polls: Default::default(),
            player: Default::default(),
            gift_cards: Default::default(),
            media_view: Default::default(),
            stars: Default::default(),
            star_ref: Default::default(),
            cards: Default::default(),
            status: Default::default(),
            info: info::InfoUi::new(accounts.read(cx).is_demo()),
            userpic_pressed: None,
            autoscroll: None,
            autoscroll_serial: 0,
            clear_revoke: false,
            chat_switch: None,
            last_opened: None,
            _chat_switch_keys: Self::chat_switch_keys(cx),
            window_handle: None,
            reveal_pending: None,
            remembered: HashMap::new(),
            back_stack: Vec::new(),
            slide: None,
            newer_available: false,
            loading_newer: false,
            highlight_query: None,
            pending_focus: None,
            highlight: None,
            center_on: None,
            day_background: None,
            day_background_busy: false,
            chat_wallpapers: HashMap::new(),
            chat_wallpaper_images: Vec::new(),
            chat_wallpaper_busy: false,
            me: cx.entity().downgrade(),
            text_ui: Default::default(),
            unread_target: None,
            unread_bar: None,
            read_till: 0,
            thread_read: None,
            window_active: true,
            sent_active: None,
            viewed: HashSet::new(),
            scan_offset: 0.,
            members: HashMap::new(),
            userpics: HashMap::new(),
            userpic_requests: RefCell::new(HashSet::new()),
            drafts: HashMap::new(),
            draft_tags: HashMap::new(),
            input_text: String::new(),
            draft_generation: 0,
            draft_dirty_since: None,
            layers,
            country_box: None,
            dictation: Default::default(),
            ai: Default::default(),
            window_w: 0.,
            folder_lists: HashMap::new(),
            column_slide: None,
            tabs_anim: None,
            tabs_chosen: None,
            folder_slide: None,
            menu_accounts_toggled: None,
            tabs_bar: std::cell::Cell::new((0., 0.)),
            title_hovered: None,
            jump_hovered: None,
            to_down_shown: Fade::new(0., TO_DOWN_DURATION),
            to_up_shown: Fade::new(0., TO_DOWN_DURATION),
            scroll_date: Fade::new(0., SCROLL_DATE_FADE),
            input,
            search,
            accounts,
            intro: None,
            intro_slide: None,
            reply_to: HashMap::new(),
            select: Default::default(),
            deleting: None,
            forward_box: None,
            share_box: None,
            box_tabs: Default::default(),
            forward_options: None,
            forwarding: HashMap::new(),
            editing: None,
            edits_sent: Vec::new(),
            thread: None,
            forum: None,
            forum_hiding: None,
            rows_view: Default::default(),
            folders: Vec::new(),
            active_folder: 0,
            connection: chrome::Connection::new(),
            button_hovered: None,
            devices: Default::default(),
            button_ripples: Vec::new(),
            pressed_button: None,
            bot_loading: HashMap::new(),
            bot_button_bounds: Default::default(),
            send_switch: (false, Instant::now() - Duration::from_secs(1)),
            fatal: None,
            commands,
            record: Default::default(),
            focus: cx.focus_handle(),
            icon_font: icon_font.into(),
            first_list_frame_logged: false,
            open_on_start: None,
        }
    }

    fn palette(&self) -> &'static Palette {
        if self.select.painting() {
            return tdr_theme::palette_selected(self.dark);
        }
        tdr_theme::palette(self.dark)
    }

    /// Light or dark.
    pub fn is_dark(&self) -> bool {
        self.dark
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        let palette = self.palette();
        self.input
            .update(cx, |input, cx| input.set_palette(palette, cx));
        self.search
            .update(cx, |input, cx| input.set_palette(palette, cx));
        if let Some((intro, _)) = &self.intro {
            intro.update(cx, |v, cx| v.set_palette(palette, cx));
        }
        cx.notify();
    }
}

impl MainView {}

impl Focusable for MainView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The account shown no more (switched away, logged out): offline.
impl Drop for MainView {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::WindowActive(false));
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // `Updates::updateOnline`: online while the window is active.
        let active = window.is_window_active();
        if self.sent_active != Some(active) {
            self.sent_active = Some(active);
            let _ = self.commands.send(Command::WindowActive(active));
        }
        self.custom_locked.set(self.custom_emoji_locked(cx));
        self.step_download_bar(window);
        self.step_info(window, cx);
        self.step_focus(window, cx);
        self.step_chat_switch(window, cx);
        self.step_search(window, cx);
        self.step_stories(window);
        self.step_dissolve(window);
        self.ask_reactions();
        self.reactions_ui.premium = self
            .accounts
            .read(cx)
            .active()
            .and_then(|s| s.me.as_ref())
            .is_some_and(|m| m.premium);
        if crate::profile::off("view") {
            // Performance experiment: an empty frame, every vsync.
            window.request_animation_frame();
            return div()
                .size_full()
                .bg(c(self.palette().window_bg))
                .into_any_element();
        }
        crate::profile::time("MainView::render", || self.render_view(window, cx))
    }
}

impl MainView {}

impl MainView {
    /// The window's part of the memory report (`TDR_MEMORY`), every few seconds.
    fn report_memory(&self) {
        static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
        if !crate::memory::on() {
            return;
        }
        let mut last = LAST.lock().unwrap();
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(4)) {
            return;
        }
        *last = Some(Instant::now());
        let decoded: Vec<usize> = self
            .userpics
            .values()
            .filter_map(|p| {
                p.image
                    .borrow()
                    .as_ref()
                    .and_then(|i| i.as_bytes(0))
                    .map(<[u8]>::len)
            })
            .collect();
        let files: usize = self.userpics.values().map(|p| p.bytes.len()).sum();
        crate::memory::set_ui_stats(format!(
            "userpics {} (decoded {}, {:.1} MB; files {:.1} MB), message layouts {},              chats {}, messages {}, extra chats {}",
            self.userpics.len(),
            decoded.len(),
            decoded.iter().sum::<usize>() as f64 / 1048576.,
            files as f64 / 1048576.,
            self.text_ui.cache.borrow().len(),
            self.dialogs.len(),
            self.messages.len(),
            self.extra_chats.len(),
        ));
    }
}
