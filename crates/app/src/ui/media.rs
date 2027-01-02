//! Media in messages (tdesktop's `HistoryView::Media` views): photos and
//! albums (`Photo`, `GroupedMedia` with `Ui::LayoutMediaGroup`), videos and
//! GIFs (`Gif`), round video messages, stickers and large emoji
//! (`UnwrappedMedia` with `Sticker` / `LargeEmoji`), files, music and voice
//! messages (`Document`), polls (`Poll`), link previews (`WebPage`), places
//! (`Location`), contacts (`Contact`) and cards for the rest.
//!
//! Files open and download by a click (`downloads`), voice messages play (`player`).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Corners, DevicePixels, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, RenderImage, StatefulInteractiveElement, Styled, Window, canvas, div,
    point, prelude::FluentBuilder,
};
use tdr_data::media::{DocKind, DocRef, FileLoc, MediaView, PhotoRef};
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;

use super::{MainView, c, text_width};
use crate::bridge::{Command, MessageItem};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::scale::{self, lg};

/// `maxMediaSize`, `minPhotoSize`, `historyPhotoBubbleMinWidth`,
/// `maxGifSize`, `maxVideoMessageSize`, `maxStickerSize`,
/// `maxAnimatedEmojiSize`, `msgDateImgDelta`, `msgDateImgPadding`,
/// `mediaInBubbleSkip`, `historyGroupSkip`, `historyGroupWidthMin`.
pub(super) const MAX_MEDIA_SIZE: f32 = 430.;
const MIN_PHOTO_SIZE: f32 = 100.;
const PHOTO_BUBBLE_MIN_WIDTH: f32 = 200.;
const MAX_GIF_SIZE: f32 = 320.;
const MAX_VIDEO_MESSAGE_SIZE: f32 = 240.;
const MAX_STICKER_SIZE: f32 = 224.;
const MAX_ANIMATED_EMOJI_SIZE: f32 = 112.;
pub(super) const DATE_IMG_DELTA: f32 = 4.;
pub(super) const DATE_IMG_PADDING: (f32, f32) = (8., 2.);
pub(super) const MEDIA_IN_BUBBLE_SKIP: f32 = 5.;
const GROUP_SKIP: f32 = 4.;
const GROUP_WIDTH_MIN: f32 = 100.;
/// `msgFileLayout`, `msgFileThumbLayout` (padding, name top, status top,
/// link top, thumb size, thumb skip), `msgFileMinWidth`, `msgFileTopMinus`.
struct FileLayout {
    padding: [f32; 4],
    name_top: f32,
    status_top: f32,
    link_top: f32,
    thumb: f32,
    thumb_skip: f32,
}
const FILE: FileLayout = FileLayout {
    padding: [12., 8., 10., 8.],
    name_top: 12.,
    status_top: 34.,
    link_top: 0.,
    thumb: 44.,
    thumb_skip: 11.,
};
const FILE_THUMB: FileLayout = FileLayout {
    padding: [6., 6., 10., 6.],
    name_top: 11.,
    status_top: 31.,
    link_top: 55.,
    thumb: 72.,
    thumb_skip: 14.,
};
/// `msgFileLayoutGrouped`, `msgFileThumbLayoutGrouped`.
const FILE_GROUPED: FileLayout = FileLayout {
    padding: [12., 5., 10., 5.],
    name_top: 9.,
    status_top: 31.,
    link_top: 0.,
    thumb: 44.,
    thumb_skip: 11.,
};
const FILE_THUMB_GROUPED: FileLayout = FileLayout {
    padding: [6., 3., 10., 3.],
    name_top: 8.,
    status_top: 28.,
    link_top: 52.,
    thumb: 72.,
    thumb_skip: 14.,
};
/// `historyAudioDownloadSize`, `historyAudioDownloadShift`,
/// `historyReplyPreview`, `roundRadiusSmall`.
pub(super) const REPLY_PREVIEW: f32 = 32.;
const REPLY_PREVIEW_RADIUS: f32 = 3.;
/// `mediaUnreadSize`, `mediaUnreadSkip`, `mediaUnreadTop`.
/// `historyVideoMessageMuteSize`.
const ROUND_MUTE_SIZE: f32 = 25.;
const MEDIA_UNREAD_SIZE: f32 = 7.;
const MEDIA_UNREAD_SKIP: f32 = 5.;
const MEDIA_UNREAD_TOP: f32 = 6.;
/// `historyVideoTimestampProgressLine`.
const VIDEO_TIMESTAMP_LINE: f32 = 4.;
/// `historyGroupRadialSize`: the play button of a small album part.
const GROUP_RADIAL_SIZE: f32 = 44.;
/// `msgFileRadialLine`.
const AUDIO_DOWNLOAD_SIZE: f32 = 20.;
const AUDIO_DOWNLOAD_SHIFT: f32 = 28.;
const RADIAL_LINE: f32 = 3.;
const FILE_MIN_WIDTH: f32 = 268.;
const FILE_TOP_MINUS: f32 = 6.;
/// `historyCall*`.
const CALL_WIDTH: f32 = 240.;
const CALL_HEIGHT: f32 = 56.;
const CALL_LEFT: f32 = 16.;
const CALL_TOP: f32 = 9.;
const CALL_STATUS_TOP: f32 = 29.;
const CALL_STATUS_SKIP: f32 = 4.;
const CALL_ICON_SKIP: f32 = 8.;
const CALL_ICON_POSITION: (f32, f32) = (12., 10.);
const CALL_ARROW_POSITION: (f32, f32) = (-1., 1.);

/// `historyCallIcon` or `historyCallCameraIcon`.
fn call_icon(call: &crate::bridge::CallLine) -> Icon {
    if call.video {
        Icon::CallCamera
    } else {
        Icon::CallAnswer
    }
}
/// `msgWaveformBar`, `msgWaveformSkip`, `msgWaveformMin`, `msgWaveformMax`,
/// `TranscribeButton`'s loading outline: a part of the rounded rectangle's
/// edge, 2 px wide, turning around it and growing and shrinking
/// (`InfiniteRadialAnimation`'s arc, drawn with a dash pattern there): small
/// squares along the edge, every half device pixel.
fn paint_outline_arc(
    window: &mut Window,
    bounds: gpui::Bounds<gpui::Pixels>,
    radius: f32,
    age: f32,
    color: gpui::Rgba,
) {
    let (x0, y0) = (f32::from(bounds.left()), f32::from(bounds.top()));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let thick = lg(2.);
    // The line runs along the middle of the stroke, inside the edge.
    let (x0, y0, w, h) = (x0 + thick / 2., y0 + thick / 2., w - thick, h - thick);
    let r = (radius - thick / 2.).clamp(0., w.min(h) / 2.);
    let (sw, sh) = (w - 2. * r, h - 2. * r);
    let arc = std::f32::consts::FRAC_PI_2 * r;
    let total = 2. * (sw + sh) + 4. * arc;
    // A point at `d` along the edge, clockwise from the top left's end.
    let at = |d: f32| -> (f32, f32) {
        let mut d = d.rem_euclid(total);
        let corner = |cx: f32, cy: f32, from: f32, d: f32| {
            let a = from + d / r.max(0.001);
            (cx + r * a.cos(), cy + r * a.sin())
        };
        use std::f32::consts::PI;
        if d < sw {
            return (x0 + r + d, y0);
        }
        d -= sw;
        if d < arc {
            return corner(x0 + w - r, y0 + r, -PI / 2., d);
        }
        d -= arc;
        if d < sh {
            return (x0 + w, y0 + r + d);
        }
        d -= sh;
        if d < arc {
            return corner(x0 + w - r, y0 + h - r, 0., d);
        }
        d -= arc;
        if d < sw {
            return (x0 + w - r - d, y0 + h);
        }
        d -= sw;
        if d < arc {
            return corner(x0 + r, y0 + h - r, PI / 2., d);
        }
        d -= arc;
        if d < sh {
            return (x0, y0 + h - r - d);
        }
        d -= sh;
        corner(x0 + r, y0 + r, PI, d)
    };
    let from = total * (age / 1.4).fract();
    let length = total * (0.3 + 0.2 * (age * std::f32::consts::TAU / 2.2).sin());
    let step = 0.5 / window.scale_factor();
    let mut d = 0.;
    while d < length {
        let (x, y) = at(from + d);
        window.paint_quad(gpui::fill(
            gpui::Bounds::new(
                gpui::point(gpui::px(x - thick / 2.), gpui::px(y - thick / 2.)),
                gpui::size(gpui::px(thick), gpui::px(thick)),
            ),
            color,
        ));
        d += step;
    }
}

/// `historyTranscribeSkip`, `historyTranscribeSize`, `historyTranscribeRadius`.
const TRANSCRIBE_SKIP: f32 = 10.;
const TRANSCRIBE_SIZE: (f32, f32) = (28., 22.);
const TRANSCRIBE_RADIUS: f32 = 4.;
/// `dialogsTTLBadgeSize`, `...InnerMargins`, `...Skip`, `kPenWidth`.
const ONCE_BADGE: f32 = 20.;
const ONCE_BADGE_INNER: f32 = 2.;
const ONCE_BADGE_SKIP: f32 = 1.;
const ONCE_BADGE_LINE: f32 = 1.5;
/// `kWaveformSamplesCount`.
const WAVE_BAR: f32 = 2.;
const WAVE_SKIP: f32 = 1.;
const WAVE_MIN: f32 = 3.;
const WAVE_MAX: f32 = 17.;
const WAVE_SAMPLES: usize = 100;
/// `largeEmojiSize`, `largeEmojiOutline`, `largeEmojiSkip`.
pub(super) const LARGE_EMOJI: f32 = 36.;
pub(super) const LARGE_EMOJI_OUTLINE: f32 = 1.;
const LARGE_EMOJI_SKIP: f32 = 4.;
/// `emojiSize`: an emoji in text.
const EMOJI_SIZE: f32 = 18.;
/// `historyPagePreview.padding`, `webPagePhotoDelta`, `contactsPhotoSize`,
/// `locationSize`.
const PAGE_PADDING: [f32; 4] = [10., 5., 7., 7.];
const PAGE_PHOTO_DELTA: f32 = 8.;
const CONTACT_PHOTO: f32 = 46.;
/// `dialogsMiniPreview`, `dialogsMiniPreviewRadius`, `dialogsMiniPreviewSkip`,
/// `dialogsMiniPreviewRight`, `dialogsMiniPreviewTop`.
const MINI_PREVIEW: f32 = 16.;
const MINI_PREVIEW_RADIUS: f32 = 2.;
pub(super) const MINI_PREVIEW_SKIP: f32 = 2.;
pub(super) const MINI_PREVIEW_RIGHT: f32 = 3.;
pub(super) const MINI_PREVIEW_TOP: f32 = 1.;
const PAGE_BUTTON_HEIGHT: f32 = 36.;
/// `kStickerSetLines`: the set's preview is this many lines high.
const STICKER_SET_LINES: f32 = 3.;
const LOCATION_SIZE: (f32, f32) = (320., 240.);
/// The bubble's padding (`msgPadding`).
const PAD: [f32; 4] = [11., 8., 11., 8.];
/// `msgFileThumbRadius*`, the media corners inside a bubble.
const THUMB_RADIUS: f32 = 6.;
const FONT: f32 = 13.;
/// `msgMinWidth`.
const MSG_MIN_WIDTH: f32 = 160.;
pub(super) const DATE_FONT: f32 = 13.;
/// Media pictures not drawn for this long leave the GPU and memory.
const PICTURE_KEEP: Duration = Duration::from_secs(30);

/// A decoded picture and when it was last drawn.
struct Picture {
    image: Arc<RenderImage>,
    size: (u32, u32),
    used: Cell<Instant>,
}

/// The pictures of messages' media and what is asked for.
#[derive(Default)]
pub(super) struct MediaUi {
    /// Messages with paid media: the price, whether it is still locked.
    paid: RefCell<HashMap<i32, (i64, bool)>>,
    /// The message whose row the mouse is over (`Element::isUnderCursor`):
    /// stickers and large emoji show their time then.
    pub(super) hovered: Option<(PeerKey, i32)>,
    /// The message drawn now is the last and ours, without a bubble
    /// (`isLastAndSelfMessage`).
    pub(super) last_self: Cell<bool>,
    pictures: HashMap<String, Picture>,
    asked: RefCell<HashSet<String>>,
    wanted: RefCell<Vec<(FileLoc, Origin)>>,
    failed: HashSet<String>,
    /// Blurred previews (`thumbnailInline`, small thumbnails), by key.
    blurred: RefCell<HashMap<String, Option<Arc<RenderImage>>>>,
    /// The animated emoji for messages of one emoji (`EmojiPack`).
    pub(super) animated: HashMap<String, tdr_data::emoji_sets::EmojiDocument>,
    animated_asked: Cell<bool>,
    /// When a message's animated emoji started (it plays once).
    played: RefCell<HashMap<(PeerKey, i32), Instant>>,
    /// The message whose media draws now (an expired file reference is
    /// refreshed from it) and its chat's kind for the auto-download rules.
    origin: Cell<Option<(PeerKey, i32)>>,
    /// A click on a preview's picture was for the picture, not for the link.
    pub(super) page_taken: Cell<bool>,
    source: Cell<Option<tdr_data::auto_download::Source>>,
    /// Bytes received of pictures and documents being downloaded (or sent).
    progress: HashMap<String, usize>,
    /// Files of our messages being uploaded (their local copies): they show
    /// the progress and are never asked for.
    pub(super) uploading: HashSet<String>,
    /// More about those with a picture of ours or a size not known at first: the
    /// picture's key (kept while it is needed) and the bytes to upload.
    upload_files: HashMap<String, (Option<String>, usize)>,
    /// The camera's last frame of a round video being sent, until its file
    /// plays.
    posters: HashMap<String, Arc<RenderImage>>,
    /// Documents known to be downloaded (or not), and those asked about.
    docs: HashMap<String, bool>,
    docs_asked: RefCell<HashSet<String>>,
    docs_wanted: RefCell<Vec<(FileLoc, Origin, bool)>>,
    /// Videos playing (`crate::video`), by their file's key, with when they
    /// were painted last; their files (maybe still downloading) with when
    /// they were painted last; videos asked for, and the side they are wanted
    /// at (device pixels); streams that failed.
    players: RefCell<HashMap<String, (crate::video::Player, Instant)>>,
    pub(super) streams: RefCell<HashMap<String, (Arc<crate::stream::StreamFile>, Instant)>>,
    pub(super) videos_asked: RefCell<HashMap<String, u32>>,
    videos_wanted: RefCell<Vec<(FileLoc, Origin, usize)>>,
    videos_failed: RefCell<HashSet<String>>,
    /// The message being drawn is an unplayed voice message (`isUnreadMedia`).
    pub(super) unread: Cell<bool>,
    /// The message being drawn's time block (`skipBlockWidth`).
    pub(super) skip_w: Cell<f32>,
    /// The width the message being drawn may take.
    pub(super) avail: Cell<f32>,
    /// The message being drawn (its chat and id).
    pub(super) item: Cell<Option<(PeerKey, i32)>>,
    /// Its transcription: shown (the button collapses it), running since.
    pub(super) transcript: Cell<Option<(bool, Option<Instant>)>>,
    /// Its button is locked (`TranscribeButton::hasLock`).
    pub(super) locked: Cell<bool>,
    /// It is drawn in the layer of a message played once (`Context::TTLViewer`).
    once_layer: Cell<bool>,
    /// Our profile photo's video: asked for, and what came.
    video_userpic_asked: Cell<bool>,
    video_userpic: RefCell<Option<(FileLoc, usize)>>,
}

/// A video not painted for this long stops (its thread and its frames go).
const PLAYER_KEEP: Duration = Duration::from_secs(1);
/// GIFs of a grid downloaded at once.
const GIF_CELLS_LOADING: usize = 4;
/// Its file is kept (and keeps downloading) for this long after that.
const STREAM_KEEP: Duration = Duration::from_secs(20);

/// A video playing by itself, as painted now.
pub(super) struct Playing {
    /// Its frame (`None` until the first one is decoded) and the milliseconds
    /// left of the loop.
    frame: Option<(Arc<RenderImage>, (u32, u32))>,
    left: Option<u64>,
    /// It waits for the download: the radial shows.
    buffering: bool,
    /// Bytes downloaded while the file still downloads.
    loading: Option<usize>,
    /// Where it plays and the loop's length, milliseconds.
    position: Option<(u64, u64)>,
}

/// The message a file came in (its file reference is refreshed from it).
type Origin = Option<(PeerKey, i32)>;

/// A document's download state as drawn (`dataLoaded`, `loading`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum DocState {
    Idle,
    Loading(usize),
    Loaded,
}

/// What a click on a file does (`DocumentOpenClickHandler`,
/// `DocumentSaveClickHandler`, `DocumentCancelClickHandler`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum MediaAct {
    /// The round button: cancel, open or download.
    Toggle,
    /// Open it (downloaded first): photos, videos, music.
    Open,
    /// The corner button: download or cancel, never open.
    Download,
}

/// Where the time goes over a picture (`InfoDisplayType`): on a dark pill
/// (`Image`) or on the service color under stickers (`Background`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum InfoOver {
    Image,
    Background,
}

/// The time shown over media (`BottomInfo`): views, the time, the checks.
#[derive(Clone, Debug)]
pub(super) struct InfoLine {
    pub(super) views: Option<String>,
    pub(super) pinned: bool,
    pub(super) time: String,
    pub(super) read: Option<bool>,
    /// Being sent: the clock (`historySendingInvertedIcon`) for the checks.
    pub(super) sending: bool,
}

/// An item of a message of only emoji (`Ui::Text::IsolatedEmoji`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Isolated {
    Emoji(u16),
    Custom(i64),
}

/// What a message shows as media and how it sits in the bubble.
#[derive(Clone, Debug)]
pub(super) enum Plan {
    Photo(PhotoRef),
    Video(DocRef),
    /// The parts and their messages' ids (each part's file reference is
    /// refreshed from its own message).
    Album(Vec<Arc<MediaView>>, Vec<i32>),
    Round(DocRef),
    Sticker {
        id: i64,
        w: f32,
        h: f32,
        emoji: bool,
    },
    Large(Vec<Isolated>),
    /// A text of custom emoji only (`HistoryView::CustomEmoji`): lines of
    /// them, `single` logical pixels each, side by side without gaps.
    CustomEmoji {
        lines: Vec<Vec<i64>>,
        single: f32,
    },
    File(DocRef),
    /// An album of files or music (`GroupedMedia` in `Mode::Column`).
    Files(Vec<DocRef>, Vec<i32>),
    Poll(super::polls::PollPlan),
    /// `true`: the text doesn't show the link (`previewOfHiddenUrl`).
    WebPage(Box<tdr_data::media::WebPageView>, bool),
    Geo(tdr_data::media::GeoView),
    Contact(tdr_data::media::ContactView),
    /// A call (`HistoryView::Call`).
    Call(crate::bridge::CallLine),
    /// A dice (`HistoryView::Dice`, `SlotMachine`).
    Dice {
        emoji: String,
        value: i32,
        forwarded: bool,
    },
    /// A giveaway or its winners.
    Shown(super::cards::Shown),
    Todo(Box<super::todo::TodoPlan>),
    /// Games and invoices.
    Card {
        title: String,
        lines: Vec<String>,
        photo: Option<PhotoRef>,
        /// In a quote box like a link preview; an invoice's text is not
        /// (`HistoryView::Invoice`: the title and the description in the
        /// bubble's padding).
        boxed: bool,
        /// An invoice's amount and what it is: the last line, or a pill over
        /// its picture.
        status: Option<(String, String)>,
    },
}

impl Plan {
    /// Drawn without a bubble at all (`UnwrappedMedia`).
    pub(super) fn unwrapped(&self) -> bool {
        matches!(
            self,
            Plan::Round(_)
                | Plan::Sticker { .. }
                | Plan::Dice { .. }
                | Plan::Large(_)
                | Plan::CustomEmoji { .. }
        )
    }

    /// `Media::allowsFastShare`: a bot's message with it has the "share" button.
    pub(super) fn allows_fast_share(&self) -> bool {
        match self {
            Plan::Photo(_)
            | Plan::Video(_)
            | Plan::Album(..)
            | Plan::Round(_)
            | Plan::File(_)
            | Plan::Files(..)
            | Plan::WebPage(..) => true,
            // A game.
            Plan::Card { boxed, photo, .. } => *boxed && photo.is_some(),
            _ => false,
        }
    }

    /// `Content::alwaysShowOutTimestamp`: on the right side the time stays.
    pub(super) fn always_out_timestamp(&self) -> bool {
        match self {
            Plan::Large(_) => true,
            Plan::CustomEmoji { lines, .. } => lines.len() == 1 && lines[0].len() > 3,
            _ => false,
        }
    }

    /// May go without a bubble when nothing else is shown (`needsBubble`).
    pub(super) fn bubble_optional(&self) -> bool {
        match self {
            Plan::Photo(_) | Plan::Video(_) | Plan::Album(..) => true,
            Plan::Geo(g) => g.title.is_empty() && g.address.is_empty(),
            _ => false,
        }
    }

    /// Above the caption (`aboveTextByDefault`); link previews go under it.
    pub(super) fn above_text(&self) -> bool {
        // A poll's text is its description (`Header::_description`).
        !matches!(self, Plan::WebPage(..) | Plan::Poll(..))
    }

    /// At the bubble's bottom the time goes over it (`InfoDisplayType::Image`).
    pub(super) fn info_over(&self) -> bool {
        match self {
            Plan::Photo(_) | Plan::Video(_) | Plan::Album(..) => true,
            Plan::Geo(g) => g.title.is_empty() && g.address.is_empty(),
            _ => false,
        }
    }
}

/// The upload of a local copy and the picture it shows.
#[derive(Clone, Default)]
pub(super) struct UploadState {
    pub uploading: bool,
    pub loaded: usize,
    pub size: usize,
    pub picture: Option<(Arc<RenderImage>, (u32, u32))>,
}

impl MediaUi {
    pub(super) fn upload_state(&self, view: &MediaView) -> UploadState {
        use crate::bridge::send_files::{picture_key, upload_key};
        let picture = picture_key(view).and_then(|key| self.pictures.get(&key));
        let key = upload_key(view).unwrap_or_default();
        UploadState {
            uploading: self.uploading.contains(&key),
            loaded: self.progress.get(&key).copied().unwrap_or(0),
            size: self.upload_files.get(&key).map_or(0, |f| f.1),
            picture: picture.map(|p| (p.image.clone(), p.size)),
        }
    }

    pub(super) fn restore_upload(&mut self, view: &MediaView, state: UploadState) {
        use crate::bridge::send_files::{picture_key, upload_key};
        let Some(key) = upload_key(view) else {
            return;
        };
        let picture_key = picture_key(view);
        if let Some((key, (image, size))) = picture_key.clone().zip(state.picture) {
            let used = Cell::new(Instant::now());
            self.pictures.insert(key, Picture { image, size, used });
        }
        (self.upload_files).insert(key.clone(), (picture_key, state.size));
        self.blur_ours(view);
        if state.uploading {
            self.progress.insert(key.clone(), state.loaded);
            self.uploading.insert(key);
        } else {
            self.upload_stopped(view);
        }
    }

    /// The upload has failed: the copy stays, with the file we have.
    pub(super) fn upload_stopped(&mut self, view: &MediaView) {
        if let Some(key) = crate::bridge::send_files::upload_key(view) {
            self.uploading.remove(&key);
            self.progress.remove(&key);
            self.docs.insert(key, true);
        }
    }

    /// What our photo or video shows under its spoiler, made of its own picture.
    fn blur_ours(&self, view: &MediaView) {
        let hidden = match view {
            MediaView::Photo {
                photo,
                spoiler: true,
            } => format!("stripped:photo:{}", photo.id),
            MediaView::Document { doc, spoiler: true } => format!("stripped:doc:{}", doc.id),
            _ => return,
        };
        let key = crate::bridge::send_files::picture_key(view);
        if let Some(picture) = key.and_then(|key| self.pictures.get(&key)) {
            let blurred = super::send_files::blurred(&picture.image);
            self.blurred.borrow_mut().insert(hidden, blurred);
        }
    }
}

/// A photo under a spoiler: its sizes kept (for the layout) but never
/// downloaded.
fn hidden_photo(photo: &PhotoRef) -> PhotoRef {
    let mut hidden = photo.clone();
    for size in &mut hidden.sizes {
        size.kind.clear();
    }
    hidden
}

/// A video under a spoiler: known by its thumbnail without a name, neither loaded nor
/// played.
fn hidden_video(doc: &DocRef) -> DocRef {
    let nameless = tdr_data::media::SizeRef {
        kind: String::new(),
        w: 0,
        h: 0,
        size: 0,
    };
    DocRef {
        thumbs: vec![nameless],
        ..doc.clone()
    }
}

fn is_hidden(doc: &DocRef) -> bool {
    doc.thumbs.first().is_some_and(|t| t.kind.is_empty())
}

