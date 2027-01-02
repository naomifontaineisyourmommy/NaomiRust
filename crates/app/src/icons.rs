//! tdesktop's icons (`Telegram/Resources/icons`, vendored in `assets/tdesktop-icons`).
//!
//! They are grayscale masks in three scales; tdesktop tints them with a palette color at
//! draw time. GPUI draws images as they are, so a tinted copy is made once per
//! (icon, color, scale) and cached.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use gpui::{Div, RenderImage, Window, div, img, prelude::*, px};
use tdr_data::filters::FilterIcon;
use tdr_theme::Color;

/// Where an icon's mask comes from.
enum Source {
    /// Grayscale masks @1x, @2x, @3x.
    Png([&'static [u8]; 3]),
    /// A vector icon drawn at this style size (`name-WxH` in tdesktop's styles).
    Svg(&'static [u8], u32, u32),
    /// Masks drawn at another style size (`name-WxH` of a PNG).
    PngSized([&'static [u8]; 3], u32, u32),
}

macro_rules! icon_bytes {
    ($name:literal) => {
        [
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/tdesktop-icons/",
                $name,
                ".png"
            ))
            .as_slice(),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/tdesktop-icons/",
                $name,
                "@2x.png"
            ))
            .as_slice(),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/tdesktop-icons/",
                $name,
                "@3x.png"
            ))
            .as_slice(),
        ]
    };
}

macro_rules! svg_file {
    ($name:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/tdesktop-icons/",
            $name,
            ".svg"
        ))
        .as_slice()
    };
}

