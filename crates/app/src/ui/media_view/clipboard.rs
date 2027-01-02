//! A picture on the clipboard, as Qt puts one there: a PNG and a bitmap (`CF_DIB`), which
//! older programs read.

use std::sync::Arc;

use gpui::RenderImage;

/// The picture's pixels from GPUI's order: RGBA.
fn pixels(image: &RenderImage) -> Option<image::RgbaImage> {
    let size = image.size(0);
    let mut bytes = image.as_bytes(0)?.to_vec();
    for px in bytes.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bytes)
}

fn png(rgba: &image::RgbaImage) -> Option<Vec<u8>> {
    let mut out = std::io::Cursor::new(Vec::new());
    rgba.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// `BITMAPINFOHEADER` and the rows from the bottom, 24 bits a pixel, over white.
#[cfg(any(windows, test))]
fn dib(rgba: &image::RgbaImage) -> Vec<u8> {
    let (w, h) = rgba.dimensions();
    let stride = (w as usize * 3).next_multiple_of(4);
    let size = stride * h as usize;
    let mut out = Vec::with_capacity(40 + size);
    out.extend(40u32.to_le_bytes());
    out.extend((w as i32).to_le_bytes());
    out.extend((h as i32).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(24u16.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend((size as u32).to_le_bytes());
    out.extend([0u8; 16]);
    for row in rgba.rows().rev() {
        let start = out.len();
        for px in row {
            let a = u32::from(px[3]);
            let over = |v: u8| ((u32::from(v) * a + 255 * (255 - a)) / 255) as u8;
            out.extend([over(px[2]), over(px[1]), over(px[0])]);
        }
        out.resize(start + stride, 0);
    }
    out
}

/// What goes to the clipboard: made aside, a large picture takes a while.
pub struct Copied {
    png: Vec<u8>,
    #[cfg(windows)]
    dib: Vec<u8>,
}

pub fn prepare(image: &Arc<RenderImage>) -> Option<Copied> {
    let rgba = pixels(image)?;
    Some(Copied {
        png: png(&rgba)?,
        #[cfg(windows)]
        dib: dib(&rgba),
    })
}

#[cfg(windows)]
pub fn write(copied: Copied, _: &mut gpui::App) {
    use windows::Win32::System::Ole::CF_DIB;
    crate::clipboard::write_data(&[("PNG", 0, &copied.png), ("", CF_DIB.0.into(), &copied.dib)]);
}

#[cfg(not(windows))]
pub fn write(copied: Copied, cx: &mut gpui::App) {
    let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, copied.png);
    cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bitmap_is_upside_down_with_even_rows() {
        let mut picture = image::RgbaImage::new(1, 2);
        picture.put_pixel(0, 0, image::Rgba([1, 2, 3, 255]));
        picture.put_pixel(0, 1, image::Rgba([9, 9, 9, 0]));
        let bytes = dib(&picture);
        assert_eq!(bytes.len(), 40 + 8);
        // The lower row is see-through: white.
        assert_eq!(bytes[40..44], [255, 255, 255, 0]);
        assert_eq!(bytes[44..48], [3, 2, 1, 0]);
    }
}