/// `FormatSizeText`.
pub(super) fn format_size(size: i64) -> String {
    if size >= 1024 * 1024 {
        let tenth = size * 10 / (1024 * 1024);
        format!("{}.{} MB", tenth / 10, tenth % 10)
    } else if size >= 1024 {
        let tenth = size * 10 / 1024;
        format!("{}.{} KB", tenth / 10, tenth % 10)
    } else {
        format!("{size} B")
    }
}

/// `FormatDurationText`: "m:ss" or "h:mm:ss".
pub(crate) fn format_duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// Lines of `text` at most `width` wide (words wrapped, long words cut),
/// `max` lines at most (the last one cut with "…" when it draws).
pub(super) fn wrap(
    window: &Window,
    text: &str,
    size: f32,
    weight: FontWeight,
    width: f32,
    max: usize,
) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split(' ') {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if line.is_empty() || text_width(window, &candidate, size, weight) <= width {
                line = candidate;
            } else {
                lines.push(std::mem::take(&mut line));
                line = word.to_string();
            }
            if lines.len() >= max {
                return lines;
            }
        }
        lines.push(line);
        if lines.len() >= max {
            break;
        }
    }
    lines.truncate(max.max(1));
    lines
}

/// `Ui::Text::OnlyCustomEmoji`: a text of custom emoji and line breaks only
/// (no spaces, links or spoilers), as lines of ids.
pub(super) fn only_custom_emoji(item: &MessageItem) -> Option<Vec<Vec<i64>>> {
    let text = item.text.as_str();
    if text.is_empty() || item.media_view.is_some() || item.service.is_some() {
        return None;
    }
    let mut custom: Vec<(std::ops::Range<usize>, i64)> = Vec::new();
    for e in &item.entities {
        match e.kind {
            crate::rich_text::Kind::CustomEmoji(id) => custom.push((e.range.clone(), id)),
            _ => return None,
        }
    }
    custom.sort_by_key(|(r, _)| r.start);
    let mut lines = vec![Vec::new()];
    let mut at = 0;
    while at < text.len() {
        if let Some((range, id)) = custom.iter().find(|(r, _)| r.start == at) {
            lines.last_mut().unwrap().push(*id);
            at = range.end.max(at + 1);
        } else if text[at..].starts_with('\n') {
            lines.push(Vec::new());
            at += 1;
        } else {
            return None;
        }
    }
    lines.iter().any(|l| !l.is_empty()).then_some(lines)
}

/// `CustomEmoji::CustomEmoji`: the size of one, by the larger of the lines
/// count and the longest line: one to three are drawn as stickers (112 px
/// scaled by 1, 0.7, 0.52), four and five at `SizeTag::Isolated`, six and
/// seven at `SizeTag::Large`, more at the text's size (`FrameSizeFromTag`:
/// the emoji size by 1.12).
fn custom_emoji_single(lines: &[Vec<i64>]) -> f32 {
    let s = scale::get();
    let dim = lines
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(1)
        .max(lines.len());
    let device = |v: f32| (v * s).round();
    let adjust = |size: f32| (size * 1.12).round();
    let px = match dim {
        1 => device(MAX_ANIMATED_EMOJI_SIZE),
        2 => (0.7 * device(MAX_ANIMATED_EMOJI_SIZE)).round(),
        3 => (0.52 * device(MAX_ANIMATED_EMOJI_SIZE)).round(),
        4 | 5 => adjust(device(LARGE_EMOJI) + 2. * device(LARGE_EMOJI_OUTLINE)),
        6 | 7 => adjust((24. * s).round()),
        _ => adjust(device(EMOJI_SIZE)),
    };
    px / s
}

/// `CustomEmoji::countCurrentSize`: the lines wrapped at `max_w`.
fn custom_emoji_size(lines: &[Vec<i64>], single: f32, max_w: f32) -> (f32, f32) {
    let per_row = ((max_w / single + 0.001).floor() as usize).max(1);
    let (mut w, mut h) = (0f32, 0.);
    for line in lines {
        let count = line.len();
        w = w.max(per_row.min(count) as f32 * single);
        h += count.div_ceil(per_row).max(1) as f32 * single;
    }
    (w, h)
}

/// `Ui::Text::IsolatedEmoji`: a text of one to three emoji and nothing else.
pub(super) fn isolated_emoji(item: &MessageItem) -> Option<Vec<Isolated>> {
    let text = item.text.as_str();
    if text.is_empty() || item.media_view.is_some() || item.service.is_some() {
        return None;
    }
    let custom: Vec<(std::ops::Range<usize>, i64)> = item
        .entities
        .iter()
        .filter_map(|e| match e.kind {
            crate::rich_text::Kind::CustomEmoji(id) => Some((e.range.clone(), id)),
            _ => None,
        })
        .collect();
    if item.entities.len() != custom.len() {
        return None;
    }
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        if out.len() == 3 {
            return None;
        }
        if let Some((range, id)) = custom.iter().find(|(r, _)| r.start == at) {
            out.push(Isolated::Custom(*id));
            at = range.end;
            continue;
        }
        let (emoji, len) = tdr_emoji::find(&text[at..])?;
        out.push(Isolated::Emoji(emoji));
        at += len;
    }
    (!out.is_empty()).then_some(out)
}

/// The album a message ends (`Data::Groups`): its photos and videos, this
/// one last; `None` for the album's other messages (the last one draws it).
pub(super) fn album_of(messages: &[MessageItem], i: usize) -> Option<Vec<&MessageItem>> {
    let item = &messages[i];
    // Photos and videos make a grid, files and music a column.
    let kind = |m: &MessageItem| match m.media_view.as_deref() {
        Some(v) if v.is_visual() => Some(true),
        Some(MediaView::Document { doc, .. })
            if matches!(doc.kind, DocKind::File | DocKind::Audio) =>
        {
            Some(false)
        }
        _ => None,
    };
    let Some((group, mine)) = item.grouped_id.zip(kind(item)) else {
        return Some(vec![item]);
    };
    let same = |m: &MessageItem| m.grouped_id == Some(group) && kind(m) == Some(mine);
    if messages.get(i + 1).is_some_and(same) {
        return None;
    }
    let mut start = i;
    while start > 0 && same(&messages[start - 1]) {
        start -= 1;
    }
    Some(messages[start..=i].iter().collect())
}

/// `lng_message_unsupported`.
pub(super) const UNSUPPORTED: &str = "This message is not supported by your version of Telegram. Please update to the latest version in Settings > Advanced, or install it from https://desktop.telegram.org";

impl MediaUi {
    /// Whose file the next pictures and documents are.
    pub(super) fn set_origin(&self, origin: Option<(PeerKey, i32)>) {
        self.origin.set(origin);
    }

    /// The bytes of a document on its way.
    pub(super) fn progress_of(&self, key: &str) -> Option<usize> {
        self.progress.get(key).copied()
    }
}

impl MainView {
    /// A media picture: drawn when decoded, asked for once.
    pub(super) fn media_picture(&self, loc: &FileLoc) -> Option<(Arc<RenderImage>, (u32, u32))> {
        let key = loc.key();
        if let Some(p) = self.media_ui.pictures.get(&key) {
            p.used.set(Instant::now());
            return Some((p.image.clone(), p.size));
        }
        if !self.media_ui.failed.contains(&key) && self.media_ui.asked.borrow_mut().insert(key) {
            crate::repaint::soon();
            self.media_ui
                .wanted
                .borrow_mut()
                .push((loc.clone(), self.media_ui.origin.get()));
        }
        None
    }

    /// Bytes of a file being downloaded now.
    fn media_progress(&self, loc: &FileLoc) -> Option<usize> {
        let key = loc.key();
        // A file on this computer is only read: no ring for that.
        let started = self.media_ui.progress.get(&key).copied();
        (self.media_ui.asked.borrow().contains(&key)
            || self.media_ui.docs_asked.borrow().contains(&key))
        .then(|| started.or_else(|| (!crate::downloads::known(&key)).then_some(0)))
        .flatten()
        .filter(|_| !self.media_ui.failed.contains(&key))
    }

    /// A picture or a document is coming: `loaded` bytes so far.
    /// A picture as the chat shows it (at most 1024 px), if it is there.
    pub(super) fn chat_picture(&self, key: &str) -> Option<(Arc<RenderImage>, (u32, u32))> {
        let p = self.media_ui.pictures.get(key)?;
        Some((p.image.clone(), p.size))
    }

    /// The file of a video the chat plays.
    pub(super) fn playing_file(&self, key: &str) -> Option<Arc<crate::stream::StreamFile>> {
        let streams = self.media_ui.streams.borrow();
        let file = streams.get(key).map(|(file, _)| file.clone());
        file.filter(|file| !file.failed())
    }

    pub(super) fn media_progress_came(&mut self, key: String, loaded: usize) {
        self.media_ui.progress.insert(key, loaded);
    }

    /// The picture of a round video being sent until its file plays.
    pub(super) fn set_upload_poster(&mut self, key: String, image: Arc<RenderImage>) {
        if let Some(old) = self.media_ui.posters.insert(key, image) {
            crate::video::replaced(old);
        }
    }

    /// A click area cancelling the upload of our message being sent
    /// (`_cancell` while `isSending`).
    fn upload_cancel(&self, doc: &DocRef) -> Option<AnyElement> {
        self.upload_cancel_of(&doc.file().key())
    }

