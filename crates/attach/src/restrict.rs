//! What a chat doesn't take (`Data::FileRestrictionError`).

use tdr_data::describe::{Banned, SendBans, SendKind};

use crate::list::{FileType, PreparedFile, fits_slowmode};

/// Why files can't be sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// `lng_slowmode_no_many`.
    Slowmode,
    Kind(SendKind, Banned),
}

/// One file; `compress`: pictures go as photos (`None`: not decided, either will do).
pub fn refusal_of(file: &PreparedFile, bans: &SendBans, compress: Option<bool>) -> Option<Refusal> {
    let banned = |kind| bans.of(kind).map(|b| Refusal::Kind(kind, b));
    match file.kind {
        FileType::Photo => {
            let photos = banned(SendKind::Photos);
            if compress == Some(true) && photos.is_some() {
                return photos;
            }
            let sticker = file.is_sticker();
            let other = banned(if sticker {
                SendKind::Stickers
            } else {
                SendKind::Files
            })?;
            (compress == Some(false) || photos.is_some()).then_some(match photos {
                Some(photos) if !sticker => photos,
                _ => other,
            })
        }
        FileType::Video if file.is_gif() => banned(SendKind::Gifs),
        FileType::Video => banned(SendKind::Videos),
        FileType::Music => banned(SendKind::Music),
        FileType::File => banned(SendKind::Files),
        // `Type::None` is checked by nothing in tdesktop, and the server refuses the
        // animated pictures the chat bans: say so before they are uploaded.
        FileType::None => banned(SendKind::Gifs),
    }
}

/// All of them together.
pub fn refusal(
    files: &[PreparedFile],
    waiting: bool,
    bans: &SendBans,
    mut compress: Option<bool>,
) -> Option<Refusal> {
    if bans.slowmode {
        if !fits_slowmode(files, waiting) {
            return Some(Refusal::Slowmode);
        }
        if files.len() > 1 && files.iter().any(PreparedFile::is_sticker) {
            if compress == Some(false) {
                return Some(Refusal::Slowmode);
            }
            compress = Some(true);
        }
    }
    files.iter().find_map(|f| refusal_of(f, bans, compress))
}

/// `AnyFileRestrictionError`: nothing at all may be attached.
pub fn nothing_allowed(bans: &SendBans) -> Option<Refusal> {
    use SendKind as K;
    let all = [
        K::Stickers,
        K::Gifs,
        K::Photos,
        K::Videos,
        K::Music,
        K::Files,
    ];
    if all.iter().any(|k| bans.of(*k).is_none()) {
        return None;
    }
    bans.of(K::Files).map(|b| Refusal::Kind(K::Files, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::tests::file;

    fn kind(refusal: Option<Refusal>) -> Option<SendKind> {
        match refusal {
            Some(Refusal::Kind(kind, _)) => Some(kind),
            _ => None,
        }
    }

    #[test]
    fn photos_may_still_go_as_files() {
        let photo = file(FileType::Photo);
        let bans = SendBans::everyone(&[SendKind::Photos]);
        assert_eq!(
            kind(refusal_of(&photo, &bans, Some(true))),
            Some(SendKind::Photos)
        );
        assert_eq!(refusal_of(&photo, &bans, Some(false)), None);
        assert_eq!(refusal_of(&photo, &bans, None), None);
        let bans = SendBans::everyone(&[SendKind::Files]);
        assert_eq!(refusal_of(&photo, &bans, Some(true)), None);
        assert_eq!(
            kind(refusal_of(&photo, &bans, Some(false))),
            Some(SendKind::Files)
        );
        let bans = SendBans::everyone(&[SendKind::Files, SendKind::Photos]);
        assert_eq!(
            kind(refusal_of(&photo, &bans, None)),
            Some(SendKind::Photos)
        );
    }

    #[test]
    fn other_kinds() {
        let bans = SendBans::everyone(&[SendKind::Music, SendKind::Videos]);
        assert_eq!(
            kind(refusal(
                &[file(FileType::File), file(FileType::Music)],
                false,
                &bans,
                None
            )),
            Some(SendKind::Music)
        );
        assert_eq!(
            refusal(&[file(FileType::File)], false, &bans, Some(true)),
            None
        );
        assert_eq!(nothing_allowed(&bans), None);
        let all = SendBans::everyone(&[
            SendKind::Stickers,
            SendKind::Gifs,
            SendKind::Photos,
            SendKind::Videos,
            SendKind::Music,
            SendKind::Files,
        ]);
        assert_eq!(kind(nothing_allowed(&all)), Some(SendKind::Files));
    }

    #[test]
    fn slow_mode() {
        let mut bans = SendBans::default();
        bans.slowmode = true;
        let photos = [file(FileType::Photo), file(FileType::Photo)];
        assert_eq!(refusal(&photos, false, &bans, None), None);
        assert_eq!(refusal(&photos, true, &bans, None), Some(Refusal::Slowmode));
        let mut stickers = photos;
        stickers[0].mime = "image/webp".into();
        assert_eq!(
            refusal(&stickers, false, &bans, Some(false)),
            Some(Refusal::Slowmode)
        );
        assert_eq!(refusal(&stickers, false, &bans, None), None);
    }
}
