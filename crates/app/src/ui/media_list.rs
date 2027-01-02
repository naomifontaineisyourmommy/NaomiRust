//! Lists of files, links, music, voice messages, photos and videos
//! (`Info::Media::ListWidget` with `overview/overview_layout.cpp`): the
//! Downloads window and the tabs of the search.

mod sections;

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, Corners, FontWeight, MouseButton, Pixels, Point, Window, div, prelude::*,
};
use tdr_data::media::{DocKind, DocRef, MediaView, PhotoRef, WebPageView};
use tdr_data::tdr_storage::PeerKey;

use sections::{Layout, Rect, Split};
pub(super) use sections::{grid, zoomed};

use super::media::{MediaAct, format_duration, format_size, radial_circle};
use super::{MainView, c, px};
use crate::bridge::MessageItem;
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::popup_menu::{Entry, MenuAction};
use crate::rich_text::Kind as TextKind;
use crate::scale::{self, lg};

/// `overviewFileLayout`.
const MAX_WIDTH: f32 = 520.;
const FILE_THUMB: f32 = 70.;
const FILE_PADDING: (f32, f32, f32) = (3., 16., 3.);
const FILE_NAME_TOP: f32 = 7.;
const FILE_STATUS_TOP: f32 = 24.;
const FILE_DATE_TOP: f32 = 49.;
pub(super) const SONG_PADDING: (f32, f32, f32, f32) = (17., 7., 10., 6.);
pub(super) const SONG_THUMB: f32 = 36.;
const SONG_NAME_TOP: f32 = 7.;
const SONG_STATUS_TOP: f32 = 25.;
/// `overviewFileExt*`.
const EXT_TOP: f32 = 24.;
const EXT_PADDING: f32 = 5.;
const EXT_FONT: f32 = 18.;
/// `links*`.
const LINK_PHOTO: f32 = 46.;
const LINK_PADDING: f32 = 12.;
const LINK_MARGIN: (f32, f32) = (7., 5.);
const LINK_TEXT_TOP: f32 = 6.;
const LINK_LETTER: f32 = 24.;
const BORDER: f32 = 1.;
/// `infoMediaHeaderPosition.x`, `infoMediaSkip`, `infoMediaLeft`,
/// `infoMediaMinGridSize`.
const LIST_LEFT: f32 = 14.;
const GRID_SKIP: f32 = 2.;
pub(in crate::ui) const GRID_LEFT: f32 = 3.;
const GRID_MIN: f32 = 82.;
/// `overviewVideoStatus*`.
const VIDEO_STATUS_MARGIN: f32 = 3.;
const VIDEO_STATUS_PADDING: f32 = 6.;
const VIDEO_STATUS_RADIUS: f32 = 4.;
/// `overviewSmallCheck`, `overviewCheckSkip`.
const CHECK: f32 = 20.;
const CHECK_SKIP: f32 = 5.;
const FONT: f32 = 13.;
const RADIUS: f32 = 3.;
const UNREAD_SKIP: f32 = 5.;
const UNREAD_TOP: f32 = 6.;
const UNREAD_SIZE: f32 = 7.;

/// A message, or a download's.
pub(super) type RowKey = (PeerKey, i32);

/// What a list shows (`Storage::SharedMediaType`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(crate) enum MediaKind {
    Photo,
    Video,
    File,
    Link,
    Music,
    Voice,
    /// Only in a chat's profile.
    Gif,
    Poll,
    /// Messages of the chat forwarded to Saved Messages.
    Saved,
}

impl MediaKind {
    /// Cells in a grid, not rows.
    fn grid(self) -> bool {
        matches!(self, MediaKind::Photo | MediaKind::Video | MediaKind::Gif)
    }

    /// Its cells can be larger and smaller (`supportsGridZoom`).
    pub(super) fn zooms(self) -> bool {
        matches!(self, MediaKind::Photo | MediaKind::Video)
    }

    /// The title of its page (`SharedMediaTitle`).
    pub(super) fn title(self) -> &'static str {
        match self {
            MediaKind::Photo => "Photos",
            MediaKind::Video => "Videos",
            MediaKind::File => "Files",
            MediaKind::Link => "Shared links",
            MediaKind::Music => "Audio files",
            MediaKind::Voice => "Voice messages",
            MediaKind::Gif => "GIFs",
            MediaKind::Poll => "Polls",
            MediaKind::Saved => "Saved Messages",
        }
    }

    /// `EmptyWidget::setType`, `setSearchQuery`.
    fn empty(self, query: bool) -> (Icon, &'static str) {
        match (self, query) {
            (MediaKind::Photo, _) => (Icon::MediaPhotoEmpty, "No photos here yet"),
            (MediaKind::Video, _) => (Icon::MediaVideoEmpty, "No videos here yet"),
            (MediaKind::Music, false) => (Icon::MediaAudioEmpty, "No music files here yet"),
            (MediaKind::Music, true) => (Icon::MediaAudioEmpty, "No music files found"),
            (MediaKind::File, false) => (Icon::MediaFileEmpty, "No files here yet"),
            (MediaKind::File, true) => (Icon::MediaFileEmpty, "No files found"),
            (MediaKind::Link, false) => (Icon::MediaLinkEmpty, "No shared links here yet"),
            (MediaKind::Link, true) => (Icon::MediaLinkEmpty, "No shared links found"),
            (MediaKind::Voice, false) => (Icon::MediaVoiceEmpty, "No voice messages here yet"),
            (MediaKind::Gif, _) => (Icon::MediaVideoEmpty, "No GIFs here yet"),
            (MediaKind::Poll, _) => (Icon::MediaFileEmpty, "No polls here yet"),
            (MediaKind::Saved, _) => (Icon::MediaFileEmpty, "No messages here yet"),
            (MediaKind::Voice, true) => (Icon::MediaVoiceEmpty, "No voice messages found"),
        }
    }

    /// Whole messages, as in a chat.
    pub(super) fn messages(self) -> bool {
        matches!(self, MediaKind::Poll | MediaKind::Saved)
    }

    /// `GenerateSelectedText`.
    pub(super) fn selected(self, count: usize) -> String {
        let (one, other) = match self {
            MediaKind::Photo => ("Photo", "Photos"),
            MediaKind::Video => ("Video", "Videos"),
            MediaKind::File => ("File", "Files"),
            MediaKind::Link => ("shared link", "shared links"),
            MediaKind::Music => ("Audio file", "Audio files"),
            MediaKind::Voice => ("Voice message", "Voice messages"),
            MediaKind::Gif => ("GIF", "GIFs"),
            MediaKind::Poll => ("Poll", "Polls"),
            MediaKind::Saved => ("Message", "Messages"),
        };
        format!("{count} {}", if count == 1 { one } else { other })
    }
}

/// Which list a row is in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ListId {
    Downloads,
    Search,
    /// The songs played now, under the player's bar.
    Player,
    /// A page of a profile.
    Profile(super::info::Place),
}

/// A link of a message (`Link::LinkEntry`): what it opens, what it says.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LinkEntry {
    pub(super) url: String,
    pub(super) shown: String,
    pub(super) email: bool,
}

/// `Overview::Layout::Link`.
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct LinkRow {
    pub(super) links: Vec<LinkEntry>,
    pub(super) main: String,
    pub(super) title: String,
    pub(super) text: String,
    pub(super) letter: String,
}

#[derive(Clone)]
pub(super) struct MediaRow {
    pub(super) key: RowKey,
    pub(super) kind: MediaKind,
    pub(super) date: i32,
    pub(super) doc: Option<Arc<DocRef>>,
    pub(super) photo: Option<Arc<PhotoRef>>,
    pub(super) spoiler: bool,
    pub(super) link: Option<Arc<LinkRow>>,
    /// A voice message's sender (and where it is), or the file's name.
    pub(super) name: String,
    /// A voice message not listened to.
    pub(super) unplayed: bool,
    pub(super) message: Option<Arc<MessageItem>>,
    /// A download: its id in the list, its file.
    pub(super) download: Option<(i64, PathBuf)>,
}

/// A list with what is selected in it.
#[derive(Default)]
pub(super) struct MediaList {
    pub(super) rows: Vec<MediaRow>,
    pub(super) selected: BTreeSet<RowKey>,
    /// The size of its cells changes.
    pub(super) zoom: Option<Zoom>,
    /// Links' heights by their row and the width (device pixels).
    heights: RefCell<HashMap<(RowKey, u32), f32>>,
}