    fn upload_cancel_of(&self, key: &str) -> Option<AnyElement> {
        if !self.media_ui.uploading.contains(key) {
            return None;
        }
        // A part of an album is a message of its own.
        let (peer, msg_id) = (self.media_ui.origin.get()).or(self.media_ui.item.get())?;
        let me = self.me.clone();
        Some(
            div()
                .id(gpui::SharedString::from(format!("upload-cancel-{msg_id}")))
                // Without a place an absolute child stands after the
                // circle in the flow, under it.
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded_full()
                .cursor_pointer()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| {
                    let _ = me.update(cx, |this, cx| {
                        this.cancel_upload(peer, msg_id);
                        cx.notify();
                    });
                })
                .into_any_element(),
        )
    }

    /// The local copy of a message with a file went away (sent or failed).
    pub(super) fn forget_upload(&mut self, item: &crate::bridge::MessageItem) {
        if let Some(view) = item.media_view.as_deref() {
            self.forget_upload_of(view);
        }
    }

    pub(super) fn forget_upload_of(&mut self, view: &MediaView) {
        if let Some(key) = crate::bridge::send_files::upload_key(view)
            && (self.media_ui.uploading.remove(&key)
                | self.media_ui.upload_files.remove(&key).is_some())
        {
            self.media_ui.progress.remove(&key);
            self.media_ui.videos_asked.borrow_mut().remove(&key);
            if let Some(image) = self.media_ui.posters.remove(&key) {
                crate::video::replaced(image);
            }
            self.media_ui.streams.borrow_mut().remove(&key);
            drop(self.media_ui.players.borrow_mut().remove(&key));
        }
    }

    /// A local copy with a file came into the chat: its upload's radial shows, and its
    /// picture, which we have.
    pub(super) fn upload_started(
        &mut self,
        view: &MediaView,
        picture: Option<(Arc<RenderImage>, (u32, u32))>,
    ) {
        use crate::bridge::send_files::{picture_key, upload_key};
        let Some(key) = upload_key(view) else {
            return;
        };
        let picture_key = picture_key(view).zip(picture).map(|(key, (image, size))| {
            let used = Cell::new(Instant::now());
            let picture = Picture { image, size, used };
            self.media_ui.pictures.insert(key.clone(), picture);
            key
        });
        self.media_ui.uploading.insert(key.clone());
        self.media_ui.upload_files.insert(key, (picture_key, 0));
        self.media_ui.blur_ours(view);
    }

    /// How many bytes an upload has in all.
    pub(super) fn upload_size_came(&mut self, key: &str, size: usize) {
        if let Some(file) = self.media_ui.upload_files.get_mut(key) {
            file.1 = size;
        }
    }

    /// The server's message shows the picture of its local copy: it isn't downloaded.
    pub(super) fn take_picture(&mut self, from: &MediaView, to_view: &MediaView) {
        use crate::bridge::send_files::picture_key;
        if let (Some(from), Some(to)) = (picture_key(from), picture_key(to_view))
            && !self.media_ui.pictures.contains_key(&to)
            && let Some(picture) = self.media_ui.pictures.remove(&from)
        {
            self.media_ui.pictures.insert(to, picture);
            self.media_ui.blur_ours(to_view);
        }
    }

    /// Whether a document is in the file cache (`Document::dataLoaded`); one
    /// the rules auto-download is asked for at once.
    pub(super) fn document_state(&self, doc: &DocRef) -> DocState {
        let loc = doc.file();
        let key = loc.key();
        if self.media_ui.docs.get(&key) == Some(&true) {
            return DocState::Loaded;
        }
        if self.media_ui.uploading.contains(&key) {
            // The size of a round video still encoding is a guess.
            let bytes = self.media_ui.progress.get(&key).copied().unwrap_or(0);
            let till = (doc.size.max(1) as usize * 99) / 100;
            return DocState::Loading(bytes.min(till));
        }
        if let Some(&bytes) = self.media_ui.progress.get(&key) {
            return DocState::Loading(bytes);
        }
        if self.media_ui.failed.contains(&key) {
            return DocState::Idle;
        }
        let source = self
            .media_ui
            .source
            .get()
            .unwrap_or(tdr_data::auto_download::Source::User);
        let kind = match doc.kind {
            DocKind::Sticker => tdr_data::auto_download::DocumentKind::Sticker,
            DocKind::Gif => tdr_data::auto_download::DocumentKind::Gif,
            DocKind::Voice => tdr_data::auto_download::DocumentKind::Voice,
            DocKind::Round => tdr_data::auto_download::DocumentKind::Round,
            DocKind::Audio => tdr_data::auto_download::DocumentKind::Music,
            DocKind::Video => tdr_data::auto_download::DocumentKind::Video,
            DocKind::File => tdr_data::auto_download::DocumentKind::File,
        };
        // GIFs that play by themselves (`ShouldAutoPlay`) are downloaded to
        // play; videos and round videos that do are streamed instead.
        let autoplay = tdr_data::auto_download::autoplay(source, kind, doc.size);
        let streamed = autoplay && matches!(doc.kind, DocKind::Video | DocKind::Round);
        let autoload = !streamed
            && (tdr_data::auto_download::document(source, kind, doc.size)
                || (autoplay && doc.kind == DocKind::Gif));
        if !self.media_ui.docs.contains_key(&key)
            && self.media_ui.docs_asked.borrow_mut().insert(key.clone())
        {
            crate::repaint::soon();
            self.media_ui.docs_wanted.borrow_mut().push((
                loc,
                self.media_ui.origin.get(),
                autoload,
            ));
        }
        if !self.media_ui.docs.contains_key(&key) && crate::downloads::known(&key) {
            // `filepath(true)`, `loadedInMediaCache`: here already, the
            // answer is on its way.
            DocState::Loaded
        } else if autoload && !self.media_ui.docs.contains_key(&key) {
            DocState::Loading(0)
        } else {
            DocState::Idle
        }
    }

    /// The same for a file in a list (`Overview::Layout::Document`: what the
    /// rules auto-download loads there too; the other kinds don't).
    pub(super) fn document_state_in(&self, doc: &DocRef, origin: (PeerKey, i32)) -> DocState {
        let loc = doc.file();
        let key = loc.key();
        if let Some(&bytes) = self.media_ui.progress.get(&key) {
            return DocState::Loading(bytes);
        }
        match self.media_ui.docs.get(&key) {
            Some(true) => return DocState::Loaded,
            Some(false) => return DocState::Idle,
            None => {}
        }
        use tdr_data::auto_download::{DocumentKind, Source, document};
        let source = match self.chat_item(origin.0).map(|c| c.kind) {
            Some(tdr_data::describe::PeerKind::Channel) => Source::Channel,
            Some(tdr_data::describe::PeerKind::Group) => Source::Group,
            _ => Source::User,
        };
        let autoload = doc.kind == DocKind::File && document(source, DocumentKind::File, doc.size);
        let loc_key = key.clone();
        if self.media_ui.docs_asked.borrow_mut().insert(key) {
            crate::repaint::soon();
            self.media_ui
                .docs_wanted
                .borrow_mut()
                .push((loc, Some(origin), autoload));
        }
        if crate::downloads::known(&loc_key) {
            DocState::Loaded
        } else if autoload {
            DocState::Loading(0)
        } else {
            DocState::Idle
        }
    }

    /// A video playing by itself (`ShouldAutoPlay`) shown `(w, h)` big: a GIF
    /// once its file is downloaded, a video or a round video while it
    /// downloads (`Media::Streaming`); `None` while it isn't playing (its
    /// thumbnail shows).
    fn video_frame(&self, doc: &DocRef, (w, h): (f32, f32)) -> Option<Playing> {
        let source = self
            .media_ui
            .source
            .get()
            .unwrap_or(tdr_data::auto_download::Source::User);
        let kind = match doc.kind {
            DocKind::Gif => tdr_data::auto_download::DocumentKind::Gif,
            DocKind::Round => tdr_data::auto_download::DocumentKind::Round,
            DocKind::Video => tdr_data::auto_download::DocumentKind::Video,
            _ => return None,
        };
        if !tdr_data::auto_download::autoplay(source, kind, doc.size) {
            return None;
        }
        let key = doc.file().key();
        if self.media_ui.uploading.contains(&key) {
            // Our round video or GIF being sent plays its own file (given to us,
            // never asked for).
            if doc.kind != DocKind::Round && !self.media_ui.streams.borrow().contains_key(&key) {
                return None;
            }
            let side = ((w.max(h) * scale::get()).ceil() as u32).max(2);
            return self.stream_frame(doc.file(), doc.size.max(0) as usize, side);
        }
        let loaded = self.document_state(doc) == DocState::Loaded;
        if doc.kind == DocKind::Gif && !loaded {
            return None;
        }
        // A failed stream is tried again only from the cache (downloaded with
        // a new file reference).
        if self.media_ui.videos_failed.borrow().contains(&key) {
            if !loaded {
                return None;
            }
            self.media_ui.videos_failed.borrow_mut().remove(&key);
        }
        let side = ((w.max(h) * scale::get()).ceil() as u32).max(2);
        self.stream_frame(doc.file(), doc.size.max(0) as usize, side)
    }

    /// A GIF of a profile's list playing in a `w` x `h` cell: while it downloads, a few
    /// of them at once, so that the pictures of the others aren't held up.
    pub(super) fn gif_cell(&self, doc: &DocRef, size: (f32, f32)) -> Option<AnyElement> {
        let file = (doc.file(), doc.size.max(0) as usize);
        self.gif_cell_of(doc, file, size, Corners::default())
    }

    /// The same with the GIF's small video, if it has one.
    pub(super) fn gif_preview_cell(&self, doc: &DocRef, size: (f32, f32)) -> Option<AnyElement> {
        self.gif_cell_of(doc, doc.preview_video(), size, Corners::default())
    }

    /// The panel's GIF on its way to the chat.
    pub(super) fn gif_flying(
        &self,
        doc: &DocRef,
        size: (f32, f32),
        corners: Corners<Pixels>,
    ) -> AnyElement {
        self.gif_cell_of(doc, doc.preview_video(), size, corners)
            .unwrap_or_else(|| {
                let stripped =
                    (doc.stripped.clone()).map(|b| (format!("stripped:doc:{}", doc.id), b));
                let thumb = doc.thumb().map(|t| doc.thumb_file(t));
                let bg = self.palette().window_bg_over;
                self.cover_canvas(thumb, stripped, bg, corners, false, None)
                    .into_any_element()
            })
    }

    pub(super) fn gif_cell_of(
        &self,
        doc: &DocRef,
        (file, bytes): (FileLoc, usize),
        size: (f32, f32),
        corners: Corners<Pixels>,
    ) -> Option<AnyElement> {
        let key = file.key();
        let playing = if self.media_ui.videos_failed.borrow().contains(&key) {
            self.video_frame(doc, size)?
        } else {
            let known = self.media_ui.streams.borrow().contains_key(&key);
            let (streams, asked) = (&self.media_ui.streams, &self.media_ui.videos_asked);
            let loading = |(f, _): &&(Arc<crate::stream::StreamFile>, Instant)| !f.is_complete();
            let coming = streams.borrow().values().filter(loading).count() + asked.borrow().len();
            if !known && !asked.borrow().contains_key(&key) && coming >= GIF_CELLS_LOADING {
                crate::repaint::after_ms(150);
                return None;
            }
            let side = ((size.0.max(size.1) * scale::get()).ceil() as u32).max(2);
            self.stream_frame(file, bytes, side)?
        };
        let (image, frame) = playing.frame?;
        Some(frame_canvas(image, frame, corners))
    }

    /// A video file playing (streamed while it downloads) at `side` device
    /// pixels: asked for on the first call, then its frame.
    fn stream_frame(&self, loc: FileLoc, size: usize, side: u32) -> Option<Playing> {
        let key = loc.key();
        let now = Instant::now();
        let mut streams = self.media_ui.streams.borrow_mut();
        let mut players = self.media_ui.players.borrow_mut();
        let Some((file, used)) = streams.get_mut(&key) else {
            let mut asked = self.media_ui.videos_asked.borrow_mut();
            if let std::collections::hash_map::Entry::Vacant(e) = asked.entry(key) {
                e.insert(side);
                crate::repaint::soon();
                self.media_ui.videos_wanted.borrow_mut().push((
                    loc,
                    self.media_ui.origin.get(),
                    size,
                ));
            }
            return None;
        };
        *used = now;
        if file.failed() {
            drop(players.remove(&key));
            streams.remove(&key);
            self.media_ui.videos_failed.borrow_mut().insert(key);
            return None;
        }
        let file = file.clone();
        let (player, used) = players
            .entry(key)
            .or_insert_with(|| (crate::video::Player::start(file.clone(), side), now));
        *used = now;
        if player.failed() {
            return None;
        }
        let left = player.left_ms();
        let frame = player.frame();
        let position = player.position_ms();
        Some(Playing {
            position,
            buffering: frame.is_none() || player.buffering(),
            frame,
            left,
            loading: (!file.is_complete()).then(|| file.loaded()),
        })
    }

    /// Our profile photo's video (`UserpicButton` plays it in Settings): its
    /// frame `side` logical pixels big, once asked for and loaded.
    pub(super) fn video_userpic_frame(&self, side: f32) -> Option<(Arc<RenderImage>, (u32, u32))> {
        if !self.media_ui.video_userpic_asked.replace(true) {
            let _ = self.commands.send(Command::LoadVideoUserpic);
        }
        let (loc, size) = self.media_ui.video_userpic.borrow().clone()?;
        self.media_ui.origin.set(None);
        let side = ((side * scale::get()).ceil() as u32).max(2);
        self.stream_frame(loc, size, side)?.frame
    }

    pub(super) fn video_userpic_came(&mut self, found: Option<(FileLoc, usize)>) {
        *self.media_ui.video_userpic.borrow_mut() = found;
    }

    /// A video's file came (maybe still downloading): it starts playing.
    pub(super) fn video_stream_came(&mut self, key: String, file: Arc<crate::stream::StreamFile>) {
        if self
            .media_ui
            .videos_asked
            .borrow_mut()
            .remove(&key)
            .is_none()
        {
            return;
        }
        self.media_ui
            .streams
            .borrow_mut()
            .insert(key, (file, Instant::now()));
    }

    /// A document's state came.
    pub(super) fn document_state_came(&mut self, key: String, loaded: bool) {
        self.media_ui.docs_asked.borrow_mut().remove(&key);
        self.media_ui.progress.remove(&key);
        self.media_ui.docs.insert(key, loaded);
    }

    /// A download the user asked for shows its radial at once.
    pub(super) fn document_loading(&mut self, key: String) {
        self.media_ui.failed.remove(&key);
        self.media_ui.progress.entry(key).or_insert(0);
    }

    /// Whether a document is downloaded (on the disk or in the cache).
    pub(super) fn document_loaded(&self, key: &str) -> bool {
        self.media_ui.docs.get(key) == Some(&true)
    }

    pub(super) fn loading_bytes(&self, key: &str) -> Option<usize> {
        self.media_ui.progress.get(key).copied()
    }

    /// The invisible button over a file, a photo or a part of them.
    fn media_click(&self, loc: FileLoc, name: String, act: MediaAct) -> Option<AnyElement> {
        let origin = self.media_ui.origin.get().filter(|(_, id)| *id > 0)?;
        if self.media_ui.uploading.contains(&loc.key()) {
            return None;
        }
        let me = self.me.clone();
        let id = format!("media-{act:?}-{}-{}", origin.1, loc.key());
        Some(
            div()
                .id(gpui::SharedString::from(id))
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .cursor_pointer()
                // The corner button lies over the one that opens the file: a
                // click there must not reach it too.
                .when(act == MediaAct::Download, |d| {
                    d.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                })
                .on_click(move |e, window, cx| {
                    // A drag over it selects messages.
                    if let gpui::ClickEvent::Mouse(m) = e
                        && (m.down.position - m.up.position).magnitude() > 4.
                    {
                        return;
                    }
                    let _ = me.update(cx, |this, cx| {
                        if !this.select.any() {
                            this.media_clicked(&loc, &name, origin, act, window, cx);
                        }
                    });
                })
                .into_any_element(),
        )
    }

    /// A picture came (or failed).
    pub(super) fn media_picture_came(
        &mut self,
        key: String,
        image: Option<(Arc<RenderImage>, (u32, u32))>,
    ) {
        self.media_ui.asked.borrow_mut().remove(&key);
        self.media_ui.progress.remove(&key);
        if image.is_none() {
            self.media_ui.docs_asked.borrow_mut().remove(&key);
        }
        match image {
            Some((image, size)) => {
                self.media_ui.pictures.insert(
                    key,
                    Picture {
                        image,
                        size,
                        used: Cell::new(Instant::now()),
                    },
                );
            }
            None => {
                self.media_ui.failed.insert(key);
            }
        }
    }

    /// Sends what was asked for during the last frame and drops what was not
    /// drawn for a while.
    pub(super) fn flush_media(&mut self, window: &mut Window) {
        for (loc, origin) in self.media_ui.wanted.borrow_mut().drain(..) {
            let _ = self.commands.send(Command::LoadMedia(loc, origin));
        }
        for (loc, origin, size) in self.media_ui.videos_wanted.borrow_mut().drain(..) {
            let _ = self
                .commands
                .send(Command::StreamVideo { loc, origin, size });
        }
        // Files of videos not painted for a while are let go (their downloads
        // stop).
        self.media_ui
            .streams
            .borrow_mut()
            .retain(|_, (_, used)| used.elapsed() <= STREAM_KEEP);
        // Videos not painted lately stop.
        let mut players = self.media_ui.players.borrow_mut();
        let stale: Vec<String> = players
            .iter()
            .filter(|(_, (_, used))| used.elapsed() > PLAYER_KEEP)
            .map(|(key, _)| key.clone())
            .collect();
        for key in stale {
            if let Some((player, _)) = players.remove(&key) {
                player.stop();
            }
        }
        drop(players);
        for (loc, origin, autoload) in self.media_ui.docs_wanted.borrow_mut().drain(..) {
            let _ = self.commands.send(Command::LoadDocument {
                loc,
                origin,
                autoload,
            });
        }
        if self.media_ui.blurred.borrow().len() > 300 {
            self.media_ui.blurred.borrow_mut().clear();
        }
        let stale: Vec<String> = self
            .media_ui
            .pictures
            .iter()
            .filter(|(_, p)| p.used.get().elapsed() > PICTURE_KEEP)
            // Ours can't be loaded again.
            .filter(|(k, _)| {
                !self
                    .media_ui
                    .upload_files
                    .values()
                    .any(|f| f.0.as_ref() == Some(*k))
            })
            .map(|(k, _)| k.clone())
            .collect();
        for key in stale {
            if let Some(p) = self.media_ui.pictures.remove(&key) {
                let _ = window.drop_image(p.image);
            }
            self.media_ui.blurred.borrow_mut().remove(&key);
        }
    }

    /// The animated version of an emoji (`EmojiPack::stickerForEmoji`),
    /// the set asked for once.
    pub(super) fn animated_emoji_doc(&self, emoji: u16) -> Option<i64> {
        if !self.media_ui.animated_asked.replace(true) {
            let _ = self.commands.send(Command::LoadAnimatedEmoji);
        }
        let text = tdr_emoji::get(emoji)?.text();
        let base = text.trim_end_matches('\u{fe0f}');
        self.media_ui
            .animated
            .iter()
            .find(|(e, _)| e.trim_end_matches('\u{fe0f}') == base)
            .map(|(_, d)| d.id)
    }

    /// The animated emoji came: their documents are custom emoji.
    pub(super) fn animated_emoji_came(
        &mut self,
        list: Vec<(String, tdr_data::emoji_sets::EmojiDocument)>,
    ) {
        for (_, doc) in &list {
            crate::custom_emoji::remember(doc);
        }
        self.media_ui.animated = list.into_iter().collect();
    }

    /// A blurred version of a small picture or of an inline thumbnail
    /// (`Images::Blur`), made once.
    fn blurred_picture(&self, key: &str, source: BlurSource) -> Option<Arc<RenderImage>> {
        if let Some(found) = self.media_ui.blurred.borrow().get(key) {
            return found.clone();
        }
        let made = match source {
            BlurSource::Inline(bytes) => tdr_data::media::expand_inline_bytes(bytes)
                .and_then(|jpeg| image::load_from_memory(&jpeg).ok())
                .map(|i| i.to_rgba8())
                .map(|small| blur_rgba(small, true)),
            BlurSource::Picture(image) => {
                let size = image.size(0);
                let (w, h) = (size.width.0 as u32, size.height.0 as u32);
                image
                    .as_bytes(0)
                    .and_then(|bytes| image::RgbaImage::from_raw(w, h, bytes.to_vec()))
                    .map(|bgra| blur_rgba(bgra, false))
            }
        };
        self.media_ui
            .blurred
            .borrow_mut()
            .insert(key.to_string(), made.clone());
        made
    }

    /// What a message shows as media (`Element::refreshMedia`): its media, an
    /// album (`group`: the album's items, this one last), or its text of only
    /// emoji drawn large.
    /// How an article's block shows its media.
    pub(super) fn article_plan(&self, views: &[MediaView], msg_id: i32) -> Option<Plan> {
        let [view] = views else {
            let parts = views.iter().cloned().map(Arc::new).collect();
            return Some(Plan::Album(parts, vec![msg_id; views.len()]));
        };
        Some(match view {
            MediaView::Photo { photo, spoiler } => Plan::Photo(if *spoiler {
                hidden_photo(photo)
            } else {
                photo.clone()
            }),
            MediaView::Document { doc, .. } => match doc.kind {
                DocKind::Video | DocKind::Gif => Plan::Video(doc.clone()),
                _ => Plan::File(doc.clone()),
            },
            _ => return None,
        })
    }

    pub(super) fn media_plan(&self, item: &MessageItem, group: &[&MessageItem]) -> Option<Plan> {
        // A bot's description is laid out like an article under its picture.
        if item.is_article() && !crate::bridge::about::is_about(item.id) {
            return None;
        }
        if group.len() > 1 {
            let (parts, ids): (Vec<Arc<MediaView>>, Vec<i32>) = group
                .iter()
                .filter_map(|m| m.media_view.clone().map(|v| (v, m.id)))
                .filter(|(v, _)| v.is_visual())
                .unzip();
            if parts.len() > 1 {
                return Some(Plan::Album(parts, ids));
            }
            let (docs, ids): (Vec<DocRef>, Vec<i32>) = group
                .iter()
                .filter_map(|m| match m.media_view.as_deref() {
                    Some(MediaView::Document { doc, .. }) => Some((doc.clone(), m.id)),
                    _ => None,
                })
                .unzip();
            if docs.len() > 1 {
                return Some(Plan::Files(docs, ids));
            }
        }
        if let Some(call) = &item.call {
            return Some(Plan::Call(call.clone()));
        }
        if let Some(lines) = only_custom_emoji(item) {
            let single = custom_emoji_single(&lines);
            return Some(Plan::CustomEmoji { lines, single });
        }
        if let Some(emoji) = isolated_emoji(item) {
            // One emoji with an animation: the animated sticker
            // (`Sticker::EmojiSize`); else the emoji drawn large.
            if let [Isolated::Emoji(e)] = emoji.as_slice()
                && let Some(id) = self.animated_emoji_doc(*e)
            {
                let side = MAX_ANIMATED_EMOJI_SIZE;
                return Some(Plan::Sticker {
                    id,
                    w: side,
                    h: side,
                    emoji: true,
                });
            }
            return Some(Plan::Large(emoji));
        }
        let view = item.media_view.as_deref()?;
        {
            let mut paid = self.media_ui.paid.borrow_mut();
            match view {
                MediaView::Paid { stars, locked, .. } => {
                    paid.insert(item.id, (*stars, *locked));
                }
                _ if !paid.is_empty() => {
                    paid.remove(&item.id);
                }
                _ => {}
            }
        }
        Some(match view {
            // Under a spoiler only the blurred preview shows (the particles
            // and the reveal are not here yet).
            MediaView::Photo { photo, spoiler } => Plan::Photo(if *spoiler {
                hidden_photo(photo)
            } else {
                photo.clone()
            }),
            MediaView::Document { doc, spoiler } => match doc.kind {
                DocKind::Video | DocKind::Gif => Plan::Video(if *spoiler {
                    hidden_video(doc)
                } else {
                    doc.clone()
                }),
                // `Document` with `_transcribedRound`: a round video whose
                // transcription shows is drawn like a voice message (a round
                // has no caption, so any text is the transcription).
                DocKind::Round if !item.text.is_empty() => Plan::File(doc.clone()),
                DocKind::Round => Plan::Round(doc.clone()),
                DocKind::Sticker => {
                    // `Sticker::Size`: its dimensions within 224 x 224.
                    let (w, h) = downscale(
                        (doc.w as f32, doc.h as f32),
                        MAX_STICKER_SIZE,
                        MAX_STICKER_SIZE,
                    );
                    Plan::Sticker {
                        id: doc.id,
                        w,
                        h,
                        emoji: false,
                    }
                }
                _ => Plan::File(doc.clone()),
            },
            MediaView::Poll(poll) => {
                let forwarded = item.forwarded.is_some() || item.original.is_some();
                Plan::Poll(self.poll_plan(poll, self.selected, item.id, item.out, forwarded))
            }
            MediaView::WebPage(page) => {
                let shown = item.entities.iter().filter_map(|e| match &e.kind {
                    crate::rich_text::Kind::Url(url)
                        if item.text.get(e.range.clone()) == Some(url.as_str()) =>
                    {
                        Some(url.as_str())
                    }
                    _ => None,
                });
                let hidden = page.kind != "telegram_botapp"
                    && crate::links::preview_hidden(&page.url, shown);
                Plan::WebPage(
                    Box::new(page.clone()),
                    hidden || crate::links::shown_asks(&page.url),
                )
            }
            MediaView::Geo(geo) => Plan::Geo(geo.clone()),
            MediaView::Contact(contact) => Plan::Contact(contact.clone()),
            MediaView::Dice { emoji, value } => Plan::Dice {
                emoji: emoji.clone(),
                value: *value,
                forwarded: item.forwarded.is_some(),
            },
            MediaView::Game {
                title,
                description,
                photo,
            } => Plan::Card {
                title: title.clone(),
                lines: vec![description.clone()],
                photo: photo.clone(),
                boxed: true,
                status: None,
            },
            MediaView::Invoice {
                title,
                description,
                amount,
                currency,
                receipt,
                test,
                paid_media,
                photo,
            } => {
                // `IsOrdinaryUnpaidCreditsInvoice` shows no status line;
                // others end with "AMOUNT INVOICE" / "RECEIPT" (TEST ...).
                let ordinary = currency == "XTR" && receipt.is_none() && !test && !paid_media;
                let status = (!ordinary).then(|| {
                    let label = match (receipt.is_some(), *test) {
                        (true, true) => "Test receipt",
                        (true, false) => "Receipt",
                        (false, true) => "Test invoice",
                        (false, false) => "Invoice",
                    };
                    (format_amount(*amount, currency), label.to_uppercase())
                });
                Plan::Card {
                    title: title.clone(),
                    lines: vec![description.clone()],
                    photo: photo.clone(),
                    boxed: false,
                    status,
                }
            }
            MediaView::Giveaway(_) | MediaView::Winners(_) => {
                Plan::Shown(super::cards::shown_of(item)?)
            }
            MediaView::Todo(todo) => Plan::Todo(Box::new(self.todo_plan(todo, item))),
            MediaView::Paid { items, .. } => match items.as_slice() {
                [] => return None,
                [MediaView::Photo { photo, spoiler }] => Plan::Photo(if *spoiler {
                    hidden_photo(photo)
                } else {
                    photo.clone()
                }),
                [MediaView::Document { doc, .. }] => Plan::Video(doc.clone()),
                items => Plan::Album(
                    items.iter().cloned().map(Arc::new).collect(),
                    vec![item.id; items.len()],
                ),
            },
            // Its picture takes its place once known (`bridge`).
            MediaView::Story { .. } => return None,
            // `lng_message_unsupported`: plain text in the bubble.
            MediaView::Unsupported => return None,
        })
    }

    /// `Document::countOptimalSize`: of a file, alone or one of several.
    fn file_max_width(
        &self,
        doc: &DocRef,
        (item, grouped): (&MessageItem, bool),
        info_skip: f32,
        window: &Window,
    ) -> f32 {
        let layout = file_layout(doc);
        let left = lg(layout.padding[0]) + lg(layout.thumb) + lg(layout.thumb_skip);
        let status = max_status_width(doc, window);
        // Beside the time, when nothing is under the file.
        let right = if layout.thumb > FILE.thumb {
            lg(layout.padding[2])
        } else if matches!(doc.kind, DocKind::Voice | DocKind::Round) {
            lg(MEDIA_UNREAD_SKIP) + lg(MEDIA_UNREAD_SIZE) + info_skip + lg(PAD[2])
        } else {
            info_skip + lg(PAD[2])
        };
        let mut w = lg(FILE_MIN_WIDTH).max(left + status + right);
        if matches!(doc.kind, DocKind::Voice | DocKind::Round) {
            w = w.max(
                WAVE_SAMPLES as f32 * (lg(WAVE_BAR) + lg(WAVE_SKIP))
                    + lg(layout.padding[0])
                    + lg(layout.padding[2])
                    + lg(layout.thumb)
                    + lg(layout.thumb_skip)
                    + transcribe_width(doc),
            );
        } else {
            let name = text_width(window, &file_name(doc), FONT, FontWeight::SEMIBOLD);
            w = w.max(left + name + lg(layout.padding[2]));
        }
        w = w.min(lg(super::MSG_MAX_WIDTH));
        // The time beside "OPEN WITH" at the bubble's bottom.
        if layout.thumb > FILE.thumb && (grouped || item.text.is_empty()) {
            let info = info_skip - lg(super::MSG_DATE_SPACE) + lg(super::MSG_DATE_DELTA_X);
            let link = file_link_width(window);
            let right = lg(layout.thumb_skip) + info + lg(layout.padding[2]);
            w = w.max(left + link + right);
        }
        w
    }

    /// The bubble width the media wants (`maxWidth`), its paddings included.
    ///
    /// `info_skip` is the time's skip block (`skipBlockWidth`).
    pub(super) fn media_max_width(
        &self,
        plan: &Plan,
        item: &MessageItem,
        info_skip: f32,
        window: &Window,
    ) -> f32 {
        let pads = lg(PAD[0]) + lg(PAD[2]);
        match plan {
            Plan::Photo(photo) => {
                let (w, h) = photo_desired(photo.dimensions());
                w.max(lg(PHOTO_BUBBLE_MIN_WIDTH))
                    .max(h.min(lg(MAX_MEDIA_SIZE)))
                    .min(lg(MAX_MEDIA_SIZE))
                    .max(lg(PHOTO_BUBBLE_MIN_WIDTH))
            }
            Plan::Video(doc) => {
                let (w, _) = video_size(doc);
                w.max(lg(PHOTO_BUBBLE_MIN_WIDTH))
            }
            Plan::Album(parts, _) => album_width(parts),
            Plan::Round(_)
            | Plan::Sticker { .. }
            | Plan::Dice { .. }
            | Plan::Large(_)
            | Plan::CustomEmoji { .. } => 0.,
            Plan::Files(docs, _) => docs
                .iter()
                .map(|d| self.file_max_width(d, (item, true), info_skip, window))
                .fold(0., f32::max),
            Plan::File(doc) => self.file_max_width(doc, (item, false), info_skip, window),
            Plan::Poll(poll) => poll.width(window).max(lg(FILE_MIN_WIDTH)),
            Plan::Shown(card) => card.width(),
            Plan::Todo(todo) => todo.width(window),
            Plan::WebPage(page, _) if page.gift.is_some() => {
                let text = |t: &str| text_width(window, t, FONT, FontWeight::SEMIBOLD);
                let w = text(&page.site_name)
                    .max(text(&page.title))
                    .max(lg(super::gift_card::PREVIEW));
                (pads + lg(PAGE_PADDING[0]) + lg(PAGE_PADDING[2]) + w).min(lg(super::MSG_MAX_WIDTH))
            }
            Plan::WebPage(page, _) => {
                let texts = [
                    (&page.site_name, FontWeight::SEMIBOLD),
                    (&page.title, FontWeight::SEMIBOLD),
                    (&page.description, FontWeight::NORMAL),
                ];
                let mut w = 0f32;
                for (t, weight) in texts {
                    w = w.max(text_width(window, t, FONT, weight));
                }
                let photo = if !page.large_media && page.photo.is_some() {
                    lg(PAGE_PHOTO_DELTA) + 3. * scale::font(FONT).height
                } else {
                    0.
                };
                let media = if page.large_media {
                    page.photo
                        .as_ref()
                        .map_or(0., |p| photo_desired(p.dimensions()).0)
                } else {
                    0.
                };
                (pads + lg(PAGE_PADDING[0]) + lg(PAGE_PADDING[2]) + w + photo)
                    .max(media + pads)
                    .min(lg(super::MSG_MAX_WIDTH))
            }
            Plan::Geo(geo) => {
                let mut w = lg(LOCATION_SIZE.0);
                for t in [&geo.title, &geo.address] {
                    w = w.max(pads + text_width(window, t, FONT, FontWeight::SEMIBOLD));
                }
                w.min(lg(MAX_MEDIA_SIZE))
            }
            // `Call::countOptimalSize`.
            Plan::Call(call) => {
                let title = text_width(window, &call.title, FONT, FontWeight::SEMIBOLD);
                let status = crate::icons::icon_width(Icon::CallArrowIn, window)
                    + lg(CALL_STATUS_SKIP)
                    + text_width(window, &call.status, FONT, FontWeight::NORMAL);
                let icon_skip = lg(CALL_ICON_SKIP)
                    + crate::icons::icon_width(call_icon(call), window)
                    + lg(CALL_ICON_POSITION.0);
                lg(CALL_WIDTH).max(lg(CALL_LEFT) + title.max(status) + icon_skip)
            }
            Plan::Contact(contact) => {
                let name = format!("{} {}", contact.first_name, contact.last_name);
                let lines = text_width(window, name.trim(), FONT, FontWeight::SEMIBOLD)
                    .max(text_width(window, &contact.phone, FONT, FontWeight::NORMAL));
                (pads + lg(PAGE_PADDING[0]) * 2. + lg(CONTACT_PHOTO) + lines + lg(PAGE_PADDING[2]))
                    .max(lg(MSG_MIN_WIDTH))
                    .min(lg(super::MSG_MAX_WIDTH))
            }
            Plan::Card {
                title,
                lines,
                boxed,
                photo,
                status,
            } => {
                let mut w = text_width(window, title, FONT, FontWeight::SEMIBOLD);
                for l in lines {
                    w = w.max(text_width(window, l, FONT, FontWeight::NORMAL));
                }
                let _ = item;
                if !*boxed {
                    match (photo, status) {
                        // The time may stand beside the picture.
                        (Some(photo), _) => {
                            let photo = Plan::Photo(photo.clone());
                            let full = self.bubbleless_size(&photo, lg(MAX_MEDIA_SIZE));
                            w = w.max(full.0 + info_skip);
                        }
                        (None, Some(status)) => w = w.max(status_width(status, window)),
                        _ => {}
                    }
                }
                let inside = if *boxed {
                    lg(PAGE_PADDING[0]) + lg(PAGE_PADDING[2])
                } else {
                    0.
                };
                (pads + inside + w)
                    .max(lg(MSG_MIN_WIDTH))
                    .min(lg(super::MSG_MAX_WIDTH))
            }
        }
    }

    /// The text wraps so that the bubble is no wider than this media
    /// (`WebPage::allowsNarrowBubble`).
    pub(super) fn narrows_text(plan: &Plan) -> bool {
        matches!(plan, Plan::WebPage(page, _) if page.gift.is_some())
    }

    /// The bubble's width for media that sets it (`enforceBubbleWidth`:
    /// photos, videos and GIFs, albums) with `avail` room, a caption
    /// `caption` wide with its padding (`textualMaxWidth`) and
    /// `minWidthForMedia`: their `countOptimalSize`, then `countCurrentSize`
    /// at that or less. `None` for other media.
    pub(super) fn media_bubble_width(
        &self,
        plan: &Plan,
        avail: f32,
        caption: f32,
        min_for_media: f32,
    ) -> Option<f32> {
        let max_media = lg(MAX_MEDIA_SIZE);
        let msg_max = lg(super::MSG_MAX_WIDTH);
        let bubble_min = lg(PHOTO_BUBBLE_MIN_WIDTH);
        let caption = caption.min(msg_max);
        Some(match plan {
            Plan::Photo(photo) => {
                let desired = photo_desired(photo.dimensions());
                let optimal = desired
                    .0
                    .max(min_for_media.clamp(bubble_min, max_media))
                    .max(desired.1)
                    .max(caption)
                    .min(msg_max);
                let new_w = avail.min(optimal);
                let thumb_max = new_w.min(max_media);
                let min_w = min_for_media.clamp(thumb_max.min(bubble_min), thumb_max);
                let (pw, _) = photo_media_size(desired, new_w, optimal);
                pw.max(min_w).max(caption).min(thumb_max)
            }
            Plan::Video(doc) => {
                let max_size = if doc.kind == DocKind::Gif {
                    lg(MAX_GIF_SIZE)
                } else {
                    max_media
                };
                let dims = video_dims(doc);
                let thumb_opt = msg_max.min(max_size);
                let (sw, _) = downscale(dims, thumb_opt, max_size);
                let optimal = sw
                    .max(min_for_media.clamp(bubble_min, max_media))
                    .min(thumb_opt)
                    .max(caption);
                let new_w = avail.min(optimal);
                let thumb = new_w.min(max_size);
                let (sw, _) = downscale(dims, thumb, max_size);
                sw.max(min_for_media)
                    .clamp(lg(MIN_PHOTO_SIZE).min(thumb), thumb)
                    .max(caption)
                    .min(thumb)
            }
            Plan::Album(parts, _) => avail.min(album_width(parts)),
            _ => return None,
        })
    }

    /// Whether files at the bubble's bottom leave a line for the time under them:
    /// an album whose time stands with the views, a signature or "edited"
    /// (`GroupedMedia`), a file whose status would run into the time
    /// (`Document::countCurrentSize`).
    pub(super) fn file_info_line(
        &self,
        plan: &Plan,
        w: f32,
        (info_w, long_info): (f32, bool),
        window: &Window,
    ) -> bool {
        match plan {
            Plan::Files(..) => long_info,
            // Under the button.
            Plan::Shown(_) => true,
            Plan::File(doc) => {
                let layout = file_layout(doc);
                let needed = if layout.thumb > FILE.thumb {
                    lg(layout.thumb) + lg(layout.thumb_skip) + file_link_width(window)
                } else {
                    let status = text_width(window, &file_status(doc), FONT, FontWeight::NORMAL);
                    lg(FILE.thumb) + lg(MEDIA_UNREAD_SKIP) + status
                };
                let around = lg(layout.padding[0]) + lg(layout.thumb_skip) + lg(layout.padding[2]);
                w < needed + around + info_w
            }
            _ => false,
        }
    }

    /// The media's height at bubble width `w` (`countCurrentSize`); `top` and
    /// `bottom` say whether it touches the bubble's edges
    /// (`isBubbleTop` / `isBubbleBottom`).
    pub(super) fn media_height(
        &self,
        plan: &Plan,
        w: f32,
        (top, bottom): (bool, bool),
        caption_w: f32,
        window: &Window,
    ) -> f32 {
        let line_h = scale::font(FONT).height;
        let pads = lg(PAD[0]) + lg(PAD[2]);
        match plan {
            Plan::Photo(photo) => photo_height(
                photo.dimensions(),
                w,
                self.media_ui.avail.get().max(w),
                caption_w,
            ),
            Plan::Video(doc) => {
                let (vw, vh) = video_size(doc);
                let (_, h) = media_size((vw, vh), w);
                adjust_for_less_crop((vw, vh), (w, h.max(lg(MIN_PHOTO_SIZE))))
            }
            Plan::Album(parts, _) => album_layout(parts, w).1,
            Plan::Round(_)
            | Plan::Sticker { .. }
            | Plan::Dice { .. }
            | Plan::Large(_)
            | Plan::CustomEmoji { .. } => 0.,
            Plan::File(doc) => {
                let layout = file_layout(doc);
                let mut h = lg(layout.padding[1]) + lg(layout.thumb) + lg(layout.padding[3]);
                if !top {
                    h -= lg(FILE_TOP_MINUS);
                }
                h
            }
            // `GroupedMedia::groupedPadding` around the grouped parts.
            Plan::Files(docs, _) => {
                let parts: f32 = docs
                    .iter()
                    .map(|d| {
                        let l = grouped_layout(d);
                        lg(l.padding[1]) + lg(l.thumb) + lg(l.padding[3])
                    })
                    .sum();
                let top_pad = lg(FILE.padding[1])
                    - lg(FILE_GROUPED.padding[1])
                    - if top { 0. } else { lg(FILE_TOP_MINUS) };
                let bottom_pad = lg(FILE.padding[3]) - lg(FILE_GROUPED.padding[3]);
                top_pad + parts + bottom_pad
            }
            Plan::Poll(poll) => poll.height(w, window),
            Plan::Shown(card) => card.height(w, window),
            Plan::Todo(todo) => todo.height(w, top, window),
            Plan::WebPage(page, _) => self.webpage_layout(page, w, (top, bottom), window).height,
            Plan::Geo(geo) => {
                let (mw, mh) = (lg(LOCATION_SIZE.0), lg(LOCATION_SIZE.1));
                let map_h = (mh * w.min(lg(MAX_MEDIA_SIZE)) / mw).max(lg(MIN_PHOTO_SIZE));
                let mut h = map_h;
                if !geo.title.is_empty() || !geo.address.is_empty() {
                    h += lg(MEDIA_IN_BUBBLE_SKIP);
                    if !geo.title.is_empty() {
                        h += line_h;
                    }
                    if !geo.address.is_empty() {
                        h += line_h;
                    }
                    if bottom {
                        h += lg(PAD[3]);
                    }
                }
                h
            }
            Plan::Call(_) => lg(CALL_HEIGHT) - if top { 0. } else { lg(FILE_TOP_MINUS) },
            Plan::Contact(contact) => {
                let box_h = lg(PAGE_PADDING[1])
                    + lg(CONTACT_PHOTO)
                    + lg(PAGE_PADDING[3])
                    + if contact.user_id != 0 {
                        lg(PAGE_BUTTON_HEIGHT)
                    } else {
                        0.
                    };
                page_box_padding((top, bottom)).1 + box_h + page_box_padding((top, bottom)).3
            }
            Plan::Card {
                title,
                lines,
                photo,
                boxed,
                status,
            } => {
                let (inner, mut h) = if *boxed {
                    (
                        w - pads - lg(PAGE_PADDING[0]) - lg(PAGE_PADDING[2]),
                        lg(PAGE_PADDING[1]) + line_h + lg(PAGE_PADDING[3]),
                    )
                } else {
                    let titles = wrap(window, title, FONT, FontWeight::SEMIBOLD, w - pads, 2);
                    (w - pads, line_h * titles.len().max(1) as f32)
                };
                let mut last_w = None;
                for l in lines {
                    let max = if *boxed { 6 } else { 4096 };
                    let wrapped = wrap(window, l, FONT, FontWeight::NORMAL, inner, max);
                    last_w = wrapped
                        .last()
                        .map(|t| text_width(window, t, FONT, FontWeight::NORMAL));
                    h += wrapped.len() as f32 * line_h;
                }
                if !*boxed {
                    if let Some(photo) = photo {
                        let (pw, ph) = self.bubbleless_size(&Plan::Photo(photo.clone()), inner);
                        h += lg(MEDIA_IN_BUBBLE_SKIP) + ph;
                        last_w = Some(pw);
                    } else if let Some(status) = status {
                        // `mediaInBubbleSkip` above it.
                        h += lg(MEDIA_IN_BUBBLE_SKIP) + line_h;
                        last_w = Some(status_width(status, window));
                    }
                }
                // `assignBottomInfoSkipBlock`: the time on the text's last
                // line when it fits there, or beside the picture.
                if !*boxed
                    && bottom
                    && last_w.is_some_and(|w| w + self.media_ui.skip_w.get() <= inner)
                {
                    h -= scale::font(DATE_FONT).height;
                }
                if let Some(p) = photo.as_ref().filter(|_| *boxed) {
                    h += lg(MEDIA_IN_BUBBLE_SKIP) + photo_height(p.dimensions(), inner, inner, 0.);
                }
                page_box_padding((top, bottom)).1 + h + page_box_padding((top, bottom)).3
            }
        }
    }

    /// The size of media drawn without a bubble (`UnwrappedMedia`, a photo or
    /// a video alone).
    pub(super) fn bubbleless_size(&self, plan: &Plan, max_w: f32) -> (f32, f32) {
        match plan {
            Plan::Photo(photo) => {
                let (dw, dh) = photo_desired(photo.dimensions());
                let (w, h) =
                    photo_media_size((dw, dh), max_w.min(lg(MAX_MEDIA_SIZE)), lg(MAX_MEDIA_SIZE));
                (w.max(lg(MIN_PHOTO_SIZE)), h.max(lg(MIN_PHOTO_SIZE)))
            }
            Plan::Video(doc) => {
                let (w, h) = media_size(video_size(doc), max_w);
                (w.max(lg(MIN_PHOTO_SIZE)), h.max(lg(MIN_PHOTO_SIZE)))
            }
            Plan::Album(parts, _) => {
                let w = max_w.min(lg(MAX_MEDIA_SIZE));
                (w, album_layout(parts, w).1)
            }
            Plan::Geo(_) => {
                let w = lg(LOCATION_SIZE.0).min(max_w);
                (w, lg(LOCATION_SIZE.1) * w / lg(LOCATION_SIZE.0))
            }
            Plan::Round(_) => {
                let s = lg(MAX_VIDEO_MESSAGE_SIZE).min(max_w);
                (s, s)
            }
            Plan::Sticker { w, h, .. } => (lg(*w), lg(*h)),
            Plan::Dice { .. } => (lg(super::cards::DICE), lg(super::cards::DICE)),
            Plan::CustomEmoji { lines, single } => custom_emoji_size(lines, *single, max_w),
            Plan::Large(items) => {
                let single = lg(LARGE_EMOJI) + 2. * lg(LARGE_EMOJI_OUTLINE);
                let skip = lg(LARGE_EMOJI_SKIP) - 2. * lg(LARGE_EMOJI_OUTLINE);
                let n = items.len() as f32;
                (n * single + (n - 1.) * skip, single)
            }
            _ => (max_w, 0.),
        }
    }

    /// The media drawn `w` x `h` (`draw`), its corners rounded by `corners`
    /// (where it touches the bubble's).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_media(
        &self,
        plan: &Plan,
        key: (PeerKey, i32),
        (w, h): (f32, f32),
        corners: Corners<Pixels>,
        (out, top, bottom): (bool, bool, bool),
        window: &Window,
    ) -> AnyElement {
        let media = self.render_plan(plan, key, (w, h), corners, (out, top, bottom), window);
        let paid = (self.media_ui.paid.borrow().get(&key.1).copied())
            .filter(|_| matches!(plan, Plan::Photo(_) | Plan::Video(_) | Plan::Album(..)));
        let media = match paid {
            Some((stars, locked)) => self.paid_over(stars, locked, key.1, media, (w, h), window),
            None => media,
        };
        self.hide_flying_media(key, corners, media)
    }

    /// A photo in a circle.
    pub(super) fn round_photo(&self, photo: &PhotoRef, side: f32, window: &Window) -> AnyElement {
        let corners = Corners::all(gpui::px(side / 2.));
        div()
            .size(gpui::px(side))
            .child(self.render_photo(photo, (side, side), corners, window))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_plan(
        &self,
        plan: &Plan,
        key: (PeerKey, i32),
        (w, h): (f32, f32),
        corners: Corners<Pixels>,
        (out, top, bottom): (bool, bool, bool),
        window: &Window,
    ) -> AnyElement {
        use tdr_data::auto_download::Source;
        self.media_ui.origin.set(Some(key));
        self.media_ui
            .source
            .set(Some(match self.chat_item(key.0).map(|c| c.kind) {
                Some(tdr_data::describe::PeerKind::Channel) => Source::Channel,
                Some(tdr_data::describe::PeerKind::Group) => Source::Group,
                _ => Source::User,
            }));
        match plan {
            Plan::Photo(photo) => self.render_photo(photo, (w, h), corners, window),
            Plan::Video(doc) => self.render_video(doc, (w, h), corners, false, window),
            Plan::Album(parts, ids) => {
                self.render_album(parts, (key.0, ids), (w, h), corners, window)
            }
            Plan::Round(doc) => self.render_round(doc, w, window),
            Plan::Sticker { id, emoji, .. } => self.render_sticker(*id, *emoji, key, (w, h)),
            Plan::Large(items) => self.render_large_emoji(items, (w, h), out),
            Plan::CustomEmoji { lines, single } => {
                self.render_custom_emoji(lines, *single, (w, h), out)
            }
            Plan::File(doc) => self.render_file(doc, (w, h), (out, top, false), window),
            Plan::Files(docs, ids) => {
                self.render_files(docs, (key.0, ids), (w, h), (out, top), window)
            }
            Plan::Poll(poll) => self.render_poll(poll, key, (w, h), out, corners, window),
            Plan::Dice {
                emoji,
                value,
                forwarded,
            } => self.render_dice(emoji, *value, *forwarded, key.1, w),
            Plan::Shown(card) => self.render_shown_card(card, key, (w, h), out, window),
            Plan::Todo(todo) => self.render_todo(todo, key, (w, h), (out, top), window),
            Plan::WebPage(page, hidden) => {
                let edges = (out, top, bottom);
                self.render_webpage(key.1, (page, *hidden), (w, h), edges, window)
            }
            Plan::Geo(geo) => self.render_geo(geo, (w, h), corners, (top, bottom), window),
            Plan::Contact(contact) => {
                self.render_contact(contact, (w, h), (out, top, bottom), window)
            }
            Plan::Call(call) => self.render_call(call, (w, h), (out, top), window),
            Plan::Card {
                title,
                lines,
                photo,
                boxed,
                status,
            } => self.render_card(
                key,
                (title, lines, status.as_ref()),
                photo.as_ref(),
                *boxed,
                (w, h),
                (out, top, bottom),
                window,
            ),
        }
    }

    /// A picture of `loc` cropped into the element (`Images::Prepare` with
    /// `PrepareWithBlurredBackground`): the inline thumbnail blurred until it
    /// loads; when too much would be cut, fitted over its blurred self.
    pub(super) fn picture_canvas(
        &self,
        loc: Option<FileLoc>,
        stripped: Option<(String, Vec<u8>)>,
        fill: Color,
        corners: Corners<Pixels>,
        small_blur: bool,
    ) -> AnyElement {
        let picture = loc.as_ref().and_then(|l| self.media_picture(l));
        let blurred = match (&picture, &stripped) {
            (Some((image, (w, h))), _) if small_blur && *w < 240 && *h < 240 => {
                self.blurred_picture(&loc.as_ref().unwrap().key(), BlurSource::Picture(image))
            }
            (_, Some((key, bytes))) => self.blurred_picture(key, BlurSource::Inline(bytes)),
            _ => None,
        };
        let sharp = picture.filter(|(_, (w, h))| !(small_blur && *w < 240 && *h < 240));
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                // `DecideFrameResize` (3/4): cropped at the top and the
                // bottom while 3/4 of it stays, else fitted over its blur.
                let cover = sharp.as_ref().is_some_and(|(_, (iw, ih))| {
                    frame_resize_expands((w, h), (*iw as f32, *ih as f32), (3., 4.))
                        || blurred.is_none()
                });
                // Under a picture that covers it all nothing is painted: its
                // antialiased edge would show what is under it as a line.
                if !cover {
                    match &blurred {
                        Some(blur) => {
                            let size = blur.size(0);
                            let (bw, bh) = (size.width.0 as f32, size.height.0 as f32);
                            paint_cover(window, bounds, corners, blur.clone(), (bw, bh));
                            // `FillBlurredBackground` darkens it.
                            if sharp.is_some() {
                                let shade = gpui::hsla(0., 0., 0., 48. / 255.);
                                window.paint_quad(gpui::fill(bounds, shade).corner_radii(corners));
                            }
                        }
                        None => {
                            window.paint_quad(gpui::fill(bounds, c(fill)).corner_radii(corners));
                        }
                    }
                }
                if let Some((image, (iw, ih))) = &sharp {
                    let (iw, ih) = (*iw as f32, *ih as f32);
                    if cover {
                        paint_cover(window, bounds, corners, image.clone(), (iw, ih));
                    } else {
                        let fit = (w / iw).min(h / ih);
                        let (fw, fh) = (iw * fit, ih * fit);
                        let inner = Bounds::new(
                            point(
                                bounds.origin.x + gpui::px((w - fw) / 2.),
                                bounds.origin.y + gpui::px((h - fh) / 2.),
                            ),
                            gpui::size(gpui::px(fw), gpui::px(fh)),
                        );
                        // Filling it all but a fraction of a pixel, it takes the
                        // rounding (else its square corners would show).
                        let fitted = if fw >= w - 1. && fh >= h - 1. {
                            corners
                        } else {
                            Corners::default()
                        };
                        paint_cover(window, inner, fitted, image.clone(), (iw, ih));
                    }
                }
            },
        )
        .size_full()
        .into_any_element()
    }

    /// A list's thumbnail (`CropMediaFrame`, `Image::pix` of an exact size):
    /// it always fills the element, cropped at the middle; the inline one
    /// blurred until it loads. `blur`: blurred for good. `overlay` darkens it
    /// in the very same pixels.
    pub(super) fn cover_canvas(
        &self,
        loc: Option<FileLoc>,
        stripped: Option<(String, Vec<u8>)>,
        fill: Color,
        corners: Corners<Pixels>,
        blur: bool,
        overlay: Option<Color>,
    ) -> AnyElement {
        let picture = loc.as_ref().and_then(|l| self.media_picture(l));
        let blurred = match (&picture, &stripped, &loc) {
            (Some((image, _)), _, Some(loc)) if blur => {
                self.blurred_picture(&loc.key(), BlurSource::Picture(image))
            }
            (None, Some((key, bytes)), _) => self.blurred_picture(key, BlurSource::Inline(bytes)),
            _ => None,
        };
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                // Whole device pixels: an image is moved to them, a filled
                // shape is not, and a line would show between the two.
                let k = window.scale_factor();
                let snap = |v: Pixels| gpui::px((f32::from(v) * k).round() / k);
                let bounds = Bounds::from_corners(
                    point(snap(bounds.left()), snap(bounds.top())),
                    point(snap(bounds.right()), snap(bounds.bottom())),
                );
                if let Some(image) = &blurred {
                    let size = image.size(0);
                    let size = (size.width.0 as f32, size.height.0 as f32);
                    paint_cover(window, bounds, corners, image.clone(), size);
                } else if let Some((image, (w, h))) = &picture {
                    let size = (*w as f32, *h as f32);
                    paint_cover(window, bounds, corners, image.clone(), size);
                } else {
                    window.paint_quad(gpui::fill(bounds, c(fill)).corner_radii(corners));
                }
                if let Some(color) = overlay {
                    window.paint_quad(gpui::fill(bounds, c(color)).corner_radii(corners));
                }
            },
        )
        .size_full()
        .into_any_element()
    }

    fn render_photo(
        &self,
        photo: &PhotoRef,
        (w, h): (f32, f32),
        corners: Corners<Pixels>,
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let large = photo.large().filter(|s| !s.kind.is_empty());
        // `AutoDownload::Should`: its large size within the limit.
        let source = self
            .media_ui
            .source
            .get()
            .unwrap_or(tdr_data::auto_download::Source::User);
        let auto = large.is_some_and(|s| tdr_data::auto_download::photo(source, i64::from(s.size)));
        let uploading = (photo.large())
            .map(|s| {
                let mut size = s.clone();
                // (A hidden one has no name of its size.)
                if size.kind.is_empty() {
                    size.kind = "y".into();
                }
                photo.file(&size).key()
            })
            .filter(|k| self.media_ui.uploading.contains(k));
        let loc = large.filter(|_| auto).map(|s| photo.file(s));
        let stripped = photo
            .stripped
            .clone()
            .map(|b| (format!("stripped:photo:{}", photo.id), b));
        let picture = self.picture_canvas(loc.clone(), stripped, p.msg_file_in_bg, corners, false);
        // `Photo::draw`: the radial with its cancel cross while it loads, a
        // download button when it is not loaded by itself.
        let overlay = match (&loc, large) {
            _ if uploading.is_some() => {
                let key = uploading.as_deref().unwrap_or_default();
                let ready = self.media_ui.progress.get(key).copied().unwrap_or(0);
                let total = self.media_ui.upload_files.get(key).map_or(0, |f| f.1);
                Some(loading_overlay((w, h), ready, total, p, window))
            }
            (Some(loc), Some(size)) => self
                .media_progress(loc)
                .map(|bytes| loading_overlay((w, h), bytes, size.size.max(0) as usize, p, window)),
            (None, Some(_)) => Some(download_overlay((w, h), p, window)),
            _ => None,
        };
        let click =
            large.and_then(|s| self.media_click(photo.file(s), "photo.jpg".into(), MediaAct::Open));
        div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .child(picture)
            .children(overlay)
            .children(click)
            .children(uploading.and_then(|key| self.upload_cancel_of(&key)))
            .into_any_element()
    }

    fn render_video(
        &self,
        doc: &DocRef,
        (w, h): (f32, f32),
        corners: Corners<Pixels>,
        small: bool,
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let hidden = is_hidden(doc);
        let loc = doc.thumb().map(|t| doc.thumb_file(t));
        let stripped = doc
            .stripped
            .clone()
            .map(|b| (format!("stripped:doc:{}", doc.id), b));
        let gif = doc.kind == DocKind::Gif;
        let size = doc.size.max(0) as usize;
        // Playing by itself: its frame instead of the thumbnail, the time
        // left instead of the duration, no play button (`Gif::draw` with an
        // active autoplay); while it streams, how much came instead of the
        // size, and the radial while it waits for the download.
        let playing = if small || hidden {
            None
        } else {
            self.video_frame(doc, (w, h))
        };
        // The status in the top left corner (`Gif::draw`): the duration and
        // the size, "GIF" for animations.
        // Without "Show file size and download progress" as tdesktop: a
        // video only has its time, a GIF its size and progress in the corner.
        let sizes = crate::app_settings::show_download_sizes();
        // Ours being sent: how much went, and the radial with its cross in the middle.
        let uploading = match self.document_state(doc) {
            DocState::Loading(bytes) if self.media_ui.uploading.contains(&doc.file().key()) => {
                Some(bytes)
            }
            _ => None,
        };
        let status = if let Some(bytes) = uploading {
            format_download(bytes, size)
        } else if gif && sizes {
            "GIF".to_string()
        } else if gif {
            match self.document_state(doc) {
                _ if playing.as_ref().is_some_and(|p| p.frame.is_some()) => "GIF".into(),
                DocState::Loading(bytes) => format_download(bytes, size),
                DocState::Loaded => "GIF".into(),
                _ => format!("GIF, {}", format_size(doc.size)),
            }
        } else {
            let time = match &playing {
                Some(Playing {
                    frame: Some(_),
                    left: Some(left),
                    ..
                }) => format_duration((*left / 1000) as i64),
                _ => format_duration(doc.duration.floor() as i64),
            };
            match &playing {
                Some(Playing {
                    loading: Some(loaded),
                    ..
                }) if sizes => format!("{time}, {}", format_download(*loaded, size)),
                Some(_) => time,
                None if !sizes => time,
                None => format!("{time}, {}", format_size(doc.size)),
            }
        };
        let thumb = lg(FILE.thumb);
        let picture = match playing.as_ref().and_then(|p| p.frame.as_ref()) {
            Some((image, frame_size)) => frame_canvas(image.clone(), *frame_size, corners),
            None => self.picture_canvas(loc, stripped, p.msg_service_bg, corners, true),
        };
        // `historyGroupRadialSize` in a small part.
        let radial = if small { lg(GROUP_RADIAL_SIZE) } else { thumb };
        // A GIF on its way: the radial and how much came, as photos.
        let overlay = match (&playing, self.document_state(doc)) {
            _ if let Some(bytes) = uploading => Some(
                div()
                    .absolute()
                    .left(gpui::px((w - radial) / 2.))
                    .top(gpui::px((h - radial) / 2.))
                    .child(radial_circle(
                        radial,
                        bytes,
                        size,
                        (p.msg_date_img_bg, p.history_file_thumb_icon_fg),
                        window,
                    ))
                    .children(self.upload_cancel(doc))
                    .into_any_element(),
            ),
            (Some(playing), _) if playing.buffering => Some(
                div()
                    .absolute()
                    .left(gpui::px((w - thumb) / 2.))
                    .top(gpui::px((h - thumb) / 2.))
                    .child(radial_circle(
                        thumb,
                        playing.loading.unwrap_or(size),
                        size,
                        (p.msg_date_img_bg, p.history_file_thumb_icon_fg),
                        window,
                    ))
                    .into_any_element(),
            ),
            (None, DocState::Loading(loaded)) if gif => {
                Some(loading_overlay((w, h), loaded, size, p, window))
            }
            _ => None,
        };
        // `paintTimestampMark`: a playing video's position, a line at its
        // bottom (`historyVideoTimestampProgressLine`), from 200 ms on.
        let mark = playing
            .as_ref()
            .filter(|_| !gif)
            .filter(|p| p.frame.is_some())
            .and_then(|p| p.position)
            .filter(|(at, _)| *at >= 200)
            .map(|(at, total)| {
                let (played, rest) = (c(p.window_bg_active), c(p.mediaview_playback_progress_fg));
                let progress = at as f32 / total as f32;
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        paint_timestamp_mark(window, bounds, corners, progress, (played, rest));
                    },
                )
                .absolute()
                .left_0()
                .top_0()
                .size_full()
            });
        // `PaintVideoCornerStatus`: a video that doesn't play by itself has
        // the download button in its status (`downloadInCorner`), the
        // duration over the size; one playing has the mute icon after it.
        let video_file = doc.kind == DocKind::Video;
        // On its way to the disk: how much came, and the cancel button.
        let state = self.document_state(doc);
        let download = video_file
            && playing.is_none()
            && !small
            && state != DocState::Loaded
            && uploading.is_none();
        let mute = video_file && playing.as_ref().is_some_and(|p| p.frame.is_some());
        let corner = (!small).then(|| {
            if download {
                let (loading, size) = match state {
                    DocState::Loading(bytes) if sizes => {
                        (Some(bytes), format_download(bytes, size))
                    }
                    DocState::Loading(bytes) => (Some(bytes), format_size(doc.size)),
                    _ => (None, format_size(doc.size)),
                };
                let click = self.media_click(doc.file(), file_name(doc), MediaAct::Download);
                corner_download_status(
                    (format_duration(doc.duration.floor() as i64), size),
                    loading.map(|bytes| (bytes, doc.size.max(0) as usize)),
                    click,
                    p,
                    window,
                )
            } else if video_file && state == DocState::Loaded && playing.is_none() {
                corner_status(
                    format_duration(doc.duration.floor() as i64),
                    mute,
                    p,
                    window,
                )
            } else {
                corner_status(status.clone(), mute, p, window)
            }
        });
        // `Gif::needCornerStatusDisplay`: "GIF" shows under the mouse only.
        let shown = !gif
            || uploading.is_some()
            || self.media_ui.last_self.get()
            || (self.media_ui.hovered.is_some()
                && self.media_ui.hovered == self.media_ui.item.get());
        let corner = corner.filter(|_| shown);
        let gif = gif || playing.is_some() || uploading.is_some();
        let thumb = radial;
        div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .child(picture)
            .children(mark)
            .children(overlay)
            .children(self.media_click(doc.file(), file_name(doc), MediaAct::Open))
            .children(corner)
            .when(!gif, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(gpui::px((w - thumb) / 2.))
                        .top(gpui::px((h - thumb) / 2.))
                        .size(gpui::px(thumb))
                        .rounded_full()
                        .bg(c(p.msg_date_img_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(
                            Icon::HistoryFilePlay,
                            p.history_file_thumb_icon_fg,
                            window,
                        )),
                )
            })
            .into_any_element()
    }

    /// `GroupedMedia` in a grid: each part cropped into its cell, only the
    /// outer corners rounded.
    fn render_album(
        &self,
        parts: &[Arc<MediaView>],
        (peer, ids): (PeerKey, &[i32]),
        (w, h): (f32, f32),
        corners: Corners<Pixels>,
        window: &Window,
    ) -> AnyElement {
        let (cells, _) = album_layout(parts, w);
        let mut root = div().relative().w(gpui::px(w)).h(gpui::px(h));
        for ((part, (x, y, cw, ch, sides)), id) in parts.iter().zip(cells).zip(ids) {
            self.media_ui.origin.set(Some((peer, *id)));
            let cell_corners = Corners {
                top_left: if sides.top && sides.left {
                    corners.top_left
                } else {
                    gpui::px(0.)
                },
                top_right: if sides.top && sides.right {
                    corners.top_right
                } else {
                    gpui::px(0.)
                },
                bottom_left: if sides.bottom && sides.left {
                    corners.bottom_left
                } else {
                    gpui::px(0.)
                },
                bottom_right: if sides.bottom && sides.right {
                    corners.bottom_right
                } else {
                    gpui::px(0.)
                },
            };
            let element = match part.as_ref() {
                MediaView::Photo { photo, spoiler } => {
                    let shown = if *spoiler {
                        hidden_photo(photo)
                    } else {
                        photo.clone()
                    };
                    self.render_photo(&shown, (cw, ch), cell_corners, window)
                }
                MediaView::Document { doc, spoiler } => {
                    let shown = if *spoiler {
                        hidden_video(doc)
                    } else {
                        doc.clone()
                    };
                    // A part not as wide as the album is small (`_smallGroupPart`):
                    // no autoplay, no status, a smaller play button.
                    let small = !(sides.left && sides.right);
                    self.render_video(&shown, (cw, ch), cell_corners, small, window)
                }
                _ => div().into_any_element(),
            };
            root = root.child(
                div()
                    .absolute()
                    .left(gpui::px(x))
                    .top(gpui::px(y))
                    .child(element),
            );
        }
        root.into_any_element()
    }

    /// A round video message: its thumbnail in a circle, the duration under
    /// it on the service color.
    fn render_round(&self, doc: &DocRef, side: f32, window: &Window) -> AnyElement {
        let p = self.palette();
        let loc = doc.thumb().map(|t| doc.thumb_file(t));
        let stripped = doc
            .stripped
            .clone()
            .map(|b| (format!("stripped:doc:{}", doc.id), b));
        let corners = Corners::all(gpui::px(side / 2.));
        let key = self.media_ui.item.get();
        let once_layer = self.media_ui.once_layer.get();
        let ring_fg = p.history_video_message_progress_fg;
        let heard = key.and_then(|key| self.round_heard(key, doc.id, once_layer, ring_fg));
        // (Until its first picture with the sound is there, the one without goes on.)
        let (heard_frame, heard) = match heard {
            Some(h) => (h.frame, Some((h.left, h.ring))),
            None => (None, None),
        };
        let playing = match &heard_frame {
            Some(_) => None,
            None => self.video_frame(doc, (side, side)),
        };
        let muted = heard.is_none() && playing.as_ref().is_some_and(|p| p.frame.is_some());
        let unread = self.media_ui.unread.get();
        // `Gif::updateStatusText`: a round video playing by itself (muted,
        // looped) keeps its duration; only the round player (a click, with
        // the sound) counts down.
        let shown = (heard.as_ref()).map_or(doc.duration.floor() as i64, |(left, _)| *left);
        let poster = self.media_ui.posters.get(&doc.file().key());
        let frame = heard_frame.as_ref();
        let frame = frame.or_else(|| playing.as_ref().and_then(|p| p.frame.as_ref()));
        let picture = match (frame, poster) {
            (Some((image, size)), _) => frame_canvas(image.clone(), *size, corners),
            (None, Some(image)) => {
                let side = crate::round::SIDE;
                frame_canvas(image.clone(), (side, side), corners)
            }
            (None, None) => self.picture_canvas(loc, stripped, p.msg_service_bg, corners, true),
        };
        let thumb = lg(FILE.thumb);
        let size = doc.size.max(0) as usize;
        // Our round video being sent shows its upload (`FileUploader`).
        let uploading = self
            .media_ui
            .uploading
            .contains(&doc.file().key())
            .then(|| match self.document_state(doc) {
                DocState::Loading(bytes) => bytes,
                _ => 0,
            });
        let loading = uploading.or_else(|| {
            playing
                .as_ref()
                .filter(|p| p.buffering)
                .map(|playing| playing.loading.unwrap_or(size))
        });
        let radial = loading.map(|loading| {
            div()
                .absolute()
                .left(gpui::px((side - thumb) / 2.))
                .top(gpui::px((side - thumb) / 2.))
                .child(radial_circle(
                    thumb,
                    loading,
                    size,
                    (p.msg_date_img_bg, p.history_file_thumb_icon_fg),
                    window,
                ))
        });
        let glow = self
            .media_ui
            .item
            .get()
            .and_then(|(_, id)| self.transcript_glow(id));
        div()
            .relative()
            .size(gpui::px(side))
            .rounded_full()
            .when_some(glow.as_ref(), |d, (lights, _)| d.shadow(lights.clone()))
            .child(picture)
            .children(glow.map(|(_, rim)| {
                super::transcripts::glow_rim(rim, Corners::all(gpui::px(side / 2.)), None)
            }))
            .children(muted.then(|| {
                let badge = lg(ROUND_MUTE_SIZE);
                div()
                    .absolute()
                    .left(gpui::px(((side - badge) / 2.).round()))
                    .top(gpui::px(lg(DATE_IMG_DELTA)))
                    .size(gpui::px(badge))
                    .rounded_full()
                    .bg(c(p.msg_date_img_bg))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::VideoMute, p.history_file_thumb_icon_fg, window))
            }))
            .children(heard.map(|(_, ring)| ring))
            .children(radial)
            .children(match key {
                // (Seen from a layer it only plays.)
                Some(key) if !once_layer && uploading.is_none() => self
                    .round_zone(key, doc)
                    .or_else(|| self.voice_click(key, doc, (side, side))),
                _ => None,
            })
            .children(self.upload_cancel(doc))
            .child(
                date_pill(
                    format_duration(shown),
                    (0., 0.),
                    p.msg_service_bg,
                    p.msg_service_fg,
                    true,
                )
                .top_auto()
                .bottom(gpui::px(0.))
                .when(unread, |d| {
                    d.flex().items_start().child(
                        div()
                            .flex_none()
                            .ml(gpui::px(lg(MEDIA_UNREAD_SKIP)))
                            .mt(gpui::px(lg(MEDIA_UNREAD_TOP)))
                            .size(gpui::px(lg(MEDIA_UNREAD_SIZE)))
                            .rounded_full()
                            .bg(c(p.msg_service_fg)),
                    )
                }),
            )
            .into_any_element()
    }

    /// `TranscribeButton` of a round video (`roundview`): a service circle
    /// as big as the share button with `historyFastTranscribeIcon`, the lock
    /// at `historyFastTranscribeLockPos`, the arc running while the text is
    /// made.
    pub(super) fn render_round_transcribe(&self, window: &Window) -> AnyElement {
        let p = self.palette();
        let size = lg(super::FAST_SHARE_SIZE);
        let me = self.me.clone();
        let item = self.media_ui.item.get();
        let (_, running) = self.media_ui.transcript.get().unwrap_or((false, None));
        let fg = p.msg_service_fg;
        let arc = running.map(|since| {
            crate::repaint::at(Instant::now() + std::time::Duration::from_millis(33));
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    paint_outline_arc(
                        window,
                        bounds,
                        size / 2.,
                        since.elapsed().as_secs_f32(),
                        c(fg),
                    );
                },
            )
            .absolute()
            .size_full()
        });
        let locked = self.media_ui.locked.get() && running.is_none();
        div()
            .id(gpui::SharedString::from(format!(
                "round-transcribe-{}",
                item.map_or(0, |(_, id)| id)
            )))
            .relative()
            .size(gpui::px(size))
            .rounded_full()
            .bg(c(p.msg_service_bg))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(icon(Icon::Transcribe, fg, window))
            .children(arc)
            .when(locked, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(scale::px(18.))
                        .top(scale::px(13.))
                        .child(icon(Icon::MiniLock, fg, window)),
                )
            })
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, _, cx| {
                let Some((peer, id)) = item else { return };
                let _ = me.update(cx, |this, cx| {
                    this.toggle_transcript(peer, id);
                    cx.notify();
                });
            })
            .into_any_element()
    }

    /// A sticker (`Sticker::draw`): a custom emoji at its size; an animated
    /// emoji plays once, then stays on its first frame.
    fn render_sticker(
        &self,
        id: i64,
        emoji: bool,
        key: (PeerKey, i32),
        (w, h): (f32, f32),
    ) -> AnyElement {
        let started = emoji.then(|| {
            *self
                .media_ui
                .played
                .borrow_mut()
                .entry(key)
                .or_insert_with(Instant::now)
        });
        let picture = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let s = scale::get();
                let side = (w.max(h) * s).round() as u32;
                let side_l = side as f32 / s;
                let at = point(
                    bounds.origin.x + gpui::px((w - side_l) / 2.),
                    bounds.origin.y + gpui::px((h - side_l) / 2.),
                );
                match started {
                    Some(start) => {
                        let clip = super::reactions::Clip {
                            id,
                            side,
                            start: Some(start),
                        };
                        let target =
                            Bounds::new(at, gpui::size(gpui::px(side_l), gpui::px(side_l)));
                        clip.paint(target, window);
                    }
                    None => {
                        use crate::custom_emoji as emoji;
                        // Just sent: the panel's small picture until its own is ready.
                        let own = Bounds::new(at, gpui::size(gpui::px(side_l), gpui::px(side_l)));
                        if emoji::ready(id, side) || !emoji::paint_any(id, own, window) {
                            emoji::paint(id, at, side, gpui::Hsla::default(), window);
                        }
                    }
                }
            },
        )
        .w(gpui::px(w))
        .h(gpui::px(h));
        if emoji {
            return picture.into_any_element();
        }
        let me = self.me.clone();
        div()
            .id(("message-sticker", key.1 as usize))
            .cursor_pointer()
            .child(picture)
            .on_click(move |e, _, cx| {
                // A drag over it selects messages.
                if let gpui::ClickEvent::Mouse(m) = e
                    && (m.down.position - m.up.position).magnitude() > 4.
                {
                    return;
                }
                let _ = me.update(cx, |this, cx| {
                    if !this.select.any() {
                        this.open_sticker(id);
                        cx.notify();
                    }
                });
            })
            .into_any_element()
    }

    /// `CustomEmoji::draw`: the lines, wrapped at the width, `single` apart.
    fn render_custom_emoji(
        &self,
        lines: &[Vec<i64>],
        single: f32,
        (w, h): (f32, f32),
        out: bool,
    ) -> AnyElement {
        let p = self.palette();
        let text_fg = c(if out {
            p.history_text_out_fg
        } else {
            p.history_text_in_fg
        });
        let lines = lines.to_vec();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let s = scale::get();
                let side = (single * s).round() as u32;
                let per_row = ((w / single + 0.001).floor() as usize).max(1);
                let mut y = 0.;
                for line in &lines {
                    for row in line.chunks(per_row) {
                        let mut x = 0.;
                        for id in row {
                            let at =
                                point(bounds.origin.x + gpui::px(x), bounds.origin.y + gpui::px(y));
                            crate::custom_emoji::paint(*id, at, side, text_fg.into(), window);
                            x += single;
                        }
                        y += single;
                    }
                    if line.is_empty() {
                        y += single;
                    }
                }
            },
        )
        .w(gpui::px(w))
        .h(gpui::px(h))
        .into_any_element()
    }

    /// A mini picture before a chat list's last line (`MessageView::paint`,
    /// `PreparePreviewImage`): the picture cropped to a square, rounded by
    /// `dialogsMiniPreviewRadius` (round for video messages), its blurred
    /// inline preview until it loads (and under a spoiler), a play icon over
    /// videos.
    pub(super) fn preview_mini(
        &self,
        image: &crate::bridge::PreviewImage,
        window: &Window,
    ) -> AnyElement {
        self.mini_picture(image, MINI_PREVIEW, MINI_PREVIEW_RADIUS, true, window)
    }

    /// A replied message's media picture (`historyReplyPreview`: 32 px,
    /// `RoundSmall`).
    pub(super) fn reply_preview(
        &self,
        image: &crate::bridge::PreviewImage,
        window: &Window,
    ) -> AnyElement {
        self.mini_picture(image, REPLY_PREVIEW, REPLY_PREVIEW_RADIUS, false, window)
    }

    fn mini_picture(
        &self,
        image: &crate::bridge::PreviewImage,
        side: f32,
        radius: f32,
        play_icon: bool,
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        self.media_ui.origin.set(Some(image.origin));
        let side = lg(side);
        let picture = if image.spoiler {
            None
        } else {
            image.loc.as_ref().and_then(|l| self.media_picture(l))
        };
        let blurred = match (&picture, &image.stripped) {
            (None, Some((key, bytes))) => self.blurred_picture(key, BlurSource::Inline(bytes)),
            _ => None,
        };
        let shown = picture.or_else(|| {
            blurred.map(|b| {
                let size = b.size(0);
                (b, (size.width.0 as u32, size.height.0 as u32))
            })
        });
        let corners = Corners::all(gpui::px(if image.round { side / 2. } else { lg(radius) }));
        let fill = p.msg_file_in_bg;
        div()
            .relative()
            .flex_none()
            .size(gpui::px(side))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| match &shown {
                        // `PreparePreviewImage`: too long pictures are not shown.
                        Some((image, (w, h))) if w * 20 >= *h && h * 20 >= *w => {
                            paint_cover(
                                window,
                                bounds,
                                corners,
                                image.clone(),
                                (*w as f32, *h as f32),
                            );
                        }
                        Some(_) => {}
                        None => {
                            window.paint_quad(gpui::fill(bounds, c(fill)).corner_radii(corners));
                        }
                    },
                )
                .size_full(),
            )
            .children((play_icon && image.play).then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::DialogsMiniPlay, p.video_play_icon_fg, window))
            }))
            .into_any_element()
    }

    /// `LargeEmoji`: up to three emoji at `largeEmojiSize`.
    fn render_large_emoji(&self, items: &[Isolated], (w, h): (f32, f32), out: bool) -> AnyElement {
        let p = self.palette();
        let text_fg = c(if out {
            p.history_text_out_fg
        } else {
            p.history_text_in_fg
        });
        let items = items.to_vec();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let s = scale::get();
                let single = lg(LARGE_EMOJI) + 2. * lg(LARGE_EMOJI_OUTLINE);
                let skip = lg(LARGE_EMOJI_SKIP) - 2. * lg(LARGE_EMOJI_OUTLINE);
                let side = (lg(LARGE_EMOJI) * s).round() as u32;
                let mut x = 0.;
                for item in &items {
                    let at = point(
                        bounds.origin.x + gpui::px(x + lg(LARGE_EMOJI_OUTLINE)),
                        bounds.origin.y + gpui::px(lg(LARGE_EMOJI_OUTLINE)),
                    );
                    match item {
                        Isolated::Emoji(e) => crate::emoji::paint(*e, at, side, window),
                        Isolated::Custom(id) => {
                            crate::custom_emoji::paint(*id, at, side, text_fg.into(), window);
                        }
                    }
                    x += single + skip;
                }
            },
        )
        .w(gpui::px(w))
        .h(gpui::px(h))
        .into_any_element()
    }

    /// `Document::draw`: the round icon (or the thumbnail), the name or the
    /// waveform, the status.
    fn render_file(
        &self,
        doc: &DocRef,
        (w, h): (f32, f32),
        (out, top, grouped): (bool, bool, bool),
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let layout = if grouped {
            grouped_layout(doc)
        } else {
            file_layout(doc)
        };
        let top_minus = if top || grouped {
            0.
        } else {
            lg(FILE_TOP_MINUS)
        };
        let thumb = lg(layout.thumb);
        let (tx, ty) = (lg(layout.padding[0]), lg(layout.padding[1]) - top_minus);
        let name_left = tx + thumb + lg(layout.thumb_skip);
        let name_w = w - name_left - lg(layout.padding[2]);
        let file_bg = if out {
            p.msg_file_out_bg
        } else {
            p.msg_file_in_bg
        };
        let icon_fg = if out {
            p.history_file_out_icon_fg
        } else {
            p.history_file_in_icon_fg
        };
        let name_fg = if out {
            p.history_file_name_out_fg
        } else {
            p.history_file_name_in_fg
        };
        let status_fg = if out {
            p.msg_out_date_fg
        } else {
            p.msg_in_date_fg
        };
        let bubble_bg = if out { p.msg_out_bg } else { p.msg_in_bg };
        let link_fg = if out {
            p.msg_file_thumb_link_out_fg
        } else {
            p.msg_file_thumb_link_in_fg
        };
        // Files may be downloaded (`Data::AutoDownload`); voice messages and
        // music are streamed, never downloaded first.
        let uploading = self.media_ui.uploading.contains(&doc.file().key());
        let state = if matches!(doc.kind, DocKind::File | DocKind::Audio) || uploading {
            self.document_state(doc)
        } else {
            DocState::Idle
        };
        let act = MediaAct::Toggle;
        let clickable = matches!(doc.kind, DocKind::File | DocKind::Audio);
        let click = |act| {
            clickable
                .then(|| self.media_click(doc.file(), file_name(doc), act))
                .flatten()
        };
        let thumbed = layout.thumb > FILE.thumb;
        let mut root = div().relative().w(gpui::px(w)).h(gpui::px(h));
        // A voice message, maybe the one played now.
        let voice = super::player::is_voice(doc);
        // (Of an album's songs each is its own message.)
        let key = match doc.kind {
            DocKind::Audio => self.media_ui.origin.get(),
            _ => self.media_ui.item.get().filter(|_| voice),
        };
        let heard = key.and_then(|key| self.heard(key, doc.id));
        let once_layer = self.media_ui.once_layer.get();
        let play_glyph = if heard.as_ref().is_some_and(|h| h.pause) {
            Icon::HistoryFilePause
        } else {
            Icon::HistoryFilePlay
        };
        if let Some(key) = key
            && !self.media_ui.uploading.contains(&doc.file().key())
        {
            let till = name_left + name_w - if voice { transcribe_width(doc) } else { 0. };
            root = root.children(self.voice_click(key, doc, (till, h)));
            if !once_layer && doc.kind == DocKind::Voice {
                root = root.children(self.voice_blobs(key, doc, (tx, ty, thumb), file_bg));
            }
        }
        if thumbed {
            let loc = doc.thumb().map(|t| doc.thumb_file(t));
            let corners = Corners::all(gpui::px(lg(THUMB_RADIUS)));
            let inner = lg(FILE.thumb);
            let overlay = match state {
                DocState::Loaded => None,
                DocState::Loading(bytes) => Some(radial_circle(
                    inner,
                    bytes,
                    doc.size.max(0) as usize,
                    (p.msg_date_img_bg, p.history_file_thumb_icon_fg),
                    window,
                )),
                DocState::Idle => Some(
                    div()
                        .size(gpui::px(inner))
                        .rounded_full()
                        .bg(c(p.msg_date_img_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(
                            Icon::HistoryFileDownload,
                            p.history_file_thumb_icon_fg,
                            window,
                        ))
                        .into_any_element(),
                ),
            };
            let link = match state {
                DocState::Loaded => "OPEN WITH",
                DocState::Loading(_) => "CANCEL",
                DocState::Idle => "DOWNLOAD",
            };
            root = root
                .child(
                    div()
                        .absolute()
                        .left(gpui::px(tx))
                        .top(gpui::px(ty))
                        .size(gpui::px(thumb))
                        .child(self.picture_canvas(loc, None, file_bg, corners, false))
                        .children(overlay.map(|o| {
                            div()
                                .absolute()
                                .left(gpui::px((thumb - inner) / 2.))
                                .top(gpui::px((thumb - inner) / 2.))
                                .child(o)
                        }))
                        .children(click(act))
                        .children(self.upload_cancel(doc)),
                )
                .child(
                    div()
                        .absolute()
                        .left(gpui::px(name_left))
                        .top(gpui::px(lg(layout.link_top) - top_minus))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(scale::font(FONT).size)
                        .text_color(c(link_fg))
                        .child(link)
                        .children(click(MediaAct::Toggle)),
                );
        } else {
            let circle: AnyElement = match state {
                DocState::Loading(bytes) if doc.kind != DocKind::Audio || uploading => {
                    radial_circle(
                        thumb,
                        bytes,
                        doc.size.max(0) as usize,
                        (file_bg, icon_fg),
                        window,
                    )
                }
                // `isSongWithCover`: music with a thumbnail shows it in the
                // circle (`DrawThumbnailAsSongCover`, darkened by
                // `songCoverOverlayFg`) with `historyFileThumbPlay` over it.
                _ if (doc.kind == DocKind::Audio && doc.thumb().is_some())
                    || doc.kind == DocKind::Round =>
                {
                    let loc = doc.thumb().map(|t| doc.thumb_file(t));
                    let stripped = doc
                        .stripped
                        .clone()
                        .map(|b| (format!("stripped:doc:{}", doc.id), b));
                    let round = Corners::all(gpui::px(thumb / 2.));
                    div()
                        .relative()
                        .size(gpui::px(thumb))
                        .child(self.picture_canvas(loc, stripped, file_bg, round, false))
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .size(gpui::px(thumb))
                                .rounded_full()
                                .bg(c(p.song_cover_overlay_fg))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon(play_glyph, p.history_file_thumb_icon_fg, window)),
                        )
                        .into_any_element()
                }
                _ if once_layer => {
                    let side = crate::icons::style_size(Icon::HistoryFilePause);
                    let flame = super::player::flame(icon_fg, lg(side.0.min(side.1)));
                    div()
                        .size(gpui::px(thumb))
                        .rounded_full()
                        .bg(c(file_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .children(flame.map(|f| div().flex_none().child(f)))
                        .into_any_element()
                }
                _ => {
                    // `historyFilePlay` for music and voice; a downloaded file
                    // shows what it is (`historyFileImage`/`Document`).
                    let glyph = match (doc.kind, state) {
                        (DocKind::Voice | DocKind::Audio, _) => play_glyph,
                        (_, DocState::Loaded) if doc.is_image() => Icon::HistoryFileImage,
                        (_, DocState::Loaded) => Icon::HistoryFileDocument,
                        _ => Icon::HistoryFileDownload,
                    };
                    div()
                        .size(gpui::px(thumb))
                        .rounded_full()
                        .bg(c(file_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(glyph, icon_fg, window))
                        .into_any_element()
                }
            };
            root = root.child(
                div()
                    .absolute()
                    .left(gpui::px(tx))
                    .top(gpui::px(ty))
                    .size(gpui::px(thumb))
                    .child(circle)
                    // (A song plays by a click anywhere: `voice_click`.)
                    .children((doc.kind != DocKind::Audio).then(|| click(act)).flatten())
                    .children(self.upload_cancel(doc)),
            );
            // `TTLRectFromInner`: to be played once.
            if voice && doc.once && !once_layer {
                let size = lg(ONCE_BADGE);
                // The line goes along the circle's edge, half of it outside.
                let line = lg(ONCE_BADGE_LINE);
                let at = thumb - size - line / 2. + 2. * lg(ONCE_BADGE_INNER) - lg(ONCE_BADGE_SKIP);
                root = root.child(
                    div()
                        .absolute()
                        .left(gpui::px(tx + at))
                        .top(gpui::px(ty + at))
                        .size(gpui::px(size + line))
                        .rounded_full()
                        .bg(c(file_bg))
                        .border(gpui::px(line))
                        .border_color(c(bubble_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(Icon::VoiceOnceBadge, icon_fg, window)),
                );
            }
            // `drawCornerDownload`: music streams, its download is a small
            // button at the corner of the play one.
            if doc.kind == DocKind::Audio && state != DocState::Loaded && !uploading {
                let glyph = match state {
                    DocState::Loading(_) => Icon::HistoryAudioCancel,
                    _ => Icon::HistoryAudioDownload,
                };
                let size = lg(AUDIO_DOWNLOAD_SIZE);
                let shift = lg(AUDIO_DOWNLOAD_SHIFT);
                root = root.child(
                    div()
                        .absolute()
                        .left(gpui::px(tx + shift))
                        .top(gpui::px(ty + shift))
                        .size(gpui::px(size))
                        .rounded_full()
                        .bg(c(file_bg))
                        .border(gpui::px(lg(1.)))
                        .border_color(c(bubble_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(glyph, icon_fg, window))
                        .children(click(MediaAct::Download)),
                );
            }
        }
        if voice {
            let active = if out {
                p.msg_waveform_out_active
            } else {
                p.msg_waveform_in_active
            };
            let inactive = if out {
                p.msg_waveform_out_inactive
            } else {
                p.msg_waveform_in_inactive
            };
            let waveform = if doc.kind == DocKind::Round {
                round_waveform(doc.id)
            } else {
                doc.waveform.clone()
            };
            // `TranscribeButton` after the waveform (`historyTranscribeSkip`),
            // as tall as its top line.
            let transcribe_w = transcribe_width(doc);
            let wave_w = name_w - transcribe_w + lg(WAVE_SKIP);
            let file_fg = if out {
                p.msg_file_out_bg
            } else {
                p.msg_file_in_bg
            };
            let mut button_bg = c(file_fg);
            button_bg.a *= if out { 0.18 } else { 0.12 };
            let me = self.me.clone();
            let item = self.media_ui.item.get();
            let (shown, running) = self.media_ui.transcript.get().unwrap_or((false, None));
            // `TranscribeButton::paint`: the outline runs around while the
            // text is made (`historyTranscribeRadialAnimation`).
            let waveform_fg = if out {
                p.msg_waveform_out_active
            } else {
                p.msg_waveform_in_active
            };
            let outline = running.map(|since| {
                crate::repaint::at(Instant::now() + std::time::Duration::from_millis(33));
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        paint_outline_arc(
                            window,
                            bounds,
                            lg(TRANSCRIBE_RADIUS),
                            since.elapsed().as_secs_f32(),
                            c(waveform_fg),
                        );
                    },
                )
                .absolute()
                .size_full()
            });
            let transcribe = (!doc.once).then(|| {
                div()
                    .id(gpui::SharedString::from(format!("transcribe-{}", doc.id)))
                    .absolute()
                    .left(gpui::px(
                        name_left + name_w - transcribe_w + lg(TRANSCRIBE_SKIP),
                    ))
                    .top(gpui::px(ty))
                    .w(scale::px(TRANSCRIBE_SIZE.0))
                    .h(scale::px(TRANSCRIBE_SIZE.1))
                    .rounded(scale::px(TRANSCRIBE_RADIUS))
                    .bg(button_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .relative()
                    .children(outline)
                    .child(icon(
                        if shown {
                            Icon::TranscribeHide
                        } else {
                            Icon::Transcribe
                        },
                        file_fg,
                        window,
                    ))
                    // `historyTranscribeLock` at `historyTranscribeLockPos`.
                    .when(
                        self.media_ui.locked.get() && !shown && running.is_none(),
                        |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .left(scale::px(17.))
                                    .top(scale::px(9.))
                                    .child(icon(Icon::MiniLock, file_fg, window)),
                            )
                        },
                    )
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        let Some((peer, id)) = item else { return };
                        let _ = me.update(cx, |this, cx| {
                            this.toggle_transcript(peer, id);
                            cx.notify();
                        });
                    })
            });
            root = root.children(transcribe);
            // An incoming voice message not listened to yet is drawn as
            // played through (`progress` 1 with `hasUnreadMediaFlag`).
            let (progress, hover) = match &heard {
                Some(heard) => (heard.progress, heard.hover),
                None if !out && self.media_ui.unread.get() => (1., None),
                None => (0., None),
            };
            let wave_h = lg(WAVE_MAX) + lg(1.);
            if let Some(flames) = self.once_flames().filter(|_| once_layer) {
                // What is left burns down from its end.
                let left = 1. - progress;
                root = root.child(super::player::burning(
                    flames,
                    (tx, ty, thumb),
                    (name_left, ty, wave_w, wave_h),
                    left,
                    (bubble_bg, active),
                    move |bounds, window| {
                        let none = gpui::Rgba {
                            a: 0.,
                            ..c(inactive)
                        };
                        paint_waveform(window, bounds, &waveform, c(active), none, left)
                    },
                ));
            } else {
                root = root.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let (on, off) = (c(active), c(inactive));
                            paint_waveform(window, bounds, &waveform, on, off, progress);
                            if let Some(hover) = hover {
                                paint_waveform_hover(
                                    window, bounds, &waveform, on, progress, hover,
                                );
                            }
                        },
                    )
                    .absolute()
                    .left(gpui::px(name_left))
                    .top(gpui::px(ty))
                    .w(gpui::px(wave_w))
                    .h(gpui::px(wave_h)),
                );
                let zone_top = lg(layout.name_top) - top_minus;
                let zone_bottom = ty + lg(WAVE_MAX) + lg(WAVE_MIN);
                root = root.children(key.and_then(|key| {
                    let zone = (
                        name_left,
                        zone_top,
                        name_w - transcribe_w,
                        zone_bottom - zone_top,
                    );
                    self.voice_seek_zone(key, doc, zone)
                }));
            }
        } else {
            // `elisionMiddle`: a long name keeps its end (the extension).
            root = root.child(
                div()
                    .absolute()
                    .left(gpui::px(name_left))
                    .top(gpui::px(lg(layout.name_top) - top_minus))
                    .w(gpui::px(name_w))
                    .h(scale::font(FONT).line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(scale::font(FONT).size)
                    .text_color(c(name_fg))
                    .child(one_line(file_name(doc)).middle()),
            );
        }
        let status = match state {
            _ if heard.is_some() => heard.map(|h| h.status).unwrap_or_default(),
            DocState::Loading(bytes) => format_download(bytes, doc.size.max(0) as usize),
            // tdesktop: only the duration once it is here, and voice messages
            // come by themselves.
            _ if !crate::app_settings::show_download_sizes()
                && (matches!(doc.kind, DocKind::Voice | DocKind::Round)
                    || (doc.kind == DocKind::Audio && state == DocState::Loaded)) =>
            {
                format_duration(doc.duration.floor() as i64)
            }
            _ => file_status(doc),
        };
        // `isUnreadMedia`: a voice message not listened to has a dot after its
        // status (`mediaUnreadSize` at `mediaUnreadSkip`, `mediaUnreadTop`).
        let dot = (voice && self.media_ui.unread.get()).then(|| {
            let status_w = text_width(window, &status, FONT, FontWeight::NORMAL).ceil();
            div()
                .absolute()
                .left(gpui::px(name_left + status_w + lg(MEDIA_UNREAD_SKIP)))
                .top(gpui::px(
                    lg(layout.status_top) - top_minus + lg(MEDIA_UNREAD_TOP),
                ))
                .size(gpui::px(lg(MEDIA_UNREAD_SIZE)))
                .rounded_full()
                .bg(c(file_bg))
        });
        root.children(dot)
            .child(
                div()
                    .absolute()
                    .left(gpui::px(name_left))
                    .top(gpui::px(lg(layout.status_top) - top_minus))
                    .w(gpui::px(name_w))
                    .h(scale::font(FONT).line_height())
                    .text_size(scale::font(FONT).size)
                    .text_color(c(status_fg))
                    .child(one_line(status)),
            )
            .into_any_element()
    }

    /// The bubble of a voice message alone with its time, `time_w` wide.
    pub(super) fn voice_bubble_size(
        &self,
        doc: &DocRef,
        item: &MessageItem,
        time_w: f32,
        window: &Window,
    ) -> (f32, f32) {
        if doc.kind == DocKind::Round {
            return (lg(MAX_VIDEO_MESSAGE_SIZE), lg(MAX_VIDEO_MESSAGE_SIZE));
        }
        let info_skip = lg(super::MSG_DATE_SPACE) + time_w - lg(super::MSG_DATE_DELTA_X);
        let w = self.file_max_width(doc, (item, false), info_skip, window);
        (
            w.ceil(),
            lg(FILE.padding[1]) + lg(FILE.thumb) + lg(FILE.padding[3]),
        )
    }

    /// The message of the layer where it is played once.
    pub(super) fn render_once_voice(
        &self,
        doc: &DocRef,
        key: (PeerKey, i32),
        size: (f32, f32),
        out: bool,
        window: &Window,
    ) -> AnyElement {
        self.media_ui.origin.set(Some(key));
        self.media_ui.item.set(Some(key));
        self.media_ui.unread.set(false);
        self.media_ui.transcript.set(None);
        self.media_ui.once_layer.set(true);
        let bubble = match doc.kind {
            DocKind::Round => self.render_round(doc, size.0, window),
            _ => self.render_file(doc, size, (out, true, false), window),
        };
        self.media_ui.once_layer.set(false);
        bubble
    }

    /// `GroupedMedia` in `Mode::Column`: the files under each other in their
    /// grouped layouts.
    fn render_files(
        &self,
        docs: &[DocRef],
        (peer, ids): (PeerKey, &[i32]),
        (w, h): (f32, f32),
        (out, top): (bool, bool),
        window: &Window,
    ) -> AnyElement {
        let mut y = lg(FILE.padding[1])
            - lg(FILE_GROUPED.padding[1])
            - if top { 0. } else { lg(FILE_TOP_MINUS) };
        let mut root = div().relative().w(gpui::px(w)).h(gpui::px(h));
        for (doc, id) in docs.iter().zip(ids) {
            self.media_ui.origin.set(Some((peer, *id)));
            let l = grouped_layout(doc);
            let part_h = lg(l.padding[1]) + lg(l.thumb) + lg(l.padding[3]);
            root = root.child(
                div()
                    .absolute()
                    .left_0()
                    .top(gpui::px(y))
                    .child(self.render_file(doc, (w, part_h), (out, true, true), window)),
            );
            y += part_h;
        }
        root.into_any_element()
    }

    /// `WebPage` sizes: the box (inside the bubble's padding), its lines and
    /// the photo.
    fn webpage_layout(
        &self,
        page: &tdr_data::media::WebPageView,
        w: f32,
        edges: (bool, bool),
        window: &Window,
    ) -> PageLayout {
        let (pl, pt, pr, pb) = page_box_padding(edges);
        let line_h = scale::font(FONT).height;
        let box_w = w - pl - pr;
        let inner = box_w - lg(PAGE_PADDING[0]) - lg(PAGE_PADDING[2]);
        let small_photo = if !page.set_stickers.is_empty() {
            Some(STICKER_SET_LINES * line_h)
        } else {
            (!page.large_media && page.photo.is_some() && page.gift.is_none())
                .then(|| (3. * line_h).min(lg(80.)))
        };
        let text_w = inner - small_photo.map_or(0., |s| s + lg(PAGE_PHOTO_DELTA));
        let title = if page.title.is_empty() {
            &page.author
        } else {
            &page.title
        };
        let site = (!page.site_name.is_empty()).then(|| page.site_name.clone());
        let title_lines = if title.is_empty() {
            Vec::new()
        } else {
            wrap(window, title, FONT, FontWeight::SEMIBOLD, text_w, 2)
        };
        let desc_max = 3 + usize::from(site.is_none()) + usize::from(title_lines.is_empty());
        let desc_lines = if page.description.is_empty() || page.gift.is_some() {
            Vec::new()
        } else {
            wrap(
                window,
                &page.description,
                FONT,
                FontWeight::NORMAL,
                text_w,
                desc_max,
            )
        };
        let text_h =
            (site.is_some() as u8 as f32 + (title_lines.len() + desc_lines.len()) as f32) * line_h;
        let mut box_h =
            lg(PAGE_PADDING[1]) + text_h.max(small_photo.unwrap_or(0.)) + lg(PAGE_PADDING[3]);
        let large = (page.large_media || page.gift.is_some()).then(|| {
            if page.gift.is_some() {
                return Some((inner, super::gift_card::preview_height()));
            }
            let photo = page
                .photo
                .as_ref()
                .map(|p| p.dimensions())
                .or_else(|| page.document.as_ref().map(|d| (d.w.max(1), d.h.max(1))));
            photo.map(|dims| {
                let h = photo_height(dims, inner, inner, 0.);
                (inner, h)
            })
        });
        if let Some(Some((_, h))) = large {
            box_h += lg(MEDIA_IN_BUBBLE_SKIP) + h;
        }
        let button = page_button(page);
        if button.is_some() {
            box_h += lg(PAGE_BUTTON_HEIGHT);
        }
        PageLayout {
            button,
            height: pt + box_h + pb,
            box_w,
            site,
            title_lines,
            desc_lines,
            small_photo,
            large: large.flatten(),
        }
    }

    fn render_webpage(
        &self,
        id: i32,
        (page, hidden): (&tdr_data::media::WebPageView, bool),
        (w, h): (f32, f32),
        (out, top, bottom): (bool, bool, bool),
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let layout = self.webpage_layout(page, w, (top, bottom), window);
        let (pl, pt, _, pb) = page_box_padding((top, bottom));
        let line_h = scale::font(FONT).height;
        let (bar, site_fg) = if out {
            (p.msg_out_reply_bar_color, p.msg_out_service_fg)
        } else {
            (p.msg_in_reply_bar_color, p.msg_in_service_fg)
        };
        let text_fg = if out {
            p.history_text_out_fg
        } else {
            p.history_text_in_fg
        };
        let box_h = h - pt - pb;
        let inner_left = lg(PAGE_PADDING[0]);
        let inner_w = layout.box_w - lg(PAGE_PADDING[0]) - lg(PAGE_PADDING[2]);
        let mut boxed = div()
            .absolute()
            .left(gpui::px(pl))
            .top(gpui::px(pt))
            .w(gpui::px(layout.box_w))
            .h(gpui::px(box_h))
            .text_size(scale::font(FONT).size)
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        crate::rich_text::paint_quote_box(bounds, bar, false, window);
                    },
                )
                .absolute()
                .size_full(),
            );
        let text_w = inner_w - layout.small_photo.map_or(0., |s| s + lg(PAGE_PHOTO_DELTA));
        let mut y = lg(PAGE_PADDING[1]);
        if let Some(site) = &layout.site {
            boxed = boxed.child(text_line(
                site.clone(),
                (inner_left, y),
                text_w,
                site_fg,
                FontWeight::SEMIBOLD,
            ));
            y += line_h;
        }
        for line in &layout.title_lines {
            boxed = boxed.child(text_line(
                line.clone(),
                (inner_left, y),
                text_w,
                text_fg,
                FontWeight::SEMIBOLD,
            ));
            y += line_h;
        }
        for line in &layout.desc_lines {
            boxed = boxed.child(text_line(
                line.clone(),
                (inner_left, y),
                text_w,
                text_fg,
                FontWeight::NORMAL,
            ));
            y += line_h;
        }
        if let (Some(side), false) = (layout.small_photo, page.set_stickers.is_empty()) {
            // A set's first stickers in a square (`stickerSetData`): one fills it
            // (a set of stickers), up to four are two by two (emoji).
            let rows = (page.set_stickers.len() as f32).sqrt().ceil().max(1.) as usize;
            let cell = side / rows as f32;
            let ids: Vec<i64> = page
                .set_stickers
                .iter()
                .filter_map(|d| match d {
                    tdr_data::tdr_tl::enums::Document::Document(d) => Some(d.id),
                    _ => None,
                })
                .collect();
            for (k, id) in ids.into_iter().enumerate() {
                let (cx, cy) = ((k % rows) as f32 * cell, (k / rows) as f32 * cell);
                boxed = boxed.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let side = (cell * scale::get()).round() as u32;
                            crate::custom_emoji::paint(
                                id,
                                bounds.origin,
                                side,
                                gpui::Hsla::default(),
                                window,
                            );
                        },
                    )
                    .absolute()
                    .left(gpui::px(inner_left + inner_w - side + cx))
                    .top(gpui::px(lg(PAGE_PADDING[1]) + cy))
                    .size(gpui::px(cell)),
                );
            }
        } else if let (Some(side), Some(photo)) = (layout.small_photo, page.photo.as_ref()) {
            let loc = photo
                .sizes
                .iter()
                .filter(|s| s.w >= 80)
                .min_by_key(|s| s.w)
                .or_else(|| photo.large())
                .map(|s| photo.file(s));
            boxed = boxed.child(
                div()
                    .absolute()
                    .left(gpui::px(inner_left + inner_w - side))
                    .top(gpui::px(lg(PAGE_PADDING[1])))
                    .size(gpui::px(side))
                    .child(self.picture_canvas(
                        loc,
                        None,
                        p.msg_file_in_bg,
                        Corners::all(gpui::px(lg(THUMB_RADIUS))),
                        false,
                    )),
            );
        }
        if let Some((mw, mh)) = layout.large {
            let top = y.max(lg(PAGE_PADDING[1])) + lg(MEDIA_IN_BUBBLE_SKIP);
            let corners = Corners::all(gpui::px(lg(THUMB_RADIUS)));
            let element = match (&page.photo, &page.document) {
                _ if page.gift.is_some() => (page.gift.as_ref()).map_or_else(
                    || div().into_any_element(),
                    |u| self.gift_preview(id, u, (mw, mh), window),
                ),
                (Some(photo), _) => self.render_photo(photo, (mw, mh), corners, window),
                (None, Some(doc)) => self.render_video(doc, (mw, mh), corners, false, window),
                _ => div().into_any_element(),
            };
            // `WebPage::draw`: a video page's picture gets the play icon,
            // YouTube's red one (`youtubeIcon`) or `videoIcon`.
            let play = (page.kind == "video" && page.photo.is_some() && page.document.is_none())
                .then(|| {
                    let (bg, arrow, at, bg_color, fg_color) = if page.site_name == "YouTube" {
                        (
                            Icon::YoutubePlayBg,
                            Icon::YoutubePlay,
                            (24., 12.),
                            p.youtube_play_icon_bg,
                            p.youtube_play_icon_fg,
                        )
                    } else {
                        (
                            Icon::VideoPlayBg,
                            Icon::VideoPlay,
                            (12., 12.),
                            p.video_play_icon_bg,
                            p.video_play_icon_fg,
                        )
                    };
                    let (iw, ih) = (
                        crate::icons::icon_width(bg, window),
                        crate::icons::icon_height(bg, window),
                    );
                    div()
                        .absolute()
                        .left(gpui::px(((mw - iw) / 2.).round()))
                        .top(gpui::px(((mh - ih) / 2.).round()))
                        .child(icon(bg, bg_color, window))
                        .child(
                            div()
                                .absolute()
                                .left(gpui::px(lg(at.0)))
                                .top(gpui::px(lg(at.1)))
                                .child(icon(arrow, fg_color, window)),
                        )
                });
            boxed = boxed.child(
                div()
                    .absolute()
                    .left(gpui::px(inner_left))
                    .top(gpui::px(top))
                    .child(element)
                    .children(play),
            );
        }
        if let Some(text) = layout.button {
            boxed = boxed.child(box_button(text, (layout.box_w, box_h), site_fg));
        }
        // The whole preview opens its link (`WebPage::_openl`): t.me links
        // and sets here, the rest in the browser.
        // One that is only a photo opens it.
        let (url, me) = (page.url.clone(), self.me.clone());
        let file = (page.photo.as_ref())
            .filter(|_| super::media_view::page_is_photo(page) && page.document.is_none())
            .and_then(|photo| photo.large().map(|s| photo.file(s)));
        div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .child(
                boxed
                    .id(gpui::SharedString::from(format!("page-{}", page.url)))
                    .cursor_pointer()
                    .on_click(move |_, window, cx| {
                        let _ = me.update(cx, |this, cx| {
                            // Its picture was clicked and is open.
                            if this.media_ui.page_taken.take() {
                                return;
                            }
                            if let Some(file) = &file
                                && let Some(peer) = this.selected
                                && this.open_media_view(file, (peer, id), window, cx)
                            {
                                return;
                            }
                            if hidden {
                                this.open_hidden_url(&url, window, cx);
                            } else {
                                this.open_url(&url, window, cx);
                            }
                        });
                    }),
            )
            .into_any_element()
    }

    /// `Location::draw`: the map with the pin, the venue's title and address
    /// under it.
    fn render_geo(
        &self,
        geo: &tdr_data::media::GeoView,
        (w, h): (f32, f32),
        corners: Corners<Pixels>,
        (_top, bottom): (bool, bool),
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let line_h = scale::font(FONT).height;
        let with_text = !geo.title.is_empty() || !geo.address.is_empty();
        let text_h = if with_text {
            lg(MEDIA_IN_BUBBLE_SKIP)
                + line_h * (!geo.title.is_empty() as u8 + !geo.address.is_empty() as u8) as f32
                + if bottom { lg(PAD[3]) } else { 0. }
        } else {
            0.
        };
        let map_h = h - text_h;
        let map_corners = if with_text {
            Corners {
                bottom_left: gpui::px(0.),
                bottom_right: gpui::px(0.),
                ..corners
            }
        } else {
            corners
        };
        let pin = crate::icons::icon_width(Icon::MapPoint, window);
        let mut root = div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .text_size(scale::font(FONT).size)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(gpui::px(w))
                    .h(gpui::px(map_h))
                    .child(self.picture_canvas(
                        Some(geo.map()),
                        None,
                        p.msg_service_bg,
                        map_corners,
                        false,
                    ))
                    .child(
                        div()
                            .absolute()
                            .left(gpui::px((w - pin) / 2.))
                            .top(gpui::px(map_h / 2. - lg(42.)))
                            .child(icon(Icon::MapPoint, p.map_point_drop, window))
                            .child(div().absolute().left_0().top_0().child(icon(
                                Icon::MapPointInner,
                                p.map_point_dot,
                                window,
                            ))),
                    ),
            );
        let mut y = map_h + lg(MEDIA_IN_BUBBLE_SKIP);
        let inner = w - lg(PAD[0]) - lg(PAD[2]);
        if !geo.title.is_empty() {
            root = root.child(text_line(
                geo.title.clone(),
                (lg(PAD[0]), y),
                inner,
                p.history_text_in_fg,
                FontWeight::SEMIBOLD,
            ));
            y += line_h;
        }
        if !geo.address.is_empty() {
            root = root.child(text_line(
                geo.address.clone(),
                (lg(PAD[0]), y),
                inner,
                p.msg_in_date_fg,
                FontWeight::NORMAL,
            ));
        }
        root.into_any_element()
    }

    /// `Contact::draw`: a box with the userpic, the name and the phone.
    /// `Call::draw`: the title, the arrow and the status under it, the call
    /// button at the right; a click calls back (calls are not here yet).
    fn render_call(
        &self,
        call: &crate::bridge::CallLine,
        (w, h): (f32, f32),
        (out, top): (bool, bool),
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let top_minus = if top { 0. } else { lg(FILE_TOP_MINUS) };
        let (name_fg, status_fg, icon_fg) = if out {
            (
                p.history_file_name_out_fg,
                p.media_out_fg,
                p.msg_file_out_bg,
            )
        } else {
            (p.history_file_name_in_fg, p.media_in_fg, p.msg_file_in_bg)
        };
        let arrow_fg = if call.missed {
            p.history_call_arrow_missed_in_fg
        } else if out {
            p.history_call_arrow_out_fg
        } else {
            p.history_call_arrow_in_fg
        };
        let arrow = if out {
            Icon::CallArrowOut
        } else {
            Icon::CallArrowIn
        };
        let button = call_icon(call);
        let font = scale::font(FONT);
        let text_w = (w
            - lg(CALL_LEFT)
            - lg(CALL_ICON_SKIP)
            - crate::icons::icon_width(button, window)
            - lg(CALL_ICON_POSITION.0))
        .max(0.);
        div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .text_size(font.size)
            .line_height(font.line_height())
            .child(
                div()
                    .absolute()
                    .left(gpui::px(lg(CALL_LEFT)))
                    .top(gpui::px(lg(CALL_TOP) - top_minus))
                    .w(gpui::px(text_w))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(name_fg))
                    .child(crate::one_line::one_line(call.title.clone())),
            )
            .child(
                div()
                    .absolute()
                    .left(gpui::px(lg(CALL_LEFT)))
                    .top(gpui::px(lg(CALL_STATUS_TOP) - top_minus))
                    .flex()
                    .text_color(c(status_fg))
                    .child(
                        div()
                            .flex_none()
                            .relative()
                            .left(gpui::px(lg(CALL_ARROW_POSITION.0)))
                            .top(gpui::px(lg(CALL_ARROW_POSITION.1)))
                            .mr(gpui::px(lg(CALL_STATUS_SKIP)))
                            .child(icon(arrow, arrow_fg, window)),
                    )
                    .child(div().whitespace_nowrap().child(call.status.clone())),
            )
            .child(
                div()
                    .absolute()
                    .right(gpui::px(lg(CALL_ICON_POSITION.0)))
                    .top(gpui::px(lg(CALL_ICON_POSITION.1) - top_minus))
                    .child(icon(button, icon_fg, window)),
            )
            .into_any_element()
    }

    fn render_contact(
        &self,
        contact: &tdr_data::media::ContactView,
        (w, h): (f32, f32),
        (out, top, bottom): (bool, bool, bool),
        _window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let (pl, pt, pr, pb) = page_box_padding((top, bottom));
        let line_h = scale::font(FONT).height;
        let name = format!("{} {}", contact.first_name, contact.last_name)
            .trim()
            .to_string();
        let color = if contact.user_id != 0 {
            crate::bridge::color_index(contact.user_id)
        } else {
            0
        };
        let (bar, name_fg) = if out {
            (p.msg_out_reply_bar_color, p.msg_out_service_fg)
        } else {
            let c = super::name_color(p, color);
            (c, c)
        };
        let text_fg = if out {
            p.history_text_out_fg
        } else {
            p.history_text_in_fg
        };
        let box_w = w - pl - pr;
        let photo = lg(CONTACT_PHOTO);
        let line_left = lg(PAGE_PADDING[0]) + photo + lg(PAGE_PADDING[0]);
        let line_w = box_w - line_left - lg(PAGE_PADDING[2]);
        let initials = name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(2)
            .collect::<String>()
            .to_uppercase();
        let top_y = lg(PAGE_PADDING[1]);
        let text_top = top_y + (photo - 2. * line_h) / 2.;
        div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .text_size(scale::font(FONT).size)
            .child(
                div()
                    .absolute()
                    .left(gpui::px(pl))
                    .top(gpui::px(pt))
                    .w(gpui::px(box_w))
                    .h(gpui::px(h - pt - pb))
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                crate::rich_text::paint_quote_box(bounds, bar, false, window);
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(gpui::px(lg(PAGE_PADDING[0])))
                            .top(gpui::px(top_y))
                            .child(self.userpic(
                                CONTACT_PHOTO,
                                (contact.user_id != 0).then(|| PeerKey::user(contact.user_id)),
                                None,
                                &initials,
                                color,
                                false,
                            )),
                    )
                    .child(text_line(
                        name,
                        (line_left, text_top),
                        line_w,
                        name_fg,
                        FontWeight::SEMIBOLD,
                    ))
                    .children(
                        (contact.user_id != 0)
                            .then(|| box_button("MESSAGE", (box_w, h - pt - pb), name_fg)),
                    )
                    .child(text_line(
                        contact.phone.clone(),
                        (line_left, text_top + line_h),
                        line_w,
                        text_fg,
                        FontWeight::NORMAL,
                    )),
            )
            .into_any_element()
    }

    /// Media this client draws as a simple card: a title and lines in a box.
    #[allow(clippy::too_many_arguments)]
    fn render_card(
        &self,
        key: (PeerKey, i32),
        (title, lines, status): (&str, &[String], Option<&(String, String)>),
        photo: Option<&PhotoRef>,
        card: bool,
        (w, h): (f32, f32),
        (out, top, bottom): (bool, bool, bool),
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let (pl, pt, pr, pb) = page_box_padding((top, bottom));
        let line_h = scale::font(FONT).height;
        let (bar, title_fg) = if out {
            (p.msg_out_reply_bar_color, p.msg_out_service_fg)
        } else {
            (p.msg_in_reply_bar_color, p.msg_in_service_fg)
        };
        let text_fg = if out {
            p.history_text_out_fg
        } else {
            p.history_text_in_fg
        };
        let box_w = w - pl - pr;
        let (inner, left, mut y) = if card {
            (
                box_w - lg(PAGE_PADDING[0]) - lg(PAGE_PADDING[2]),
                lg(PAGE_PADDING[0]),
                lg(PAGE_PADDING[1]),
            )
        } else {
            (box_w, 0., 0.)
        };
        let mut boxed = div()
            .absolute()
            .left(gpui::px(pl))
            .top(gpui::px(pt))
            .w(gpui::px(box_w))
            .h(gpui::px(h - pt - pb))
            .text_size(scale::font(FONT).size)
            .when(card, |d| {
                d.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            crate::rich_text::paint_quote_box(bounds, bar, false, window);
                        },
                    )
                    .absolute()
                    .size_full(),
                )
            })
            .when(card, |d| {
                d.child(text_line(
                    title.to_string(),
                    (left, y),
                    inner,
                    title_fg,
                    FontWeight::SEMIBOLD,
                ))
            });
        if !card {
            // `Invoice::selectedText`: the title and the description are one text
            // to select.
            let (text, height) =
                self.render_invoice_text(key, title, lines, (out, title_fg), inner, window);
            boxed = boxed.child(
                div()
                    .absolute()
                    .left(gpui::px(left))
                    .top(gpui::px(y))
                    .w(gpui::px(inner))
                    .child(text),
            );
            y += height;
        } else {
            y += line_h;
        }
        for l in lines.iter().filter(|_| card) {
            for line in wrap(window, l, FONT, FontWeight::NORMAL, inner, 6) {
                boxed = boxed.child(text_line(
                    line,
                    (left, y),
                    inner,
                    text_fg,
                    FontWeight::NORMAL,
                ));
                y += line_h;
            }
        }
        let status = status.map(|(amount, label)| {
            div()
                .flex()
                .whitespace_nowrap()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(amount.clone()),
                )
                .child(format!("\u{a0}{label}"))
        });
        if let Some(photo) = photo {
            let (pw, ph) = if card {
                (inner, photo_height(photo.dimensions(), inner, inner, 0.))
            } else {
                self.bubbleless_size(&Plan::Photo(photo.clone()), inner)
            };
            boxed = boxed.child(
                div()
                    .absolute()
                    .left(gpui::px(left))
                    .top(gpui::px(y + lg(MEDIA_IN_BUBBLE_SKIP)))
                    .child(self.render_photo(
                        photo,
                        (pw, ph),
                        Corners::all(gpui::px(lg(THUMB_RADIUS))),
                        window,
                    ))
                    // Its texts are the message's size in the time's pill.
                    .children(status.map(|status| {
                        let at = lg(DATE_IMG_DELTA);
                        let pad = (lg(DATE_IMG_PADDING.0), lg(DATE_IMG_PADDING.1));
                        div()
                            .absolute()
                            .left(gpui::px(at))
                            .top(gpui::px(at))
                            .px(gpui::px(pad.0))
                            .h(gpui::px(scale::font(DATE_FONT).height + 2. * pad.1))
                            .rounded(gpui::px(lg(6.)))
                            .bg(c(p.msg_date_img_bg))
                            .text_color(c(p.msg_date_img_fg))
                            .line_height(scale::font(FONT).line_height())
                            .child(status.pt(gpui::px(pad.1)))
                    })),
            );
        } else if let Some(status) = status {
            boxed = boxed.child(
                status
                    .absolute()
                    .left(gpui::px(left))
                    .top(gpui::px(y + lg(MEDIA_IN_BUBBLE_SKIP)))
                    .line_height(scale::font(FONT).line_height())
                    .text_color(c(text_fg)),
            );
        }
        div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .child(boxed)
            .into_any_element()
    }
}