/// Makes [`Icon`] of the table in `icons/table.rs`: a name and where its mask comes from
/// (`png`, `svg` or `sized`, a PNG at another style size).
macro_rules! icons {
    ($($(#[$doc:meta])* $name:ident = $kind:ident($($source:tt)*),)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Icon {
            $($(#[$doc])* $name,)*
            /// Folder icons (`Ui::FilterIcon`, `folders/folders_*`).
            Folder(FilterIcon),
            /// The rating (`level*`, `infoRating*`): a level's shape, by its place.
            Level(u8),
        }

        impl Icon {
            pub(super) fn source(self) -> Source {
                match self {
                    $(Icon::$name => $kind!($($source)*),)*
                    Icon::Folder(f) => Source::Png(folder_files(f)),
                    Icon::Level(level) => Source::Svg(level_file(level), 26, 26),
                }
            }
        }
    };
}

macro_rules! png {
    ($name:literal) => {
        Source::Png(icon_bytes!($name))
    };
}

macro_rules! sized {
    ($name:literal, $w:literal, $h:literal) => {
        Source::PngSized(icon_bytes!($name), $w, $h)
    };
}

macro_rules! svg {
    ($name:literal, $w:literal, $h:literal) => {
        Source::Svg(svg_file!($name), $w, $h)
    };
}

fn folder_files(icon: FilterIcon) -> [&'static [u8]; 3] {
    use FilterIcon as F;
    match icon {
        F::Cat => icon_bytes!("folders__folders_cat"),
        F::Book => icon_bytes!("folders__folders_book"),
        F::Money => icon_bytes!("folders__folders_money"),
        F::Game => icon_bytes!("folders__folders_game"),
        F::Light => icon_bytes!("folders__folders_light"),
        F::Like => icon_bytes!("folders__folders_like"),
        F::Note => icon_bytes!("folders__folders_note"),
        F::Palette => icon_bytes!("folders__folders_palette"),
        F::Travel => icon_bytes!("folders__folders_travel"),
        F::Sport => icon_bytes!("folders__folders_sport"),
        F::Favorite => icon_bytes!("folders__folders_favorite"),
        F::Study => icon_bytes!("folders__folders_study"),
        F::Airplane => icon_bytes!("folders__folders_airplane"),
        F::Private => icon_bytes!("folders__folders_private"),
        F::Groups => icon_bytes!("folders__folders_group"),
        F::All => icon_bytes!("folders__folders_all"),
        F::Unread => icon_bytes!("folders__folders_unread"),
        F::Bots => icon_bytes!("folders__folders_bots"),
        F::Crown => icon_bytes!("folders__folders_crown"),
        F::Flower => icon_bytes!("folders__folders_flower"),
        F::Home => icon_bytes!("folders__folders_home"),
        F::Love => icon_bytes!("folders__folders_love"),
        F::Mask => icon_bytes!("folders__folders_mask"),
        F::Party => icon_bytes!("folders__folders_party"),
        F::Trade => icon_bytes!("folders__folders_trade"),
        F::Work => icon_bytes!("folders__folders_work"),
        F::Unmuted => icon_bytes!("folders__folders_unmuted"),
        F::Channels => icon_bytes!("folders__folders_channels"),
        F::Custom => icon_bytes!("folders__folders_custom"),
        F::Setup => icon_bytes!("folders__folders_setup"),
        F::Edit => icon_bytes!("folders__folders_edit"),
    }
}

mod table;
pub use table::Icon;

/// A level of a rating.
fn level_file(level: u8) -> &'static [u8] {
    match level {
        1 => svg_file!("levels__level1_inner"),
        2 => svg_file!("levels__level2_inner"),
        3 => svg_file!("levels__level3_inner"),
        4 => svg_file!("levels__level4_inner"),
        5 => svg_file!("levels__level5_inner"),
        6 => svg_file!("levels__level6_inner"),
        7 => svg_file!("levels__level7_inner"),
        8 => svg_file!("levels__level8_inner"),
        9 => svg_file!("levels__level9_inner"),
        10 => svg_file!("levels__level10_inner"),
        11 => svg_file!("levels__level20_inner"),
        12 => svg_file!("levels__level30_inner"),
        13 => svg_file!("levels__level40_inner"),
        14 => svg_file!("levels__level50_inner"),
        15 => svg_file!("levels__level60_inner"),
        16 => svg_file!("levels__level70_inner"),
        17 => svg_file!("levels__level80_inner"),
        _ => svg_file!("levels__level90_inner"),
    }
}

struct Tinted {
    image: Arc<RenderImage>,
    /// Device pixels of the icon itself (tdesktop's `ConvertScale` of the @1x size).
    width: f32,
    height: f32,
}

/// (icon, color, scale factor bits) -> tinted image.
type Cache = HashMap<(Icon, u32, u32), Arc<Tinted>>;

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);
static BASE_SIZES: LazyLock<Mutex<HashMap<Icon, (u32, u32)>>> = LazyLock::new(Default::default);

/// The mask to scale from: the smallest at least as large as the device pixels
/// (tdesktop takes @2x for 125 % and scales it down).
fn scale_index(scale_factor: f32) -> usize {
    if scale_factor > 2. {
        2
    } else if scale_factor > 1. {
        1
    } else {
        0
    }
}

/// Transparent border around every tinted mask, in device pixels. GPUI keeps images in
/// a texture atlas and samples them with linear filtering: an icon touching its edge
/// can pick up a line of its atlas neighbour.
const PAD: u32 = 2;

fn decode(bytes: &[u8]) -> image::RgbaImage {
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .expect("bundled icon")
        .to_rgba8()
}

/// A vector icon as a mask like the PNG ones (coverage in every channel), drawn to
/// `width` x `height` device pixels.
fn render_svg(svg: &[u8], width: u32, height: u32) -> image::RgbaImage {
    let mut out = image::RgbaImage::new(width.max(1), height.max(1));
    let Ok(tree) = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()) else {
        return out;
    };
    let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(width.max(1), height.max(1)) else {
        return out;
    };
    let size = tree.size();
    let transform = resvg::tiny_skia::Transform::from_scale(
        width as f32 / size.width(),
        height as f32 / size.height(),
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    for (px, src) in out.pixels_mut().zip(pixmap.pixels()) {
        let a = src.alpha();
        *px = image::Rgba([a, a, a, 255]);
    }
    out
}

/// The @1x size (tdesktop's style size of the icon).
fn base_size(icon: Icon) -> (u32, u32) {
    if let Some(size) = BASE_SIZES.lock().unwrap().get(&icon) {
        return *size;
    }
    let size = match icon.source() {
        Source::Png(files) => {
            let base = decode(files[0]);
            (base.width(), base.height())
        }
        Source::Svg(_, w, h) | Source::PngSized(_, w, h) => (w, h),
    };
    BASE_SIZES.lock().unwrap().insert(icon, size);
    size
}

/// The icon's style size (100 % pixels).
pub fn style_size(icon: Icon) -> (f32, f32) {
    let (w, h) = base_size(icon);
    (w as f32, h as f32)
}

/// The icon's height in logical pixels at the current scale.
pub fn icon_height(icon: Icon, _window: &Window) -> f32 {
    crate::scale::lg(base_size(icon).1 as f32)
}

/// The icon's width in logical pixels at the current scale.
pub fn icon_width(icon: Icon, _window: &Window) -> f32 {
    crate::scale::lg(base_size(icon).0 as f32)
}

fn tinted(icon: Icon, color: Color, scale_factor: f32) -> Arc<Tinted> {
    let key = (icon, color.rgba(), scale_factor.to_bits());
    if let Some(t) = CACHE.lock().unwrap().get(&key) {
        return t.clone();
    }
    let (base_w, base_h) = base_size(icon);
    // Exactly the device pixels tdesktop gives the icon, drawn 1:1.
    let width = crate::scale::device(base_w as f32).max(1.);
    let height = crate::scale::device(base_h as f32).max(1.);
    let mut mask = match icon.source() {
        Source::Png(files) | Source::PngSized(files, ..) => {
            decode(files[scale_index(scale_factor)])
        }
        Source::Svg(svg, _, _) => render_svg(svg, width as u32, height as u32),
    };
    if mask.width() != width as u32 || mask.height() != height as u32 {
        mask = image::imageops::resize(
            &mask,
            width as u32,
            height as u32,
            image::imageops::FilterType::Triangle,
        );
    }
    if matches!(
        icon,
        Icon::UpArrow | Icon::ExpandArrowSmall | Icon::CalendarUp | Icon::DropdownFlipped
    ) {
        image::imageops::flip_vertical_in_place(&mut mask);
    }
    if matches!(
        icon,
        Icon::MiniQuoteFlipped | Icon::BoxForward | Icon::ViewerPrev | Icon::ViewerPrevShadow
    ) {
        image::imageops::flip_horizontal_in_place(&mut mask);
    }
    let rgba = color.rgba();
    let (r, g, b, a) = (
        (rgba >> 24) as u8,
        (rgba >> 16) as u8,
        (rgba >> 8) as u8,
        rgba as u8,
    );
    // The masks are opaque grayscale: the gray level is the coverage (tdesktop's
    // `colorizeImage` reads the low byte). GPUI expects BGRA.
    let mut padded = image::RgbaImage::new(mask.width() + 2 * PAD, mask.height() + 2 * PAD);
    for (x, y, px) in mask.enumerate_pixels() {
        let alpha = (px[2] as u16 * a as u16 / 255) as u8;
        padded.put_pixel(x + PAD, y + PAD, image::Rgba([b, g, r, alpha]));
    }
    let frame = image::Frame::new(padded);
    let tinted = Arc::new(Tinted {
        image: Arc::new(RenderImage::new(smallvec::smallvec![frame])),
        width,
        height,
    });
    CACHE.lock().unwrap().insert(key, tinted.clone());
    tinted
}

/// The tinted icon for painting by hand: the image, the icon's logical width and
/// height, and the transparent border around it (logical pixels).
pub fn tinted_image(
    icon: Icon,
    color: Color,
    scale_factor: f32,
) -> Option<(Arc<RenderImage>, f32, f32, f32)> {
    let t = tinted(icon, color, scale_factor);
    Some((
        t.image.clone(),
        t.width / scale_factor,
        t.height / scale_factor,
        PAD as f32 / scale_factor,
    ))
}

/// The tinted icon for drawing into another image, at `scale_factor`.
pub fn tinted_pixmap(icon: Icon, color: Color, scale_factor: f32) -> resvg::tiny_skia::Pixmap {
    use resvg::tiny_skia::{ColorU8, Pixmap};
    let t = tinted(icon, color, scale_factor);
    let size = t.image.size(0);
    let (w, h) = (size.width.0 as u32, size.height.0 as u32);
    let mut out = Pixmap::new(w.max(1), h.max(1)).expect("an icon's size");
    let bytes = t.image.as_bytes(0).unwrap_or_default();
    for (to, px) in out.pixels_mut().iter_mut().zip(bytes.as_chunks::<4>().0) {
        *to = ColorU8::from_rgba(px[2], px[1], px[0], px[3]).premultiply();
    }
    out
}

/// The icon tinted with `color`, at tdesktop's size for the current scale: a box
/// exactly the icon's size, the image's transparent border hanging outside it.
pub fn icon(icon: Icon, color: Color, window: &Window) -> Div {
    let scale = window.scale_factor();
    let t = tinted(icon, color, scale);
    let pad = PAD as f32 / scale;
    div()
        .flex_none()
        .relative()
        .w(px(t.width / scale))
        .h(px(t.height / scale))
        .child(
            img(t.image.clone())
                .absolute()
                .left(px(-pad))
                .top(px(-pad))
                .w(px(t.width / scale + 2. * pad))
                .h(px(t.height / scale + 2. * pad)),
        )
}

/// The bubble tail (`bubble_tail`, 6 x 10 style px) as an outline in style pixels,
/// traced from the @3x mask: drawn as a path it is antialiased like the bubble it
/// joins at any (fractional) scroll position, where an image would snap to pixels
/// and sometimes stand a pixel off.
pub fn bubble_tail_outline() -> &'static [(f32, f32)] {
    static OUTLINE: LazyLock<Vec<(f32, f32)>> = LazyLock::new(|| {
        let mask = decode(include_bytes!(
            "../../../assets/tdesktop-icons/bubble_tail@3x.png"
        ));
        let (w, h) = (mask.width() as f32, mask.height() as f32);
        let scale = 3.;
        // The shape fills each row from its left edge to the right side: the row's
        // coverage gives where that edge is.
        let left = |y: u32| {
            let covered: f32 = (0..mask.width())
                .map(|x| mask.get_pixel(x, y)[2] as f32 / 255.)
                .sum();
            (w - covered) / scale
        };
        let mut points = vec![(w / scale, 0.), (w / scale, h / scale)];
        points.push((left(mask.height() - 1), h / scale));
        for y in (0..mask.height()).rev() {
            points.push((left(y), (y as f32 + 0.5) / scale));
        }
        points.push((left(0), 0.));
        points
    });
    &OUTLINE
}