/// `ListWidget::GridZoomAnimation`: the cells as they were fade into the new ones,
/// both scaled about a point of the view.
#[derive(Clone, Copy, Debug)]
pub(super) struct Zoom {
    pub(super) start: std::time::Instant,
    /// The step and the scroll before.
    pub(super) from: i32,
    pub(super) offset: f32,
    pub(super) anchor: (f32, f32),
}

const ZOOM_MS: f32 = 200.;

impl Zoom {
    pub(super) fn progress(&self) -> f32 {
        (self.start.elapsed().as_secs_f32() * 1000. / ZOOM_MS).min(1.)
    }
}

impl MediaList {
    pub(super) fn set_rows(&mut self, rows: Vec<MediaRow>) {
        self.selected
            .retain(|key| rows.iter().any(|r| r.key == *key));
        self.rows = rows;
        self.heights.borrow_mut().clear();
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    fn toggle(&mut self, key: RowKey) {
        if !self.selected.remove(&key) {
            self.selected.insert(key);
        }
    }

    pub(super) fn selected_rows(&self) -> Vec<MediaRow> {
        let chosen = |r: &&MediaRow| self.selected.contains(&r.key);
        self.rows.iter().filter(chosen).cloned().collect()
    }
}

/// `langDateTime`: "Dec 28 at 04:25", the year when it is far.
pub(super) fn date_time(date: i32) -> String {
    let Some(day) = crate::present::day_of(date) else {
        return String::new();
    };
    let today = chrono::Local::now().date_naive();
    let far = sections::with_year(day, today);
    let shown = if far {
        day.format("%b %-d, %Y")
    } else {
        day.format("%b %-d")
    };
    format!("{shown} at {}", crate::present::message_time(date))
}

/// `FormatSongNameFor(...).textWithEntities()`.
pub(super) fn document_title(doc: &DocRef) -> String {
    super::media::file_name(doc)
}

/// `FormatDownloadsName`.
pub(super) fn downloads_title(doc: &DocRef) -> String {
    match doc.kind {
        DocKind::Video => "Video".into(),
        DocKind::Voice => "Voice message".into(),
        DocKind::Round => "Video message".into(),
        DocKind::Sticker if doc.alt.is_empty() => "Sticker".into(),
        DocKind::Sticker => format!("{} Sticker", doc.alt),
        _ => document_title(doc),
    }
}

/// `DocumentGenericPreview::Create`: the color's index and the extension.
pub(super) fn generic_preview(doc: &DocRef) -> (usize, String) {
    let name = if doc.name.is_empty() {
        "unknown file".to_string()
    } else {
        doc.name.to_lowercase()
    };
    let ends = |list: &[&str]| list.iter().any(|e| name.ends_with(e));
    let index = if ends(&[".doc", ".docx", ".txt", ".psd"]) || doc.mime.starts_with("text/") {
        0
    } else if ends(&[".xls", ".xlsx", ".csv"]) {
        1
    } else if ends(&[".pdf", ".ppt", ".pptx", ".key"]) {
        2
    } else if ends(&[".zip", ".rar", ".ai", ".mp3", ".mov", ".avi"]) {
        3
    } else {
        let ch = match name.rfind('.') {
            Some(at) if at + 1 < name.len() => name[at + 1..].chars().next(),
            _ => name.chars().next(),
        };
        (ch.map_or(0, |ch| ch as u32) % 4) as usize
    };
    let ext = match name.rfind('.') {
        Some(at) if at + 1 < name.len() => name[at + 1..].to_string(),
        _ => name,
    };
    (index, ext)
}

/// Whether only punctuation is left there (`Link::Link`'s expressions).
fn only_punctuation(text: &str, more: &str) -> bool {
    !text.is_empty()
        && text.chars().all(|ch| {
            ch.is_whitespace() || ",.-;:`'\"()[]{}<>*&^%$#@!\\/".contains(ch) || more.contains(ch)
        })
}

/// The "site" part of an address: its letter and name.
fn site_of(url: &str) -> Option<(String, String)> {
    let mut parts = url.split('/');
    let first = parts.next()?;
    let domain = if first.ends_with(':') && parts.next() == Some("") {
        parts.next().unwrap_or(first)
    } else {
        first
    };
    let host = domain.rsplit('@').next().unwrap_or(domain);
    let names: Vec<&str> = host.split('.').filter(|p| !p.is_empty()).collect();
    let name = names.get(names.len().checked_sub(2)?)?;
    let mut chars = name.chars();
    let letter = chars.next()?.to_uppercase().to_string();
    let title = format!("{letter}{}", chars.as_str());
    Some((letter, title))
}

/// `Overview::Layout::Link::Link`.
pub(super) fn link_row(item: &MessageItem, page: Option<&WebPageView>) -> LinkRow {
    let text = item.text.as_str();
    let is_link =
        |e: &&crate::rich_text::TextEntity| matches!(&e.kind, TextKind::Url(_) | TextKind::Email);
    let mut links: Vec<LinkEntry> = item
        .entities
        .iter()
        .filter(is_link)
        .filter_map(|e| {
            let shown = text.get(e.range.clone())?.to_string();
            Some(match &e.kind {
                TextKind::Email => LinkEntry {
                    url: shown.clone(),
                    shown,
                    email: true,
                },
                TextKind::Url(url) => LinkEntry {
                    url: url.clone(),
                    shown,
                    email: false,
                },
                _ => return None,
            })
        })
        .collect();
    let mut main = links.first().map(|l| l.url.clone()).unwrap_or_default();
    if links.is_empty()
        && let Some(page) = page.filter(|p| !p.url.is_empty())
    {
        links.push(LinkEntry {
            url: page.url.clone(),
            shown: page.url.clone(),
            email: false,
        });
    }
    // The text without the links at its end.
    let mut till = text.len();
    let mut left = item.entities.len();
    while left > 0 && till > 0 {
        let e = &item.entities[left - 1];
        if !is_link(&e) {
            break;
        }
        let after = text.get(e.range.end.min(till)..till).unwrap_or("");
        if !after.is_empty() && !only_punctuation(after, "_=+") {
            break;
        }
        till = e.range.start.min(till);
        left -= 1;
    }
    if left == 0 && only_punctuation(text.get(..till).unwrap_or(""), "") {
        till = 0;
    }
    let mut shown = text.get(..till).unwrap_or("").trim().to_string();
    if let Some(page) = page {
        main = page.url.clone();
        if till == 0 {
            shown = page.description.trim().to_string();
        }
    }
    let mut title = page.map(|p| p.title.clone()).unwrap_or_default();
    let mut letter = String::new();
    if let Some((first, site)) = site_of(&main) {
        letter = first;
        if title.is_empty() {
            title = site;
        }
    }
    LinkRow {
        links,
        main,
        title,
        text: shown,
        letter,
    }
}

/// `FormatSongName::textWithEntities`: how much of a name is semibold: a
/// song's performer when it has one, else the whole name.
pub(super) fn semibold_part(name: &str, performer: &str, title: &str) -> usize {
    if performer.is_empty() || title.is_empty() || !name.starts_with(performer) {
        name.len()
    } else {
        performer.len()
    }
}

fn media_name(row: &MediaRow, color: tdr_theme::Color) -> crate::one_line::OneLine {
    let part = match &row.doc {
        Some(d) if d.kind == DocKind::Audio => semibold_part(&row.name, &d.performer, &d.title),
        _ => row.name.len(),
    };
    one_line(row.name.clone()).marked(std::iter::once(0..part).collect(), color)
}

fn section_title(title: &str, fg: tdr_theme::Color, top: f32) -> gpui::Div {
    let font = scale::font(FONT);
    div()
        .pl(px(LIST_LEFT))
        .pt(gpui::px(top))
        .text_size(font.size)
        .line_height(font.line_height())
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .text_color(c(fg))
        .child(title.to_string())
}

impl MediaList {
    /// Where the rows are, in sections in a profile's list.
    fn places(
        &self,
        kind: MediaKind,
        profile: bool,
        width: f32,
        zoom: i32,
        rows_at: (f32, f32),
        row: &dyn Fn(usize) -> f32,
    ) -> Layout {
        let split = if profile {
            sections::split_of(kind)
        } else {
            Split::None
        };
        let day = |r: &MediaRow| crate::present::day_of(r.date);
        let days: Vec<_> = self.rows.iter().map(day).collect();
        let gif = |i: usize| {
            let size = self.rows[i].doc.as_ref().map_or((0, 0), |d| {
                if d.w > 0 && d.h > 0 {
                    (d.w, d.h)
                } else {
                    d.thumb().map_or((0, 0), |t| (t.w, t.h))
                }
            });
            sections::gif_width(size.0, size.1)
        };
        let at = sections::Place {
            kind,
            split,
            width,
            zoom: if profile { zoom } else { 0 },
            row,
            gif: &gif,
            rows_at,
        };
        sections::layout(&days, chrono::Local::now().date_naive(), at)
    }