impl MainView {
    /// An invoice's title and description, selected as a message's text; its
    /// height.
    fn render_invoice_text(
        &self,
        key: (PeerKey, i32),
        title: &str,
        lines: &[String],
        (out, title_fg): (bool, Color),
        width: f32,
        window: &Window,
    ) -> (AnyElement, f32) {
        let mut text = title.to_string();
        for l in lines.iter().filter(|l| !l.is_empty()) {
            text.push('\n');
            text.push_str(l);
        }
        let entities = [crate::rich_text::TextEntity {
            range: 0..title.len(),
            kind: crate::rich_text::Kind::Bold,
        }];
        let measured = self.rich_measured(key, &text, &entities, window);
        let layout = self.rich_layout_flush(key, &measured, width, (0., 0.), true);
        let height = layout.height;
        let author = (self.messages.iter().find(|m| m.id == key.1)).map_or(0, |m| m.author.color);
        let colors = self.text_colors_of(out, author, false);
        let (mut state, dragging) = self.text_state(key);
        state.tints = Some(std::rc::Rc::new(vec![(0..title.len(), c(title_fg).into())]));
        let (view, handler_layout) = (self.me.clone(), layout.clone());
        let element = crate::rich_text::view(
            gpui::SharedString::from(format!("invoice-text-{}-{}", key.0.id, key.1)),
            layout,
            colors,
            state,
            dragging,
            move |event, window, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.on_text_event(key, &handler_layout, event, window, cx);
                });
            },
        );
        let element = div()
            .relative()
            .child(element)
            .child(self.select.track(key.1, super::selection::Part::Text(key)))
            .into_any_element();
        (element, height)
    }
}

