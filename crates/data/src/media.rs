//! What a message's media is, as the chat draws it (tdesktop's `Data::Media*`
//! and the `HistoryView::*` media views' inputs): photos with their sizes,
//! documents with their kinds and thumbnails, link previews, polls, places,
//! contacts and the rest; where their files live (`FileLoc`) and how to
//! download them.

use std::sync::OnceLock;

use tdr_api::Client;
use tdr_storage::PeerKey;
use tdr_tl::{enums, functions, types};

use crate::{Error, Result};

/// One size of a photo or a thumbnail (`photoSize`, `photoSizeProgressive`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SizeRef {
    pub kind: String,
    pub w: i32,
    pub h: i32,
    pub size: i32,
}

/// A photo (`photo`): its sizes, the tiny inline preview (`photoStrippedSize`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoRef {
    pub id: i64,
    pub access_hash: i64,
    pub file_reference: Vec<u8>,
    pub dc_id: i32,
    pub sizes: Vec<SizeRef>,
    pub stripped: Option<Vec<u8>>,
    /// A picture from the web, through Telegram's servers (`webDocument`: its
    /// address and access hash).
    pub web: Option<(String, i64)>,
}

impl PhotoRef {
    /// The largest size's dimensions.
    pub fn dimensions(&self) -> (i32, i32) {
        self.sizes
            .iter()
            .max_by_key(|s| i64::from(s.w) * i64::from(s.h))
            .map_or((1, 1), |s| (s.w.max(1), s.h.max(1)))
    }

    /// The size shown in the chat (`PhotoSize::Large`: the largest up to
    /// 1280 px, `y` or `x`).
    pub fn large(&self) -> Option<&SizeRef> {
        self.sizes
            .iter()
            .filter(|s| s.w.max(s.h) <= 1280)
            .max_by_key(|s| i64::from(s.w) * i64::from(s.h))
            .or_else(|| self.sizes.iter().min_by_key(|s| s.w))
    }

    /// `PhotoSize::Small`: the `s` size (a 100 px box), else the smallest.
    pub fn small(&self) -> Option<&SizeRef> {
        self.sizes.iter().find(|s| s.kind == "s").or_else(|| {
            self.sizes
                .iter()
                .filter(|s| s.w > 0)
                .min_by_key(|s| i64::from(s.w) * i64::from(s.h))
        })
    }

    pub fn file(&self, size: &SizeRef) -> FileLoc {
        if let Some((url, access_hash)) = &self.web {
            return FileLoc::Web {
                url: url.clone(),
                access_hash: *access_hash,
            };
        }
        if self.dc_id == 0 {
            return FileLoc::Demo {
                id: self.id,
                w: size.w,
                h: size.h,
            };
        }
        FileLoc::Photo {
            id: self.id,
            access_hash: self.access_hash,
            file_reference: self.file_reference.clone(),
            dc_id: self.dc_id,
            size: size.kind.clone(),
        }
    }
}

/// What a document is (`DocumentData::type` and its flags).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocKind {
    File,
    Video,
    Gif,
    /// A round video message.
    Round,
    Voice,
    /// Music (`song`).
    Audio,
    Sticker,
}

/// A sticker's format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StickerFormat {
    Webp,
    Tgs,
    Webm,
}

/// A document (`document`) with what its attributes say.
#[derive(Debug, Clone, PartialEq)]
pub struct DocRef {
    pub id: i64,
    pub access_hash: i64,
    pub file_reference: Vec<u8>,
    pub dc_id: i32,
    pub size: i64,
    pub mime: String,
    pub name: String,
    pub kind: DocKind,
    pub w: i32,
    pub h: i32,
    /// Seconds.
    pub duration: f64,
    /// A voice message's waveform, 5-bit values (`documentWaveformDecode`).
    pub waveform: Vec<u8>,
    pub performer: String,
    pub title: String,
    pub sticker: Option<StickerFormat>,
    /// The sticker's emoji.
    pub alt: String,
    pub thumbs: Vec<SizeRef>,
    pub stripped: Option<Vec<u8>>,
    /// A GIF's small video (`videoThumbnail`): its `thumb_size` and bytes.
    pub small_video: Option<(String, i32)>,
    /// To be played once (`ttlSeconds` of the message's media).
    pub once: bool,
    /// The document as sent (stickers are downloaded like custom emoji).
    pub raw: Option<enums::Document>,
    /// The same video in other qualities, the best first (`VideoData::qualities`).
    pub qualities: Vec<DocRef>,
}

impl DocRef {
    /// The thumbnail shown (`thumbnailLocation`: the largest `m` or `s`).
    pub fn thumb(&self) -> Option<&SizeRef> {
        self.thumbs
            .iter()
            .filter(|t| t.w > 0)
            .max_by_key(|t| i64::from(t.w) * i64::from(t.h))
    }

    pub fn thumb_file(&self, size: &SizeRef) -> FileLoc {
        if self.dc_id == 0 {
            return FileLoc::Demo {
                id: self.id,
                w: size.w,
                h: size.h,
            };
        }
        FileLoc::DocumentThumb {
            id: self.id,
            access_hash: self.access_hash,
            file_reference: self.file_reference.clone(),
            dc_id: self.dc_id,
            size: size.kind.clone(),
        }
    }

    /// The whole file (`FileLoc::Document`).
    pub fn file(&self) -> FileLoc {
        if self.dc_id == 0 {
            return FileLoc::Demo {
                id: self.id,
                w: 0,
                h: 0,
            };
        }
        FileLoc::Document {
            id: self.id,
            access_hash: self.access_hash,
            file_reference: self.file_reference.clone(),
            dc_id: self.dc_id,
        }
    }