/// An icon stretched over its parent's height (the 1 px tall `slide_shadow`).
pub fn stretched(icon: Icon, color: Color, window: &Window) -> gpui::Img {
    let scale = window.scale_factor();
    let t = tinted(icon, color, scale);
    img(t.image.clone())
        .w(px(t.width / scale))
        .h_full()
        .object_fit(gpui::ObjectFit::Fill)
}

/// An icon scaled to its parent's size.
pub fn fitted(icon: Icon, color: Color, window: &Window) -> gpui::Img {
    img(tinted(icon, color, window.scale_factor()).image.clone())
        .size_full()
        .object_fit(gpui::ObjectFit::Contain)
}

/// `settings/star.svg` filled with a gradient from the bottom left to the top right
/// (`Ui::Premium::ColorizedSvg`): Telegram Premium's star (`ButtonGradientStops`),
/// or the Stars' one (`CreditsIconGradientStops`). `size` is in style pixels.
pub fn premium_star(colors: &[(f32, Color)], size: f32, window: &Window) -> Div {
    let scale = window.scale_factor();
    let (image, side, pad) = premium_star_image(colors, size, scale);
    div().flex_none().relative().size(px(side)).child(
        img(image)
            .absolute()
            .left(px(-pad))
            .top(px(-pad))
            .size(px(side + 2. * pad)),
    )
}