    /// The row of a grid at a point of its content, and where in the row it is.
    pub(super) fn cell_at(
        &self,
        kind: MediaKind,
        width: f32,
        zoom: i32,
        (x, y): (f32, f32),
    ) -> Option<(RowKey, f32)> {
        let places = self.places(kind, true, width, zoom, (0., 0.), &|_| 0.);
        let i = places.row_at(x, y)?;
        let r = places.cells[i];
        Some((self.rows[i].key, (y - r.y) / r.h.max(1.)))
    }

    /// Where that point of the row is now, and the height of the grid.
    pub(super) fn cell_top(
        &self,
        kind: MediaKind,
        width: f32,
        zoom: i32,
        (key, part): (RowKey, f32),
    ) -> Option<(f32, f32)> {
        let i = self.rows.iter().position(|r| r.key == key)?;
        let places = self.places(kind, true, width, zoom, (0., 0.), &|_| 0.);
        let r = places.cells[i];
        Some((r.y + r.h * part, places.height))
    }
}

impl MainView {
    fn list(&self, id: ListId) -> &MediaList {
        match id {
            ListId::Downloads => &self.downloads_ui.list,
            ListId::Search => &self.search_ui.media,
            ListId::Player => self.player_list(),
            ListId::Profile(place) => self.info.list(place),
        }
    }

    fn list_mut(&mut self, id: ListId) -> &mut MediaList {
        match id {
            ListId::Downloads => &mut self.downloads_ui.list,
            ListId::Search => &mut self.search_ui.media,
            ListId::Player => self.player_list_mut(),
            ListId::Profile(place) => self.info.list_mut(place),
        }
    }

    /// A link row's lines of text (at most three) and its height.
    fn link_height(&self, list: &MediaList, row: &MediaRow, width: f32, window: &Window) -> f32 {
        let key = (row.key, (width * scale::get()).round() as u32);
        if let Some(h) = list.heights.borrow().get(&key) {
            return *h;
        }
        let Some(link) = &row.link else { return 0. };
        let line = f32::from(scale::font(FONT).line_height());
        let text_w = width - lg(LINK_PHOTO) - lg(LINK_PADDING);
        let mut h = 0.;
        if !link.title.is_empty() {
            h += line;
        }
        if !link.text.is_empty() {
            h += line * self.link_lines(&link.text, text_w, window).len() as f32;
        }
        h += link.links.len() as f32 * line;
        let h = h.max(lg(LINK_PHOTO)) + lg(LINK_MARGIN.0) + lg(LINK_MARGIN.1) + lg(BORDER);
        list.heights.borrow_mut().insert(key, h);
        h
    }

    fn link_lines(&self, text: &str, width: f32, window: &Window) -> Vec<String> {
        const LINES: usize = 3;
        let mut lines =
            super::media::wrap(window, text, FONT, FontWeight::NORMAL, width, LINES + 1);
        // `drawLeftElided`: the last line ends with "…" when there is more.
        if lines.len() > LINES {
            let more = lines.pop().unwrap_or_default();
            let last = &mut lines[LINES - 1];
            *last = format!("{last} {more}");
            if super::text_width(window, last, FONT, FontWeight::NORMAL) <= width {
                last.push('\u{2026}');
            }
        }
        lines
    }

