//! Pictures: reading them, the JPEG a photo is sent as, thumbnails
//! (`Images::Read`, `ComputePhotoJpegBytes`, `PrepareFileThumbnail`).

use std::io::Cursor;

use image::{
    AnimationDecoder, DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Rgb,
    RgbImage, RgbaImage, codecs::jpeg::JpegEncoder, imageops::FilterType, metadata::Orientation,
};

/// `Images::kReadBytesLimit`, `Images::kReadMaxArea`: larger files are not pictures to us.
pub const READ_BYTES_LIMIT: u64 = 64 * 1024 * 1024;
const READ_MAX_AREA: u64 = 12_032 * 9_024;

/// `kThumbnailQuality`, `kThumbnailSize`, `kRecompressAfterBpp`.
const QUALITY: u8 = 87;
const THUMBNAIL_SIDE: u32 = 320;
const RECOMPRESS_AFTER_BPP: u64 = 4;

/// `PhotoSideLimit`: the longest side of a sent photo ("Send in high quality" doubles it).
pub fn side_limit(large: bool) -> u32 {
    if large { 2560 } else { 1280 }
}

/// `Ui::ValidateThumbDimensions`: no more than 20 times longer than wide.
pub fn valid_dimensions(w: u32, h: u32) -> bool {
    w > 0 && h > 0 && u64::from(w) <= 20 * u64::from(h) && u64::from(h) <= 20 * u64::from(w)
}

/// `QSize::scaled` with `Qt::KeepAspectRatio`.
pub fn fit((w, h): (u32, u32), (to_w, to_h): (u32, u32)) -> (u32, u32) {
    let (w64, h64) = (u64::from(w.max(1)), u64::from(h.max(1)));
    let by_height = u64::from(to_h) * w64 / h64;
    let (rw, rh) = if by_height <= u64::from(to_w) {
        (by_height as u32, to_h)
    } else {
        (to_w, (u64::from(to_w) * h64 / w64) as u32)
    };
    (rw.max(1), rh.max(1))
}

/// The size within a square of this side; smaller pictures keep theirs.
pub fn shown_size(size: (u32, u32), side: u32) -> (u32, u32) {
    if size.0 > side || size.1 > side {
        fit(size, (side, side))
    } else {
        size
    }
}

/// A picture as it is seen: turned by its EXIF orientation.
pub struct Picture {
    pub image: DynamicImage,
    pub format: ImageFormat,
    /// It was turned: its file can't be sent as it is.
    turned: bool,
    /// More than one frame (GIF, WebP).
    pub animated: bool,
    /// The color profile of an RGB picture.
    icc: Option<Vec<u8>>,
}

/// `Images::Read`; `None`: not a picture, or too large to be one.
pub fn read(bytes: &[u8]) -> Option<Picture> {
    if bytes.len() as u64 > READ_BYTES_LIMIT {
        return None;
    }
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let format = reader.format()?;
    let mut decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > READ_MAX_AREA {
        return None;
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    // A profile of other colors (CMYK, gray) means nothing for the RGB we make.
    let icc = decoder
        .icc_profile()
        .ok()
        .flatten()
        .filter(|icc| icc.get(16..20) == Some(b"RGB "));
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    Some(Picture {
        image,
        format,
        turned: orientation != Orientation::NoTransforms,
        animated: animated(bytes, format),
        icc,
    })
}

fn animated(bytes: &[u8], format: ImageFormat) -> bool {
    match format {
        ImageFormat::Gif => image::codecs::gif::GifDecoder::new(Cursor::new(bytes))
            .is_ok_and(|d| d.into_frames().take(2).filter(Result::is_ok).count() > 1),
        ImageFormat::WebP => image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
            .is_ok_and(|d| d.has_animation()),
        _ => false,
    }
}

/// `Images::Opaque`: what is transparent becomes white.
fn opaque(image: &DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.to_rgb8();
    }
    let rgba = image.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let over = |c: u8| {
            let a = u32::from(a);
            ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8
        };
        Rgb([over(r), over(g), over(b)])
    })
}

fn scaled(image: RgbImage, size: (u32, u32)) -> RgbImage {
    if image.dimensions() == size {
        image
    } else {
        image::imageops::resize(&image, size.0, size.1, FilterType::Triangle)
    }
}

fn encode(image: &RgbImage, icc: Option<Vec<u8>>) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut out, QUALITY);
    if let Some(icc) = icc {
        let _ = encoder.set_icc_profile(icc);
    }
    encoder
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgb8,
        )
        .ok()?;
    Some(out)
}

