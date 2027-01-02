//! The files chosen to be sent and the rules about them (`ui/chat/attach/attach_prepare`,
//! `attach_send_files_way`).

use std::path::PathBuf;
use std::sync::Arc;

use image::RgbaImage;
use tdr_data::OutEntity;

use crate::{mime, photo};

/// `kMaxAlbumCount`.
pub const MAX_ALBUM: usize = 10;

/// `PreparedFile::Type`: what a file may be sent as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileType {
    /// Never in an album (an animated picture).
    None,
    Photo,
    Video,
    Music,
    File,
}

/// `AlbumType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumType {
    None,
    PhotoVideo,
    Music,
    File,
}

/// `PreparedFileInformation::media`: what was read from the file.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Media {
    #[default]
    None,
    Image {
        animated: bool,
    },
    Song {
        duration_ms: u64,
        title: String,
        performer: String,
    },
    Video {
        duration_ms: u64,
        has_audio: bool,
        /// Its index stands before its data.
        supports_streaming: bool,
    },
}

/// `PreparedFile`. The picture itself is not kept (ten photos of a phone take half a
/// gigabyte): only its preview is, and it is read again when it is sent.
#[derive(Debug, Clone)]
pub struct PreparedFile {
    pub path: Option<PathBuf>,
    /// The bytes of what has no file (pasted pictures).
    pub content: Option<Arc<[u8]>>,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub kind: FileType,
    pub media: Media,
    pub preview: Option<Arc<RgbaImage>>,
    /// The picture's size, and the size it is sent with (`shownDimensions`).
    pub original: (u32, u32),
    pub shown: (u32, u32),
    pub caption: String,
    pub entities: Vec<OutEntity>,
    pub spoiler: bool,
}

/// `Editor::kMaxGifSize`: a larger video without sound stays a video.
const MAX_GIF_SIZE: u64 = 10 * 1024 * 1024;

impl PreparedFile {
    /// `PreparedFile::isSticker`.
    pub fn is_sticker(&self) -> bool {
        self.kind == FileType::Photo && mime::is_sticker(&self.mime)
    }

    /// A video without sound goes as a GIF (`DefaultVideoAsGif`).
    pub fn is_gif(&self) -> bool {
        self.kind == FileType::Video
            && matches!(
                self.media,
                Media::Video {
                    has_audio: false,
                    ..
                }
            )
            && self.size <= MAX_GIF_SIZE
    }

    /// Whether it is sent as a GIF: never in an album, and only an MP4 can be one.
    pub fn goes_as_gif(&self, grouped: bool) -> bool {
        self.is_gif() && !grouped && self.mime == "video/mp4"
    }

    /// `canUseHighQualityPhoto`: larger than photos are usually sent.
    pub fn can_be_large(&self) -> bool {
        let side = photo::side_limit(false);
        self.kind == FileType::Photo
            && !self.is_sticker()
            && (self.original.0 > side || self.original.1 > side)
    }

    /// `PreparedFile::albumType`.
    pub fn album_type(&self, images_as_photos: bool) -> AlbumType {
        match self.kind {
            FileType::Photo if images_as_photos => AlbumType::PhotoVideo,
            FileType::Photo | FileType::File => AlbumType::File,
            FileType::Video => AlbumType::PhotoVideo,
            FileType::Music => AlbumType::Music,
            FileType::None => AlbumType::None,
        }
    }

    /// `CanBeInAlbumType`.
    pub fn fits(&self, album: AlbumType) -> bool {
        use FileType as T;
        match album {
            AlbumType::None => false,
            AlbumType::PhotoVideo => matches!(self.kind, T::Photo | T::Video),
            AlbumType::Music => self.kind == T::Music,
            AlbumType::File => matches!(self.kind, T::Photo | T::Video | T::File),
        }
    }
}

/// `SendFilesWay`: the box's checkboxes, kept between its openings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendFilesWay {
    pub group_files: bool,
    pub images_as_photos: bool,
    pub large_photos: bool,
}