    /// The list `width` wide: only what is around the visible part is drawn
    /// (`viewport`: its offset and height).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_media_list(
        &self,
        id: ListId,
        kind: MediaKind,
        width: f32,
        (offset, height): (f32, f32),
        query: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.palette();
        let list = self.list(id);
        if list.rows.is_empty() {
            let (glyph, text) = kind.empty(query);
            let full = height.max(lg(200.));
            let top = (full / 3. - crate::icons::icon_height(glyph, window) / 2.).max(0.);
            let font = scale::font(FONT);
            return div()
                .w(gpui::px(width))
                .h(gpui::px(full))
                .flex()
                .flex_col()
                .items_center()
                .pt(gpui::px(top.floor()))
                .child(icon(glyph, p.window_sub_text_fg, window))
                .child(
                    div()
                        .mt(px(14.))
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .text_color(c(p.window_sub_text_fg))
                        .child(text),
                );
        }
        // Two screens around the visible one keep a fast scroll filled.
        let (from, till) = (offset - 2. * height, offset + 3. * height);
        let zoom = self.info.zoom();
        let places = self.list_layout(id, kind, width, zoom, window);
        let mut root = div()
            .relative()
            .w(gpui::px(width))
            .flex_none()
            .h(gpui::px(places.height));
        // The cells of another size are drawn over each other, scaled to meet.
        let zooming = list.zoom.filter(|z| kind.zooms() && z.progress() < 1.);
        if let Some(z) = zooming {
            let t = crate::anim::ease_out_circ(z.progress());
            let was = self.list_layout(id, kind, width, z.from, window);
            let side = |l: &Layout| l.cells.first().map_or(1., |c| c.w.max(1.));
            let ratio = side(&places) / side(&was);
            let scaled = |k: f32, scroll: f32| {
                move |r: &Rect| Rect {
                    x: z.anchor.0 + (r.x - z.anchor.0) * k,
                    y: offset + z.anchor.1 + (r.y - scroll - z.anchor.1) * k,
                    w: r.w * k,
                    h: r.h * k,
                }
            };
            let old = scaled(crate::anim::mix(1., ratio, t), z.offset);
            let new = scaled(crate::anim::mix(1. / ratio, 1., t), offset);
            let shown = (offset, offset + height);
            let mut layer = |name: &'static str, l: &Layout, at: &dyn Fn(&Rect) -> Rect| {
                self.media_cells(id, l, shown, at, window, cx)
                    .id(name)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
            };
            let below = layer("zoom-old", &was, &old);
            let above = layer("zoom-new", &places, &new).opacity(t);
            return root.overflow_hidden().child(below).child(above);
        }
        if kind.grid() {
            return root.child(self.media_cells(id, &places, (from, till), &|r| *r, window, cx));
        }
        for (i, row) in list.rows.iter().enumerate() {
            let r = places.cells[i];
            if r.y + r.h < from || r.y > till {
                continue;
            }
            let line = !places.is_first(i);
            root = root.child(
                div()
                    .absolute()
                    .left(gpui::px(r.x))
                    .top(gpui::px(r.y))
                    .w(gpui::px(r.w))
                    .h(gpui::px(r.h))
                    .child(self.render_media_row(id, row, (i, line), (r.w, r.h), window, cx)),
            );
        }
        root = root.children(self.section_titles(&places, (from, till), &|r| *r));
        // `ListSection::paintFloatingHeader`.
        let head = lg(sections::HEADER);
        let floating = (places.sections.iter())
            .find(|s| offset > s.top + lg(3.) && offset < s.bottom)
            .filter(|s| !s.title.is_empty() && matches!(kind, MediaKind::File | MediaKind::Link));
        root.children(floating.map(|s| {
            let top = offset.min(s.bottom - head + lg(3.));
            section_title(&s.title, p.window_fg, lg(3.))
                .absolute()
                .left_0()
                .top(gpui::px(top))
                .w_full()
                .h(gpui::px(head))
                .bg(gpui::Rgba {
                    a: 0.9,
                    ..c(p.box_bg)
                })
        }))
    }

    /// Where a list's rows are.
    fn list_layout(
        &self,
        id: ListId,
        kind: MediaKind,
        width: f32,
        zoom: i32,
        window: &Window,
    ) -> Layout {
        let list = self.list(id);
        let indent = match kind {
            MediaKind::File | MediaKind::Link => lg(LIST_LEFT),
            _ => 0.,
        };
        let row_w = (width - 2. * indent).min(lg(MAX_WIDTH));
        let row_h = |i: usize| {
            let row = &list.rows[i];
            match kind {
                MediaKind::Link => self.link_height(list, row, row_w, window),
                MediaKind::File if !self.song_layout(id, row) => {
                    lg(FILE_PADDING.0) + lg(FILE_THUMB) + lg(FILE_PADDING.2) + lg(BORDER)
                }
                _ => {
                    let border = if kind == MediaKind::Voice {
                        lg(BORDER)
                    } else {
                        0.
                    };
                    lg(SONG_PADDING.1) + lg(SONG_THUMB) + lg(SONG_PADDING.3) + border
                }
            }
        };
        let profile = matches!(id, ListId::Profile(_));
        list.places(kind, profile, width, zoom, (indent, row_w), &row_h)
    }

    /// The cells of a grid and its months' names, moved by `at`.
    fn media_cells(
        &self,
        id: ListId,
        places: &Layout,
        (from, till): (f32, f32),
        at: &dyn Fn(&Rect) -> Rect,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut root = div();
        for (i, row) in self.list(id).rows.iter().enumerate() {
            let r = at(&places.cells[i]);
            if r.y + r.h < from || r.y > till {
                continue;
            }
            root = root.child(
                div()
                    .absolute()
                    .left(gpui::px(r.x))
                    .top(gpui::px(r.y))
                    .w(gpui::px(r.w))
                    .h(gpui::px(r.h))
                    .child(self.render_media_cell(id, row, i, (r.w, r.h), window, cx)),
            );
        }
        root.children(self.section_titles(places, (from, till), at))
    }

    /// `ListSection::paint`: the months or the days.
    fn section_titles(
        &self,
        places: &Layout,
        (from, till): (f32, f32),
        at: &dyn Fn(&Rect) -> Rect,
    ) -> Vec<gpui::Div> {
        let fg = self.palette().window_fg;
        let shown = places.sections.iter().filter(|s| !s.title.is_empty());
        shown
            .filter_map(|s| {
                let r = at(&Rect {
                    x: 0.,
                    y: s.top,
                    w: 0.,
                    h: lg(sections::HEADER),
                });
                (r.y + r.h >= from && r.y <= till).then(|| {
                    section_title(&s.title, fg, lg(6.))
                        .absolute()
                        .left_0()
                        .top(gpui::px(r.y))
                })
            })
            .collect()
    }

    /// `songLayout`: music in a list of files (the Downloads have their own
    /// look for everything, `forceFileLayout`).
    fn song_layout(&self, id: ListId, row: &MediaRow) -> bool {
        id != ListId::Downloads
            && row.kind != MediaKind::File
            && row.doc.as_ref().is_some_and(|d| d.kind != DocKind::File)
    }

    /// `RoundCheckbox` at the corner of a row's picture.
    fn media_check(
        &self,
        list: &MediaList,
        key: RowKey,
        (left, top): (f32, f32),
        window: &Window,
    ) -> Option<AnyElement> {
        if list.selected.is_empty() {
            return None;
        }
        let p = self.palette();
        let on = list.selected.contains(&key);
        Some(
            div()
                .absolute()
                .left(gpui::px(left))
                .top(gpui::px(top))
                .size(px(CHECK))
                .rounded_full()
                .border(px(2.))
                .border_color(c(p.overview_check_border))
                .bg(c(if on {
                    p.overview_check_bg_active
                } else {
                    p.overview_check_bg
                }))
                .when(on, |d| {
                    d.child(div().absolute().left(px(1.)).top(px(4.)).child(icon(
                        Icon::CheckboxCheck,
                        p.overview_check_fg_active,
                        window,
                    )))
                })
                .into_any_element(),
        )
    }

    /// A part of a row that does something: clicks select while rows are
    /// selected.
    #[allow(clippy::too_many_arguments)]
    fn row_area(
        &self,
        id: ListId,
        key: RowKey,
        part: String,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &MediaRow, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let part = format!("list-{id:?}-{:?}-{}-{part}", key.0, key.1);
        div()
            .id(gpui::SharedString::from(part))
            .cursor_pointer()
            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                if let gpui::ClickEvent::Mouse(m) = e
                    && (m.down.position - m.up.position).magnitude() > 4.
                {
                    return;
                }
                if !this.list(id).selected.is_empty() {
                    this.list_mut(id).toggle(key);
                } else if let Some(row) = this.list(id).rows.iter().find(|r| r.key == key).cloned()
                {
                    on_click(this, &row, window, cx);
                }
                cx.notify();
            }))
    }

    /// The row's frame: the menu on the right button, clicks that select.
    fn row_frame(
        &self,
        id: ListId,
        row: &MediaRow,
        index: usize,
        (w, h): (f32, f32),
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let key = row.key;
        div()
            .id(("media-row", index))
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_media_row_menu(id, key, e.position);
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.list(id).selected.is_empty() {
                    this.list_mut(id).toggle(key);
                    cx.notify();
                }
            }))
    }

    fn render_media_row(
        &self,
        id: ListId,
        row: &MediaRow,
        (index, line): (usize, bool),
        size: (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.media_ui.set_origin(Some(row.key));
        match row.kind {
            MediaKind::Link => self.render_link_row(id, row, (index, line), size, window, cx),
            MediaKind::Voice | MediaKind::Music => {
                self.render_song_row(id, row, index, size, window, cx)
            }
            _ => self.render_file_row(id, row, (index, line), size, window, cx),
        }
    }

    /// `Document::paint` without `songLayout`.
    fn render_file_row(
        &self,
        id: ListId,
        row: &MediaRow,
        (index, over): (usize, bool),
        (w, h): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use super::media::DocState;
        let p = self.palette();
        let frame = self.row_frame(id, row, index, (w, h), cx);
        let Some(doc) = row.doc.clone() else {
            return frame.into_any_element();
        };
        let state = match &row.download {
            // A download is what the list says: whole, or on its way.
            Some(_) => match self.media_ui.progress_of(&doc.file().key()) {
                Some(bytes) if self.downloads_ui.loading(&doc.file().key()) => {
                    DocState::Loading(bytes)
                }
                _ => DocState::Loaded,
            },
            None => self.document_state_in(&doc, row.key),
        };
        let side = lg(FILE_THUMB);
        let border = lg(BORDER);
        let left = side + lg(FILE_PADDING.1);
        let inner = lg(SONG_THUMB);
        let (color, ext) = generic_preview(&doc);
        let (bg, dark) = [
            (p.msg_file1_bg, p.msg_file1_bg_dark),
            (p.msg_file2_bg, p.msg_file2_bg_dark),
            (p.msg_file3_bg, p.msg_file3_bg_dark),
            (p.msg_file4_bg, p.msg_file4_bg_dark),
        ][color];
        let thumbed = doc.thumb().is_some();
        let corners = Corners::all(px(RADIUS));
        let picture = if thumbed {
            let loc = doc.thumb().map(|t| doc.thumb_file(t));
            let stripped = doc
                .stripped
                .clone()
                .map(|b| (format!("stripped:doc:{}", doc.id), b));
            self.cover_canvas(loc, stripped, p.image_bg, corners, false, None)
        } else {
            let ext_font = scale::font(EXT_FONT);
            div()
                .size_full()
                .rounded(px(RADIUS))
                .bg(c(bg))
                .when(state == DocState::Loaded, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(px(EXT_PADDING))
                            .right(px(EXT_PADDING))
                            .top(px(EXT_TOP))
                            .text_size(ext_font.size)
                            .line_height(ext_font.line_height())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.window_fg_active))
                            .child(one_line(ext).middle().centered()),
                    )
                })
                .into_any_element()
        };
        let circle_bg = if thumbed { p.msg_date_img_bg } else { dark };
        let total = doc.size.max(0) as usize;
        let circle = match state {
            DocState::Loaded => None,
            DocState::Loading(bytes) => Some(radial_circle(
                inner,
                bytes,
                total,
                (circle_bg, p.history_file_thumb_icon_fg),
                window,
            )),
            DocState::Idle => Some(
                div()
                    .size(gpui::px(inner))
                    .rounded_full()
                    .bg(c(circle_bg))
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
        let font = scale::font(FONT);
        let line = |top: f32| {
            div()
                .absolute()
                .left(gpui::px(left))
                .top(gpui::px(border + lg(top)))
                .text_size(font.size)
                .line_height(font.line_height())
        };
        let status = match state {
            DocState::Loading(bytes) => super::media::format_download(bytes, total),
            _ => format_size(doc.size),
        };
        let date = date_time(row.date);
        let name_w = (super::text_width(window, &row.name, FONT, FontWeight::SEMIBOLD).ceil() + 1.)
            .min(w - left);
        let list = self.list(id);
        let check = lg(FILE_THUMB) - lg(CHECK_SKIP) - lg(CHECK);
        frame
            // `skipBorder`: not over a section's first row.
            .when(over, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(gpui::px(left))
                        .top_0()
                        .w(gpui::px(w - left))
                        .h(gpui::px(border))
                        .bg(c(p.shadow_fg)),
                )
            })
            .child(
                self.row_area(id, row.key, "thumb".into(), cx, |this, row, window, cx| {
                    this.media_row_act(row, MediaAct::Toggle, window, cx);
                })
                .absolute()
                .left_0()
                .top(gpui::px(border + lg(FILE_PADDING.0)))
                .size(gpui::px(side))
                .child(picture)
                .children(circle.map(|o| {
                    div()
                        .absolute()
                        .left(gpui::px((side - inner) / 2.))
                        .top(gpui::px((side - inner) / 2.))
                        .child(o)
                }))
                .children(self.media_check(list, row.key, (check, check), window)),
            )
            .child(
                line(FILE_NAME_TOP).w(gpui::px(name_w)).child(
                    self.row_area(id, row.key, "name".into(), cx, |this, row, window, cx| {
                        this.media_row_act(row, MediaAct::Open, window, cx);
                    })
                    .w_full()
                    .text_color(c(p.history_file_name_in_fg))
                    .child(media_name(row, p.history_file_name_in_fg)),
                ),
            )
            .child(
                line(FILE_STATUS_TOP)
                    .w(gpui::px(w - left))
                    .text_color(c(p.media_in_fg))
                    .child(one_line(status)),
            )
            .child(
                line(FILE_DATE_TOP).child(
                    self.row_area(id, row.key, "date".into(), cx, |this, row, window, cx| {
                        this.show_row_message(row, window, cx);
                    })
                    .text_color(c(p.media_in_fg))
                    .whitespace_nowrap()
                    .hover(|s| s.underline())
                    .child(date),
                ),
            )
            .into_any_element()
    }

    /// `Voice::paint` and `Document::paint` with `songLayout`.
    fn render_song_row(
        &self,
        id: ListId,
        row: &MediaRow,
        index: usize,
        (w, h): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use super::media::DocState;
        let p = self.palette();
        let frame = self.row_frame(id, row, index, (w, h), cx);
        let Some(doc) = row.doc.clone() else {
            return frame.into_any_element();
        };
        let music = row.kind == MediaKind::Music;
        let side = lg(SONG_THUMB);
        let left = lg(SONG_PADDING.0) + side + lg(SONG_PADDING.2);
        let text_w = w - left - lg(SONG_PADDING.0);
        let state = if music {
            self.document_state_in(&doc, row.key)
        } else {
            DocState::Idle
        };
        let heard = self.row_heard(id, row);
        let covered = doc.thumb().is_some();
        let round = Corners::all(gpui::px(side / 2.));
        let circle = if covered {
            let loc = doc.thumb().map(|t| doc.thumb_file(t));
            let stripped = doc
                .stripped
                .clone()
                .map(|b| (format!("stripped:doc:{}", doc.id), b));
            let over = if music {
                p.song_cover_overlay_fg
            } else {
                p.msg_date_img_bg
            };
            // A round video's is blurred when it has an inline one
            // (`Voice::paint`).
            let blur = !music && stripped.is_some();
            self.cover_canvas(loc, stripped, p.image_bg, round, blur, Some(over))
        } else {
            div()
                .size_full()
                .rounded_full()
                .bg(c(if id == ListId::Player {
                    p.media_player_active_fg
                } else {
                    p.msg_file_in_bg
                }))
                .into_any_element()
        };
        let glyph = if heard.as_ref().is_some_and(|h| h.pause) {
            Icon::PlaylistPause
        } else {
            Icon::PlaylistPlay
        };
        // `overviewSongPlay` over a cover, `overviewVoicePlay` else (also over
        // a round video's thumbnail).
        let glyph_fg = if covered && music {
            p.history_file_thumb_icon_fg
        } else {
            p.history_file_in_icon_fg
        };
        let duration = format_duration(doc.duration.floor() as i64);
        let played = heard.is_some();
        let status = if let Some(heard) = heard {
            heard.status
        } else if music {
            match state {
                DocState::Loading(bytes) => {
                    super::media::format_download(bytes, doc.size.max(0) as usize)
                }
                DocState::Loaded if !crate::app_settings::show_download_sizes() => duration.clone(),
                _ => format!("{duration}, {}", format_size(doc.size)),
            }
        } else {
            format!("{}, {duration}", date_time(row.date))
        };
        let font = scale::font(FONT);
        let status_w = super::text_width(window, &status, FONT, FontWeight::NORMAL).ceil();
        let status_top = lg(SONG_STATUS_TOP);
        let unread = (row.kind == MediaKind::Voice && row.unplayed).then(|| {
            div()
                .absolute()
                .left(gpui::px(left + status_w + lg(UNREAD_SKIP)))
                .top(gpui::px(status_top + lg(UNREAD_TOP)))
                .size(px(UNREAD_SIZE))
                .rounded_full()
                .bg(c(p.msg_file_in_bg))
        });
        // The message's text after the date (`Voice::_caption`); text of the same
        // length, so that the ranges of its entities stay.
        let caption = row
            .message
            .as_ref()
            .filter(|m| row.kind == MediaKind::Voice && !m.text.trim().is_empty())
            .map(|m| {
                let mut at = status_w + lg(UNREAD_SKIP);
                if row.unplayed {
                    at += lg(UNREAD_SKIP) + lg(UNREAD_SIZE);
                }
                let spoilers = m.entities.iter().filter(|e| e.kind == TextKind::Spoiler);
                let custom = m.entities.iter().filter_map(|e| match e.kind {
                    TextKind::CustomEmoji(id) => Some((e.range.clone(), id)),
                    _ => None,
                });
                let fg = p.history_file_name_in_fg;
                div()
                    .absolute()
                    .left(gpui::px(left + at))
                    .top(gpui::px(status_top))
                    .w(gpui::px((text_w - at).max(0.)))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(fg))
                    .child(
                        one_line(m.text.replace(['\n', '\r'], " "))
                            .spoilers(spoilers.map(|e| e.range.clone()).collect(), fg)
                            .custom_emoji(custom.collect()),
                    )
            });
        let corner = (music && state != DocState::Loaded).then(|| {
            let glyph = match state {
                DocState::Loading(_) => Icon::HistoryAudioCancel,
                _ => Icon::HistoryAudioDownload,
            };
            let size = lg(20.);
            self.row_area(id, row.key, "corner".into(), cx, |this, row, window, cx| {
                this.media_row_act(row, MediaAct::Download, window, cx);
            })
            .absolute()
            .left(gpui::px(lg(SONG_PADDING.0) + side + lg(4.) - size))
            .top(gpui::px(lg(SONG_PADDING.1) + side + lg(4.) - size))
            .size(gpui::px(size))
            .rounded_full()
            .bg(c(p.msg_file_in_bg))
            .border(px(1.))
            .border_color(c(p.window_bg))
            .flex()
            .items_center()
            .justify_center()
            .child(icon(glyph, p.history_file_in_icon_fg, window))
        });
        let check = side + lg(CHECK_SKIP) - lg(CHECK);
        frame
            .child(
                self.row_area(id, row.key, "play".into(), cx, move |this, row, _, cx| {
                    this.play_list_row(id, row, cx);
                })
                .absolute()
                .left(px(SONG_PADDING.0))
                .top(px(SONG_PADDING.1))
                .size(gpui::px(side))
                .child(circle)
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(glyph, glyph_fg, window)),
                )
                .children(self.media_check(
                    self.list(id),
                    row.key,
                    (check, check),
                    window,
                )),
            )
            .children(corner)
            .child(
                div()
                    .absolute()
                    .left(gpui::px(left))
                    .top(px(SONG_NAME_TOP))
                    .w(gpui::px(text_w))
                    .child(
                        self.row_area(id, row.key, "name".into(), cx, move |this, row, _, cx| {
                            this.play_list_row(id, row, cx);
                        })
                        .w_full()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .text_color(c(p.history_file_name_in_fg))
                        .child(media_name(row, p.history_file_name_in_fg)),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left(gpui::px(left))
                    .top(gpui::px(status_top))
                    .w(gpui::px((status_w + 1.).min(text_w)))
                    .flex()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(p.media_in_fg))
                    .map(|d| {
                        if music || played {
                            return d.child(one_line(status));
                        }
                        // The date is a link (`Voice::Voice`'s `_details`).
                        d.whitespace_nowrap()
                            .child(
                                self.row_area(
                                    id,
                                    row.key,
                                    "date".into(),
                                    cx,
                                    |this, row, window, cx| this.show_row_message(row, window, cx),
                                )
                                .flex_none()
                                .hover(|s| s.underline())
                                .child(date_time(row.date)),
                            )
                            .child(format!(", {duration}"))
                    }),
            )
            .children(unread)
            .children(caption)
            .into_any_element()
    }

    /// `Link::paint`.
    fn render_link_row(
        &self,
        id: ListId,
        row: &MediaRow,
        (index, over): (usize, bool),
        (w, h): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let frame = self.row_frame(id, row, index, (w, h), cx);
        let Some(link) = row.link.clone() else {
            return frame.into_any_element();
        };
        let font = scale::font(FONT);
        let line = f32::from(font.line_height());
        let side = lg(LINK_PHOTO);
        let left = side + lg(LINK_PADDING);
        let text_w = w - left;
        let pix_top = lg(LINK_MARGIN.0) + lg(BORDER);
        let corners = Corners::all(px(RADIUS));
        let photo = row
            .photo
            .as_ref()
            .and_then(|ph| ph.small().map(|s| (ph.file(s), ph.id, ph.stripped.clone())));
        let picture = match (photo, &row.doc) {
            (Some((loc, id, stripped)), _) => {
                let stripped = stripped.map(|b| (format!("stripped:photo:{id}"), b));
                self.cover_canvas(Some(loc), stripped, p.image_bg, corners, false, None)
            }
            (None, Some(doc)) if doc.thumb().is_some() => {
                let loc = doc.thumb().map(|t| doc.thumb_file(t));
                self.cover_canvas(loc, None, p.image_bg, corners, false, None)
            }
            _ => {
                // `EmptyUserpic::PaintSquare`-like: the letter on a file color.
                let colors = [
                    p.msg_file1_bg,
                    p.msg_file2_bg,
                    p.msg_file3_bg,
                    p.msg_file4_bg,
                ];
                let at = link.letter.chars().next().map_or(0, |ch| ch as u32) % 4;
                let letter = scale::font(LINK_LETTER);
                div()
                    .size_full()
                    .rounded(px(RADIUS))
                    .bg(c(colors[at as usize]))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(letter.size)
                    .line_height(letter.line_height())
                    .text_color(c(p.window_fg_active))
                    .child(link.letter.clone())
                    .into_any_element()
            }
        };
        let centered = !link.title.is_empty() && link.text.is_empty() && link.links.len() == 1;
        let mut top = if centered {
            pix_top + ((side - 2. * line) / 2.).floor()
        } else {
            lg(LINK_TEXT_TOP)
        };
        let check = side + lg(CHECK_SKIP) - lg(CHECK);
        let main = link.main.clone();
        let open_main = {
            let main = main.clone();
            move |this: &mut Self, _: &MediaRow, window: &mut Window, cx: &mut Context<Self>| {
                this.open_url(&main, window, cx);
            }
        };
        let mut root = frame
            .when(over, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(gpui::px(left))
                        .top_0()
                        .w(gpui::px(text_w))
                        .h(gpui::px(lg(BORDER)))
                        .bg(c(p.shadow_fg)),
                )
            })
            .child(
                self.row_area(id, row.key, "thumb".into(), cx, open_main.clone())
                    .absolute()
                    .left_0()
                    .top(gpui::px(pix_top))
                    .size(gpui::px(side))
                    .child(picture)
                    .children(self.media_check(self.list(id), row.key, (check, check), window)),
            );
        let place = |top: f32| {
            div()
                .absolute()
                .left(gpui::px(left))
                .top(gpui::px(top))
                .text_size(font.size)
                .line_height(font.line_height())
        };
        if !link.title.is_empty() {
            let title_w = super::text_width(window, &link.title, FONT, FontWeight::SEMIBOLD);
            root = root.child(
                place(top)
                    .w(gpui::px((title_w.ceil() + 1.).min(text_w)))
                    .child(
                        self.row_area(id, row.key, "title".into(), cx, open_main)
                            .w_full()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.window_fg))
                            .child(one_line(link.title.clone())),
                    ),
            );
            top += line;
        }
        for text in self.link_lines(&link.text, text_w, window) {
            if link.text.is_empty() {
                break;
            }
            root = root.child(
                place(top)
                    .w(gpui::px(text_w))
                    .text_color(c(p.window_fg))
                    .child(one_line(text)),
            );
            top += line;
        }
        for (n, entry) in link.links.iter().enumerate() {
            let entry_w = super::text_width(window, &entry.shown, FONT, FontWeight::NORMAL);
            let url = if entry.email {
                format!("mailto:{}", entry.url)
            } else {
                entry.url.clone()
            };
            root = root.child(
                place(top)
                    .w(gpui::px((entry_w.ceil() + 1.).min(text_w)))
                    .child(
                        self.row_area(id, row.key, format!("url{n}"), cx, move |this, _, w, cx| {
                            this.open_url(&url, w, cx);
                        })
                        .w_full()
                        .text_color(c(p.window_active_text_fg))
                        .hover(|s| s.underline())
                        .on_mouse_down(MouseButton::Right, {
                            let (entry, key) = (entry.clone(), row.key);
                            cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.open_media_link_menu(id, key, &entry, e.position);
                                cx.notify();
                            })
                        })
                        .child(one_line(entry.shown.clone())),
                    ),
            );
            top += line;
        }
        root.into_any_element()
    }

    /// `Photo::paint`, `Video::paint`: a cell of a grid; `Gif::paint` in a row.
    fn render_media_cell(
        &self,
        id: ListId,
        row: &MediaRow,
        index: usize,
        (w, h): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use super::media::DocState;
        self.media_ui.set_origin(Some(row.key));
        let p = self.palette();
        let side = w.min(h);
        let need = (side * scale::get()).ceil() as i32;
        let round = row.doc.as_ref().is_some_and(|d| d.kind == DocKind::Round);
        let corners = Corners::all(gpui::px(if round { side / 2. } else { 0. }));
        let (loc, stripped) = match (&row.photo, &row.doc) {
            (Some(photo), _) => (
                // The smallest size that fills the cell.
                photo
                    .sizes
                    .iter()
                    .filter(|s| !s.kind.is_empty() && s.w.min(s.h) >= need)
                    .min_by_key(|s| i64::from(s.w) * i64::from(s.h))
                    .or_else(|| photo.large())
                    .map(|s| photo.file(s)),
                photo
                    .stripped
                    .clone()
                    .map(|b| (format!("stripped:photo:{}", photo.id), b)),
            ),
            (None, Some(doc)) => (
                doc.thumb().map(|t| doc.thumb_file(t)),
                doc.stripped
                    .clone()
                    .map(|b| (format!("stripped:doc:{}", doc.id), b)),
            ),
            _ => (None, None),
        };
        let gif = row.kind == MediaKind::Gif;
        let playing = (row.doc.as_ref())
            .filter(|_| gif && !row.spoiler)
            .and_then(|doc| self.gif_cell(doc, (w, h)));
        let poster = |loc: Option<tdr_data::media::FileLoc>, stripped| {
            self.cover_canvas(
                loc.filter(|_| !row.spoiler),
                stripped,
                p.window_bg_over,
                corners,
                false,
                None,
            )
        };
        let picture = playing.unwrap_or_else(|| poster(loc, stripped));
        let selected = self.list(id).selected.contains(&row.key);
        let selecting = !self.list(id).selected.is_empty();
        let font = scale::font(FONT);
        let status = row.doc.as_ref().filter(|_| !selecting).map(|doc| {
            let state = self.document_state_in(doc, row.key);
            if let DocState::Loading(bytes) = state {
                let inner = lg(SONG_THUMB);
                return div()
                    .absolute()
                    .left(gpui::px((w - inner) / 2.))
                    .top(gpui::px((h - inner) / 2.))
                    .child(radial_circle(
                        inner,
                        bytes,
                        doc.size.max(0) as usize,
                        (p.msg_date_img_bg, p.history_file_thumb_icon_fg),
                        window,
                    ))
                    .into_any_element();
            }
            if gif {
                return div().into_any_element();
            }
            div()
                .absolute()
                .left(px(VIDEO_STATUS_MARGIN))
                .bottom(px(VIDEO_STATUS_MARGIN))
                .px(px(VIDEO_STATUS_PADDING))
                .rounded(px(VIDEO_STATUS_RADIUS))
                .bg(c(p.msg_date_img_bg))
                .flex()
                .items_center()
                .gap(px(VIDEO_STATUS_PADDING))
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(p.msg_date_img_fg))
                .whitespace_nowrap()
                .child(icon(
                    Icon::OverviewVideoPlay,
                    p.history_file_thumb_icon_fg,
                    window,
                ))
                .child(format_duration(doc.duration.floor() as i64))
                .into_any_element()
        });
        let check = |v: f32| v - lg(CHECK_SKIP) - lg(CHECK);
        self.row_frame(id, row, index, (w, h), cx)
            .child(
                self.row_area(id, row.key, "cell".into(), cx, |this, row, window, cx| {
                    this.media_row_act(row, MediaAct::Toggle, window, cx);
                })
                .size_full()
                .child(picture)
                .when(selected, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .bg(c(p.overview_photo_select_overlay)),
                    )
                })
                .children(status)
                .children(self.media_check(
                    self.list(id),
                    row.key,
                    (check(w), check(h)),
                    window,
                )),
            )
            .into_any_element()
    }

    /// The play button and the name of a song or a voice message.
    fn play_list_row(&mut self, id: ListId, row: &MediaRow, cx: &mut Context<Self>) {
        self.play_row(row, id == ListId::Player, cx);
        // Listened to.
        let rows = &mut self.list_mut(id).rows;
        if let Some(row) = rows.iter_mut().find(|r| r.key == row.key) {
            row.unplayed = false;
        }
    }

    /// A click on a row's file or photo.
    fn media_row_act(
        &mut self,
        row: &MediaRow,
        act: MediaAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Music plays here, downloaded or not.
        if act == MediaAct::Open
            && row.photo.is_none()
            && let Some(doc) = &row.doc
            && doc.kind == DocKind::Audio
            && !self.downloads_ui.loading(&doc.file().key())
        {
            self.play_row(row, false, cx);
            return;
        }
        if let Some((_, path)) = &row.download {
            let key = row.doc.as_ref().map(|d| d.file().key()).unwrap_or_default();
            if self.downloads_ui.loading(&key) {
                if act != MediaAct::Open {
                    self.cancel_file_download(&key);
                }
            } else {
                self.launch_file(path.clone(), cx);
            }
            return;
        }
        if act != MediaAct::Download
            && let Some(message) = &row.message
        {
            let from = (row.key.0, self.list_topic(row.key.0));
            if self.open_found_media(message, from, window, cx) {
                return;
            }
        }
        if let Some(photo) = &row.photo {
            if let Some(size) = photo.large() {
                let loc = photo.file(size);
                self.media_clicked(&loc, "photo.jpg", row.key, MediaAct::Open, window, cx);
            }
        } else if let Some(doc) = &row.doc {
            let name = document_title(doc);
            self.media_clicked(&doc.file(), &name, row.key, act, window, cx);
        }
    }

    /// `JumpToMessageClickHandler`.
    fn show_row_message(&mut self, row: &MediaRow, window: &mut Window, cx: &mut Context<Self>) {
        self.layers.hide_all();
        self.show_message(row.key.0, row.key.1, window, cx);
    }

    /// `ListWidget::showContextMenu`.
    pub(super) fn open_media_row_menu(&mut self, id: ListId, key: RowKey, at: Point<Pixels>) {
        let list = self.list(id);
        let Some(row) = list.rows.iter().find(|r| r.key == key).cloned() else {
            return;
        };
        // What another account plays isn't this one's to act on.
        if id == ListId::Player && self.plays_another() {
            return;
        }
        let mut e = Vec::new();
        self.push_row_entries(id, &row, None, &mut e);
        if !e.is_empty() {
            self.open_menu(e, at, super::menus::MenuTag::Other);
        }
    }

    /// The same over one of a message's links.
    fn open_media_link_menu(
        &mut self,
        id: ListId,
        key: RowKey,
        link: &LinkEntry,
        at: Point<Pixels>,
    ) {
        let Some(row) = self.list(id).rows.iter().find(|r| r.key == key).cloned() else {
            return;
        };
        let mut e = Vec::new();
        self.push_row_entries(id, &row, Some(link), &mut e);
        if !e.is_empty() {
            self.open_menu(e, at, super::menus::MenuTag::Other);
        }
    }

    /// The menu of a message of a profile's list (polls, saved messages): the row's own
    /// entries and what can be done with its poll.
    pub(super) fn open_media_message_menu(
        &mut self,
        id: ListId,
        key: RowKey,
        item: &MessageItem,
        at: Point<Pixels>,
    ) {
        let Some(row) = self.list(id).rows.iter().find(|r| r.key == key).cloned() else {
            return;
        };
        let mut e = Vec::new();
        self.push_row_entries(id, &row, None, &mut e);
        // Under "Go To Message".
        let mut place = usize::from(row.message.is_some()).min(e.len());
        for entry in self.poll_entries(key, item) {
            e.insert(place, entry);
            place += 1;
        }
        if !item.text.is_empty() && !item.perms.noforwards {
            let copy = MenuAction::Copy(item.text.to_string(), None);
            e.insert(place, Entry::action("Copy Text", Icon::MenuCopy, copy));
        }
        if !e.is_empty() {
            if row.kind.messages() {
                self.open_menu(e, at, super::menus::MenuTag::Message);
                self.attach_reactions(key);
            } else {
                self.open_menu(e, at, super::menus::MenuTag::Other);
            }
        }
    }

    fn push_row_entries(
        &self,
        id: ListId,
        row: &MediaRow,
        link: Option<&LinkEntry>,
        e: &mut Vec<Entry>,
    ) {
        let action = |act| MenuAction::MediaRow(id, row.key, act);
        if row.message.is_some() {
            e.push(Entry::action(
                "Go To Message",
                Icon::MenuShowInChat,
                action(RowAct::Go),
            ));
        }
        if let Some(doc) = &row.doc
            && row.kind != MediaKind::Link
        {
            let key = doc.file().key();
            if self.downloads_ui.loading(&key) {
                e.push(Entry::action(
                    "Cancel Download",
                    Icon::MenuCancel,
                    action(RowAct::Cancel),
                ));
            } else {
                let saved = row.download.is_some() || self.downloads_ui.path(&key).is_some();
                if saved {
                    e.push(Entry::action(
                        "Show in Folder",
                        Icon::MenuShowInFolder,
                        action(RowAct::Reveal),
                    ));
                }
                if id != ListId::Downloads
                    && row.message.as_ref().is_some_and(|m| !m.perms.noforwards)
                {
                    e.push(Entry::action(
                        "Save As...",
                        Icon::MenuDownload,
                        action(RowAct::SaveAs),
                    ));
                }
            }
        }
        if let Some(link) = link {
            let (label, text) = if link.email {
                ("Copy Email Address", link.url.clone())
            } else {
                ("Copy Link", link.url.clone())
            };
            e.push(Entry::action(
                label,
                Icon::MenuCopy,
                MenuAction::Copy(text, None),
            ));
        }
        let list = self.list(id);
        let delete = if id == ListId::Downloads {
            "Delete from disk"
        } else {
            "Delete"
        };
        let chosen = list.selected_rows();
        if list.selected.contains(&row.key) {
            if chosen.iter().all(row_can_forward) {
                e.push(Entry::action(
                    "Forward Selected",
                    Icon::MenuForward,
                    action(RowAct::ForwardSelected),
                ));
            }
            if id == ListId::Downloads {
                e.push(Entry::action(
                    delete,
                    Icon::MenuDelete,
                    action(RowAct::DeleteSelected),
                ));
            }
            e.push(Entry::action(
                "Clear Selection",
                Icon::MenuSelect,
                action(RowAct::ClearSelection),
            ));
            return;
        }
        if chosen.is_empty() {
            if row_can_forward(row) {
                e.push(Entry::action(
                    "Forward",
                    Icon::MenuForward,
                    action(RowAct::Forward),
                ));
            }
            let can_delete = id == ListId::Downloads
                || row
                    .message
                    .as_ref()
                    .is_some_and(|m| self.row_can_delete(row.key.0, m));
            if can_delete {
                e.push(Entry::action(
                    delete,
                    Icon::MenuDelete,
                    action(RowAct::Delete),
                ));
            }
        }
        // A song of a profile is in no message.
        if id == ListId::Downloads || (row.message.is_some() && id != ListId::Player) {
            e.push(Entry::action(
                "Select",
                Icon::MenuSelect,
                action(RowAct::Select),
            ));
        }
    }

    /// The chosen item of a row's menu.
    pub(super) fn media_row_action(
        &mut self,
        id: ListId,
        key: RowKey,
        act: RowAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = self.list(id).rows.iter().find(|r| r.key == key).cloned();
        let Some(row) = row else { return };
        let doc_key = row.doc.as_ref().map(|d| d.file().key());
        match act {
            RowAct::Go => self.show_row_message(&row, window, cx),
            RowAct::Cancel => {
                if let Some(key) = doc_key {
                    self.cancel_file_download(&key);
                }
            }
            RowAct::Reveal => {
                let path = match &row.download {
                    Some((_, path)) => Some(path.clone()),
                    None => doc_key.and_then(|k| self.downloads_ui.path(&k).cloned()),
                };
                if let Some(path) = path {
                    cx.reveal_path(&path);
                }
            }
            RowAct::SaveAs => {
                if let Some(doc) = &row.doc {
                    let name = crate::downloads::document_name(doc, row.date);
                    self.save_file_as(doc.file(), name, row.key, window, cx);
                }
            }
            RowAct::Forward => self.forward_rows(&[row], window, cx),
            RowAct::ForwardSelected => {
                let rows = self.list(id).selected_rows();
                self.forward_rows(&rows, window, cx);
            }
            RowAct::Delete if id == ListId::Downloads => self.ask_delete_downloads(vec![row]),
            RowAct::DeleteSelected if id == ListId::Downloads => {
                let rows = self.list(id).selected_rows();
                self.ask_delete_downloads(rows);
            }
            RowAct::Delete => {
                if let Some(m) = &row.message {
                    self.delete_found_message(row.key.0, m, cx);
                }
            }
            RowAct::DeleteSelected => {}
            RowAct::Select => {
                self.list_mut(id).selected.insert(key);
            }
            RowAct::ClearSelection => self.list_mut(id).selected.clear(),
        }
        cx.notify();
    }

    /// "Forward to…" with these messages (of one chat: the first one's, as a
    /// forward goes from one chat).
    pub(super) fn forward_rows(
        &mut self,
        rows: &[MediaRow],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(from) = rows.first().map(|r| r.key.0) else {
            return;
        };
        let mut messages: Vec<MessageItem> = rows
            .iter()
            .filter(|r| r.key.0 == from)
            .filter_map(|r| r.message.as_deref().cloned())
            .collect();
        messages.sort_by_key(|m| m.id);
        self.list_mut(ListId::Downloads).selected.clear();
        self.list_mut(ListId::Search).selected.clear();
        for place in [super::info::Place::Layer, super::info::Place::Side] {
            self.list_mut(ListId::Profile(place)).selected.clear();
        }
        self.forward_items(from, messages, window, cx);
    }

    /// The top bar while rows are selected (`TopBar::createSelectionControls`).
    pub(super) fn render_media_selection(
        &self,
        id: ListId,
        kind: MediaKind,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let rows = self.list(id).selected_rows();
        if rows.is_empty() {
            return None;
        }
        let p = self.palette();
        let colors = (p.menu_icon_fg, p.menu_icon_fg_over);
        let ripple = ((4., (height - 40.) / 2.), 40.);
        let font = scale::font(14.);
        let forward = rows.iter().all(row_can_forward);
        let (cancel_id, forward_id, delete_id) = match id {
            ListId::Downloads => ("dl-sel-cancel", "dl-sel-forward", "dl-sel-delete"),
            ListId::Search => ("se-sel-cancel", "se-sel-forward", "se-sel-delete"),
            ListId::Player => ("pl-sel-cancel", "pl-sel-forward", "pl-sel-delete"),
            ListId::Profile(super::info::Place::Layer) => {
                ("in-sel-cancel", "in-sel-forward", "in-sel-delete")
            }
            ListId::Profile(super::info::Place::Side) => {
                ("is-sel-cancel", "is-sel-forward", "is-sel-delete")
            }
        };
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(px(height))
                .occlude()
                .bg(c(p.window_bg))
                .flex()
                .items_center()
                .child(self.icon_button(
                    cancel_id,
                    Icon::InfoClose,
                    (48., height),
                    None,
                    ripple,
                    colors,
                    window,
                    cx,
                    move |this, _, _| this.list_mut(id).selected.clear(),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w(gpui::px(0.))
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.window_bold_fg))
                        .child(one_line(kind.selected(rows.len()))),
                )
                .when(forward, |d| {
                    d.child(self.icon_button(
                        forward_id,
                        Icon::MenuForward,
                        (48., height),
                        None,
                        ripple,
                        colors,
                        window,
                        cx,
                        move |this, window, cx| {
                            let rows = this.list(id).selected_rows();
                            this.forward_rows(&rows, window, cx);
                        },
                    ))
                })
                .when(id == ListId::Downloads, |d| {
                    d.child(self.icon_button(
                        delete_id,
                        Icon::MenuDelete,
                        (48., height),
                        None,
                        ripple,
                        colors,
                        window,
                        cx,
                        move |this, _, _| {
                            let rows = this.list(id).selected_rows();
                            this.ask_delete_downloads(rows);
                        },
                    ))
                })
                .into_any_element(),
        )
    }
}

