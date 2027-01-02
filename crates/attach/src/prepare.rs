//! Reading the chosen files and making of them what is uploaded
//! (`Storage::PrepareMediaList`, `FileLoadTask`).

use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use tdr_data::send_files::{FileKind, OutAttribute, OutFile, UploadSource, file_size_limit};

use crate::list::{FileType, Media, PreparedFile};
use crate::{mime, photo, song, video};

/// `PreparedList::Error`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareError {
    Directory(String),
    /// Empty, or it can't be read.
    Empty(String),
    TooLarge {
        name: String,
        size: u64,
    },
}

/// `kMaxStickerBytesSize`, `GoodStickerDimensions`.
const MAX_STICKER_BYTES: u64 = 2 * 1024 * 1024;
const MAX_STICKER_AREA: u64 = 2560 * 2560;

/// `filedialogDefaultName`: the name of what has none, `image_2027-01-02_15-04-05.png`.
pub fn default_name(mime: &str) -> String {
    let (prefix, extension) = match mime {
        "image/jpeg" => ("photo", ".jpg".to_string()),
        "image/png" => ("image", ".png".to_string()),
        _ => ("file", mime::extension_of(mime)),
    };
    let now = chrono::Local::now().format("_%Y-%m-%d_%H-%M-%S");
    format!("{prefix}{now}{extension}")
}

fn empty(name: String, size: u64, mime: &str) -> PreparedFile {
    PreparedFile {
        path: None,
        content: None,
        name,
        size,
        mime: mime.to_string(),
        kind: FileType::File,
        media: Media::None,
        preview: None,
        original: (0, 0),
        shown: (0, 0),
        caption: String::new(),
        entities: Vec::new(),
        spoiler: false,
    }
}

/// A file of the disk, its picture's preview no wider than `preview` device pixels.
/// Reads the whole picture: not for the window's thread.
pub fn prepare_file(
    path: &Path,
    preview: u32,
    large: bool,
    premium: bool,
) -> Result<PreparedFile, PrepareError> {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let unreadable = |_| PrepareError::Empty(name.clone());
    let info = std::fs::metadata(path).map_err(unreadable)?;
    if info.is_dir() {
        return Err(PrepareError::Directory(name));
    }
    let size = info.len();
    let mut file = std::fs::File::open(path).map_err(unreadable)?;
    if size == 0 {
        return Err(PrepareError::Empty(name));
    }
    if size > file_size_limit(premium) {
        return Err(PrepareError::TooLarge { name, size });
    }
    let mut head = Vec::new();
    file.by_ref()
        .take(64)
        .read_to_end(&mut head)
        .map_err(unreadable)?;
    let mut result = empty(name.clone(), size, mime::of_file(&name, &head));
    result.path = Some(path.to_path_buf());
    if mime::may_be_song(&name, &result.mime) {
        fill_song(&mut result, file, preview);
    } else if mime::may_be_video(&name, &result.mime) {
        fill_video(&mut result, path, preview, large);
    } else if may_be_picture(&result.mime, size) {
        let bytes = std::fs::read(path).map_err(unreadable)?;
        fill_picture(&mut result, &bytes, preview, large);
    }
    Ok(result)
}

/// A picture without a file (pasted, a QR code): its encoded bytes.
pub fn prepare_content(content: Arc<[u8]>, preview: u32, large: bool) -> PreparedFile {
    let mime = mime::of_data(&content).unwrap_or(mime::UNKNOWN);
    let size = content.len() as u64;
    let mut result = empty(default_name(mime), size, mime);
    if may_be_picture(mime, size) {
        fill_picture(&mut result, &content, preview, large);
    }
    result.content = Some(content);
    result
}

