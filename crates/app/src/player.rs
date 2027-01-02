//! What plays in the window, without the window: which voice message comes after
//! another (`Media::Player::Instance`).

use tdr_data::media::{DocKind, DocRef, MediaView};

use crate::bridge::MessageItem;

pub fn document(item: &MessageItem) -> Option<&DocRef> {
    match item.media_view.as_deref() {
        Some(MediaView::Document { doc, .. }) => Some(doc),
        _ => None,
    }
}

/// The voice message played after the message `id` among `messages` (older ones first).
/// A round video or a message to be played once ends the row (`jumpByItem` refuses the
/// latter; round videos play with their sound from the next stage on).
pub fn next_voice<'a>(
    messages: impl IntoIterator<Item = &'a MessageItem>,
    id: i32,
) -> Option<&'a MessageItem> {
    messages
        .into_iter()
        .filter(|m| m.id > id)
        .find(|m| document(m).is_some_and(|d| matches!(d.kind, DocKind::Voice | DocKind::Round)))
        .filter(|m| document(m).is_some_and(|d| d.kind == DocKind::Voice && !d.once))
}

/// `FormatPlayedText`.
pub fn played_text(seconds: f64, duration: f64) -> String {
    let text = |s: f64| crate::ui::format_duration(s.max(0.) as i64);
    format!("{} / {}", text(seconds), text(duration))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::StreamFile;
    use std::sync::atomic::AtomicBool;
    use tdr_audio::Source;

    fn messages() -> Vec<MessageItem> {
        crate::bridge::demo_media_history(0)
    }

    fn kind(m: &MessageItem) -> Option<DocKind> {
        document(m).map(|d| d.kind)
    }

    #[test]
    fn the_next_voice_message() {
        let all = messages();
        let first = all
            .iter()
            .find(|m| m.media_unread && kind(m) == Some(DocKind::Voice))
            .unwrap();
        let second = next_voice(&all, first.id).unwrap();
        assert!(second.id > first.id);
        assert_eq!(kind(second), Some(DocKind::Voice));
        // The last one has nothing after it.
        assert!(next_voice(&all, i32::MAX - 1).is_none());
    }

    #[test]
    fn one_to_be_played_once_ends_the_row() {
        let all = messages();
        let once = all
            .iter()
            .position(|m| document(m).is_some_and(|d| d.once))
            .unwrap();
        let before = all[once].id - 1;
        assert!(next_voice(&all, before).is_none());
    }

    #[test]
    fn a_round_video_ends_the_row() {
        let all = messages();
        let round = all
            .iter()
            .position(|m| kind(m) == Some(DocKind::Round))
            .unwrap();
        assert!(next_voice(&all, all[round].id - 1).is_none());
    }

    #[test]
    fn reads_what_was_downloaded() {
        let source = StreamFile::complete(vec![1, 2, 3, 4]);
        let mut buf = [0; 3];
        assert_eq!(
            source.read_at(2, &mut buf, &AtomicBool::new(false)),
            Some(2)
        );
        assert_eq!(buf, [3, 4, 0]);
        assert!(Source::is_complete(&*source));
    }

    #[test]
    fn gives_up_once_cancelled() {
        let source = StreamFile::new(10);
        let mut buf = [0; 3];
        assert_eq!(source.read_at(0, &mut buf, &AtomicBool::new(true)), None);
        assert!(!Source::is_complete(&*source));
    }

    #[test]
    fn played_of_the_whole() {
        assert_eq!(played_text(3.9, 12.), "00:03 / 00:12");
        assert_eq!(played_text(-1., 3700.), "00:00 / 1:01:40");
    }
}
