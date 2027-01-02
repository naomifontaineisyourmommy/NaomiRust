//! Reading the chosen files and making of them what is uploaded
//! (`Storage::PrepareMediaList`, `FileLoadTask`).

use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use tdr_data::send_files::{FileKind, OutAttribute, OutFile, UploadSource, file_size_limit};

use crate::list::{FileType, Media, PreparedFile};
use crate::{mime, photo};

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
    if may_be_picture(&result.mime, size) {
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

/// `FileThumbnailUploadRequired`: the server makes the others itself.
fn thumbnail_needed(mime: &str, size: u64) -> bool {
    size > 5 * 1024 * 1024
        || !matches!(
            mime,
            "image/jpeg" | "image/gif" | "image/png" | "image/webp" | "video/mp4"
        )
}

/// What is uploaded for a file (`FileLoadTask::process`): `compress` sends pictures as
/// photos. Encodes pictures: not for the window's thread.
pub fn outgoing(file: &PreparedFile, compress: bool, large: bool) -> Result<OutFile, PrepareError> {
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
    if let Media::Image { animated } = file.media {
        let (w, h) = file.original;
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
                thumb = photo::thumbnail(&picture.image).map(|(bytes, _)| bytes.into());
            }
        }
    }
    Ok(out(
        source,
        FileKind::Document {
            mime: file.mime.clone(),
            attributes,
            force_file: !compress && file.kind == FileType::Video,
        },
        thumb,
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

        let photo = outgoing(&file, true, false).unwrap();
        assert_eq!(photo.kind, FileKind::Photo { w: 1280, h: 640 });
        assert!(matches!(&photo.source, UploadSource::Bytes(b) if b.starts_with(b"\xFF\xD8")));

        let document = outgoing(&file, false, false).unwrap();
        assert_eq!(document.name, "Scan.png");
        assert_eq!(document.source.size(), file.size);
        assert_eq!(
            attributes(&document),
            [OutAttribute::ImageSize { w: 1600, h: 800 }]
        );
        assert!(document.thumb.is_none());

        // Gone before it was sent.
        std::fs::remove_file(&path).unwrap();
        assert!(outgoing(&file, true, false).is_err());
        assert!(outgoing(&file, false, false).is_err());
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
        assert!(attributes(&outgoing(&file, true, false).unwrap()).is_empty());
        // A broken picture, and one too narrow for a photo.
        let broken = folder.file("broken.png", b"\x89PNG\r\n\x1A\nnothing");
        let broken = prepare_file(&broken, 385, false, false).unwrap();
        assert_eq!(broken.kind, FileType::File);
        let narrow = folder.file("narrow.png", &png(&sample(2100, 100)));
        let narrow = prepare_file(&narrow, 385, false, false).unwrap();
        assert_eq!(narrow.kind, FileType::File);
        assert_eq!(
            attributes(&outgoing(&narrow, true, false).unwrap()),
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
        assert!(outgoing(&file, false, false).unwrap().thumb.is_some());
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
        let sent = outgoing(&file, false, false).unwrap();
        assert_eq!(
            attributes(&sent),
            [
                OutAttribute::ImageSize { w: 512, h: 512 },
                OutAttribute::Sticker
            ]
        );
        assert!(matches!(
            outgoing(&file, true, false).unwrap().kind,
            FileKind::Photo { .. }
        ));
    }
}