/// A bitmap of the Windows clipboard (`CF_DIB`: a BMP without its file header) as a PNG.
pub fn png_of_dib(dib: &[u8]) -> Option<Vec<u8>> {
    let reader = std::io::Cursor::new(dib);
    let decoder = image::codecs::bmp::BmpDecoder::new_without_file_header(reader).ok()?;
    let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
    // Many programs leave the alpha empty.
    let empty = |p: &image::RgbaImage| p.pixels().all(|p| p.0[3] == 0);
    if picture.as_rgba8().is_some_and(empty) {
        picture = picture.to_rgb8().into();
    }
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

fn may_be_picture(mime: &str, size: u64) -> bool {
    size <= photo::READ_BYTES_LIMIT
        && matches!(
            mime,
            "image/jpeg" | "image/png" | "image/gif" | "image/webp" | "image/bmp"
        )
}

/// `PrepareDetails` for pictures.
fn fill_picture(file: &mut PreparedFile, bytes: &[u8], preview: u32, large: bool) {
    let Some(picture) = photo::read(bytes) else {
        return;
    };
    let (w, h) = (picture.image.width(), picture.image.height());
    file.media = Media::Image {
        animated: picture.animated,
    };
    file.original = (w, h);
    file.shown = photo::shown_size((w, h), photo::side_limit(large));
    if picture.animated {
        file.kind = FileType::None;
    } else if photo::valid_dimensions(w, h) {
        file.kind = FileType::Photo;
    }
    file.preview = Some(Arc::new(photo::preview(&picture.image, preview)));
}

fn fill_song(file: &mut PreparedFile, source: std::fs::File, preview: u32) {
    let Some(song) = song::read(source) else {
        return;
    };
    file.kind = FileType::Music;
    file.media = Media::Song {
        duration_ms: song.duration_ms,
        title: song.title,
        performer: song.performer,
    };
    if let Some(cover) = song.cover {
        file.original = (cover.width(), cover.height());
        file.preview = Some(Arc::new(photo::preview(&cover, preview)));
    }
}

fn fill_video(file: &mut PreparedFile, path: &Path, preview: u32, large: bool) {
    let Some(video) = video::read(path) else {
        return;
    };
    let size = video.size;
    if !photo::valid_dimensions(size.0, size.1) {
        return;
    }
    file.kind = FileType::Video;
    file.media = Media::Video {
        duration_ms: video.duration_ms,
        has_audio: video.has_audio,
        supports_streaming: video.supports_streaming,
    };
    file.original = size;
    file.shown = photo::shown_size(size, photo::side_limit(large));
    file.preview = Some(Arc::new(photo::preview(&video.frame, preview)));
}

/// `FileThumbnailUploadRequired`: the server makes the others itself.
fn thumbnail_needed(mime: &str, size: u64) -> bool {
    size > 5 * 1024 * 1024
        || !matches!(
            mime,
            "image/jpeg" | "image/gif" | "image/png" | "image/webp" | "video/mp4"
        )
}

/// What is uploaded for a file (`FileLoadTask::process`): `compress` sends pictures as
/// photos and videos as videos, `grouped`: it is a part of an album. Encodes pictures: not
/// for the window's thread.
pub fn outgoing(
    file: &PreparedFile,
    compress: bool,
    large: bool,
    grouped: bool,
) -> Result<OutFile, PrepareError> {
    let lost = || PrepareError::Empty(file.name.clone());
    let read = || -> Result<Arc<[u8]>, PrepareError> {
        match (&file.content, &file.path) {
            (Some(content), _) => Ok(content.clone()),
            (None, Some(path)) => std::fs::read(path).map(Arc::from).map_err(|_| lost()),
            (None, None) => Err(lost()),
        }
    };
    let out = |source, kind, thumb| OutFile {
        source,
        name: file.name.clone(),
        kind,
        thumb,
        spoiler: file.spoiler,
    };
    if compress && file.kind == FileType::Photo {
        let bytes = read()?;
        let picture = photo::read(&bytes).ok_or_else(lost)?;
        let (jpeg, (w, h)) = photo::photo_jpeg(picture, &bytes, large).ok_or_else(lost)?;
        return Ok(out(
            UploadSource::Bytes(jpeg.into()),
            FileKind::Photo { w, h },
            None,
        ));
    }
    let source = match (&file.content, &file.path) {
        (Some(content), _) => UploadSource::Bytes(content.clone()),
        (None, Some(path)) => {
            // It may have changed since it was chosen.
            let size = std::fs::metadata(path).map_err(|_| lost())?.len();
            if size == 0 {
                return Err(lost());
            }
            UploadSource::File {
                path: path.clone(),
                size,
            }
        }
        (None, None) => return Err(lost()),
    };
    let size = source.size();
    let mut attributes = Vec::new();
    let mut thumb = None;
    let (w, h) = file.original;
    if let Media::Image { animated } = file.media {
        attributes.push(OutAttribute::ImageSize { w, h });
        if photo::valid_dimensions(w, h) {
            let sticker = mime::is_sticker(&file.mime)
                && size < MAX_STICKER_BYTES
                && u64::from(w) * u64::from(h) <= MAX_STICKER_AREA;
            if sticker {
                attributes.push(OutAttribute::Sticker);
            } else if animated {
                attributes.push(OutAttribute::Animated);
            }
            if thumbnail_needed(&file.mime, size)
                && let Some(picture) = photo::read(&read()?)
            {
                thumb = photo::thumbnail(&picture.image);
            }
        }
    }
    if let Media::Song {
        duration_ms,
        title,
        performer,
    } = &file.media
    {
        attributes.push(OutAttribute::Audio {
            duration: (duration_ms / 1000) as i32,
            title: title.clone(),
            performer: performer.clone(),
        });
        if w > 0
            && thumbnail_needed(&file.mime, size)
            && let Some(path) = &file.path
        {
            let song = std::fs::File::open(path).ok().and_then(song::read);
            thumb = song.and_then(|s| photo::thumbnail(&s.cover?));
        }
    }
    if let Media::Video {
        duration_ms,
        has_audio,
        supports_streaming,
    } = file.media
    {
        if compress {
            if file.goes_as_gif(grouped) {
                attributes.push(OutAttribute::Animated);
            }
            attributes.push(OutAttribute::Video {
                duration: duration_ms as f64 / 1000.,
                w,
                h,
                supports_streaming,
                nosound: !has_audio,
            });
        }
        if thumbnail_needed(&file.mime, size)
            && let Some(path) = &file.path
        {
            thumb = video::read(path).and_then(|v| photo::thumbnail(&v.frame));
        }
    }
    Ok(out(
        source,
        FileKind::Document {
            mime: file.mime.clone(),
            attributes,
            force_file: !compress && file.kind == FileType::Video,
        },
        thumb.map(|(bytes, _)| bytes.into()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photo::tests::{png, sample};
    use std::path::PathBuf;

    /// A folder of the test, removed with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("tdr-attach-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn attributes(file: &OutFile) -> &[OutAttribute] {
        match &file.kind {
            FileKind::Document { attributes, .. } => attributes,
            FileKind::Photo { .. } => panic!("a photo"),
        }
    }

    #[test]
    fn a_picture_goes_as_a_photo_or_as_a_file() {
        let folder = Folder::new("photo");
        let path = folder.file("Scan.png", &png(&sample(1600, 800)));
        let file = prepare_file(&path, 385, false, false).unwrap();
        assert_eq!(file.kind, FileType::Photo);
        assert_eq!((file.original, file.shown), ((1600, 800), (1280, 640)));
        assert_eq!(file.preview.as_ref().unwrap().dimensions(), (385, 192));

        let photo = outgoing(&file, true, false, false).unwrap();
        assert_eq!(photo.kind, FileKind::Photo { w: 1280, h: 640 });
        assert!(matches!(&photo.source, UploadSource::Bytes(b) if b.starts_with(b"\xFF\xD8")));

        let document = outgoing(&file, false, false, false).unwrap();
        assert_eq!(document.name, "Scan.png");
        assert_eq!(document.source.size(), file.size);
        assert_eq!(
            attributes(&document),
            [OutAttribute::ImageSize { w: 1600, h: 800 }]
        );
        assert!(document.thumb.is_none());

        // Gone before it was sent.
        std::fs::remove_file(&path).unwrap();
        assert!(outgoing(&file, true, false, false).is_err());
        assert!(outgoing(&file, false, false, false).is_err());
    }

    #[test]
    fn what_is_not_a_picture_is_a_file() {
        let folder = Folder::new("file");
        let path = folder.file("notes.txt", b"hello");
        let file = prepare_file(&path, 385, false, false).unwrap();
        assert_eq!(
            (file.kind, file.mime.as_str()),
            (FileType::File, "text/plain")
        );
        assert!(attributes(&outgoing(&file, true, false, false).unwrap()).is_empty());
        // A broken picture, and one too narrow for a photo.
        let broken = folder.file("broken.png", b"\x89PNG\r\n\x1A\nnothing");
        let broken = prepare_file(&broken, 385, false, false).unwrap();
        assert_eq!(broken.kind, FileType::File);
        let narrow = folder.file("narrow.png", &png(&sample(2100, 100)));
        let narrow = prepare_file(&narrow, 385, false, false).unwrap();
        assert_eq!(narrow.kind, FileType::File);
        assert_eq!(
            attributes(&outgoing(&narrow, true, false, false).unwrap()),
            [OutAttribute::ImageSize { w: 2100, h: 100 }]
        );
    }

    #[test]
    fn errors_name_the_file() {
        let folder = Folder::new("errors");
        let prepare = |path: &Path| prepare_file(path, 385, false, false).unwrap_err();
        let nothing = folder.file("nothing.txt", b"");
        assert_eq!(prepare(&nothing), PrepareError::Empty("nothing.txt".into()));
        let missing = folder.0.join("missing.txt");
        assert_eq!(prepare(&missing), PrepareError::Empty("missing.txt".into()));
        assert!(matches!(prepare(&folder.0), PrepareError::Directory(_)));
    }

    #[test]
    fn pasted_pictures_get_a_name_and_bmp_a_thumbnail() {
        let file = prepare_content(png(&sample(50, 40)).into(), 385, false);
        assert_eq!(file.kind, FileType::Photo);
        assert!(file.name.starts_with("image_") && file.name.ends_with(".png"));

        let mut bmp = std::io::Cursor::new(Vec::new());
        sample(50, 40)
            .write_to(&mut bmp, image::ImageFormat::Bmp)
            .unwrap();
        let file = prepare_content(bmp.into_inner().into(), 385, false);
        assert_eq!(
            (file.kind, file.mime.as_str()),
            (FileType::Photo, "image/bmp")
        );
        assert!(
            outgoing(&file, false, false, false)
                .unwrap()
                .thumb
                .is_some()
        );
    }

    #[test]
    fn a_bitmap_of_the_clipboard_becomes_a_png() {
        let mut bmp = std::io::Cursor::new(Vec::new());
        sample(50, 40)
            .write_to(&mut bmp, image::ImageFormat::Bmp)
            .unwrap();
        // The file header takes 14 bytes.
        let png = png_of_dib(&bmp.into_inner()[14..]).unwrap();
        let file = prepare_content(png.into(), 385, false);
        assert_eq!(file.mime, "image/png");
        assert_eq!(file.original, (50, 40));
        assert!(png_of_dib(b"nothing").is_none());
    }

    #[test]
    fn a_webp_file_is_a_sticker() {
        let mut webp = std::io::Cursor::new(Vec::new());
        sample(512, 512)
            .write_to(&mut webp, image::ImageFormat::WebP)
            .unwrap();
        let file = prepare_content(webp.into_inner().into(), 385, false);
        assert!(file.is_sticker());
        let sent = outgoing(&file, false, false, false).unwrap();
        assert_eq!(
            attributes(&sent),
            [
                OutAttribute::ImageSize { w: 512, h: 512 },
                OutAttribute::Sticker
            ]
        );
        assert!(matches!(
            outgoing(&file, true, false, false).unwrap().kind,
            FileKind::Photo { .. }
        ));
    }

    fn sample_file(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data")
            .join(name)
    }

    #[test]
    fn songs_tell_their_names_and_lengths() {
        let read = |name: &str| prepare_file(&sample_file(name), 100, false, false).unwrap();
        let song = |file: &PreparedFile| match &file.media {
            Media::Song {
                duration_ms,
                title,
                performer,
            } => (*duration_ms, title.clone(), performer.clone()),
            other => panic!("{other:?}"),
        };
        let mp3 = read("song.mp3");
        assert_eq!(mp3.kind, FileType::Music);
        let (length, title, performer) = song(&mp3);
        assert!((2_900..3_150).contains(&length), "{length}");
        assert_eq!(
            (title.as_str(), performer.as_str()),
            ("Morning Ferry", "The Demos")
        );
        assert_eq!(mp3.original, (8, 8));
        let sent = outgoing(&mp3, true, false, false).unwrap();
        assert_eq!(
            attributes(&sent),
            [OutAttribute::Audio {
                duration: (length / 1000) as i32,
                title,
                performer
            }]
        );
        assert!(sent.thumb.unwrap().starts_with(b"\xFF\xD8"));

        for (name, title, performer, length) in [
            ("song.ogg", "Second Wind", "", 2_000),
            ("song.m4a", "Slow River", "Paper Boats", 2_000),
            ("bare.flac", "", "", 1_000),
        ] {
            let file = read(name);
            let (ms, t, p) = song(&file);
            assert_eq!((t.as_str(), p.as_str()), (title, performer), "{name}");
            assert!(ms.abs_diff(length) < 100, "{name}: {ms}");
            assert!(file.preview.is_none());
            assert!(outgoing(&file, true, false, false).unwrap().thumb.is_none());
        }
        // Called so, but no music.
        let folder = Folder::new("song");
        let fake = folder.file("fake.mp3", b"hello");
        let fake = prepare_file(&fake, 100, false, false).unwrap();
        assert_eq!(fake.kind, FileType::File);
    }

    #[cfg(windows)]
    #[test]
    fn a_video_is_seen_upright() {
        let path = sample_file("turned.mp4");
        let file = prepare_file(&path, 100, false, false).unwrap();
        assert_eq!((file.kind, file.original), (FileType::Video, (96, 128)));
        // Its left half was red: turned clockwise, the upper one is.
        let preview = file.preview.clone().unwrap();
        let (w, h) = preview.dimensions();
        assert!((w * 4).abs_diff(h * 3) <= 4, "{w} {h}");
        // No black stripes at the edges.
        let at = |y| preview.get_pixel(w / 8, y).0;
        let (top, bottom) = (at(h / 20), at(h - h / 20 - 1));
        assert!(top[0] > 200 && top[2] < 60, "{top:?} {bottom:?}");
        assert!(bottom[2] > 200 && bottom[0] < 60, "{top:?} {bottom:?}");
        let sent = outgoing(&file, true, false, false).unwrap();
        let [
            OutAttribute::Video {
                duration,
                w: 96,
                h: 128,
                supports_streaming: true,
                nosound: false,
            },
        ] = attributes(&sent)
        else {
            panic!("{sent:?}");
        };
        assert!((duration - 1.).abs() < 0.1, "{duration}");
        assert!(sent.thumb.is_none());
        // As a file it is only a file.
        let sent = outgoing(&file, false, false, false).unwrap();
        assert!(attributes(&sent).is_empty());
        assert!(matches!(
            sent.kind,
            FileKind::Document {
                force_file: true,
                ..
            }
        ));
    }

    #[cfg(windows)]
    #[test]
    fn a_silent_video_is_a_gif_but_not_in_an_album() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../webm/tests/data/test.mp4");
        let file = prepare_file(&path, 100, false, false).unwrap();
        let animated = |grouped| {
            let sent = outgoing(&file, true, false, grouped).unwrap();
            attributes(&sent).contains(&OutAttribute::Animated)
        };
        assert!(file.is_gif() && animated(false) && !animated(true));
    }
}