    /// What plays in the lists of GIFs: the small video when there is one, and its
    /// size in bytes.
    pub fn preview_video(&self) -> (FileLoc, usize) {
        match &self.small_video {
            Some((kind, size)) if self.dc_id != 0 => (
                FileLoc::DocumentThumb {
                    id: self.id,
                    access_hash: self.access_hash,
                    file_reference: self.file_reference.clone(),
                    dc_id: self.dc_id,
                    size: kind.clone(),
                },
                (*size).max(0) as usize,
            ),
            _ => (self.file(), self.size.max(0) as usize),
        }
    }

    /// The file's extension, lower case (`DocumentFileNameForSave`'s).
    pub fn extension(&self) -> String {
        self.name
            .rsplit_once('.')
            .map(|(_, e)| e.to_lowercase())
            .unwrap_or_default()
    }

    /// An image file shown as a file (`isImage`).
    pub fn is_image(&self) -> bool {
        self.mime.starts_with("image/")
    }
}

/// A link preview (`webPage`).
#[derive(Debug, Clone, PartialEq)]
pub struct WebPageView {
    pub url: String,
    pub kind: String,
    pub site_name: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub photo: Option<PhotoRef>,
    pub document: Option<DocRef>,
    /// The photo is shown large under the text (`!computeDefaultSmallMedia`).
    pub large_media: bool,
    pub duration: Option<i32>,
    /// It has an Instant View (`cached_page`).
    pub iv: bool,
    /// A sticker or emoji set's link: its first stickers (shown 2 x 2) and
    /// whether it is an emoji set.
    pub set_stickers: Vec<enums::Document>,
    pub emoji_set: bool,
    /// A collectible's link (`webPageAttributeUniqueStarGift`): the gift shown, and
    /// the documents its pictures are.
    pub gift: Option<Box<crate::gifts::Unique>>,
    pub gift_docs: Vec<enums::Document>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PollAnswerView {
    pub option: Vec<u8>,
    pub text: String,
    pub entities: Vec<crate::describe::Entity>,
    pub voters: i32,
    pub chosen: bool,
    pub correct: bool,
    /// Whose userpics stand beside the count.
    pub recent: Vec<PeerKey>,
    /// Its picture.
    pub photo: Option<PhotoRef>,
    pub document: Option<DocRef>,
}

/// A poll (`poll` with `pollResults`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PollView {
    pub id: i64,
    pub hash: i64,
    pub question: String,
    pub entities: Vec<crate::describe::Entity>,
    pub answers: Vec<PollAnswerView>,
    pub total_voters: i32,
    pub closed: bool,
    pub quiz: bool,
    pub public: bool,
    pub multiple: bool,
    /// We voted (some answer is `chosen`).
    pub voted: bool,
    /// It is our poll.
    pub creator: bool,
    /// Results only show when it ends.
    pub hide_results: bool,
    /// The vote can't be taken back.
    pub no_revote: bool,
    /// Everyone sees the answers in their own order.
    pub shuffled: bool,
    /// Others may add answers.
    pub open: bool,
    pub subscribers_only: bool,
    /// Only from these countries.
    pub countries: Vec<String>,
    pub close_date: Option<i32>,
    pub recent: Vec<PeerKey>,
    /// A quiz's explanation.
    pub solution: Option<(String, Vec<crate::describe::Entity>)>,
    /// The picture over the question.
    pub photo: Option<PhotoRef>,
    pub document: Option<DocRef>,
}

impl PollView {
    /// The answers in the order they are shown to `user`.
    pub fn sort_for(&mut self, user: i64) {
        if self.shuffled && !self.creator {
            let id = self.id;
            self.answers
                .sort_by_cached_key(|a| crate::polls::shuffle_value(user, id, &a.option));
        }
    }
}

/// A place (`messageMediaGeo`, `messageMediaVenue`, `messageMediaGeoLive`).
#[derive(Debug, Clone, PartialEq)]
pub struct GeoView {
    pub lat: f64,
    pub long: f64,
    pub access_hash: i64,
    pub title: String,
    pub address: String,
    pub live_period: Option<i32>,
}

impl GeoView {
    /// The map image (`LocationThumbnail`: 320 x 240 at zoom 15, scale 2).
    pub fn map(&self) -> FileLoc {
        self.map_sized((320, 240), 15)
    }