/// [`premium_star`]'s image: the image, the star's logical side and the
/// transparent border around it (logical pixels).
pub fn premium_star_image(
    colors: &[(f32, Color)],
    size: f32,
    scale: f32,
) -> (Arc<RenderImage>, f32, f32) {
    type Stars = HashMap<(u32, Vec<u32>), Arc<RenderImage>>;
    static CACHE: LazyLock<Mutex<Stars>> = LazyLock::new(Default::default);
    let device = crate::scale::device(size).max(1.);
    let key = (
        device.to_bits(),
        colors.iter().map(|(_, c)| c.rgba()).collect::<Vec<_>>(),
    );
    let cached = CACHE.lock().unwrap().get(&key).cloned();
    let image = cached.unwrap_or_else(|| {
        let svg = std::str::from_utf8(include_bytes!(
            "../../../assets/tdesktop-icons/settings__star.svg"
        ))
        .unwrap_or_default();
        let stops: String = colors
            .iter()
            .map(|(at, c)| format!("<stop offset='{at}' stop-color='#{:06x}'/>", c.rgba() >> 8))
            .collect();
        let gradient = format!(
            "<linearGradient id='Gradient2' x1='0' x2='1' y1='1' y2='0'>{stops}</linearGradient>"
        );
        // The fill first: the gradient may have "#ffffff" of its own.
        let svg = svg
            .replace("#fff", "url(#Gradient2)")
            .replace("gradientPlaceholder", &gradient);
        let n = device as u32;
        let mut out = image::RgbaImage::new(n + 2 * PAD, n + 2 * PAD);
        if let (Ok(tree), Some(mut pixmap)) = (
            resvg::usvg::Tree::from_data(svg.as_bytes(), &resvg::usvg::Options::default()),
            resvg::tiny_skia::Pixmap::new(n, n),
        ) {
            let size = tree.size();
            let transform = resvg::tiny_skia::Transform::from_scale(
                n as f32 / size.width(),
                n as f32 / size.height(),
            );
            resvg::render(&tree, transform, &mut pixmap.as_mut());
            for (i, px) in pixmap.pixels().iter().enumerate() {
                let c = px.demultiply();
                let (x, y) = (i as u32 % n, i as u32 / n);
                // GPUI expects BGRA.
                out.put_pixel(
                    x + PAD,
                    y + PAD,
                    image::Rgba([c.blue(), c.green(), c.red(), c.alpha()]),
                );
            }
        }
        let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            out
        )]));
        CACHE.lock().unwrap().insert(key, image.clone());
        image
    });
    (image, device / scale, PAD as f32 / scale)
}

/// `GenerateStars`: `count` Stars one behind another with a gap between them,
/// `height` logical pixels high. The image and its logical width.
pub fn star_pile(
    count: usize,
    height: f32,
    (from, to, stroke): (Color, Color, Color),
    scale: f32,
) -> (Arc<RenderImage>, f32) {
    use resvg::tiny_skia::{BlendMode, Pixmap, PixmapPaint, Transform};
    type Piles = HashMap<(usize, u32, u32), Arc<RenderImage>>;
    static CACHE: LazyLock<Mutex<Piles>> = LazyLock::new(Default::default);
    /// `kOutlineWidth`, `kStrokeWidth`, `kShift` (device pixels).
    const OUTLINE: f32 = 0.6;
    const STROKE: f32 = 3.;
    const SHIFT: u32 = 3;
    let h = (height * scale).round().max(1.) as u32;
    let count = count.max(1);
    let w = h + SHIFT * (count as u32 - 1);
    let key = (count, h, from.rgba());
    let cached = CACHE.lock().unwrap().get(&key).cloned();
    let image = cached.unwrap_or_else(|| {
        let hex = |c: Color| format!("#{:06x}", c.rgba() >> 8);
        let gradient = format!(
            "<linearGradient id='Gradient2' x1='0' x2='1' y1='1' y2='0'>\
             <stop offset='0' stop-color='{}'/><stop offset='1' stop-color='{}'/>\
             </linearGradient>",
            hex(from),
            hex(to)
        );
        let svg = include_str!("../../../assets/tdesktop-icons/settings__star.svg")
            .replace("#fff", "url(#Gradient2)")
            .replace("gradientPlaceholder", &gradient)
            .replace("stroke=\"none\"", &format!("stroke=\"{}\"", hex(stroke)))
            .replace("stroke-width=\"1\"", &format!("stroke-width=\"{STROKE}\""));
        let side = h as f32 - 2. * OUTLINE;
        // A star in a square of the pile's height, moved by parts of a pixel.
        let star = |dx: f32, dy: f32| {
            let mut out = Pixmap::new(h, h)?;
            let options = resvg::usvg::Options::default();
            let tree = resvg::usvg::Tree::from_str(&svg, &options).ok()?;
            let (vw, vh) = (tree.size().width(), tree.size().height());
            let at = Transform::from_translate(OUTLINE + dx, OUTLINE + dy)
                .pre_scale(side / (vw + 2. * STROKE), side / (vh + 2. * STROKE))
                .pre_translate(STROKE, STROKE);
            resvg::render(&tree, at, &mut out.as_mut());
            Some(out)
        };
        let mut cut = Vec::new();
        if count > 1 {
            for dx in [-OUTLINE, 0., OUTLINE] {
                for dy in [-OUTLINE, 0., OUTLINE] {
                    cut.extend(star(dx, dy));
                }
            }
        }
        let mut out = Pixmap::new(w, h);
        if let (Some(out), Some(star)) = (&mut out, star(0., 0.)) {
            let clear = PixmapPaint {
                blend_mode: BlendMode::DestinationOut,
                ..PixmapPaint::default()
            };
            for i in (0..count as u32).rev() {
                let x = (i * SHIFT) as i32;
                let at = Transform::identity();
                for hole in &cut {
                    out.draw_pixmap(x, 0, hole.as_ref(), &clear, at, None);
                }
                out.draw_pixmap(x, 0, star.as_ref(), &PixmapPaint::default(), at, None);
            }
        }
        let mut bitmap = image::RgbaImage::new(w, h);
        if let Some(out) = out {
            for (to, px) in bitmap.pixels_mut().zip(out.pixels()) {
                let c = px.demultiply();
                // GPUI expects BGRA.
                *to = image::Rgba([c.blue(), c.green(), c.red(), c.alpha()]);
            }
        }
        let frame = image::Frame::new(bitmap);
        let image = Arc::new(RenderImage::new(smallvec::smallvec![frame]));
        CACHE.lock().unwrap().insert(key, image.clone());
        image
    });
    (image, w as f32 / scale)
}