/// A photo ready to be sent: its JPEG and size. A small enough JPEG goes as it is, only
/// without its metadata (`ComputePhotoJpegBytes`).
pub fn photo_jpeg(picture: Picture, file: &[u8], large: bool) -> Option<(Vec<u8>, (u32, u32))> {
    let (w, h) = (picture.image.width(), picture.image.height());
    let size = shown_size((w, h), side_limit(large));
    if size == (w, h)
        && picture.format == ImageFormat::Jpeg
        && !picture.turned
        && file.len() as u64 <= u64::from(w) * u64::from(h) * RECOMPRESS_AFTER_BPP / 8
        && let Some(clean) = without_metadata(file)
    {
        return Some((clean, size));
    }
    let full = scaled(opaque(&picture.image), size);
    Some((encode(&full, picture.icc)?, size))
}

/// The JPEG thumbnail of a document and its size (`PrepareFileThumbnail`).
pub fn thumbnail(image: &DynamicImage) -> Option<(Vec<u8>, (u32, u32))> {
    let (w, h) = (image.width(), image.height());
    if !valid_dimensions(w, h) {
        return None;
    }
    let side = f64::from(THUMBNAIL_SIDE);
    let size = if w <= THUMBNAIL_SIDE && h <= THUMBNAIL_SIDE {
        (w, h)
    } else if w > h {
        let h = (side * f64::from(h) / f64::from(w)).round() as u32;
        (THUMBNAIL_SIDE, h.max(1))
    } else {
        let w = (side * f64::from(w) / f64::from(h)).round() as u32;
        (w.max(1), THUMBNAIL_SIDE)
    };
    let small = scaled(opaque(image), size);
    Some((encode(&small, None)?, size))
}

/// A picture for the box, no wider than `width` device pixels (`UpdateImageDetails`).
pub fn preview(image: &DynamicImage, width: u32) -> RgbaImage {
    let (w, h) = (image.width().max(1), image.height().max(1));
    let to = width.clamp(1, w);
    let size = (
        to,
        ((u64::from(h) * u64::from(to) / u64::from(w)) as u32).max(1),
    );
    DynamicImage::ImageRgb8(scaled(opaque(image), size)).to_rgba8()
}