    /// The map of another size.
    pub fn map_sized(&self, (w, h): (i32, i32), zoom: i32) -> FileLoc {
        let (w, h) = (w.clamp(16, 1024), h.clamp(16, 1024));
        if self.access_hash == 0 {
            return FileLoc::Demo {
                id: (self.lat * 1000.) as i64,
                w,
                h,
            };
        }
        FileLoc::Map {
            lat: self.lat.to_bits(),
            long: self.long.to_bits(),
            access_hash: self.access_hash,
            w,
            h,
            zoom,
            scale: 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactView {
    pub first_name: String,
    pub last_name: String,
    pub phone: String,
    pub user_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoView {
    pub title: String,
    pub items: Vec<TodoTask>,
    /// Others may mark tasks as done.
    pub others_complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoTask {
    pub id: i32,
    pub text: String,
    /// Who marked it as done.
    pub done_by: Option<PeerKey>,
}

/// A giveaway announced (`Data::GiveawayStart`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GiveawayView {
    pub channels: Vec<i64>,
    /// ISO codes.
    pub countries: Vec<String>,
    pub prize: String,
    pub quantity: i32,
    /// Of Telegram Premium, or else it is for `stars`.
    pub months: i32,
    pub stars: i64,
    pub until: i32,
    pub only_new: bool,
}

/// Its winners (`Data::GiveawayResults`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WinnersView {
    pub channel: i64,
    pub more_channels: i32,
    /// The message that announced it.
    pub launch: i32,
    pub winners: Vec<i64>,
    pub count: i32,
    pub unclaimed: i32,
    pub prize: String,
    pub months: i32,
    pub stars: i64,
    pub until: i32,
    pub only_new: bool,
}

/// A message's media as the chat shows it.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum MediaView {
    Photo {
        photo: PhotoRef,
        spoiler: bool,
    },
    Document {
        doc: DocRef,
        spoiler: bool,
    },
    WebPage(WebPageView),
    Poll(PollView),
    Geo(GeoView),
    Contact(ContactView),
    Dice {
        emoji: String,
        value: i32,
    },
    Game {
        title: String,
        description: String,
        photo: Option<PhotoRef>,
    },
    Invoice {
        title: String,
        description: String,
        amount: i64,
        currency: String,
        /// The receipt's message once paid (`receipt_msg_id`).
        receipt: Option<i32>,
        test: bool,
        /// Paid media (`extended_media`).
        paid_media: bool,
        photo: Option<PhotoRef>,
    },
    /// A forwarded story.
    Story {
        peer: PeerKey,
        id: i32,
        /// What it shows, when the message says it.
        media: Option<Box<MediaView>>,
        gone: bool,
    },
    Giveaway(GiveawayView),
    Winners(WinnersView),
    /// Photos and videos opened for Stars; `locked` while not paid, with blurred
    /// pictures then.
    Paid {
        stars: i64,
        locked: bool,
        items: Vec<MediaView>,
    },
    Todo(TodoView),
    /// Media this client does not show (a placeholder line).
    Unsupported,
}

impl MediaView {
    /// A photo or a video in a grid (albums).
    pub fn is_visual(&self) -> bool {
        match self {
            MediaView::Photo { .. } => true,
            MediaView::Document { doc, .. } => {
                matches!(doc.kind, DocKind::Video | DocKind::Gif)
            }
            _ => false,
        }
    }
}

/// `documentWaveformDecode`: 5-bit values packed little-endian.
pub fn decode_waveform(bytes: &[u8]) -> Vec<u8> {
    let count = bytes.len() * 8 / 5;
    (0..count)
        .map(|i| {
            let bit = i * 5;
            let byte = bit / 8;
            let shift = bit % 8;
            let lo = u16::from(bytes[byte]);
            let hi = u16::from(*bytes.get(byte + 1).unwrap_or(&0));
            (((hi << 8 | lo) >> shift) & 0x1f) as u8
        })
        .collect()
}

fn sizes_of(list: &[enums::PhotoSize]) -> (Vec<SizeRef>, Option<Vec<u8>>) {
    let mut sizes = Vec::new();
    let mut stripped = None;
    for s in list {
        match s {
            enums::PhotoSize::PhotoSize(s) => sizes.push(SizeRef {
                kind: s.r#type.clone(),
                w: s.w,
                h: s.h,
                size: s.size,
            }),
            enums::PhotoSize::PhotoCachedSize(s) => sizes.push(SizeRef {
                kind: s.r#type.clone(),
                w: s.w,
                h: s.h,
                size: s.bytes.len() as i32,
            }),
            enums::PhotoSize::Progressive(s) => sizes.push(SizeRef {
                kind: s.r#type.clone(),
                w: s.w,
                h: s.h,
                size: s.sizes.last().copied().unwrap_or(0),
            }),
            enums::PhotoSize::PhotoStrippedSize(s) => stripped = Some(s.bytes.to_vec()),
            _ => {}
        }
    }
    (sizes, stripped)
}

pub fn photo_ref(photo: &enums::Photo) -> Option<PhotoRef> {
    let enums::Photo::Photo(p) = photo else {
        return None;
    };
    let (sizes, stripped) = sizes_of(&p.sizes);
    Some(PhotoRef {
        id: p.id,
        access_hash: p.access_hash,
        file_reference: p.file_reference.to_vec(),
        dc_id: p.dc_id,
        sizes,
        stripped,
        web: None,
    })
}

/// `Session::photoFromWeb`: a bot's picture on its own server.
pub(crate) fn web_photo(document: &enums::WebDocument) -> Option<PhotoRef> {
    // The ones without a proxy would be asked from their own servers.
    let enums::WebDocument::WebDocument(d) = document else {
        return None;
    };
    // `GetSizeForDocument`.
    let (w, h) = d.attributes.iter().find_map(|a| match a {
        enums::DocumentAttribute::ImageSize(s) => Some((s.w, s.h)),
        _ => None,
    })?;
    if w <= 0 || h <= 0 {
        return None;
    }
    Some(PhotoRef {
        id: d.access_hash,
        access_hash: d.access_hash,
        file_reference: Vec::new(),
        dc_id: 0,
        // The size told is not reliable, it isn't used.
        sizes: vec![SizeRef {
            kind: "x".into(),
            w,
            h,
            size: 0,
        }],
        stripped: None,
        web: Some((d.url.clone(), d.access_hash)),
    })
}

/// `DocumentData::setVideoQualities`: one of each height, the smaller file of two.
fn qualities_of(list: &[enums::Document]) -> Vec<DocRef> {
    let height = |d: &DocRef| d.w.min(d.h);
    let mut out: Vec<DocRef> = (list.iter())
        .filter_map(|d| doc_ref(d, false, false, true))
        .filter(|d| d.kind == DocKind::Video && height(d) > 0)
        .collect();
    out.sort_by_key(|d| (std::cmp::Reverse(height(d)), d.size));
    out.dedup_by_key(|d| height(d));
    out
}

pub fn doc_ref(
    document: &enums::Document,
    voice: bool,
    round: bool,
    video: bool,
) -> Option<DocRef> {
    use enums::DocumentAttribute as A;
    let enums::Document::Document(d) = document else {
        return None;
    };
    let (thumbs, stripped) = sizes_of(d.thumbs.as_deref().unwrap_or(&[]));
    let mut out = DocRef {
        id: d.id,
        access_hash: d.access_hash,
        file_reference: d.file_reference.to_vec(),
        dc_id: d.dc_id,
        size: d.size,
        mime: d.mime_type.clone(),
        name: String::new(),
        kind: DocKind::File,
        w: 0,
        h: 0,
        duration: 0.,
        waveform: Vec::new(),
        performer: String::new(),
        title: String::new(),
        sticker: None,
        alt: String::new(),
        thumbs,
        stripped,
        small_video: d.video_thumbs.iter().flatten().find_map(|v| match v {
            enums::VideoSize::VideoSize(v) if v.r#type == "v" => Some((v.r#type.clone(), v.size)),
            _ => None,
        }),
        once: false,
        raw: None,
        qualities: Vec::new(),
    };
    let (mut is_voice, mut is_round, mut is_video) = (voice, round, video);
    let (mut audio, mut animated, mut sticker) = (false, false, false);
    for a in &d.attributes {
        match a {
            A::Filename(f) => out.name = f.file_name.clone(),
            A::ImageSize(s) => {
                out.w = s.w;
                out.h = s.h;
            }
            A::Video(v) => {
                is_video = true;
                is_round |= v.round_message;
                out.w = v.w;
                out.h = v.h;
                out.duration = v.duration;
            }
            A::Audio(a) => {
                audio = true;
                is_voice |= a.voice;
                out.duration = f64::from(a.duration);
                out.title = a.title.clone().unwrap_or_default();
                out.performer = a.performer.clone().unwrap_or_default();
                if let Some(w) = &a.waveform {
                    out.waveform = decode_waveform(w);
                }
            }
            A::Sticker(s) => {
                sticker = true;
                out.alt = s.alt.clone();
            }
            A::Animated => animated = true,
            _ => {}
        }
    }
    out.kind = if sticker {
        out.sticker = match out.mime.as_str() {
            "application/x-tgsticker" => Some(StickerFormat::Tgs),
            "video/webm" => Some(StickerFormat::Webm),
            "image/webp" => Some(StickerFormat::Webp),
            _ => None,
        };
        if out.sticker.is_some() {
            out.raw = Some(document.clone());
            if out.w == 0 {
                out.w = 512;
                out.h = 512;
            }
            DocKind::Sticker
        } else {
            DocKind::File
        }
    } else if is_voice {
        DocKind::Voice
    } else if is_round {
        DocKind::Round
    } else if animated && (is_video || out.mime == "image/gif") {
        DocKind::Gif
    } else if is_video {
        DocKind::Video
    } else if audio {
        DocKind::Audio
    } else {
        DocKind::File
    };
    Some(out)
}

fn text_of(t: &enums::TextWithEntities) -> String {
    let enums::TextWithEntities::TextWithEntities(t) = t;
    t.text.clone()
}

fn entities_of(t: &enums::TextWithEntities) -> Vec<crate::describe::Entity> {
    let enums::TextWithEntities::TextWithEntities(t) = t;
    crate::describe::entities(&t.entities)
}

fn geo_of(geo: &enums::GeoPoint) -> Option<(f64, f64, i64)> {
    match geo {
        enums::GeoPoint::GeoPoint(g) => Some((g.lat, g.long, g.access_hash)),
        enums::GeoPoint::Empty => None,
    }
}

/// Media not paid for yet: only its size and a tiny picture.
fn preview_photo(m: &types::MessageExtendedMediaPreview) -> PhotoRef {
    let stripped = match &m.thumb {
        Some(enums::PhotoSize::PhotoStrippedSize(s)) => Some(s.bytes.to_vec()),
        _ => None,
    };
    // Blurred pictures are kept by this id.
    let id = (stripped.iter().flatten()).fold(1i64, |id, b| {
        id.wrapping_mul(0x100_0000_01b3) ^ i64::from(*b)
    });
    PhotoRef {
        id,
        access_hash: 0,
        file_reference: Vec::new(),
        dc_id: 0,
        sizes: vec![SizeRef {
            kind: String::new(),
            w: m.w.unwrap_or(0).max(1),
            h: m.h.unwrap_or(0).max(1),
            size: 0,
        }],
        stripped,
        web: None,
    }
}

/// The media of a message as the chat shows it.
pub fn media_view(media: &enums::MessageMedia) -> Option<MediaView> {
    use enums::MessageMedia as M;
    Some(match media {
        M::Empty => return None,
        M::Photo(p) => MediaView::Photo {
            photo: photo_ref(p.photo.as_ref()?)?,
            spoiler: p.spoiler,
        },
        M::Document(d) => MediaView::Document {
            doc: DocRef {
                once: d.ttl_seconds.is_some(),
                qualities: qualities_of(d.alt_documents.as_deref().unwrap_or_default()),
                ..doc_ref(d.document.as_ref()?, d.voice, d.round, d.video)?
            },
            spoiler: d.spoiler,
        },
        M::WebPage(w) => {
            let enums::WebPage::WebPage(page) = &w.webpage else {
                return None;
            };
            let photo = page.photo.as_ref().and_then(photo_ref);
            let document = page
                .document
                .as_ref()
                .and_then(|d| doc_ref(d, false, false, false));
            let kind = page.r#type.clone().unwrap_or_default();
            // `computeDefaultSmallMedia`: articles and the like show a small
            // photo at the right; the sender may force either.
            let small_default = !page.has_large_media
                || matches!(
                    kind.as_str(),
                    "article"
                        | "telegram_user"
                        | "telegram_bot"
                        | "telegram_channel"
                        | "telegram_megagroup"
                        | "telegram_chat"
                );
            let large_media = if w.force_large_media {
                true
            } else if w.force_small_media {
                false
            } else {
                !small_default && (photo.is_some() || document.is_some())
            };
            let set = page
                .attributes
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .find_map(|a| match a {
                    enums::WebPageAttribute::StickerSet(s) => Some(s),
                    _ => None,
                });
            let mut gift_docs = Vec::new();
            let gift = (page.attributes.iter().flatten()).find_map(|a| match a {
                enums::WebPageAttribute::UniqueStarGift(g) => {
                    crate::gifts::of_kind(&g.gift, &mut gift_docs)?.unique
                }
                _ => None,
            });
            MediaView::WebPage(WebPageView {
                gift: gift.map(Box::new),
                gift_docs,
                iv: page.cached_page.is_some(),
                set_stickers: set
                    .map(|s| s.stickers.iter().take(4).cloned().collect())
                    .unwrap_or_default(),
                emoji_set: set.is_some_and(|s| s.emojis),
                url: page.url.clone(),
                kind,
                site_name: page.site_name.clone().unwrap_or_default(),
                title: page.title.clone().unwrap_or_default(),
                description: page.description.clone().unwrap_or_default(),
                author: page.author.clone().unwrap_or_default(),
                photo,
                document,
                large_media,
                duration: page.duration,
            })
        }
        M::Poll(p) => {
            let enums::Poll::Poll(poll) = &p.poll;
            let enums::PollResults::PollResults(results) = &p.results;
            let voters = results.results.as_deref().unwrap_or(&[]);
            let peers = |list: Option<&Vec<enums::Peer>>| -> Vec<PeerKey> {
                let list = list.into_iter().flatten();
                list.map(crate::convert::peer_key).collect()
            };
            // A photo, or a video, sticker or file.
            let pictures = |media: Option<&M>| match media {
                Some(M::Photo(p)) => (p.photo.as_ref().and_then(photo_ref), None),
                Some(M::Document(d)) => {
                    let doc = d.document.as_ref();
                    let doc = doc.and_then(|x| doc_ref(x, d.voice, d.round, d.video));
                    (None, doc)
                }
                _ => (None, None),
            };
            let answers: Vec<PollAnswerView> = poll
                .answers
                .iter()
                .filter_map(|a| match a {
                    enums::PollAnswer::PollAnswer(a) => Some(a),
                    _ => None,
                })
                .map(|a| {
                    let result = voters.iter().find_map(|v| {
                        let enums::PollAnswerVoters::PollAnswerVoters(v) = v;
                        (v.option == a.option).then_some(v)
                    });
                    let (photo, document) = pictures(a.media.as_ref());
                    PollAnswerView {
                        option: a.option.to_vec(),
                        text: text_of(&a.text),
                        entities: entities_of(&a.text),
                        recent: peers(result.and_then(|r| r.recent_voters.as_ref())),
                        photo,
                        document,
                        voters: result.and_then(|r| r.voters).unwrap_or(0),
                        chosen: result.is_some_and(|r| r.chosen),
                        correct: result.is_some_and(|r| r.correct),
                    }
                })
                .collect();
            let voted = answers.iter().any(|a| a.chosen);
            let (photo, document) = pictures(p.attached_media.as_ref());
            MediaView::Poll(PollView {
                id: poll.id,
                hash: poll.hash,
                question: text_of(&poll.question),
                entities: entities_of(&poll.question),
                creator: poll.creator,
                hide_results: poll.hide_results_until_close,
                no_revote: poll.revoting_disabled,
                shuffled: poll.shuffle_answers,
                open: poll.open_answers,
                subscribers_only: poll.subscribers_only,
                countries: poll.countries_iso2.clone().unwrap_or_default(),
                close_date: poll.close_date,
                recent: peers(results.recent_voters.as_ref()),
                solution: results.solution.clone().filter(|s| !s.is_empty()).map(|s| {
                    let entities = results.solution_entities.as_deref().unwrap_or(&[]);
                    (s, crate::describe::entities(entities))
                }),
                photo,
                document,
                total_voters: results.total_voters.unwrap_or(0),
                closed: poll.closed,
                quiz: poll.quiz,
                public: poll.public_voters,
                multiple: poll.multiple_choice,
                voted,
                answers,
            })
        }
        M::Geo(g) => {
            let (lat, long, access_hash) = geo_of(&g.geo)?;
            MediaView::Geo(GeoView {
                lat,
                long,
                access_hash,
                title: String::new(),
                address: String::new(),
                live_period: None,
            })
        }
        M::Venue(v) => {
            let (lat, long, access_hash) = geo_of(&v.geo)?;
            MediaView::Geo(GeoView {
                lat,
                long,
                access_hash,
                title: v.title.clone(),
                address: v.address.clone(),
                live_period: None,
            })
        }
        M::GeoLive(g) => {
            let (lat, long, access_hash) = geo_of(&g.geo)?;
            MediaView::Geo(GeoView {
                lat,
                long,
                access_hash,
                title: String::new(),
                address: String::new(),
                live_period: Some(g.period),
            })
        }
        M::Contact(c) => MediaView::Contact(ContactView {
            first_name: c.first_name.clone(),
            last_name: c.last_name.clone(),
            phone: c.phone_number.clone(),
            user_id: c.user_id,
        }),
        M::Dice(d) => MediaView::Dice {
            emoji: d.emoticon.clone(),
            value: d.value,
        },
        M::Game(g) => {
            let enums::Game::Game(game) = &g.game;
            MediaView::Game {
                title: game.title.clone(),
                description: game.description.clone(),
                photo: photo_ref(&game.photo),
            }
        }
        M::Invoice(i) => MediaView::Invoice {
            title: i.title.clone(),
            description: i.description.clone(),
            amount: i.total_amount,
            currency: i.currency.clone(),
            receipt: i.receipt_msg_id.filter(|&id| id != 0),
            test: i.test,
            paid_media: i.extended_media.is_some(),
            photo: i.photo.as_ref().and_then(web_photo),
        },
        M::Story(s) => MediaView::Story {
            peer: crate::convert::peer_key(&s.peer),
            id: s.id,
            media: match &s.story {
                Some(enums::StoryItem::StoryItem(story)) => media_view(&story.media).map(Box::new),
                _ => None,
            },
            gone: matches!(s.story, Some(enums::StoryItem::Deleted(_))),
        },
        M::Giveaway(g) => MediaView::Giveaway(GiveawayView {
            channels: g.channels.clone(),
            countries: g.countries_iso2.clone().unwrap_or_default(),
            prize: g.prize_description.clone().unwrap_or_default(),
            quantity: g.quantity,
            months: g.months.unwrap_or(0),
            stars: g.stars.unwrap_or(0),
            until: g.until_date,
            only_new: g.only_new_subscribers,
        }),
        M::GiveawayResults(g) => MediaView::Winners(WinnersView {
            channel: g.channel_id,
            more_channels: g.additional_peers_count.unwrap_or(0),
            launch: g.launch_msg_id,
            winners: g.winners.clone(),
            count: g.winners_count,
            unclaimed: g.unclaimed_count,
            prize: g.prize_description.clone().unwrap_or_default(),
            months: g.months.unwrap_or(0),
            stars: g.stars.unwrap_or(0),
            until: g.until_date,
            only_new: g.only_new_subscribers,
        }),
        M::PaidMedia(p) => {
            let mut locked = false;
            let items = (p.extended_media.iter())
                .filter_map(|m| match m {
                    enums::MessageExtendedMedia::MessageExtendedMedia(m) => media_view(&m.media),
                    enums::MessageExtendedMedia::Preview(m) => {
                        locked = true;
                        Some(MediaView::Photo {
                            photo: preview_photo(m),
                            spoiler: true,
                        })
                    }
                })
                .collect();
            MediaView::Paid {
                stars: p.stars_amount,
                locked,
                items,
            }
        }
        M::ToDo(t) => {
            let enums::TodoList::TodoList(list) = &t.todo;
            let done: Vec<(i32, PeerKey)> = (t.completions.iter().flatten())
                .map(|c| {
                    let enums::TodoCompletion::TodoCompletion(c) = c;
                    (c.id, crate::convert::peer_key(&c.completed_by))
                })
                .collect();
            MediaView::Todo(TodoView {
                title: text_of(&list.title),
                items: list
                    .list
                    .iter()
                    .map(|i| {
                        let enums::TodoItem::TodoItem(i) = i;
                        TodoTask {
                            id: i.id,
                            text: text_of(&i.title),
                            done_by: done.iter().find(|d| d.0 == i.id).map(|d| d.1),
                        }
                    })
                    .collect(),
                others_complete: list.others_can_complete,
            })
        }
        _ => MediaView::Unsupported,
    })
}

/// Where a file is (`InputFileLocation`, or a map image on the web file DC).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FileLoc {
    Photo {
        id: i64,
        access_hash: i64,
        file_reference: Vec<u8>,
        dc_id: i32,
        size: String,
    },
    DocumentThumb {
        id: i64,
        access_hash: i64,
        file_reference: Vec<u8>,
        dc_id: i32,
        size: String,
    },
    /// A whole document (auto-downloaded small files).
    Document {
        id: i64,
        access_hash: i64,
        file_reference: Vec<u8>,
        dc_id: i32,
    },
    /// `inputWebFileGeoPointLocation` (coordinates as `f64` bits).
    Map {
        lat: u64,
        long: u64,
        access_hash: i64,
        w: i32,
        h: i32,
        zoom: i32,
        scale: i32,
    },
    /// `inputWebFileLocation`.
    Web { url: String, access_hash: i64 },
    /// The demo's pictures, drawn locally (files of DC 0).
    Demo { id: i64, w: i32, h: i32 },
}

impl FileLoc {
    /// Its key in the file cache.
    pub fn key(&self) -> String {
        match self {
            FileLoc::Photo { id, size, .. } => format!("photo:{id}:{size}"),
            FileLoc::DocumentThumb { id, size, .. } => format!("thumb:{id}:{size}"),
            FileLoc::Document { id, .. } => format!("doc:{id}"),
            FileLoc::Map {
                lat, long, w, h, ..
            } => format!("map:{lat:x}:{long:x}:{w}x{h}"),
            FileLoc::Web { url, .. } => format!("web:{url}"),
            FileLoc::Demo { id, w, h } => format!("demo:{id}:{w}x{h}"),
        }
    }
}

/// `help.getConfig`'s `webfile_dc_id`, asked for once.
async fn webfile_dc(client: &Client) -> Result<i32> {
    static DC: OnceLock<i32> = OnceLock::new();
    if let Some(dc) = DC.get() {
        return Ok(*dc);
    }
    let enums::Config::Config(config) = client.invoke(&functions::help::GetConfig {}).await?;
    let _ = DC.set(config.webfile_dc_id);
    Ok(config.webfile_dc_id)
}

/// Every picture a media has (to find a location again after its file
/// reference was refreshed).
pub fn locations(view: &MediaView) -> Vec<FileLoc> {
    let photo = |p: &PhotoRef| p.sizes.iter().map(|s| p.file(s)).collect::<Vec<_>>();
    let doc = |d: &DocRef| {
        let mut out: Vec<_> = d.thumbs.iter().map(|t| d.thumb_file(t)).collect();
        out.push(d.file());
        out.extend(d.qualities.iter().map(DocRef::file));
        out
    };
    match view {
        MediaView::Photo { photo: p, .. } => photo(p),
        MediaView::Document { doc: d, .. } => doc(d),
        MediaView::WebPage(w) => {
            let mut out = w.photo.as_ref().map(photo).unwrap_or_default();
            out.extend(w.document.as_ref().map(doc).unwrap_or_default());
            out
        }
        MediaView::Game { photo: Some(p), .. } | MediaView::Invoice { photo: Some(p), .. } => {
            photo(p)
        }
        MediaView::Geo(g) => vec![g.map()],
        MediaView::Paid { items, .. } => items.iter().flat_map(locations).collect(),
        _ => Vec::new(),
    }
}

/// All the files of a cached message, every picture of an article included.
pub fn message_locations(raw: &Option<(i32, Vec<u8>)>) -> Vec<FileLoc> {
    if let Some(flat) = crate::rich::article_of(raw) {
        return crate::rich::media(&flat)
            .iter()
            .flat_map(locations)
            .chain(crate::rich::maps(&flat))
            .collect();
    }
    of_message(raw).as_ref().map(locations).unwrap_or_default()
}

/// `FILE_REFERENCE_EXPIRED` and the like: the file is there, its reference
/// in the cached message is too old (`refreshFileReference` asks again).
pub fn is_file_reference_error(error: &Error) -> bool {
    error.to_string().contains("FILE_REFERENCE")
}

/// Downloads a whole file.
pub async fn download(client: &Client, loc: &FileLoc) -> Result<Vec<u8>> {
    download_with_progress(client, loc, &mut |_| {}).await
}

/// `upload.getFile`'s part: the limit must divide 1 MiB and offsets be its
/// multiples.
pub const DOWNLOAD_PART: usize = 512 * 1024;

/// One part of a file (`DOWNLOAD_PART` bytes at `offset`, fewer at its end):
/// streamed videos ask for the parts they read first.
pub async fn download_part(client: &Client, loc: &FileLoc, offset: usize) -> Result<Vec<u8>> {
    let (location, dc_id) = match loc {
        FileLoc::Document {
            id,
            access_hash,
            file_reference,
            dc_id,
        } => (
            types::InputDocumentFileLocation {
                id: *id,
                access_hash: *access_hash,
                file_reference: tdr_tl::Bytes::copy_from_slice(file_reference),
                thumb_size: String::new(),
            }
            .into(),
            *dc_id,
        ),
        // A GIF's small video (`thumb_size` "v").
        FileLoc::DocumentThumb {
            id,
            access_hash,
            file_reference,
            dc_id,
            size,
        } => (
            types::InputDocumentFileLocation {
                id: *id,
                access_hash: *access_hash,
                file_reference: tdr_tl::Bytes::copy_from_slice(file_reference),
                thumb_size: size.clone(),
            }
            .into(),
            *dc_id,
        ),
        // A profile photo's video (`thumb_size` "u").
        FileLoc::Photo {
            id,
            access_hash,
            file_reference,
            dc_id,
            size,
        } => (
            types::InputPhotoFileLocation {
                id: *id,
                access_hash: *access_hash,
                file_reference: tdr_tl::Bytes::copy_from_slice(file_reference),
                thumb_size: size.clone(),
            }
            .into(),
            *dc_id,
        ),
        _ => return Err(Error::Unsupported("a part of a non-document")),
    };
    let request = functions::upload::GetFile {
        precise: false,
        cdn_supported: false,
        location,
        offset: offset as i64,
        limit: DOWNLOAD_PART as i32,
    };
    match client.invoke_in(dc_id, &request).await? {
        enums::upload::File::File(part) => Ok(part.bytes.to_vec()),
        _ => Err(Error::Unsupported("CDN file")),
    }
}

/// A profile photo's video (`video_sizes`, type "u": the square MP4 that
/// `Ui::UserpicButton` plays) and its size in bytes.
pub fn photo_video(photo: &enums::Photo) -> Option<(FileLoc, usize)> {
    let enums::Photo::Photo(p) = photo else {
        return None;
    };
    p.video_sizes.as_ref()?.iter().find_map(|v| match v {
        enums::VideoSize::VideoSize(v) if v.r#type == "u" => Some((
            FileLoc::Photo {
                id: p.id,
                access_hash: p.access_hash,
                file_reference: p.file_reference.to_vec(),
                dc_id: p.dc_id,
                size: "u".into(),
            },
            v.size.max(0) as usize,
        )),
        _ => None,
    })
}