fn row_can_forward(row: &MediaRow) -> bool {
    row.message
        .as_ref()
        .is_some_and(|m| m.id > 0 && !m.perms.noforwards)
}

/// What a row's menu does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RowAct {
    Go,
    Cancel,
    Reveal,
    SaveAs,
    Forward,
    ForwardSelected,
    Delete,
    DeleteSelected,
    Select,
    ClearSelection,
}

/// The rows a message of a search gives (`Provider::createLayout`).
pub(super) fn message_row(
    kind: MediaKind,
    peer: PeerKey,
    item: &Arc<MessageItem>,
    name: String,
) -> Option<MediaRow> {
    let view = item.media_view.as_deref();
    let mut row = MediaRow {
        key: (peer, item.id),
        kind,
        date: item.date,
        doc: None,
        photo: None,
        spoiler: false,
        link: None,
        name,
        unplayed: item.media_unread,
        message: Some(item.clone()),
        download: None,
    };
    match (kind, view) {
        (MediaKind::Link, view) => {
            let page = match view {
                Some(MediaView::WebPage(page)) => Some(page),
                _ => None,
            };
            row.link = Some(Arc::new(link_row(item, page)));
            row.photo = page.and_then(|p| p.photo.clone()).map(Arc::new);
            row.doc = page.and_then(|p| p.document.clone()).map(Arc::new);
        }
        (MediaKind::Photo, Some(MediaView::Photo { photo, spoiler })) => {
            row.photo = Some(Arc::new(photo.clone()));
            row.spoiler = *spoiler;
        }
        (
            MediaKind::Video
            | MediaKind::Gif
            | MediaKind::File
            | MediaKind::Music
            | MediaKind::Voice,
            Some(MediaView::Document { doc, spoiler }),
        ) => {
            if kind != MediaKind::Voice {
                row.name = document_title(doc);
            }
            row.doc = Some(Arc::new(doc.clone()));
            row.spoiler = *spoiler;
        }
        // Drawn as in the chat (`ui/info/polls.rs`).
        (MediaKind::Poll, Some(MediaView::Poll(_))) | (MediaKind::Saved, _) => {}
        _ => return None,
    }
    Some(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_performer_is_semibold() {
        assert_eq!(semibold_part("Band – Song", "Band", "Song"), 4);
        assert_eq!(semibold_part("Song", "", "Song"), 4);
        assert_eq!(semibold_part("Band", "Band", ""), 4);
        assert_eq!(semibold_part("track.mp3", "Band", "Song"), 9);
    }

    #[test]
    fn sites() {
        assert_eq!(
            site_of("https://www.example.com/a"),
            Some(("E".into(), "Example".into()))
        );
        assert_eq!(
            site_of("me@mail.example.org"),
            Some(("E".into(), "Example".into()))
        );
        assert_eq!(site_of("localhost"), None);
    }

    #[test]
    fn punctuation_after_links() {
        assert!(only_punctuation(" !..", ""));
        assert!(!only_punctuation("see", ""));
        assert!(!only_punctuation("", ""));
    }
}