/// A JPEG without what says where and with what it was taken (EXIF, XMP, comments) and
/// without anything after its end; its colors (ICC, Adobe) stay. `None`: broken.
fn without_metadata(jpeg: &[u8]) -> Option<Vec<u8>> {
    if jpeg.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut out = Vec::with_capacity(jpeg.len());
    out.extend_from_slice(&jpeg[..2]);
    let mut at = 2;
    loop {
        if *jpeg.get(at)? != 0xFF {
            return None;
        }
        // Any number of fill bytes may stand before a marker.
        while *jpeg.get(at + 1)? == 0xFF {
            at += 1;
        }
        let marker = jpeg[at + 1];
        if marker == 0xD9 {
            out.extend_from_slice(&[0xFF, 0xD9]);
            return Some(out);
        }
        let length = usize::from(u16::from_be_bytes([*jpeg.get(at + 2)?, *jpeg.get(at + 3)?]));
        if length < 2 {
            return None;
        }
        let segment = jpeg.get(at..at + 2 + length)?;
        let dropped = match marker {
            0xE2 => !segment[4..].starts_with(b"ICC_PROFILE\0"),
            0xE0 | 0xEE => false,
            0xE1..=0xEF | 0xFE => true,
            _ => false,
        };
        if !dropped {
            out.extend_from_slice(segment);
        }
        at += 2 + length;
        if marker == 0xDA {
            // The scan's data, up to the next marker that is not a part of it.
            let from = at;
            loop {
                let next = *jpeg.get(at + 1)?;
                if jpeg[at] == 0xFF && next != 0 && next != 0xFF && !(0xD0..=0xD7).contains(&next) {
                    break;
                }
                at += 1;
            }
            out.extend_from_slice(&jpeg[from..at]);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use image::Rgba;

    /// A picture with enough detail not to compress to nothing.
    pub(crate) fn sample(w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(w, h, |x, y| {
            Rgb([(x * 7 % 256) as u8, (y * 5 % 256) as u8, (x ^ y) as u8])
        }))
    }

    pub(crate) fn jpeg(w: u32, h: u32) -> Vec<u8> {
        encode(&sample(w, h).to_rgb8(), None).unwrap()
    }

    pub(crate) fn png(image: &DynamicImage) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// An `APP1` segment with an orientation, put after the SOI.
    fn with_exif(jpeg: &[u8], orientation: u8) -> Vec<u8> {
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
        exif.extend_from_slice(&[orientation, 0, 0, 0, 0, 0, 0, 0]);
        let mut out = jpeg[..2].to_vec();
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(&exif);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    #[test]
    fn sizes_as_qt_scales_them() {
        assert_eq!(fit((4000, 3000), (1280, 1280)), (1280, 960));
        assert_eq!(fit((3000, 4000), (1280, 1280)), (960, 1280));
        assert_eq!(fit((4000, 3), (1280, 1280)), (1280, 1));
        assert_eq!(shown_size((100, 50), 1280), (100, 50));
        assert!(valid_dimensions(2000, 100) && !valid_dimensions(2001, 100));
        assert!(!valid_dimensions(0, 10));
    }

    #[test]
    fn large_photos_are_scaled_down() {
        let file = png(&sample(3000, 1500));
        let (bytes, size) = photo_jpeg(read(&file).unwrap(), &file, false).unwrap();
        assert_eq!(size, (1280, 640));
        let again = read(&bytes).unwrap();
        assert_eq!(again.format, ImageFormat::Jpeg);
        assert_eq!((again.image.width(), again.image.height()), size);
        let (_, size) = photo_jpeg(read(&file).unwrap(), &file, true).unwrap();
        assert_eq!(size, (2560, 1280));
    }

    #[test]
    fn small_jpegs_are_kept_without_their_metadata() {
        let plain = DynamicImage::ImageRgb8(RgbImage::from_pixel(300, 200, Rgb([9, 99, 199])));
        let clean = encode(&plain.to_rgb8(), None).unwrap();
        let mut file = with_exif(&clean, 1);
        file.extend_from_slice(b"a video of the moment");
        let (bytes, size) = photo_jpeg(read(&file).unwrap(), &file, false).unwrap();
        assert_eq!(size, (300, 200));
        assert_eq!(bytes, clean);
        assert_eq!(without_metadata(b"\xFF\xD8\xFF\xE1\0"), None);
        assert_eq!(without_metadata(&clean[..clean.len() - 2]), None);
    }

    #[test]
    fn turned_photos_are_sent_upright() {
        let file = with_exif(&jpeg(300, 200), 6);
        let picture = read(&file).unwrap();
        assert_eq!((picture.image.width(), picture.image.height()), (200, 300));
        let (bytes, size) = photo_jpeg(picture, &file, false).unwrap();
        assert_eq!(size, (200, 300));
        let sent = read(&bytes).unwrap();
        assert!(!sent.turned);
        assert_eq!((sent.image.width(), sent.image.height()), (200, 300));
    }

    #[test]
    fn transparency_becomes_white() {
        let clear = DynamicImage::ImageRgba8(RgbaImage::from_pixel(40, 40, Rgba([0, 0, 0, 0])));
        let file = png(&clear);
        let (bytes, _) = photo_jpeg(read(&file).unwrap(), &file, false).unwrap();
        let sent = read(&bytes).unwrap().image.to_rgb8();
        assert_eq!(sent.get_pixel(20, 20).0, [255; 3]);
    }

    #[test]
    fn thumbnails_and_previews() {
        let (bytes, size) = thumbnail(&sample(1000, 300)).unwrap();
        assert_eq!(size, (320, 96));
        assert!(read(&bytes).is_some());
        assert_eq!(thumbnail(&sample(300, 1000)).unwrap().1, (96, 320));
        assert!(thumbnail(&sample(2100, 100)).is_none());
        assert_eq!(preview(&sample(1000, 500), 385).dimensions(), (385, 192));
        assert_eq!(preview(&sample(100, 50), 385).dimensions(), (100, 50));
    }

    #[test]
    fn animated_gifs_are_told_from_still_ones() {
        let gif = |frames: usize| {
            let mut out = Vec::new();
            {
                let mut encoder = image::codecs::gif::GifEncoder::new(&mut out);
                for i in 0..frames {
                    let color = Rgba([i as u8 * 90, 0, 0, 255]);
                    encoder
                        .encode_frame(image::Frame::new(RgbaImage::from_pixel(8, 8, color)))
                        .unwrap();
                }
            }
            read(&out).unwrap()
        };
        assert!(!gif(1).animated);
        assert!(gif(3).animated);
        assert!(read(b"not a picture at all").is_none());
    }
}