impl Default for SendFilesWay {
    fn default() -> Self {
        SendFilesWay {
            group_files: true,
            images_as_photos: true,
            large_photos: false,
        }
    }
}

impl SendFilesWay {
    /// The number tdesktop keeps in its settings.
    pub fn serialize(self) -> i32 {
        let way = match (self.images_as_photos, self.group_files) {
            (true, true) => 0,
            (true, false) => 1,
            (false, false) => 2,
            (false, true) => 3,
        };
        way | if self.large_photos { 4 } else { 0 }
    }

    pub fn from_serialized(value: i32) -> Option<Self> {
        (0..8).contains(&value).then_some(SendFilesWay {
            group_files: matches!(value & 3, 0 | 3),
            images_as_photos: matches!(value & 3, 0 | 1),
            large_photos: value & 4 != 0,
        })
    }

    /// The checkboxes of a list with stickers depend on each other
    /// (`hasCompressedStickers`): they group only as photos.
    pub fn set_images_as_photos(&mut self, value: bool, stickers: bool) {
        if !value && stickers {
            self.group_files = false;
        }
        self.images_as_photos = value;
    }

    pub fn set_group_files(&mut self, value: bool, stickers: bool) {
        if value && stickers {
            self.images_as_photos = true;
        }
        self.group_files = value;
    }
}

/// What goes as one message or album: a range of the list (`GroupRange`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub files: std::ops::Range<usize>,
    pub album: AlbumType,
}

/// `GroupRanges`.
pub fn groups(files: &[PreparedFile], way: SendFilesWay, slowmode: bool) -> Vec<Group> {
    let grouped = way.group_files || slowmode;
    let type_of = |file: &PreparedFile| match file.kind {
        _ if !grouped => AlbumType::None,
        FileType::None => AlbumType::None,
        FileType::Music => AlbumType::Music,
        FileType::Photo | FileType::Video if way.images_as_photos => AlbumType::PhotoVideo,
        FileType::Photo | FileType::Video | FileType::File => AlbumType::File,
    };
    let mut result = Vec::new();
    let mut from = 0;
    let mut current = AlbumType::None;
    let mut push = |from: usize, till: usize, album| {
        if till > from {
            result.push(Group {
                files: from..till,
                album: if till - from > 1 {
                    album
                } else {
                    AlbumType::None
                },
            });
        }
    };
    for (i, file) in files.iter().enumerate() {
        let next = type_of(file);
        // What is not grouped goes one by one.
        let alone = current == AlbumType::None;
        if i > from && (current != next || alone || i - from == MAX_ALBUM) {
            push(from, i, current);
            from = i;
        }
        current = next;
    }
    push(from, files.len(), current);
    result
}

/// `canBeSentInSlowmode`: as one message or one album. `waiting`: more files than an
/// album takes are still to be read.
pub fn fits_slowmode<'a>(files: impl IntoIterator<Item = &'a PreparedFile>, waiting: bool) -> bool {
    let kinds: Vec<FileType> = files.into_iter().map(|f| f.kind).collect();
    if waiting || kinds.len() > MAX_ALBUM {
        return false;
    }
    if kinds.len() < 2 {
        return true;
    }
    let has = |kind| kinds.contains(&kind);
    let (photos, videos) = (has(FileType::Photo), has(FileType::Video));
    let (files, music) = (has(FileType::File), has(FileType::Music));
    if has(FileType::None) {
        false
    } else if music {
        !photos && !videos && !files
    } else {
        !(files && videos)
    }
}

/// `canAddCaption`: stickers have none.
pub fn can_add_caption(files: &[PreparedFile], compress: bool) -> bool {
    files.last().is_some_and(|last| {
        !mime::is_animated_sticker(&last.mime) && (compress || !mime::is_sticker(&last.mime))
    })
}