/// Downloads a whole file, telling `progress` the bytes received so far.
pub async fn download_with_progress(
    client: &Client,
    loc: &FileLoc,
    progress: &mut (dyn FnMut(usize) + Send),
) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    download_into(client, loc, &mut |bytes| {
        data.extend_from_slice(bytes);
        progress(data.len());
        true
    })
    .await?;
    Ok(data)
}

/// `upload.getWebFile`, part by part.
async fn download_web(
    client: &Client,
    location: enums::InputWebFileLocation,
    sink: &mut (dyn FnMut(&[u8]) -> bool + Send),
) -> Result<()> {
    let dc = webfile_dc(client).await?;
    let mut received = 0;
    loop {
        let request = functions::upload::GetWebFile {
            location: location.clone(),
            offset: received as i32,
            limit: DOWNLOAD_PART as i32,
        };
        let enums::upload::WebFile::WebFile(part) = client.invoke_in(dc, &request).await?;
        let done = part.bytes.len() < DOWNLOAD_PART;
        received += part.bytes.len();
        if !sink(&part.bytes) || done {
            return Ok(());
        }
    }
}

/// Downloads a whole file into `sink`, its parts in order (a file of
/// gigabytes is never whole in memory); `sink` returning false stops it.
pub async fn download_into(
    client: &Client,
    loc: &FileLoc,
    sink: &mut (dyn FnMut(&[u8]) -> bool + Send),
) -> Result<()> {
    const PART: i32 = DOWNLOAD_PART as i32;
    let (location, dc_id): (enums::InputFileLocation, i32) = match loc {
        FileLoc::Photo {
            id,
            access_hash,
            file_reference,
            dc_id,
            size,
        } => (
            types::InputPhotoFileLocation {
                id: *id,
                access_hash: *access_hash,
                file_reference: tdr_tl::Bytes::copy_from_slice(file_reference),
                thumb_size: size.clone(),
            }
            .into(),
            *dc_id,
        ),
        FileLoc::Document {
            id,
            access_hash,
            file_reference,
            dc_id,
        } => (
            types::InputDocumentFileLocation {
                id: *id,
                access_hash: *access_hash,
                file_reference: tdr_tl::Bytes::copy_from_slice(file_reference),
                thumb_size: String::new(),
            }
            .into(),
            *dc_id,
        ),
        FileLoc::DocumentThumb {
            id,
            access_hash,
            file_reference,
            dc_id,
            size,
        } => (
            types::InputDocumentFileLocation {
                id: *id,
                access_hash: *access_hash,
                file_reference: tdr_tl::Bytes::copy_from_slice(file_reference),
                thumb_size: size.clone(),
            }
            .into(),
            *dc_id,
        ),
        FileLoc::Map {
            lat,
            long,
            access_hash,
            w,
            h,
            zoom,
            scale,
        } => {
            let location: enums::InputWebFileLocation = types::InputWebFileGeoPointLocation {
                geo_point: types::InputGeoPoint {
                    lat: f64::from_bits(*lat),
                    long: f64::from_bits(*long),
                    accuracy_radius: None,
                }
                .into(),
                access_hash: *access_hash,
                w: *w,
                h: *h,
                zoom: *zoom,
                scale: *scale,
            }
            .into();
            return download_web(client, location, sink).await;
        }
        FileLoc::Web { url, access_hash } => {
            let location = types::InputWebFileLocation {
                url: url.clone(),
                access_hash: *access_hash,
            }
            .into();
            return download_web(client, location, sink).await;
        }
        FileLoc::Demo { .. } => return Err(Error::Unsupported("demo file")),
    };
    // `Storage::Downloader`: several parts asked at once (a window of
    // `PARALLEL_PARTS`), joined in order; a short part is the file's end.
    let mut tasks = tokio::task::JoinSet::new();
    let mut next = 0usize;
    let ask = |tasks: &mut tokio::task::JoinSet<_>, offset: usize| {
        let client = client.clone();
        let request = functions::upload::GetFile {
            precise: false,
            cdn_supported: false,
            location: location.clone(),
            offset: offset as i64,
            limit: PART,
        };
        tasks.spawn(async move { (offset, client.invoke_in(dc_id, &request).await) });
    };
    for _ in 0..PARALLEL_PARTS {
        ask(&mut tasks, next);
        next += DOWNLOAD_PART;
    }
    let mut parts = std::collections::BTreeMap::new();
    let mut ended = false;
    let mut received = 0;
    while let Some(joined) = tasks.join_next().await {
        let Ok((offset, answer)) = joined else {
            return Err(Error::Unsupported("download task"));
        };
        let enums::upload::File::File(part) = answer? else {
            tasks.abort_all();
            return Err(Error::Unsupported("CDN file"));
        };
        ended |= part.bytes.len() < DOWNLOAD_PART;
        parts.insert(offset, part.bytes.to_vec());
        while let Some(bytes) = parts.remove(&received) {
            let last = bytes.len() < DOWNLOAD_PART;
            received += bytes.len();
            if !sink(&bytes) || last {
                tasks.abort_all();
                return Ok(());
            }
        }
        if !ended {
            ask(&mut tasks, next);
            next += DOWNLOAD_PART;
        }
    }
    Ok(())
}