/// A forum topic's icon (`ForumTopicIconFrame`): the colored bubble of its
/// `icon_color` (`ForumTopicIcons`, gray for others) with the title's first letter
/// in white bold, or the "General" topic's "#" in `general_color`.
pub fn topic_icon(
    color_id: i32,
    general: bool,
    title: &str,
    size: f32,
    general_color: Color,
    window: &Window,
) -> gpui::AnyElement {
    let scale = window.scale_factor();
    let device = (crate::scale::lg(size) * scale).round().max(1.);
    let name = if general {
        "general"
    } else {
        match color_id {
            0x6FB9F0 => "blue",
            0xFFD67E => "yellow",
            0xCB86DB => "violet",
            0x8EEE98 => "green",
            0xFF93B2 => "rose",
            0xFB6F5F => "red",
            _ => "gray",
        }
    };
    let tint = general.then(|| general_color.rgba());
    /// (icon, device size, tint) -> image.
    type TopicIcons = HashMap<(&'static str, u32, Option<u32>), Arc<RenderImage>>;
    static CACHE: LazyLock<Mutex<TopicIcons>> = LazyLock::new(Default::default);
    let key = (name, device.to_bits(), tint);
    let cached = CACHE.lock().unwrap().get(&key).cloned();
    let image = cached.unwrap_or_else(|| {
        let svg: &[u8] = match name {
            "general" => include_bytes!("../../../assets/tdesktop-art/topic_icons__general.svg"),
            "blue" => include_bytes!("../../../assets/tdesktop-art/topic_icons__blue.svg"),
            "yellow" => include_bytes!("../../../assets/tdesktop-art/topic_icons__yellow.svg"),
            "violet" => include_bytes!("../../../assets/tdesktop-art/topic_icons__violet.svg"),
            "green" => include_bytes!("../../../assets/tdesktop-art/topic_icons__green.svg"),
            "rose" => include_bytes!("../../../assets/tdesktop-art/topic_icons__rose.svg"),
            "red" => include_bytes!("../../../assets/tdesktop-art/topic_icons__red.svg"),
            _ => include_bytes!("../../../assets/tdesktop-art/topic_icons__gray.svg"),
        };
        let n = device as u32;
        let mut out = image::RgbaImage::new(n + 2 * PAD, n + 2 * PAD);
        if let (Ok(tree), Some(mut pixmap)) = (
            resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()),
            resvg::tiny_skia::Pixmap::new(n, n),
        ) {
            let size = tree.size();
            let transform = resvg::tiny_skia::Transform::from_scale(
                n as f32 / size.width(),
                n as f32 / size.height(),
            );
            resvg::render(&tree, transform, &mut pixmap.as_mut());
            for (i, px) in pixmap.pixels().iter().enumerate() {
                let c = px.demultiply();
                let (x, y) = (i as u32 % n, i as u32 / n);
                // `style::colorizeImage` for "General": its shape in the color.
                let (r, g, b, a) = match tint {
                    Some(t) => (
                        (t >> 24) as u8,
                        (t >> 16) as u8,
                        (t >> 8) as u8,
                        ((c.alpha() as u32 * (t & 0xff)) / 255) as u8,
                    ),
                    None => (c.red(), c.green(), c.blue(), c.alpha()),
                };
                // GPUI expects BGRA.
                out.put_pixel(x + PAD, y + PAD, image::Rgba([b, g, r, a]));
            }
        }
        let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            out
        )]));
        CACHE.lock().unwrap().insert(key, image.clone());
        image
    });
    let pad = PAD as f32 / scale;
    let side = device / scale;
    // `ExtractNonEmojiLetter`: the first letter or digit.
    let letter = (!general)
        .then(|| title.chars().find(|c| c.is_alphanumeric()))
        .flatten()
        .map(|c| c.to_uppercase().to_string());
    // `normal-`, `default-`, `large-`, `infoForumTopicIcon`.
    let (font, top) = match size {
        ..20. => (10., 2.),
        20. ..24. => (11., 2.),
        24. ..30. => (13., 3.),
        _ => (15., 4.),
    };
    let font = crate::scale::font(font);
    div()
        .flex_none()
        .relative()
        .size(px(side))
        .child(
            img(image)
                .absolute()
                .left(px(-pad))
                .top(px(-pad))
                .size(px(side + 2. * pad)),
        )
        .children(letter.map(|l| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(crate::scale::lg(top)))
                .flex()
                .justify_center()
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(gpui::white())
                .child(l)
        }))
        .into_any_element()
}