/// How wide an invoice's status is.
fn status_width((amount, label): &(String, String), window: &Window) -> f32 {
    let label = format!("\u{a0}{label}");
    text_width(window, amount, FONT, FontWeight::SEMIBOLD)
        + text_width(window, &label, FONT, FontWeight::NORMAL)
}

/// The time over media (`Message::drawInfo`): views, the time, the checks on
/// a rounded pill, `inset` from the media's bottom right corner.
pub(super) fn render_info_pill(
    info: &InfoLine,
    kind: InfoOver,
    p: &tdr_theme::Palette,
    window: &Window,
) -> gpui::Div {
    let (bg, fg) = match kind {
        InfoOver::Image => (p.msg_date_img_bg, p.msg_date_img_fg),
        InfoOver::Background => (p.msg_service_bg, p.msg_service_fg),
    };
    let font = scale::font(DATE_FONT);
    let (px_, py) = (lg(DATE_IMG_PADDING.0), lg(DATE_IMG_PADDING.1));
    div()
        .flex()
        .flex_none()
        .items_center()
        .px(gpui::px(px_))
        .py(gpui::px(py))
        .rounded(gpui::px(lg(6.)))
        .bg(c(bg))
        .text_size(font.size)
        .line_height(font.line_height())
        .text_color(c(fg))
        .whitespace_nowrap()
        .children(info.views.clone().map(|v| {
            div()
                .flex()
                .items_center()
                .pr(gpui::px(lg(8.)))
                .child(icon(Icon::HistoryViews, fg, window))
                .child(v)
        }))
        // `historyPinInvertedIcon`.
        .when(info.pinned, |d| {
            d.child(div().flex_none().w(gpui::px(lg(24.))).child(icon(
                Icon::HistoryPin,
                fg,
                window,
            )))
        })
        .child(info.time.clone())
        .children(info.read.map(|read| {
            div().pl(gpui::px(lg(4.))).child(icon(
                if info.sending {
                    Icon::HistorySending
                } else if read {
                    Icon::HistoryReceived
                } else {
                    Icon::HistorySent
                },
                fg,
                window,
            ))
        }))
}

