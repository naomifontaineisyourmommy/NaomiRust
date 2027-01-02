//! What a file is, by its name and first bytes (`core/mime_type.cpp`; Qt's MIME database
//! is replaced with the types Telegram treats in its own way and the usual ones).

/// `Core::NameType`, as far as sending needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameType {
    Image,
    Video,
    Audio,
    Other,
}

const IMAGES: &str = "afdesign ai avif bmp dng gif heic icns ico jfif jpeg jpg jpg-large jxl nef \
    png png-large psd qoi raw sketch svg tga tif tiff webp";
const VIDEOS: &str = "3g2 3gp 3gpp aep avi flv h264 m4s m4v mkv mov mp4 mpeg mpg ogv srt tgs tgv \
    vob webm wmv";
const AUDIOS: &str = "aac ac3 aif amr caf cda cue flac m4a m4b mid midi mp3 ogg opus wav wma";

/// The MIME type of an extension.
const TYPES: &[(&str, &str)] = &[
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("jfif", "image/jpeg"),
    ("png", "image/png"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("bmp", "image/bmp"),
    ("tif", "image/tiff"),
    ("tiff", "image/tiff"),
    ("svg", "image/svg+xml"),
    ("ico", "image/vnd.microsoft.icon"),
    ("heic", "image/heic"),
    ("avif", "image/avif"),
    ("jxl", "image/jxl"),
    ("psd", "image/vnd.adobe.photoshop"),
    ("mp4", "video/mp4"),
    ("m4v", "video/mp4"),
    ("mov", "video/quicktime"),
    ("webm", "video/webm"),
    ("mkv", "video/x-matroska"),
    ("avi", "video/x-msvideo"),
    ("wmv", "video/x-ms-wmv"),
    ("flv", "video/x-flv"),
    ("mpg", "video/mpeg"),
    ("mpeg", "video/mpeg"),
    ("3gp", "video/3gpp"),
    ("mp3", "audio/mpeg"),
    ("m4a", "audio/mp4"),
    ("m4b", "audio/mp4"),
    ("aac", "audio/aac"),
    ("ogg", "audio/ogg"),
    ("oga", "audio/ogg"),
    ("opus", "audio/ogg"),
    ("flac", "audio/flac"),
    ("wav", "audio/x-wav"),
    ("wma", "audio/x-ms-wma"),
    ("mid", "audio/midi"),
    ("midi", "audio/midi"),
    ("tgs", "application/x-tgsticker"),
    ("tgv", "application/x-tgwallpattern"),
    ("tdesktop-theme", "application/x-tdesktop-theme"),
    ("tdesktop-palette", "application/x-tdesktop-palette"),
    ("pdf", "application/pdf"),
    ("zip", "application/zip"),
    ("7z", "application/x-7z-compressed"),
    ("rar", "application/vnd.rar"),
    ("gz", "application/gzip"),
    ("tar", "application/x-tar"),
    ("txt", "text/plain"),
    ("log", "text/plain"),
    ("md", "text/markdown"),
    ("csv", "text/csv"),
    ("htm", "text/html"),
    ("html", "text/html"),
    ("css", "text/css"),
    ("js", "text/javascript"),
    ("json", "application/json"),
    ("xml", "application/xml"),
    ("rtf", "application/rtf"),
    ("doc", "application/msword"),
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    ("xls", "application/vnd.ms-excel"),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    ("ppt", "application/vnd.ms-powerpoint"),
    (
        "pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    ("odt", "application/vnd.oasis.opendocument.text"),
    ("epub", "application/epub+zip"),
    ("fb2", "application/x-fictionbook+xml"),
    ("djvu", "image/vnd.djvu"),
    ("torrent", "application/x-bittorrent"),
    ("apk", "application/vnd.android.package-archive"),
    ("exe", "application/x-ms-dos-executable"),
    ("msi", "application/x-msi"),
];

/// What nothing is known about (Qt's default).
pub const UNKNOWN: &str = "application/octet-stream";

/// `Core::FileExtension`, in lower case: nothing where a space comes after the dot.
pub fn extension(name: &str) -> String {
    match name.rfind(['.', ' ', '\\', '/']) {
        Some(at) if name.as_bytes()[at] == b'.' => name[at + 1..].to_lowercase(),
        _ => String::new(),
    }
}

/// `FileLoadTask::CheckForSong`: files read as music.
pub fn may_be_song(name: &str, mime: &str) -> bool {
    matches!(
        extension(name).as_str(),
        "mp3" | "m4a" | "aac" | "ogg" | "flac" | "opus" | "oga"
    ) || matches!(mime, "audio/aac" | "audio/ogg" | "audio/flac")
}

/// `FileLoadTask::IsVideoFile`.
pub fn may_be_video(name: &str, mime: &str) -> bool {
    matches!(extension(name).as_str(), "mp4" | "mov" | "m4v" | "webm")
        || matches!(mime, "video/mp4" | "video/quicktime")
}

/// `Core::DetectNameType`.
pub fn name_type(name: &str) -> NameType {
    let extension = extension(name);
    let any = |list: &str| !extension.is_empty() && list.split_whitespace().any(|e| e == extension);
    if any(IMAGES) {
        NameType::Image
    } else if any(VIDEOS) {
        NameType::Video
    } else if any(AUDIOS) {
        NameType::Audio
    } else {
        NameType::Other
    }
}

/// `MimeTypeForData`: by the first bytes.
pub fn of_data(head: &[u8]) -> Option<&'static str> {
    let at = |offset: usize, magic: &[u8]| head.get(offset..offset + magic.len()) == Some(magic);
    Some(if at(0, b"RIFF") && at(8, b"WEBP") {
        "image/webp"
    } else if at(0, b"\xFF\xD8\xFF") {
        "image/jpeg"
    } else if at(0, b"\x89PNG\r\n\x1A\n") {
        "image/png"
    } else if at(0, b"GIF87a") || at(0, b"GIF89a") {
        "image/gif"
    } else if at(0, b"BM") && at(6, &[0; 4]) {
        "image/bmp"
    } else if at(4, b"ftypqt  ") {
        "video/quicktime"
    } else if at(4, b"ftypM4A ") || at(4, b"ftypM4B ") {
        "audio/mp4"
    } else if at(4, b"ftypheic") || at(4, b"ftypheix") {
        "image/heic"
    } else if at(4, b"ftypavif") {
        "image/avif"
    } else if at(4, b"ftyp") {
        "video/mp4"
    } else if at(0, b"\x1A\x45\xDF\xA3") {
        "video/webm"
    } else if at(0, b"OggS") {
        "audio/ogg"
    } else if at(0, b"fLaC") {
        "audio/flac"
    } else if at(0, b"ID3") {
        "audio/mpeg"
    } else if at(0, b"%PDF-") {
        "application/pdf"
    } else if at(0, b"PK\x03\x04") {
        "application/zip"
    } else {
        return None;
    })
}

/// `MimeTypeForFile`: a WebP is known by its bytes whatever its name is; for the rest the
/// name decides, then the bytes.
pub fn of_file(name: &str, head: &[u8]) -> &'static str {
    let data = of_data(head);
    if data == Some("image/webp") {
        return "image/webp";
    }
    let extension = extension(name);
    TYPES
        .iter()
        .find(|(e, _)| *e == extension)
        .map(|(_, mime)| *mime)
        .or(data)
        .unwrap_or(UNKNOWN)
}