/// tdesktop's logo without margins (`Window::LogoNoMargin`, `art/logo_256_no_margin`):
/// the userpic of "Telegram" while it has no photo of its own.
pub fn telegram_logo() -> Arc<RenderImage> {
    static LOGO: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
        let mut image = image::load_from_memory_with_format(
            include_bytes!("../../../assets/tdesktop-art/logo_256_no_margin.png"),
            image::ImageFormat::Png,
        )
        .expect("bundled logo")
        .to_rgba8();
        // GPUI expects BGRA.
        for px in image.pixels_mut() {
            px.0.swap(0, 2);
        }
        Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            image
        )]))
    });
    LOGO.clone()
}

/// The bubble tail filled with `rgba` (0xRRGGBBAA) at `w` x `h` device pixels,
/// mirrored for the right side, with a transparent border of one pixel. An image,
/// not a path: GPUI draws every batch of paths through a window-sized 4x MSAA
/// texture (cleared and resolved each time), which on a weak GPU made every frame
/// cost tens of milliseconds with a tail per message.
pub fn bubble_tail_image(right: bool, rgba: u32, w: u32, h: u32) -> Arc<RenderImage> {
    use resvg::tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};
    type Tails = HashMap<(bool, u32, u32, u32), Arc<RenderImage>>;
    static TAILS: LazyLock<Mutex<Tails>> = LazyLock::new(Default::default);
    let key = (right, rgba, w, h);
    if let Some(image) = TAILS.lock().unwrap().get(&key) {
        return image.clone();
    }
    let (w, h) = (w.max(1), h.max(1));
    let mut pixmap = Pixmap::new(w + 2 * PAD, h + 2 * PAD).expect("tail pixmap");
    let (sx, sy) = (w as f32 / 6., h as f32 / 10.);
    let mut pb = PathBuilder::new();
    for (k, &(x, y)) in bubble_tail_outline().iter().enumerate() {
        let x = if right { 6. - x } else { x };
        let (px, py) = (PAD as f32 + x * sx, PAD as f32 + y * sy);
        if k == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    pb.close();
    if let Some(path) = pb.finish() {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color_rgba8(
            (rgba >> 24) as u8,
            (rgba >> 16) as u8,
            (rgba >> 8) as u8,
            rgba as u8,
        );
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let mut out = image::RgbaImage::new(pixmap.width(), pixmap.height());
    for (i, p) in pixmap.pixels().iter().enumerate() {
        let c = p.demultiply();
        let (x, y) = (i as u32 % pixmap.width(), i as u32 / pixmap.width());
        // GPUI expects BGRA.
        out.put_pixel(x, y, image::Rgba([c.blue(), c.green(), c.red(), c.alpha()]));
    }
    let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        out
    )]));
    TAILS.lock().unwrap().insert(key, image.clone());
    image
}

/// The transparent border of [`bubble_tail_image`], device pixels.
pub const TAIL_PAD: u32 = PAD;