/// `applyCaption`: the file that gets the caption, of the last group: an album of photos
/// shows its first one's, other albums stand under each other.
pub fn caption_at(groups: &[Group]) -> Option<usize> {
    let last = groups.last().filter(|g| !g.files.is_empty())?;
    Some(if last.album == AlbumType::PhotoVideo {
        last.files.start
    } else {
        last.files.end - 1
    })
}

/// `canMoveCaption`: whether the caption may stand above.
pub fn can_move_caption(files: &[PreparedFile], album: bool, compress: bool) -> bool {
    if !can_add_caption(files, compress) || files.len() > MAX_ALBUM {
        false
    } else if !album || !compress {
        files.len() == 1
    } else {
        files
            .iter()
            .all(|f| matches!(f.kind, FileType::Photo | FileType::Video))
    }
}

/// `hasGroupOption`: some two neighbours can be in one album.
pub fn has_group_option(files: &[PreparedFile], slowmode: bool) -> bool {
    use FileType as T;
    !slowmode
        && files.windows(2).any(|pair| {
            matches!(
                (pair[0].kind, pair[1].kind),
                (T::Photo, T::Photo | T::Video | T::File)
                    | (T::Video, T::Video | T::Photo)
                    | (T::File, T::File | T::Photo)
                    | (T::Music, T::Music)
            )
        })
}

/// `hasSendImagesAsPhotosOption`.
pub fn has_photos_option(files: &[PreparedFile], slowmode: bool) -> bool {
    let media = |f: &PreparedFile| matches!(f.kind, FileType::Photo | FileType::Video);
    if slowmode {
        files.len() == 1 && media(&files[0])
    } else {
        files.iter().any(media)
    }
}

/// `hasSpoilerMenu`.
pub fn has_spoiler_option(files: &[PreparedFile], compress: bool) -> bool {
    files.iter().all(|f| f.kind == FileType::Video)
        || (compress
            && files
                .iter()
                .all(|f| matches!(f.kind, FileType::Photo | FileType::Video)))
}