/// A one-line label at (`x`, `y`) `w` wide.
fn text_line(
    text: String,
    (x, y): (f32, f32),
    w: f32,
    color: Color,
    weight: FontWeight,
) -> AnyElement {
    div()
        .absolute()
        .left(gpui::px(x))
        .top(gpui::px(y))
        .w(gpui::px(w.max(1.)))
        .h(scale::font(FONT).line_height())
        .font_weight(weight)
        .text_color(c(color))
        .child(one_line(text))
        .into_any_element()
}

/// A dark pill with a status text at (`x`, `y`) from the top left
/// (`Gif::drawCornerStatus` / the round video's duration).
fn date_pill(text: String, (x, y): (f32, f32), bg: Color, fg: Color, _small: bool) -> gpui::Div {
    let font = scale::font(DATE_FONT);
    div()
        .absolute()
        .left(gpui::px(x))
        .top(gpui::px(y))
        .px(gpui::px(lg(DATE_IMG_PADDING.0)))
        .py(gpui::px(lg(DATE_IMG_PADDING.1)))
        .rounded(gpui::px(lg(6.)))
        .bg(c(bg))
        .text_size(font.size)
        .line_height(font.line_height())
        .text_color(c(fg))
        .whitespace_nowrap()
        .child(text)
}

/// `PaintVideoCornerStatus` without the download: the text on
/// `msgDateImgBg`, the mute icon after it (`historyVideoMuteSize`).
fn corner_status(text: String, mute: bool, p: &tdr_theme::Palette, window: &Window) -> AnyElement {
    let pill = date_pill(
        text,
        (lg(DATE_IMG_DELTA), lg(DATE_IMG_DELTA)),
        p.msg_date_img_bg,
        p.msg_date_img_fg,
        true,
    );
    if !mute {
        return pill.into_any_element();
    }
    pill.flex()
        .items_center()
        .child(
            div()
                .flex_none()
                .w(gpui::px(lg(VIDEO_MUTE_SIZE)))
                .flex()
                .justify_center()
                .child(icon(Icon::VideoMute, p.history_file_thumb_icon_fg, window)),
        )
        .into_any_element()
}