/// The right edge of a pill `h` device pixels high over an `outer` background
/// (`SearchWithGroups::ensureRounding`'s `_rounding`, its right half): `outer`
/// outside the half circle, transparent inside. Painted over the pill's
/// content, it rounds what a rectangular clip leaves square. Returns the image
/// and its transparent border (device pixels).
pub fn round_edge_image(outer: gpui::Rgba, h: u32) -> (Arc<RenderImage>, u32) {
    use resvg::tiny_skia::{BlendMode, Paint, PathBuilder, Pixmap, Rect, Transform};
    type Edges = HashMap<(u32, u32), Arc<RenderImage>>;
    static EDGES: LazyLock<Mutex<Edges>> = LazyLock::new(Default::default);
    let to = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let rgba = u32::from_be_bytes([to(outer.r), to(outer.g), to(outer.b), to(outer.a)]);
    let key = (rgba, h);
    if let Some(image) = EDGES.lock().unwrap().get(&key) {
        return (image.clone(), PAD);
    }
    let h = h.max(2);
    let half = h / 2;
    // `_rounding` is `h + 4` wide: the half shown starts `half` from its right.
    let full_w = h + 4;
    let left = (full_w - half) as f32;
    let mut pixmap = Pixmap::new(half + 2 * PAD, h + 2 * PAD).expect("edge pixmap");
    let mut paint = Paint::default();
    paint.set_color_rgba8(to(outer.r), to(outer.g), to(outer.b), to(outer.a));
    if let Some(rect) = Rect::from_xywh(PAD as f32, PAD as f32, half as f32, h as f32) {
        pixmap.fill_rect(rect, &paint, Transform::identity(), None);
    }
    let radius = h as f32 / 2.;
    let mut pb = PathBuilder::new();
    if let Some(rect) = Rect::from_xywh(PAD as f32 - left, PAD as f32, full_w as f32, h as f32) {
        // A rounded rectangle: two half circles joined by straight sides.
        let (l, t, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
        let k = 0.552_284_8 * radius;
        pb.move_to(l + radius, t);
        pb.line_to(r - radius, t);
        pb.cubic_to(r - radius + k, t, r, t + radius - k, r, t + radius);
        pb.cubic_to(r, b - radius + k, r - radius + k, b, r - radius, b);
        pb.line_to(l + radius, b);
        pb.cubic_to(l + radius - k, b, l, b - radius + k, l, b - radius);
        pb.cubic_to(l, t + radius - k, l + radius - k, t, l + radius, t);
        pb.close();
    }
    if let Some(path) = pb.finish() {
        let clear = Paint {
            anti_alias: true,
            blend_mode: BlendMode::Clear,
            ..Paint::default()
        };
        pixmap.fill_path(
            &path,
            &clear,
            resvg::tiny_skia::FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let image = crate::vector::to_image(&pixmap);
    EDGES.lock().unwrap().insert(key, image.clone());
    (image, PAD)
}

/// `InlineList::PrepareTagBg` cut in two (`paintSingleBg`): a Saved Messages
/// tag's shape `w` x `h` device pixels in `rgba` (`PaintTagShape`: filled and
/// stroked `right_radius * 2` wide with round joins, so the corners are round;
/// the arrow `arrow` deep at the right), its dot `dot` wide a hole at 0.6 of
/// the color, `dot_skip` from the right. Returns its `left` columns and the
/// rest (the middle is a plain fill). No transparent border: the halves meet.
#[allow(clippy::too_many_arguments)]
pub fn tag_shape_images(
    rgba: u32,
    (w, h): (u32, u32),
    left: u32,
    (left_radius, right_radius, arrow): (f32, f32, f32),
    (dot, dot_skip): (f32, f32),
) -> (Arc<RenderImage>, Arc<RenderImage>) {
    use resvg::tiny_skia::{
        BlendMode, FillRule, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
    };
    type Tags = HashMap<(u32, u32, u32, u32), (Arc<RenderImage>, Arc<RenderImage>)>;
    static TAGS: LazyLock<Mutex<Tags>> = LazyLock::new(Default::default);
    let key = (rgba, w, h, left);
    if let Some(images) = TAGS.lock().unwrap().get(&key) {
        return images.clone();
    }
    let (w, h) = (w.max(2), h.max(2));
    let left = left.clamp(1, w - 1);
    let mut pixmap = Pixmap::new(w, h).expect("tag pixmap");
    let color = |alpha: f32| {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color_rgba8(
            (rgba >> 24) as u8,
            (rgba >> 16) as u8,
            (rgba >> 8) as u8,
            ((rgba & 0xff) as f32 * alpha).round() as u8,
        );
        paint
    };
    let rr = right_radius;
    let radius = left_radius - rr;
    let (x, y) = (rr, rr);
    let (right, bottom) = (w as f32 - rr, h as f32 - rr);
    let mut pb = PathBuilder::new();
    pb.move_to(x + radius, y);
    pb.line_to(right - arrow, y);
    pb.line_to(right, (y + bottom) / 2.);
    pb.line_to(right - arrow, bottom);
    pb.line_to(x + radius, bottom);
    pb.quad_to(x, bottom, x, bottom - radius);
    pb.line_to(x, y + radius);
    pb.quad_to(x, y, x + radius, y);
    pb.close();
    if let Some(path) = pb.finish() {
        let paint = color(1.);
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        let stroke = Stroke {
            width: rr * 2.,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
    // The dot: the color at 0.6 in place of the shape (`CompositionMode_Source`).
    let cx = right - dot_skip - dot / 2.;
    let cy = h as f32 / 2.;
    if let Some(circle) = PathBuilder::from_circle(cx, cy, dot / 2.) {
        let mut paint = color(0.6);
        paint.blend_mode = BlendMode::Source;
        pixmap.fill_path(
            &circle,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let cut = |from: u32, to: u32| {
        let mut out = image::RgbaImage::new(to - from, h);
        for yy in 0..h {
            for xx in from..to {
                let p = pixmap.pixel(xx, yy).unwrap().demultiply();
                // GPUI expects BGRA.
                out.put_pixel(
                    xx - from,
                    yy,
                    image::Rgba([p.blue(), p.green(), p.red(), p.alpha()]),
                );
            }
        }
        Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            out
        )]))
    };
    let images = (cut(0, left), cut(left, w));
    TAGS.lock().unwrap().insert(key, images.clone());
    images
}

/// `Ui::CreateTopBgGradient`: `center` in the middle, `edge` from half the
/// height on; `w` x `h` device pixels. The last one is kept.
pub fn radial_image(w: u32, h: u32, center: gpui::Rgba, edge: gpui::Rgba) -> Arc<RenderImage> {
    type Key = (u32, u32, u32, u32);
    static LAST: Mutex<Option<(Key, Arc<RenderImage>)>> = Mutex::new(None);
    let (w, h) = (w.max(1), h.max(1));
    let key = (w, h, u32::from(center), u32::from(edge));
    let mut last = LAST.lock().unwrap();
    if let Some((_, image)) = last.as_ref().filter(|(k, _)| *k == key) {
        return image.clone();
    }
    let (cx, cy) = (w as f32 / 2., h as f32 / 2.);
    let out = image::RgbaImage::from_fn(w, h, |x, y| {
        let away = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) / cy;
        let t = away.min(1.);
        let mix = |a: f32, b: f32| ((a + (b - a) * t) * 255.).round() as u8;
        // GPUI expects BGRA.
        image::Rgba([
            mix(center.b, edge.b),
            mix(center.g, edge.g),
            mix(center.r, edge.r),
            255,
        ])
    });
    let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        out
    )]));
    *last = Some((key, image.clone()));
    image
}

