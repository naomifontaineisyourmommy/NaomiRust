//! What is downloaded as soon as it shows (tdesktop's `Data::AutoDownload`
//! with its defaults): photos up to 8 MB everywhere; files up to 8 MB in
//! private chats and groups, never in channels; voice messages and music
//! never (they are streamed); stickers and GIFs always. Videos, round videos
//! and GIFs play inline when they are up to 50 MB (`ShouldAutoPlay`).
//!
//! The per-chat overrides and the settings box are not here yet: the
//! defaults apply.

/// Where the media is (`Source`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    User,
    Group,
    Channel,
}

/// What kind of file (`Type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Photo,
    AutoPlayVideo,
    VoiceMessage,
    AutoPlayVideoMessage,
    Music,
    AutoPlayGif,
    File,
}

/// `kDefaultMaxSize`, `kDefaultAutoPlaySize`.
const DEFAULT_MAX_SIZE: i64 = 8 * 1024 * 1024;
const DEFAULT_AUTOPLAY_SIZE: i64 = 50 * 1024 * 1024;

/// `SetDefaultsForSource`: the byte limit of a type in a source (0: never).
pub fn bytes_limit(source: Source, kind: Type) -> i64 {
    let files = if source == Source::Channel {
        0
    } else {
        DEFAULT_MAX_SIZE
    };
    match kind {
        Type::Photo | Type::VoiceMessage => DEFAULT_MAX_SIZE,
        Type::AutoPlayVideoMessage | Type::AutoPlayGif | Type::AutoPlayVideo => {
            DEFAULT_AUTOPLAY_SIZE
        }
        Type::File | Type::Music => files,
    }
}

/// `Full::shouldDownload`: streamed types (voice, music) never are.
pub fn should_download(source: Source, kind: Type, size: i64) -> bool {
    if matches!(kind, Type::VoiceMessage | Type::Music) {
        return false;
    }
    let limit = bytes_limit(source, kind);
    limit > 0 && size <= limit
}

/// `Should` for a photo: its large size.
pub fn photo(source: Source, size: i64) -> bool {
    should_download(source, Type::Photo, size)
}

/// What a document is, for the rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentKind {
    Sticker,
    Gif,
    Voice,
    Round,
    Music,
    Video,
    File,
}

/// `Should` for a document: stickers and GIFs always, the streamed and
/// played ones never, files by their size.
pub fn document(source: Source, kind: DocumentKind, size: i64) -> bool {
    match kind {
        DocumentKind::Sticker | DocumentKind::Gif => true,
        DocumentKind::Voice | DocumentKind::Round | DocumentKind::Music | DocumentKind::Video => {
            false
        }
        DocumentKind::File => should_download(source, Type::File, size),
    }
}

/// `ShouldAutoPlay`: videos, round videos and GIFs up to 50 MB.
pub fn autoplay(source: Source, kind: DocumentKind, size: i64) -> bool {
    let kind = match kind {
        DocumentKind::Sticker => return true,
        DocumentKind::Video => Type::AutoPlayVideo,
        DocumentKind::Round => Type::AutoPlayVideoMessage,
        DocumentKind::Gif => Type::AutoPlayGif,
        _ => return false,
    };
    should_download(source, kind, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_tdesktop() {
        let mb = 1024 * 1024;
        assert!(photo(Source::Channel, 2 * mb));
        assert!(!photo(Source::User, 9 * mb));
        assert!(document(Source::User, DocumentKind::File, 8 * mb));
        assert!(document(Source::Group, DocumentKind::File, mb));
        assert!(!document(Source::Channel, DocumentKind::File, 1));
        assert!(!document(Source::User, DocumentKind::Music, 1));
        assert!(!document(Source::User, DocumentKind::Voice, 1));
        assert!(document(Source::Channel, DocumentKind::Gif, 100 * mb));
        assert!(autoplay(Source::Channel, DocumentKind::Video, 50 * mb));
        assert!(!autoplay(Source::User, DocumentKind::Video, 51 * mb));
        assert!(!autoplay(Source::User, DocumentKind::Music, 1));
    }
}