/// Parts of one file asked for at once (tdesktop keeps several requests per
/// file in flight on its download sessions). Measured on a 45 MB file
/// (`tdr probe download-speed`): one at a time 0.9-1.6 MB/s, 4 at once
/// 1.9 MB/s, 8 at once 3.3 MB/s, 16 no faster.
const PARALLEL_PARTS: usize = 8;

/// `Images::ExpandInlineBytes`: a stripped thumbnail as a whole JPEG.
pub fn expand_inline_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < 3 || bytes[0] != 1 {
        return None;
    }
    let mut out = INLINE_HEADER.to_vec();
    out[164] = bytes[1];
    out[166] = bytes[2];
    out.extend_from_slice(&bytes[3..]);
    out.extend_from_slice(&[0xff, 0xd9]);
    Some(out)
}

include!("media_header.rs");

/// The media of a cached message (its TL blob).
pub fn of_message(raw: &Option<(i32, Vec<u8>)>) -> Option<MediaView> {
    match crate::describe::parse::<enums::Message>(raw)? {
        // A rich message's first photo stands for its media.
        enums::Message::Message(m) => m.media.as_ref().and_then(media_view).or_else(|| {
            let flat = crate::rich::flatten(m.rich_message.as_ref()?);
            let photo = photo_ref(flat.photo.as_ref()?)?;
            Some(MediaView::Photo {
                photo,
                spoiler: flat.photo_spoiler,
            })
        }),
        _ => None,
    }
}

/// View-once and self-destructing media (`ttl_seconds`): never saved.
pub fn self_destructs(raw: &Option<(i32, Vec<u8>)>) -> bool {
    let Some(enums::Message::Message(m)) = crate::describe::parse::<enums::Message>(raw) else {
        return false;
    };
    match &m.media {
        Some(enums::MessageMedia::Photo(p)) => p.ttl_seconds.is_some(),
        Some(enums::MessageMedia::Document(d)) => d.ttl_seconds.is_some(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waveform_unpacks_five_bits() {
        // 31, 0, 31, 0, 31, 0, ... : bits 11111 00000 repeated.
        let bytes = [
            0b1110_0000u8 | 0b11111,
            0b0000_0011 | 0b0111_1100,
            0b1111_0000 | 0b0000_1111,
        ];
        let values = decode_waveform(&bytes);
        assert_eq!(values.len(), 4);
        assert_eq!(values[0], 31);
    }

    #[test]
    fn stripped_header_expands() {
        let out = expand_inline_bytes(&[1, 40, 30, 0xaa]).unwrap();
        assert_eq!(out[164], 40);
        assert_eq!(out[166], 30);
        assert_eq!(&out[out.len() - 2..], &[0xff, 0xd9]);
    }
}