/// `PaintVideoCornerStatus` with `download`: the download button
/// (`historyVideoDownloadSize`) at its left, the duration over the size.
fn corner_download_status(
    (time, size): (String, String),
    loading: Option<(usize, usize)>,
    click: Option<AnyElement>,
    p: &tdr_theme::Palette,
    window: &Window,
) -> AnyElement {
    let font = scale::font(13.);
    let pad = (lg(DATE_IMG_PADDING.0), lg(DATE_IMG_PADDING.1));
    let side = lg(VIDEO_DOWNLOAD_SIZE);
    div()
        .absolute()
        .left(gpui::px(lg(DATE_IMG_DELTA)))
        .top(gpui::px(lg(DATE_IMG_DELTA)))
        .h(gpui::px(side + 2. * pad.1))
        .pl(gpui::px(pad.1))
        .pr(gpui::px(pad.0))
        .rounded(gpui::px(lg(6.)))
        .bg(c(p.msg_date_img_bg))
        .flex()
        .items_center()
        .child(
            div()
                .relative()
                .flex_none()
                .size(gpui::px(side))
                .flex()
                .items_center()
                .justify_center()
                .child(match loading {
                    Some((ready, total)) => radial_circle(
                        side,
                        ready,
                        total,
                        (p.msg_date_img_bg, p.history_file_thumb_icon_fg),
                        window,
                    ),
                    None => icon(Icon::VideoDownload, p.history_file_thumb_icon_fg, window)
                        .into_any_element(),
                })
                .children(click),
        )
        .child(
            div()
                .ml(gpui::px(pad.1))
                .flex()
                .flex_col()
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(p.msg_date_img_fg))
                .whitespace_nowrap()
                .child(time)
                .child(size),
        )
        .into_any_element()
}

/// `historyVideoDownloadSize`, `historyVideoMuteSize`.
const VIDEO_DOWNLOAD_SIZE: f32 = 44.;
const VIDEO_MUTE_SIZE: f32 = 22.;

struct PageLayout {
    height: f32,
    box_w: f32,
    site: Option<String>,
    title_lines: Vec<String>,
    desc_lines: Vec<String>,
    small_photo: Option<f32>,
    large: Option<(f32, f32)>,
    /// `PageToPhrase`: the button at the box's bottom.
    button: Option<&'static str>,
}

/// `HasButton` and `PageToPhrase`: what the button under a link preview says.
fn page_button(page: &tdr_data::media::WebPageView) -> Option<&'static str> {
    if page.iv {
        return Some("INSTANT VIEW");
    }
    if page.gift.is_some() {
        return Some("VIEW COLLECTIBLE");
    }
    Some(match page.kind.as_str() {
        "telegram_message" => "VIEW MESSAGE",
        "telegram_megagroup" | "telegram_chat" => "VIEW GROUP",
        "telegram_channel" => "VIEW CHANNEL",
        "telegram_megagroup_request" | "telegram_chat_request" | "telegram_channel_request" => {
            "REQUEST TO JOIN"
        }
        "telegram_channel_boost" | "telegram_group_boost" => "BOOST",
        "telegram_giftcode" => "OPEN",
        "telegram_user" => "SEND MESSAGE",
        "telegram_voicechat" => "VIDEO CHAT",
        "telegram_livestream" => "LIVE STREAM",
        "telegram_call" => "JOIN CALL",
        "telegram_botapp" => "LAUNCH",
        "telegram_theme" if page.document.is_some() => "VIEW THEME",
        "telegram_story" if page.photo.is_some() || page.document.is_some() => "VIEW STORY",
        "telegram_background" if page.document.is_some() => "VIEW WALLPAPER",
        "telegram_stickerset" => {
            if page.emoji_set {
                "VIEW EMOJI"
            } else {
                "VIEW STICKERS"
            }
        }
        _ => return None,
    })
}

/// The button at the bottom of a box (`historyPageButtonHeight`): a line
/// over it, the text in the middle.
fn box_button(text: &str, (box_w, box_h): (f32, f32), color: Color) -> AnyElement {
    let height = lg(PAGE_BUTTON_HEIGHT);
    let mut line = c(color);
    line.a *= 0.25;
    div()
        .absolute()
        .left_0()
        .top(gpui::px(box_h - height))
        .w(gpui::px(box_w))
        .h(gpui::px(height))
        .child(
            div()
                .absolute()
                .left(gpui::px(lg(PAGE_PADDING[0])))
                .right(gpui::px(lg(PAGE_PADDING[2])))
                .top_0()
                .h(gpui::px(lg(1.)))
                .bg(line),
        )
        .child(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(color))
                .child(text.to_string()),
        )
        .into_any_element()
}

/// `WebPage::inBubblePadding`: the bubble's padding around the box where the
/// box touches its edges, room for the time under it at the bottom.
fn page_box_padding((top, bottom): (bool, bool)) -> (f32, f32, f32, f32) {
    let date = scale::font(DATE_FONT).height;
    (
        lg(PAD[0]),
        if top { lg(PAD[0]) } else { 0. },
        lg(PAD[2]),
        if bottom { lg(PAD[0]) + date } else { 0. },
    )
}

/// A playing video's frame, cropped to cover the media's place.
pub(super) fn frame_canvas(
    image: Arc<RenderImage>,
    (w, h): (u32, u32),
    corners: Corners<Pixels>,
) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            paint_cover(window, bounds, corners, image.clone(), (w as f32, h as f32));
        },
    )
    .size_full()
    .into_any_element()
}

enum BlurSource<'a> {
    Inline(&'a [u8]),
    Picture(&'a Arc<RenderImage>),
}

/// `Images::Blur` of a small picture (an inline thumbnail is a JPEG: RGBA,
/// swapped to BGRA; a decoded picture already is BGRA).
pub(super) fn blur_rgba(small: image::RgbaImage, swap: bool) -> Arc<RenderImage> {
    let (w, h) = small.dimensions();
    let up = image::imageops::resize(
        &small,
        (w * 3).max(1),
        (h * 3).max(1),
        image::imageops::FilterType::Triangle,
    );
    let mut blurred = image::imageops::blur(&up, 4.);
    if swap {
        for px in blurred.pixels_mut() {
            px.0.swap(0, 2);
        }
    }
    Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        blurred
    )]))
}

/// Paints `image` (`iw` x `ih` device pixels) cropped to fill `bounds`.
pub(super) fn paint_cover(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    corners: Corners<Pixels>,
    image: Arc<RenderImage>,
    (iw, ih): (f32, f32),
) {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    if w <= 0. || h <= 0. || iw <= 0. || ih <= 0. {
        return;
    }
    let scale = (w / iw).max(h / ih);
    let (sw, sh) = (w / scale, h / scale);
    // One texel in from the edges: linear filtering never reaches the atlas
    // neighbours.
    let inset = 1.;
    let sx = ((iw - sw) / 2.).max(inset);
    let sy = ((ih - sh) / 2.).max(inset);
    let source = Bounds::new(
        point(
            DevicePixels(sx.round() as i32),
            DevicePixels(sy.round() as i32),
        ),
        gpui::size(
            DevicePixels((sw.min(iw - 2. * inset)).round().max(1.) as i32),
            DevicePixels((sh.min(ih - 2. * inset)).round().max(1.) as i32),
        ),
    );
    let _ = window.paint_image_cropped(bounds, corners, image, 0, source);
}

/// A video frame covering `bounds` (the profile photo's video).
pub(super) fn paint_frame_cover(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    corners: Corners<Pixels>,
    image: Arc<RenderImage>,
    (w, h): (u32, u32),
) {
    paint_cover(window, bounds, corners, image, (w as f32, h as f32));
}

/// `PaintVideoTimestampMark`: a line at the media's bottom, the played part in
/// `windowBgActive`, the rest in `mediaviewPlaybackProgressFg`, its ends
/// following the bottom corners.
fn paint_timestamp_mark(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    corners: Corners<Pixels>,
    progress: f32,
    (played, rest): (gpui::Rgba, gpui::Rgba),
) {
    let line = gpui::px(lg(VIDEO_TIMESTAMP_LINE));
    let (rl, rr) = (corners.bottom_left, corners.bottom_right);
    let w = bounds.size.width;
    if bounds.size.height <= line || w <= rl + rr || progress > 1. {
        return;
    }
    let used = w - rl - rr;
    let edge = rl + used * progress;
    let top = bounds.origin.y + bounds.size.height - line;
    let x = bounds.origin.x;
    if edge > gpui::px(0.) {
        let clip = Bounds::new(point(x, top), gpui::size(edge, line));
        window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
            window.paint_quad(
                gpui::fill(
                    Bounds::new(
                        point(x, top - rl * 2.),
                        gpui::size(edge + rl, line + rl * 2.),
                    ),
                    played,
                )
                .corner_radii(rl),
            );
        });
    }
    if w - edge > gpui::px(0.) {
        let left = x + edge;
        let clip = Bounds::new(point(left, top), gpui::size(w - edge, line));
        window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
            window.paint_quad(
                gpui::fill(
                    Bounds::new(
                        point(left - rr, top - rr * 2.),
                        gpui::size(w - edge + rr, line + rr * 2.),
                    ),
                    rest,
                )
                .corner_radii(rr),
            );
        });
    }
}

/// `PaintWaveform`: the bars of a voice message, played part `progress`.
/// `FillWaveform`: a transcribed round video has no waveform, it gets a
/// random one (random once per document here too, the same every frame).
fn round_waveform(id: i64) -> Vec<u8> {
    let mut seed = id as u64 ^ 0x9e37_79b9_7f4a_7c15;
    let mut next = move || {
        // splitmix64
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) & 0xff) as u8
    };
    let mut wave = vec![0u8; WAVE_SAMPLES];
    for i in (1..WAVE_SAMPLES).step_by(2) {
        let (low, high) = (next(), next());
        let peak = high % 31;
        wave[i - 1] = peak.saturating_sub(low % 3 + 2);
        wave[i] = peak;
    }
    wave
}

/// The bars of a waveform `width` wide: the left, the top and the height of each.
fn waveform_bars(width: f32, waveform: &[u8]) -> Vec<(f32, f32, f32)> {
    let bar = lg(WAVE_BAR);
    let step = bar + lg(WAVE_SKIP);
    let samples = if waveform.is_empty() {
        WAVE_SAMPLES
    } else {
        waveform.len()
    };
    // As many bars as fit: tdesktop stops at one per sample (the waveform
    // then ends short of a bubble widened by its text); more bars than
    // samples are drawn between them.
    let count = ((width / step).floor() as usize).max(1);
    let max_value = waveform.iter().copied().max().unwrap_or(0) as f32 + 1.;
    let delta = lg(WAVE_MAX) - lg(WAVE_MIN);
    let sample = |i: usize| waveform.get(i.min(samples - 1)).copied().unwrap_or(0) as f32;
    (0..count)
        .map(|k| {
            let value = if count <= samples {
                // Each bar takes the peak of its share of the samples.
                let from = k * samples / count;
                let to = ((k + 1) * samples / count).max(from + 1);
                waveform
                    .get(from..to.min(waveform.len()))
                    .and_then(|s| s.iter().max())
                    .copied()
                    .unwrap_or(0) as f32
            } else {
                // Between the two nearest samples.
                let at = (k as f32 + 0.5) * samples as f32 / count as f32 - 0.5;
                let i = at.max(0.).floor() as usize;
                let f = (at - i as f32).clamp(0., 1.);
                sample(i) + (sample(i + 1) - sample(i)) * f
            };
            let bar_value = (value * delta + max_value / 2.) / max_value;
            let top = lg(1.) + (lg(WAVE_MAX) - bar_value) / 2.;
            (k as f32 * step, top, lg(WAVE_MIN) + bar_value)
        })
        .collect()
}

/// The part of a bar from `from` to `till`.
fn paint_bar(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    (top, height): (f32, f32),
    (from, till): (f32, f32),
    color: gpui::Rgba,
) {
    if till > from && color.a > 0. {
        let origin = bounds.origin + point(gpui::px(from), gpui::px(top));
        let size = gpui::size(gpui::px(till - from), gpui::px(height));
        window.paint_quad(gpui::fill(Bounds::new(origin, size), color));
    }
}

/// Returns the last bar with a played part: its left, top, width and height.
pub(super) fn paint_waveform(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    waveform: &[u8],
    active: gpui::Rgba,
    inactive: gpui::Rgba,
    progress: f32,
) -> Option<(f32, f32, f32, f32)> {
    let width = f32::from(bounds.size.width);
    // Whole device pixels: the bar being played has both colors.
    let active_w = (width * progress * scale::get()).round() / scale::get();
    let bar = lg(WAVE_BAR);
    let mut edge = None;
    for (left, top, height) in waveform_bars(width, waveform) {
        let middle = active_w.clamp(left, left + bar);
        paint_bar(window, bounds, (top, height), (left, middle), active);
        paint_bar(
            window,
            bounds,
            (top, height),
            (middle, left + bar),
            inactive,
        );
        if left < active_w {
            edge = Some((left, top, bar, height));
        }
    }
    edge
}

/// The bars between the place played and the one under the mouse, tinted.
fn paint_waveform_hover(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    waveform: &[u8],
    active: gpui::Rgba,
    progress: f32,
    hover: f32,
) {
    let width = f32::from(bounds.size.width);
    let (from, till) = (width * progress.min(hover), width * progress.max(hover));
    let bar = lg(WAVE_BAR);
    let color = gpui::Rgba { a: 0.3, ..active };
    for (left, top, height) in waveform_bars(width, waveform) {
        let part = (left.max(from), (left + bar).min(till));
        paint_bar(window, bounds, (top, height), part, color);
    }
}

/// The transcribe button's room; a message to be played once has none.
fn transcribe_width(doc: &DocRef) -> f32 {
    if doc.once {
        0.
    } else {
        lg(TRANSCRIBE_SKIP + TRANSCRIBE_SIZE.0)
    }
}

/// `DownscaledSize`: within `max_w` x `max_h`, aspect kept.
fn downscale((w, h): (f32, f32), max_w: f32, max_h: f32) -> (f32, f32) {
    if w <= 0. || h <= 0. {
        return (max_w, max_h);
    }
    let k = (max_w / w).min(max_h / h).min(1.);
    ((w * k).round().max(1.), (h * k).round().max(1.))
}

/// `CountDesiredMediaSize`: the photo's size in the chat's pixels within
/// `maxMediaSize`.
fn photo_desired((w, h): (i32, i32)) -> (f32, f32) {
    let (w, h) = (w as f32, h as f32);
    downscale((w, h), lg(MAX_MEDIA_SIZE), lg(MAX_MEDIA_SIZE))
}

/// `CountMediaSize`: at most `width` wide.
fn media_size((w, h): (f32, f32), width: f32) -> (f32, f32) {
    if w <= width {
        (w, h)
    } else {
        (width, (h * width / w).max(1.))
    }
}

/// `CountPhotoMediaSize`.
fn photo_media_size(desired: (f32, f32), width: f32, max_width: f32) -> (f32, f32) {
    let (w, h) = media_size(desired, width.min(max_width));
    if h <= width {
        (w, h)
    } else {
        ((w * width / h).max(1.), width)
    }
}