/// `Ui::CreateTopBgGradient` with its middle `shift` device pixels higher: a
/// profile's header. A few are kept (the layer and the column have their own).
pub fn glow_image(
    w: u32,
    h: u32,
    shift: f32,
    center: gpui::Rgba,
    edge: gpui::Rgba,
) -> Arc<RenderImage> {
    type Key = (u32, u32, u32, u32, u32);
    static KEPT: Mutex<Vec<(Key, Arc<RenderImage>)>> = Mutex::new(Vec::new());
    let (w, h) = (w.max(1), h.max(1));
    let key = (w, h, shift.to_bits(), u32::from(center), u32::from(edge));
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, image)) = kept.iter().find(|(k, _)| *k == key) {
        return image.clone();
    }
    let (cx, cy) = (w as f32 / 2., h as f32 / 2. - shift);
    let radius = h as f32 / 2.;
    let out = image::RgbaImage::from_fn(w, h, |x, y| {
        let away = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) / radius;
        let t = away.min(1.);
        let mix = |a: f32, b: f32| ((a + (b - a) * t) * 255.).round() as u8;
        // GPUI expects BGRA.
        image::Rgba([
            mix(center.b, edge.b),
            mix(center.g, edge.g),
            mix(center.r, edge.r),
            255,
        ])
    });
    let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        out
    )]));
    if kept.len() >= 4 {
        kept.remove(0);
    }
    kept.push((key, image.clone()));
    image
}

/// A linear gradient from `start` to `end` (fractions of the size) through
/// `stops`, `w` x `h` device pixels (`QLinearGradient` fills: the Premium
/// cover and its subscribe button). The last few are kept.
pub fn gradient_image(
    w: u32,
    h: u32,
    start: (f32, f32),
    end: (f32, f32),
    stops: &[(f32, Color)],
) -> Arc<RenderImage> {
    type Key = (u32, u32, [u32; 4], Vec<(u32, u32)>);
    type Cache = Vec<(Key, Arc<RenderImage>)>;
    static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);
    let (w, h) = (w.max(1), h.max(1));
    let key: Key = (
        w,
        h,
        [
            start.0.to_bits(),
            start.1.to_bits(),
            end.0.to_bits(),
            end.1.to_bits(),
        ],
        stops
            .iter()
            .map(|(at, c)| (at.to_bits(), c.rgba()))
            .collect(),
    );
    if let Some((_, image)) = CACHE.lock().unwrap().iter().find(|(k, _)| *k == key) {
        return image.clone();
    }
    let mut out = image::RgbaImage::new(w, h);
    if let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(w, h) {
        let color = |c: Color| {
            let v = c.rgba();
            resvg::tiny_skia::Color::from_rgba8(
                (v >> 24) as u8,
                (v >> 16) as u8,
                (v >> 8) as u8,
                v as u8,
            )
        };
        let shader = resvg::tiny_skia::LinearGradient::new(
            resvg::tiny_skia::Point::from_xy(start.0 * w as f32, start.1 * h as f32),
            resvg::tiny_skia::Point::from_xy(end.0 * w as f32, end.1 * h as f32),
            stops
                .iter()
                .map(|(at, c)| resvg::tiny_skia::GradientStop::new(*at, color(*c)))
                .collect(),
            resvg::tiny_skia::SpreadMode::Pad,
            resvg::tiny_skia::Transform::identity(),
        );
        if let Some(shader) = shader {
            let paint = resvg::tiny_skia::Paint {
                shader,
                ..Default::default()
            };
            pixmap.fill_rect(
                resvg::tiny_skia::Rect::from_xywh(0., 0., w as f32, h as f32).unwrap(),
                &paint,
                resvg::tiny_skia::Transform::identity(),
                None,
            );
        }
        for (i, px) in pixmap.pixels().iter().enumerate() {
            let c = px.demultiply();
            // GPUI expects BGRA.
            out.put_pixel(
                i as u32 % w,
                i as u32 / w,
                image::Rgba([c.blue(), c.green(), c.red(), c.alpha()]),
            );
        }
    }
    let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        out
    )]));
    let mut cache = CACHE.lock().unwrap();
    if cache.len() >= 8 {
        cache.remove(0);
    }
    cache.push((key, image.clone()));
    image
}