/// `hasSendLargePhotosOption`.
pub fn has_large_option(files: &[PreparedFile], compress: bool) -> bool {
    compress && files.iter().any(PreparedFile::can_be_large)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn file(kind: FileType) -> PreparedFile {
        PreparedFile {
            path: None,
            content: None,
            name: "file".into(),
            size: 1000,
            mime: "application/octet-stream".into(),
            kind,
            media: Media::None,
            preview: None,
            original: (100, 100),
            shown: (100, 100),
            caption: String::new(),
            entities: Vec::new(),
            spoiler: false,
        }
    }

    fn files(kinds: &[FileType]) -> Vec<PreparedFile> {
        kinds.iter().map(|k| file(*k)).collect()
    }

    #[test]
    fn the_last_group_gets_the_caption() {
        use FileType as T;
        let way = SendFilesWay::default();
        let at = |kinds: &[T]| caption_at(&groups(&files(kinds), way, false));
        assert_eq!(at(&[]), None);
        assert_eq!(at(&[T::Photo, T::Photo]), Some(0));
        assert_eq!(at(&[T::File, T::File]), Some(1));
        assert_eq!(at(&[T::Music, T::Photo, T::Photo]), Some(1));
    }

    fn split(kinds: &[FileType], way: SendFilesWay) -> Vec<(usize, AlbumType)> {
        groups(&files(kinds), way, false)
            .into_iter()
            .map(|g| (g.files.len(), g.album))
            .collect()
    }

    use AlbumType as A;
    use FileType as T;

    #[test]
    fn photos_and_videos_group_apart_from_files() {
        let way = SendFilesWay::default();
        let kinds = [T::Photo, T::Video, T::Photo, T::File, T::File, T::Music];
        assert_eq!(
            split(&kinds, way),
            [(3, A::PhotoVideo), (2, A::File), (1, A::None)]
        );
        // As files all but the music is one album.
        let as_files = SendFilesWay {
            images_as_photos: false,
            ..way
        };
        assert_eq!(split(&kinds, as_files), [(5, A::File), (1, A::None)]);
        let alone = SendFilesWay {
            group_files: false,
            ..way
        };
        assert_eq!(split(&kinds, alone), [(1, A::None); 6]);
        assert_eq!(split(&[], way), []);
    }

    #[test]
    fn albums_hold_ten() {
        let way = SendFilesWay::default();
        assert_eq!(
            split(&[T::Photo; 21], way),
            [(10, A::PhotoVideo), (10, A::PhotoVideo), (1, A::None)]
        );
        assert_eq!(split(&[T::None; 3], way), [(1, A::None); 3]);
        // Slow mode groups even when the checkbox is off.
        let alone = SendFilesWay {
            group_files: false,
            ..way
        };
        assert_eq!(groups(&files(&[T::Photo; 3]), alone, true).len(), 1);
    }

    #[test]
    fn slow_mode_takes_one_message() {
        let fits = |kinds: &[T]| fits_slowmode(&files(kinds), false);
        assert!(fits(&[T::None]));
        assert!(fits(&[T::Photo, T::Video]));
        assert!(fits(&[T::Photo, T::File]));
        assert!(fits(&[T::Music; 10]));
        assert!(!fits(&[T::Music; 11]));
        assert!(!fits(&[T::Video, T::File]));
        assert!(!fits(&[T::Music, T::Photo]));
        assert!(!fits(&[T::None, T::Photo]));
        assert!(!fits_slowmode(&files(&[T::Photo]), true));
    }

    #[test]
    fn options_of_the_box() {
        let photo = files(&[T::Photo]);
        assert!(has_photos_option(&photo, true) && !has_group_option(&photo, false));
        assert!(has_group_option(&files(&[T::File, T::Photo]), false));
        assert!(!has_group_option(&files(&[T::File, T::Video]), false));
        assert!(!has_group_option(&files(&[T::Photo, T::Photo]), true));
        assert!(!has_photos_option(&files(&[T::File, T::Music]), false));
        assert!(has_spoiler_option(&files(&[T::Video]), false));
        assert!(!has_spoiler_option(&photo, false));
        assert!(has_spoiler_option(&photo, true));
        assert!(can_move_caption(&files(&[T::Photo, T::Video]), true, true));
        assert!(!can_move_caption(&files(&[T::Photo, T::File]), true, true));
        assert!(!can_move_caption(&files(&[T::Photo; 2]), true, false));
        assert!(can_move_caption(&files(&[T::File]), false, false));
        let mut large = files(&[T::Photo]);
        assert!(!has_large_option(&large, true));
        large[0].original = (4000, 3000);
        assert!(has_large_option(&large, true) && !has_large_option(&large, false));
        let mut sticker = files(&[T::Photo]);
        sticker[0].mime = "image/webp".into();
        assert!(can_add_caption(&sticker, true) && !can_add_caption(&sticker, false));
        assert!(!can_add_caption(&[], true));
    }

    #[test]
    fn the_way_is_kept_as_tdesktop_keeps_it() {
        for value in 0..8 {
            let way = SendFilesWay::from_serialized(value).unwrap();
            assert_eq!(way.serialize(), value);
        }
        assert_eq!(SendFilesWay::from_serialized(8), None);
        assert_eq!(SendFilesWay::default().serialize(), 0);
        let mut way = SendFilesWay::default();
        way.set_images_as_photos(false, true);
        assert!(!way.group_files);
        way.set_group_files(true, true);
        assert!(way.images_as_photos);
    }

    #[test]
    fn silent_videos_are_gifs() {
        let mut video = file(T::Video);
        let media = |has_audio| Media::Video {
            duration_ms: 1000,
            has_audio,
            supports_streaming: true,
        };
        video.media = media(false);
        assert!(video.is_gif());
        video.size = 11 * 1024 * 1024;
        assert!(!video.is_gif());
        video.size = 1;
        video.media = media(true);
        assert!(!video.is_gif());
    }
}