/// `Photo::countCurrentSize` in a bubble `w` wide (the caption may widen it).
/// `avail`: the width the message may take (`countCurrentSize`'s
/// `newWidth`): the picture's height comes from it, then the bubble's width
/// `w` (its caption may widen it) shows more of it when little would be cut
/// (`adjustHeightForLessCrop`: a phone screenshot under a caption is tall).
fn photo_height(dims: (i32, i32), w: f32, avail: f32, caption_w: f32) -> f32 {
    let desired = photo_desired(dims);
    let original = (dims.0 as f32, dims.1 as f32);
    // `countOptimalSize`'s `maxWidth` and `minHeight`.
    let max_width = desired
        .0
        .max(lg(PHOTO_BUBBLE_MIN_WIDTH))
        .max(desired.1)
        .max(caption_w.min(lg(super::MSG_MAX_WIDTH)))
        .min(lg(super::MSG_MAX_WIDTH));
    let min_height = adjust_for_less_crop(original, (max_width, desired.1.max(lg(MIN_PHOTO_SIZE))));
    let (_, h) = photo_media_size(desired, avail, max_width);
    let h = adjust_for_less_crop(original, (w, h.max(lg(MIN_PHOTO_SIZE))));
    if w >= max_width { h.min(min_height) } else { h }
}

/// The media of an article's block at `width` or less, as `Plan`s have it
/// (`LayoutFramedMediaBlockGeometry`: a picture is at most twice its own size).
pub(super) fn article_media_size(views: &[MediaView], width: f32) -> (f32, f32) {
    let framed = |(dw, dh): (f32, f32)| {
        let w = if dw > 0. {
            width.min(2. * lg(dw))
        } else {
            width
        };
        let (_, h) = photo_media_size((lg(dw), lg(dh)), w, w);
        let h = adjust_for_less_crop((dw, dh), (w, h.max(lg(MIN_PHOTO_SIZE))));
        (w, h)
    };
    match views {
        [MediaView::Photo { photo, .. }] => {
            let (w, h) = photo.dimensions();
            framed((w as f32, h as f32))
        }
        [MediaView::Document { doc, .. }] if matches!(doc.kind, DocKind::Video | DocKind::Gif) => {
            framed(video_dims(doc))
        }
        [MediaView::Document { doc, .. }] => {
            let l = file_layout(doc);
            (width, lg(l.padding[1]) + lg(l.thumb) + lg(l.padding[3]))
        }
        _ => {
            let parts: Vec<Arc<MediaView>> = views.iter().cloned().map(Arc::new).collect();
            (width, album_layout(&parts, width).1)
        }
    }
}

/// The bubble's width an article's media asks for, at most `most`.
pub(super) fn article_media_width(views: &[MediaView], most: f32) -> f32 {
    match views {
        [MediaView::Document { doc, .. }] if !matches!(doc.kind, DocKind::Video | DocKind::Gif) => {
            most.min(lg(MAX_MEDIA_SIZE))
        }
        _ => article_media_size(views, most).0,
    }
}

/// `adjustHeightForLessCrop`: as tall as the picture at that width when
/// it could be cropped to the current size (`FrameResizeMayExpand`).
fn adjust_for_less_crop((dw, dh): (f32, f32), (w, h): (f32, f32)) -> f32 {
    if dw <= 0. || dh <= 0. || !frame_resize_may_expand((w, h), (dw, dh)) {
        return h;
    }
    h.max(w * dh / dw)
}

/// `DecideFrameResize`: covering `outer` cuts only its top and bottom, and
/// at most `1 - n / d` of its height.
fn frame_resize_expands((w, h): (f32, f32), (iw, ih): (f32, f32), (n, d): (f32, f32)) -> bool {
    if w <= 0. || h <= 0. || iw <= 0. || ih <= 0. {
        return false;
    }
    let scale = (w / iw).max(h / ih);
    let (bw, bh) = (iw * scale, ih * scale);
    // (Within a pixel: sizes here are rounded to device pixels separately.)
    bw <= w + 1. && bh * n <= h * d
}

/// `FrameResizeMayExpand` (3/4, less a pixel of the smallest side).
fn frame_resize_may_expand(outer: (f32, f32), original: (f32, f32)) -> bool {
    let min = outer.0.min(outer.1).min(original.0).min(original.1);
    if 2. * 3. * min < 2. * 4. + 4. * min {
        return false;
    }
    frame_resize_expands(outer, original, (3. * min - 4., 4. * min))
}

/// `Gif::videoSize`: its dimensions, else its thumbnail's (logical).
fn video_dims(doc: &DocRef) -> (f32, f32) {
    let (w, h) = if doc.w > 0 && doc.h > 0 {
        (doc.w as f32, doc.h as f32)
    } else if let Some(t) = doc.thumb() {
        (t.w as f32, t.h as f32)
    } else {
        (1., 1.)
    };
    (lg(w), lg(h))
}

/// `Gif::countThumbSize`: within `maxMediaSize` (videos) or `maxGifSize`.
fn video_size(doc: &DocRef) -> (f32, f32) {
    let (w, h) = video_dims(doc);
    let max = if doc.kind == DocKind::Gif {
        lg(MAX_GIF_SIZE)
    } else {
        lg(MAX_MEDIA_SIZE)
    };
    downscale((w, h), max, max)
}

/// A part's place in an album: x, y, width, height and its outer sides.
pub(super) type Cell4 = (f32, f32, f32, f32, Sides);

/// The sides of an album's part that are the album's edges.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Sides {
    top: bool,
    bottom: bool,
    left: bool,
    right: bool,
}

impl Sides {
    /// A part is rounded where the album's corner is.
    pub(super) fn corners(self, radius: Pixels) -> Corners<Pixels> {
        let at = |on: bool| if on { radius } else { gpui::px(0.) };
        Corners {
            top_left: at(self.top && self.left),
            top_right: at(self.top && self.right),
            bottom_left: at(self.bottom && self.left),
            bottom_right: at(self.bottom && self.right),
        }
    }
}

/// `Ui::LayoutMediaGroup` at `historyGroupWidthMax`, scaled to `width`
/// (`GroupedMedia::countCurrentSize`): each part's place and sides, and the
/// album's height.
fn album_layout(parts: &[Arc<MediaView>], width: f32) -> (Vec<Cell4>, f32) {
    scaled_layout(album_natural(parts), width)
}

/// The same for pictures of these sizes (the "Send files" box).
pub(super) fn sizes_layout(sizes: &[(f32, f32)], width: f32) -> (Vec<Cell4>, f32) {
    let max = lg(MAX_MEDIA_SIZE);
    let layout = layout_media_group(sizes, max, lg(GROUP_WIDTH_MIN), lg(GROUP_SKIP));
    scaled_layout(layout, width)
}

fn scaled_layout(layout: Vec<Cell4>, width: f32) -> (Vec<Cell4>, f32) {
    // `GroupedMedia::countCurrentSize`: scaled from its own width.
    let natural = layout
        .iter()
        .map(|(x, _, w, _, _)| x + w)
        .fold(1f32, f32::max);
    let factor = width / natural;
    let spacing_initial = lg(GROUP_SKIP);
    let spacing = (spacing_initial * factor).round();
    let mut out = Vec::with_capacity(layout.len());
    let mut height = 0f32;
    for (x, y, w, h, sides) in layout {
        let right = x + w + if sides.right { 0. } else { spacing_initial };
        let bottom = y + h + if sides.bottom { 0. } else { spacing_initial };
        let left = (x * factor).round();
        let top = (y * factor).round();
        let cw = (right * factor).round() - left - if sides.right { 0. } else { spacing };
        let ch = (bottom * factor).round() - top - if sides.bottom { 0. } else { spacing };
        height = height.max(top + ch);
        out.push((left, top, cw, ch, sides));
    }
    (out, height)
}

/// The album's own width (`GroupedMedia::countOptimalSize`: its layout at
/// `historyGroupWidthMax`).
pub(super) fn album_width(parts: &[Arc<MediaView>]) -> f32 {
    album_natural(parts)
        .iter()
        .map(|(x, _, w, _, _)| x + w)
        .fold(1f32, f32::max)
}

/// `Ui::LayoutMediaGroup` of the album's parts at `historyGroupWidthMax`.
fn album_natural(parts: &[Arc<MediaView>]) -> Vec<Cell4> {
    let sizes: Vec<(f32, f32)> = parts
        .iter()
        .map(|p| match p.as_ref() {
            MediaView::Photo { photo, .. } => {
                let (w, h) = photo.dimensions();
                (w as f32, h as f32)
            }
            MediaView::Document { doc, .. } => video_size(doc),
            _ => (1., 1.),
        })
        .collect();
    let max = lg(MAX_MEDIA_SIZE);
    layout_media_group(&sizes, max, lg(GROUP_WIDTH_MIN), lg(GROUP_SKIP))
}

/// `Ui::LayoutMediaGroup` (`Layouter` and `ComplexLayouter`).
fn layout_media_group(
    sizes: &[(f32, f32)],
    max_width: f32,
    min_width: f32,
    spacing: f32,
) -> Vec<Cell4> {
    let count = sizes.len();
    if count == 0 {
        return Vec::new();
    }
    let ratios: Vec<f32> = sizes.iter().map(|(w, h)| w / h.max(1.)).collect();
    let proportions: String = ratios
        .iter()
        .map(|r| {
            if *r > 1.2 {
                'w'
            } else if *r < 0.8 {
                'n'
            } else {
                'q'
            }
        })
        .collect();
    let average = ratios.iter().sum::<f32>() / count as f32;
    let max_height = max_width;
    let max_size_ratio = max_width / max_height;
    let all = Sides {
        top: true,
        bottom: true,
        left: true,
        right: true,
    };
    let sides = |t: bool, b: bool, l: bool, r: bool| Sides {
        top: t,
        bottom: b,
        left: l,
        right: r,
    };
    let round = |v: f32| v.round();
    if count == 1 {
        let w = max_width;
        return vec![(0., 0., w, (sizes[0].1 * w / sizes[0].0).round(), all)];
    }
    if count >= 5 || ratios.iter().any(|r| *r > 2.) {
        return complex_layout(&ratios, average, max_width, min_width, spacing);
    }
    if count == 2 {
        if proportions == "ww" && average > 1.4 * max_size_ratio && ratios[1] - ratios[0] < 0.2 {
            let w = max_width;
            let h = round(
                (w / ratios[0])
                    .min(w / ratios[1])
                    .min((max_height - spacing) / 2.),
            );
            return vec![
                (0., 0., w, h, sides(true, false, true, true)),
                (0., h + spacing, w, h, sides(false, true, true, true)),
            ];
        } else if proportions == "ww" || proportions == "qq" {
            let w = ((max_width - spacing) / 2.).floor();
            let h = round((w / ratios[0]).min(w / ratios[1]).min(max_height));
            return vec![
                (0., 0., w, h, sides(true, true, true, false)),
                (w + spacing, 0., w, h, sides(true, true, false, true)),
            ];
        }
        let minimal = round(min_width * 1.5);
        let second = round(
            (0.4 * (max_width - spacing))
                .max((max_width - spacing) / ratios[0] / (1. / ratios[0] + 1. / ratios[1])),
        )
        .min(max_width - spacing - minimal);
        let first = max_width - second - spacing;
        let h = max_height.min(round((first / ratios[0]).min(second / ratios[1])));
        return vec![
            (0., 0., first, h, sides(true, true, true, false)),
            (
                first + spacing,
                0.,
                second,
                h,
                sides(true, true, false, true),
            ),
        ];
    }
    if count == 3 {
        if proportions.starts_with('n') {
            let first_h = max_height;
            let third_h = round(
                ((max_height - spacing) / 2.)
                    .min(ratios[1] * (max_width - spacing) / (ratios[2] + ratios[1])),
            );
            let second_h = first_h - third_h - spacing;
            let right_w = min_width.max(round(
                ((max_width - spacing) / 2.).min((third_h * ratios[2]).min(second_h * ratios[1])),
            ));
            let left_w = round(first_h * ratios[0]).min(max_width - spacing - right_w);
            return vec![
                (0., 0., left_w, first_h, sides(true, true, true, false)),
                (
                    left_w + spacing,
                    0.,
                    right_w,
                    second_h,
                    sides(true, false, false, true),
                ),
                (
                    left_w + spacing,
                    second_h + spacing,
                    right_w,
                    third_h,
                    sides(false, true, false, true),
                ),
            ];
        }
        let first_w = max_width;
        let first_h = round((first_w / ratios[0]).min((max_height - spacing) * 0.66));
        let second_w = ((max_width - spacing) / 2.).floor();
        let second_h = (max_height - first_h - spacing)
            .min(round((second_w / ratios[1]).min(second_w / ratios[2])));
        let third_w = first_w - second_w - spacing;
        return vec![
            (0., 0., first_w, first_h, sides(true, false, true, true)),
            (
                0.,
                first_h + spacing,
                second_w,
                second_h,
                sides(false, true, true, false),
            ),
            (
                second_w + spacing,
                first_h + spacing,
                third_w,
                second_h,
                sides(false, true, false, true),
            ),
        ];
    }
    // Four.
    if proportions.starts_with('w') {
        let w = max_width;
        let h0 = round((w / ratios[0]).min((max_height - spacing) * 0.66));
        let h = round((max_width - 2. * spacing) / (ratios[1] + ratios[2] + ratios[3]));
        let w0 = min_width.max(round(((max_width - 2. * spacing) * 0.4).min(h * ratios[1])));
        let w2 = round(
            min_width
                .max((max_width - 2. * spacing) * 0.33)
                .max(h * ratios[3]),
        );
        let w1 = w - w0 - w2 - 2. * spacing;
        let h1 = (max_height - h0 - spacing).min(h);
        return vec![
            (0., 0., w, h0, sides(true, false, true, true)),
            (0., h0 + spacing, w0, h1, sides(false, true, true, false)),
            (
                w0 + spacing,
                h0 + spacing,
                w1,
                h1,
                sides(false, true, false, false),
            ),
            (
                w0 + spacing + w1 + spacing,
                h0 + spacing,
                w2,
                h1,
                sides(false, true, false, true),
            ),
        ];
    }
    let h = max_height;
    let w0 = round((h * ratios[0]).min((max_width - spacing) * 0.6));
    let w = round((max_height - 2. * spacing) / (1. / ratios[1] + 1. / ratios[2] + 1. / ratios[3]));
    let h0 = round(w / ratios[1]);
    let h1 = round(w / ratios[2]);
    let h2 = h - h0 - h1 - 2. * spacing;
    let w1 = min_width.max((max_width - w0 - spacing).min(w));
    vec![
        (0., 0., w0, h, sides(true, true, true, false)),
        (w0 + spacing, 0., w1, h0, sides(true, false, false, true)),
        (
            w0 + spacing,
            h0 + spacing,
            w1,
            h1,
            sides(false, false, false, true),
        ),
        (
            w0 + spacing,
            h0 + h1 + 2. * spacing,
            w1,
            h2,
            sides(false, true, false, true),
        ),
    ]
}

/// `ComplexLayouter`: rows of up to three (or four) parts, the attempt
/// whose height is closest to `maxWidth * 4 / 3`.
fn complex_layout(
    ratios: &[f32],
    average: f32,
    max_width: f32,
    min_width: f32,
    spacing: f32,
) -> Vec<Cell4> {
    let ratios: Vec<f32> = ratios
        .iter()
        .map(|r| {
            if average > 1.1 {
                r.clamp(1., 2.75)
            } else {
                r.clamp(0.6667, 1.)
            }
        })
        .collect();
    let count = ratios.len();
    let max_height = max_width * 4. / 3.;
    let multi_height = |offset: usize, n: usize| {
        let sum: f32 = ratios[offset..offset + n].iter().sum();
        (max_width - (n as f32 - 1.) * spacing) / sum
    };
    let mut attempts: Vec<(Vec<usize>, Vec<f32>)> = Vec::new();
    let mut push = |counts: Vec<usize>| {
        let mut heights = Vec::new();
        let mut offset = 0;
        for &n in &counts {
            heights.push(multi_height(offset, n));
            offset += n;
        }
        attempts.push((counts, heights));
    };
    for first in 1..count {
        let second = count - first;
        if first > 3 || second > 3 {
            continue;
        }
        push(vec![first, second]);
    }
    for first in 1..count.saturating_sub(1) {
        for second in 1..count - first {
            let third = count - first - second;
            if third == 0 || first > 3 || second > (if average < 0.85 { 4 } else { 3 }) || third > 3
            {
                continue;
            }
            push(vec![first, second, third]);
        }
    }
    for first in 1..count.saturating_sub(1) {
        for second in 1..count - first {
            for third in 1..(count - first - second).max(1) {
                if first + second + third >= count {
                    continue;
                }
                let fourth = count - first - second - third;
                if first > 3 || second > 3 || third > 3 || fourth > 3 {
                    continue;
                }
                push(vec![first, second, third, fourth]);
            }
        }
    }
    let mut best: Option<(&Vec<usize>, &Vec<f32>)> = None;
    let mut best_diff = 0.;
    for (counts, heights) in &attempts {
        let lines = counts.len();
        let total: f32 = heights.iter().sum::<f32>() + spacing * (lines as f32 - 1.);
        let min_line = heights.iter().copied().fold(f32::MAX, f32::min);
        let bad1 = if min_line < min_width { 1.5 } else { 1. };
        let bad2 = if (1..lines).any(|l| counts[l - 1] > counts[l]) {
            1.5
        } else {
            1.
        };
        let diff = (total - max_height).abs() * bad1 * bad2;
        if best.is_none() || diff < best_diff {
            best = Some((counts, heights));
            best_diff = diff;
        }
    }
    let Some((counts, heights)) = best else {
        return Vec::new();
    };
    let rows = counts.len();
    let mut out = Vec::with_capacity(count);
    let mut index = 0;
    let mut y = 0f32;
    for (row, &cols) in counts.iter().enumerate() {
        let line_h = heights[row];
        let h = line_h.round();
        let mut x = 0f32;
        for col in 0..cols {
            let sides = Sides {
                top: row == 0,
                bottom: row == rows - 1,
                left: col == 0,
                right: col == cols - 1,
            };
            let w = if col == cols - 1 {
                max_width - x
            } else {
                (ratios[index] * line_h).round()
            };
            out.push((x, y, w, h, sides));
            x += w + spacing;
            index += 1;
        }
        y += h + spacing;
    }
    out
}

/// `msgFileThumbLayout` for files with a thumbnail (not music or voice).
fn grouped_layout(doc: &DocRef) -> &'static FileLayout {
    if file_layout(doc).thumb > FILE.thumb {
        &FILE_THUMB_GROUPED
    } else {
        &FILE_GROUPED
    }
}

fn file_layout(doc: &DocRef) -> &'static FileLayout {
    if doc.thumb().is_some() && matches!(doc.kind, DocKind::File) {
        &FILE_THUMB
    } else {
        &FILE
    }
}

/// The file's name line: music shows "Performer – Title".
pub(super) fn file_name(doc: &DocRef) -> String {
    if doc.kind == DocKind::Audio && (!doc.title.is_empty() || !doc.performer.is_empty()) {
        match (doc.performer.is_empty(), doc.title.is_empty()) {
            (false, false) => format!("{} – {}", doc.performer, doc.title),
            (true, false) => doc.title.clone(),
            _ => doc.performer.clone(),
        }
    } else if doc.name.is_empty() {
        "Unknown file".into()
    } else {
        doc.name.clone()
    }
}

/// `File::setStatusSize` before downloading: music "duration, size", voice
/// its duration (voice is downloaded at once in tdesktop), files their size.
fn file_status(doc: &DocRef) -> String {
    let duration = doc.duration.floor() as i64;
    match doc.kind {
        // Not downloaded (we never download voice messages first): the
        // duration and the size (`FormatDurationAndSizeText`).
        DocKind::Voice | DocKind::Audio | DocKind::Round => {
            format!("{}, {}", format_duration(duration), format_size(doc.size))
        }
        _ => format_size(doc.size),
    }
}

/// `thumbedLinkMaxWidth`: the widest of what is under the name of a file with a
/// picture.
fn file_link_width(window: &Window) -> f32 {
    ["DOWNLOAD", "OPEN WITH", "CANCEL"]
        .iter()
        .map(|t| text_width(window, t, FONT, FontWeight::SEMIBOLD))
        .fold(0., f32::max)
}

/// `MaxStatusWidth`: the widest of what a file says while it is downloaded and
/// played.
fn max_status_width(doc: &DocRef, window: &Window) -> f32 {
    let size = doc.size.max(0) as usize;
    let mut texts = vec![format_download(size, size), file_status(doc)];
    if matches!(doc.kind, DocKind::Voice | DocKind::Audio | DocKind::Round) {
        let duration = format_duration(doc.duration.floor() as i64);
        texts.push(format!("{duration} / {duration}"));
    }
    (texts.iter())
        .map(|t| text_width(window, t, FONT, FontWeight::NORMAL))
        .fold(0., f32::max)
}

/// `Ui::FillAmountAndCurrency`; Stars by their code.
fn format_amount(amount: i64, currency: &str) -> String {
    if currency == "XTR" {
        // Stars have no fraction (`FillAmountAndCurrency`).
        return format!("{amount} {currency}");
    }
    crate::currency::format(amount, currency)
}

/// `FormatDownloadText`: "1.2 / 4.5 MB".
pub(super) fn format_download(ready: usize, total: usize) -> String {
    let (ready, total) = (ready as i64, total as i64);
    if total >= 1024 * 1024 {
        let (r, t) = (ready * 10 / (1024 * 1024), total * 10 / (1024 * 1024));
        format!("{}.{} / {}.{} MB", r / 10, r % 10, t / 10, t % 10)
    } else if total >= 1024 {
        format!("{} / {} KB", ready / 1024, total / 1024)
    } else {
        format!("{ready} / {total} B")
    }
}

/// A round button `side` wide with the radial of a download (`RadialAnimation`:
/// the part received, turning slowly) around a cancel cross.
pub(super) fn radial_circle(
    side: f32,
    ready: usize,
    total: usize,
    (bg, fg): (Color, Color),
    window: &Window,
) -> AnyElement {
    let progress = if total > 0 {
        (ready as f32 / total as f32).clamp(0., 1.)
    } else {
        0.
    };
    div()
        .relative()
        .size(gpui::px(side))
        .rounded_full()
        .bg(c(bg))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(Icon::HistoryFileCancel, fg, window))
        .child(radial_line(
            side,
            lg(RADIAL_LINE),
            lg(RADIAL_LINE),
            progress,
            fg,
        ))
        .into_any_element()
}

/// The turning arc of a download over a square `side` wide: `line` thick,
/// `margin` from the edge.
pub(super) fn radial_line(
    side: f32,
    line: f32,
    margin: f32,
    progress: f32,
    color: Color,
) -> AnyElement {
    let color = c(color);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            crate::repaint::after_ms(33);
            let r = f32::from(bounds.size.width) / 2. - margin - line / 2.;
            let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) / 2.;
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) / 2.;
            let turn = (std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis())
                % 2000) as f32
                / 2000.;
            let start = -std::f32::consts::FRAC_PI_2 + turn * std::f32::consts::TAU;
            let length = progress.max(0.05) * std::f32::consts::TAU;
            let steps = ((length / std::f32::consts::TAU) * 48.).ceil().max(2.) as usize;
            let points: Vec<(f32, f32)> = (0..=steps)
                .map(|k| {
                    let a = start + length * k as f32 / steps as f32;
                    (cx + r * a.cos(), cy + r * a.sin())
                })
                .collect();
            crate::vector::paint_strokes(
                &[points.as_slice()],
                crate::vector::Stroke::new(line).cap(crate::vector::Cap::Round),
                color,
                window,
            );
        },
    )
    .absolute()
    .left_0()
    .top_0()
    .size(gpui::px(side))
    .into_any_element()
}

/// Over a picture that loads: the radial in the middle and, under it, how
/// much came ("1.2 / 4.5 MB").
fn loading_overlay(
    (w, h): (f32, f32),
    ready: usize,
    total: usize,
    p: &tdr_theme::Palette,
    window: &Window,
) -> AnyElement {
    let side = lg(FILE.thumb);
    let circle = radial_circle(
        side,
        ready,
        total,
        (p.msg_date_img_bg, p.history_file_thumb_icon_fg),
        window,
    );
    let font = scale::font(11.);
    let text = (total > 0 && crate::app_settings::show_download_sizes()).then(|| {
        div()
            .mt(gpui::px(lg(6.)))
            .px(gpui::px(lg(6.)))
            .rounded(gpui::px(lg(6.)))
            .bg(c(p.msg_date_img_bg))
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.msg_date_img_fg))
            .whitespace_nowrap()
            .child(format_download(ready, total))
    });
    div()
        .absolute()
        .left_0()
        .top_0()
        .w(gpui::px(w))
        .h(gpui::px(h))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(circle)
        .children(text)
        .into_any_element()
}

/// Over a picture not downloaded by itself: the download button.
fn download_overlay((w, h): (f32, f32), p: &tdr_theme::Palette, window: &Window) -> AnyElement {
    let side = lg(FILE.thumb);
    div()
        .absolute()
        .left(gpui::px((w - side) / 2.))
        .top(gpui::px((h - side) / 2.))
        .size(gpui::px(side))
        .rounded_full()
        .bg(c(p.msg_date_img_bg))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(
            Icon::HistoryFileDownload,
            p.history_file_thumb_icon_fg,
            window,
        ))
        .into_any_element()
}