/// The extension (with its dot) of files of a type, empty for an unknown one.
pub fn extension_of(mime: &str) -> String {
    TYPES
        .iter()
        .find(|(_, m)| *m == mime)
        .map_or(String::new(), |(e, _)| format!(".{e}"))
}

/// `IsMimeStickerAnimated`.
pub fn is_animated_sticker(mime: &str) -> bool {
    mime == "application/x-tgsticker"
}

/// `IsMimeSticker`.
pub fn is_sticker(mime: &str) -> bool {
    mime == "image/webp" || is_animated_sticker(mime)
}

/// `IsMimeAcceptedForPhotoVideoAlbum`: what may replace a photo or video of an album.
pub fn fits_album(mime: &str) -> bool {
    matches!(
        mime,
        "image/jpeg" | "image/png" | "video/mp4" | "video/quicktime"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_as_the_shell_sees_them() {
        assert_eq!(extension("C:\\a.b\\Photo.JPG"), "jpg");
        assert_eq!(extension("C:\\a.b\\photo"), "");
        assert_eq!(extension("mr. smith"), "");
        assert_eq!(extension("архив.zip"), "zip");
        assert_eq!(name_type("x.jpeg"), NameType::Image);
        assert_eq!(name_type("x.MOV"), NameType::Video);
        assert_eq!(name_type("x.flac"), NameType::Audio);
        assert_eq!(name_type("noextension"), NameType::Other);
        assert_eq!(name_type("x."), NameType::Other);
    }

    #[test]
    fn types_by_name_and_bytes() {
        assert_eq!(of_file("a.png", b""), "image/png");
        // A WebP named as a PNG is still a WebP.
        assert_eq!(of_file("a.png", b"RIFF\0\0\0\0WEBPVP8 "), "image/webp");
        assert_eq!(of_file("a", b"\x89PNG\r\n\x1A\n...."), "image/png");
        assert_eq!(of_file("a.weird", b"nothing known"), UNKNOWN);
        assert_eq!(of_data(b"BM"), None);
        assert_eq!(extension_of("image/jpeg"), ".jpg");
        assert_eq!(extension_of("x/y"), "");
        assert!(is_sticker("image/webp") && !is_sticker("image/png"));
    }
}
