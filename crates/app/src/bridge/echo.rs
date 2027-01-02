//! Local copies of messages being sent.

use super::*;

/// A message we send, shown at once (`HistoryItem` with a local id and
/// `Flag::Sending`) until the server's copy replaces it.
/// A text with the API's entities (UTF-16) as shown text with its spans.
pub fn out_text(text: &str, entities: &[tdr_data::OutEntity]) -> (String, Vec<TextEntity>) {
    message_text(text, &describe_entities(entities))
}

pub(super) fn describe_entities(entities: &[tdr_data::OutEntity]) -> Vec<describe::Entity> {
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

/// The demo's media messages (Daniel's chat, `--open=7`): every kind the
/// chat draws, the pictures drawn locally (`FileLoc::Demo`).
/// The demo's view of a message the user recorded.
/// A round video being sent plays from its file at once (the local copy).
pub(super) fn play_recorded(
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
            once: false,
            raw: None,
            qualities: Vec::new(),
        },
        spoiler: false,
    }
}
