//! The line under a chat's name (`HistoryItem::toPreview`).

use super::*;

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
pub(super) const MAX_PREVIEW_IMAGES: usize = 3;

/// `Media::replyPreview`: the picture beside a reply.
pub(super) fn reply_image(
    view: &tdr_data::media::MediaView,
    origin: (PeerKey, i32),
) -> Option<PreviewImage> {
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

pub(super) fn doc_preview(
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
pub(super) fn album_counts(views: &[tdr_data::media::MediaView]) -> String {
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
pub(super) type PreviewText = (
    String,
    Vec<std::ops::Range<usize>>,
    Vec<(std::ops::Range<usize>, i64)>,
    Vec<(std::ops::Range<usize>, u8)>,
);

/// `DialogsPreviewText`: a message's whole text on one line (line breaks as
/// spaces, trimmed), with its spoilers and custom emoji moved along.
pub(super) fn preview_text(m: &MessageRow, info: &describe::MessageInfo) -> PreviewText {
    let (text, spoilers, custom, formats) = preview_lines(m, info);
    (text.replace(['\n', '\r'], " "), spoilers, custom, formats)
}

/// The same with its line breaks (a reply's text: `ItemTextDefaultOptions`).
pub(super) fn preview_lines(m: &MessageRow, info: &describe::MessageInfo) -> PreviewText {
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
pub(super) fn last_line_of(store: &Storage, m: &MessageRow, is_channel: bool) -> LastLine {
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

pub(super) fn last_line_content(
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

/// An article's text without the characters its pictures and buttons stand in
/// (one-line previews).
pub fn without_objects(text: &str) -> String {
    let object = tdr_data::rich::OBJECT;
    text.replace(&format!("{object}\n"), "").replace(object, "")
}

/// `kMinLoginCode`: codes of "Telegram" are hidden from five characters on.
pub(super) const LOGIN_CODE_MIN: usize = 5;

/// A message's text: the stored one, or a rich message's flattened text.
pub(super) fn row_text(m: &MessageRow, info: &describe::MessageInfo) -> String {
    if let Some(rich) = &info.rich_text {
        return rich.clone();
    }
    match m.text.as_str() {
        "[media]" | "[service message]" => String::new(),
        t => t.to_string(),
    }
}
