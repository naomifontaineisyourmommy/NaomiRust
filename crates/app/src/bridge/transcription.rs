//! Texts of voice messages made by the server or here.

use super::*;

/// What a transcription has so far.
#[derive(Debug, Clone, PartialEq)]
pub enum TranscriptState {
    /// The text so far, more to come (`Transcribes::Entry::pending`).
    Partial(String),
    Done(String),
    Failed(String),
    /// A local one was stopped (another took its place, or the button).
    Stopped,
    /// No local model may be used: the Transcription box opens.
    Unavailable,
}

/// Server transcriptions waiting for `updateTranscribedAudio`: by id.
pub(super) static SERVER_TRANSCRIPTS: std::sync::LazyLock<
    std::sync::Mutex<HashMap<i64, (PeerKey, i32)>>,
> = std::sync::LazyLock::new(Default::default);

/// The voice message's file, from the cached message.
pub(super) fn voice_file(
    store: &Storage,
    peer: PeerKey,
    msg_id: i32,
) -> Option<tdr_data::media::FileLoc> {
    let row = store.message(peer, msg_id).ok().flatten()?;
    match tdr_data::media::of_message(&row.raw)? {
        tdr_data::media::MediaView::Document { doc, .. } => Some(doc.file()),
        _ => None,
    }
}

/// Who makes a transcription, as its cache knows it: the server, or this
/// computer.
pub(super) fn transcript_variant(local: bool) -> String {
    if local { "local:2" } else { "server" }.into()
}

/// The seconds of a `FLOOD_WAIT_X` error.
pub(super) fn flood_seconds(e: &tdr_data::Error) -> Option<i64> {
    let s = e.to_string();
    let at = s.find("FLOOD_WAIT_")? + "FLOOD_WAIT_".len();
    let digits: String = s[at..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// `lng_audio_transcribe_trials_over`: the text, its bold date and its link
/// ("Telegram Premium").
pub fn trials_over_text(until: i64) -> (String, std::ops::Range<usize>, &'static str) {
    const LINK: &str = "Telegram Premium";
    let date = trials_date(until);
    let head = "You have used all your free transcriptions this week. Wait until ";
    let text = format!("{head}{date} to use it again or subscribe to {LINK} now.");
    (text, head.len()..head.len() + date.len(), LINK)
}

/// `{date}` of the trial texts: "Dec 8 at 05:05".
pub fn trials_date(until: i64) -> String {
    use chrono::TimeZone;
    match Local.timestamp_opt(until, 0).single() {
        Some(t) => t.format("%b %-d at %H:%M").to_string(),
        None => "next week".into(),
    }
}

/// tdesktop's texts for a failed server transcription
/// (`lng_audio_transcribe_long`, `lng_attach_failed`).
pub(super) fn transcribe_error(e: &tdr_data::Error) -> String {
    if e.to_string().contains("MSG_VOICE_TOO_LONG") {
        "This voice message is too long.".into()
    } else {
        "Failed".into()
    }
}
