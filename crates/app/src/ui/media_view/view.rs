//! How the viewer is drawn: the picture, the controls over it, the caption and the small
//! pictures of an album.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, ClipboardItem, Context, Corners, CursorStyle, FontWeight, IntoElement,
    MouseButton, ParentElement, Pixels, Point, Radians, Render, RenderImage, ScrollDelta, Styled,
    Window, WindowControlArea, canvas, div, point, prelude::*, size,
};
use resvg::tiny_skia;
use tdr_data::describe::PeerKind as ChatKind;
use tdr_data::tdr_storage::{PeerKey, PeerKind};
use tdr_theme::{Color, Palette};

use super::controls::{self, Play};
use super::geometry::{Geometry, Shown};
use super::movie::Movie;
use super::{Item, Over, RING_AFTER, TITLE_HEIGHT, TOAST_MS, Turned, Viewer, items, thumbs};
use crate::bridge::Command;
use crate::icons::{self, Icon};
use crate::one_line::one_line;
use crate::popup_menu::{MenuAction, MenuColors, MenuEvent};
use crate::rich_text::{
    ArticleColors, Layout, Link, Measured, RichText, TextColors, TextEvent, TextState,
};
use crate::scale::{self, lg};
use crate::ui::{c, text_width};

/// `mediaviewControlSize`, `...IconSize`, `...IconOver`.
const NAV_WIDTH: f32 = 90.;
const BUTTON: (f32, f32) = (46., 54.);
const BUTTON_OVER: f32 = 36.;
/// `mediaviewHeaderTop`, `...TextTop`, `...TextLeft`, `...TextSkipHalf`.
const HEADER_TOP: f32 = 47.;
const TEXT_TOP: f32 = 26.;
const TEXT_LEFT: f32 = 14.;
const TEXT_SKIP: f32 = 5.;
const TITLE_BUTTON: f32 = 44.;
/// `mediaviewCaptionPadding`, `...Margin`, `...Radius`.
const CAPTION_PADDING: (f32, f32) = (11., 6.);
const CAPTION_MARGIN: f32 = 11.;
const CAPTION_RADIUS: f32 = 6.;
/// A GIF is decoded at most this big (`kMaxDisplayImageSize`), a video at the window's
/// size or this one.
const FILM_SIDE_MAX: i32 = 4096;
const MOVIE_SIDE: f32 = 1920.;
/// `radialSize`, `radialLine`.
const RING: (f32, f32) = (50., 3.);

/// Where the controls are, for the mouse.
#[derive(Default)]
pub struct Places(Vec<(Over, Bounds<Pixels>)>);

impl Places {
    /// The title's buttons are looked at first.
    pub fn over(&self, at: Point<Pixels>) -> Over {
        self.0
            .iter()
            .find(|(_, b)| b.contains(&at))
            .map_or(Over::None, |(over, _)| *over)
    }

    fn of(&self, over: Over) -> Option<Bounds<Pixels>> {
        self.0.iter().find(|(o, _)| *o == over).map(|(_, b)| *b)
    }
}

/// The shown picture's text.
#[derive(Default)]
pub struct Caption {
    measured: Option<Rc<Measured>>,
    layout: Option<(f32, Rc<Layout>)>,
    hovered: Option<u16>,
    pressed: Option<u16>,
    revealed: Option<Instant>,
    /// A long one is moved by the wheel.
    scroll: f32,
}

/// What a frame needs of the picture's texts.
struct Footer {
    header: String,
    name: String,
    date: String,
    /// Where the date stands.
    date_left: f32,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(gpui::px(x), gpui::px(y)),
        size(gpui::px(w), gpui::px(h)),
    )
}

/// `OverBackgroundColor`: over the viewer's background it looks like white at 15%.
fn over_background(bg: Color) -> Color {
    let (k1, k2) = (0.15 * 0.85 / (1. - 0.85 * 0.85), 0.15 / (1. - 0.85 * 0.85));
    let [r, g, b, _] = bg.0.to_be_bytes();
    let mix = |v: u8| (f32::from(v) * k1 + 255. * k2).round().min(255.) as u8;
    Color(u32::from_be_bytes([mix(r), mix(g), mix(b), 255]))
}

fn new_image(rgba: image::RgbaImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        rgba
    )]))
}

/// A picture's pixels (in GPUI's order).
fn pixels(image: &RenderImage) -> Option<image::RgbaImage> {
    let size = image.size(0);
    image::RgbaImage::from_raw(
        size.width.0 as u32,
        size.height.0 as u32,
        image.as_bytes(0)?.to_vec(),
    )
}

/// Paints a part of the turning ring, at its center.
fn ring_image(side: f32, progress: f32, color: Color) -> Option<Arc<RenderImage>> {
    let line = scale::device(RING.1);
    let mut pixmap = tiny_skia::Pixmap::new(side as u32, side as u32)?;
    let mut paint = tiny_skia::Paint::default();
    let [r, g, b, a] = color.0.to_be_bytes();
    paint.set_color_rgba8(r, g, b, a);
    paint.anti_alias = true;
    let turn = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
        % 2000) as f32
        / 2000.;
    let tau = std::f32::consts::TAU;
    let (center, radius) = (side / 2., side / 2. - line * 1.5);
    let mut path = tiny_skia::PathBuilder::new();
    let length = progress.clamp(0.05, 1.);
    for k in 0..=64 {
        let a = (turn - 0.25 + length * k as f32 / 64.) * tau;
        let (x, y) = (center + radius * a.cos(), center + radius * a.sin());
        if k == 0 {
            path.move_to(x, y);
        } else {
            path.line_to(x, y);
        }
    }
    let stroke = tiny_skia::Stroke {
        width: line,
        line_cap: tiny_skia::LineCap::Round,
        ..Default::default()
    };
    pixmap.stroke_path(
        &path.finish()?,
        &paint,
        &stroke,
        tiny_skia::Transform::identity(),
        None,
    );
    Some(crate::vector::to_image(&pixmap))
}

impl Viewer {
    /// The frame of what plays, or [`Viewer::still`].
    fn best(&mut self, item: &Item, cx: &gpui::App) -> Option<(Arc<RenderImage>, (u32, u32))> {
        let key = item.file()?.key();
        let film = self.film.as_ref().filter(|f| f.sent == key);
        let frame = film.and_then(|f| {
            let frame = f.play.as_ref().and_then(Play::shown);
            frame.or_else(|| f.before.clone())
        });
        match frame {
            Some(frame) => Some(frame),
            None => self.still(item, cx),
        }
    }

    /// What is known of a picture now: itself, the chat's smaller one, or its blurred
    /// inline thumbnail.
    fn still(&mut self, item: &Item, cx: &gpui::App) -> Option<(Arc<RenderImage>, (u32, u32))> {
        let key = item.file()?.key();
        if let Some(p) = self.pictures.get(&key) {
            return Some((p.image.clone(), p.size));
        }
        // A GIF's thumbnail, the chat's or the list's.
        let key = match item.film() {
            Some(doc) => doc.thumb().map(|t| doc.thumb_file(t).key()),
            None => Some(key),
        };
        let chat = (self.main.upgrade().zip(key)).and_then(|(m, k)| m.read(cx).chat_picture(&k));
        if chat.is_some() {
            return chat;
        }
        let blurred = self
            .blurred
            .entry(item.media_id())
            .or_insert_with(|| {
                let bytes = item.stripped()?;
                let jpeg = tdr_data::media::expand_inline_bytes(bytes)?;
                let small = image::load_from_memory(&jpeg).ok()?.to_rgba8();
                Some(crate::ui::media::blur_rgba(small, true))
            })
            .clone()?;
        let size = blurred.size(0);
        Some((blurred, (size.width.0 as u32, size.height.0 as u32)))
    }

    /// Plays the GIF or the video: asks for its file once, then goes on with its frames.
    fn play_film(&mut self, item: &Item, window: &Window, cx: &mut Context<Self>) {
        let (speed, paused_by_line) = (self.playing_speed(), self.slide.is_some());
        let Some(film) = self.film.as_mut().filter(|_| item.film().is_some()) else {
            return;
        };
        let doc = film.chosen.clone();
        if film.file.is_none() {
            // The chat may have it already.
            film.file = (self.main.upgrade()).and_then(|m| m.read(cx).playing_file(&film.key));
        }
        let Some(file) = film.file.clone() else {
            if !std::mem::replace(&mut film.asked, true) {
                let _ = self.commands.send(Command::StreamVideo {
                    loc: doc.file(),
                    origin: Some((item.peer, item.id)),
                    size: doc.size.max(0) as usize,
                });
            }
            self.tick_in(33, cx);
            return;
        };
        let side = doc.w.max(doc.h).clamp(2, FILM_SIDE_MAX) as u32;
        let volume = f64::from(self.volume);
        let play = film.play.get_or_insert_with(|| {
            if !item.is_video() {
                return Play::Loop(crate::video::Player::start(file, side));
            }
            let view = window.viewport_size();
            let most = f32::from(view.width.max(view.height)) * window.scale_factor();
            let side = side.min(most.max(MOVIE_SIDE) as u32);
            let length = Duration::from_secs_f64(doc.duration.max(0.));
            let mut movie = Movie::start(file, length, side, film.from);
            movie.set_volume(volume);
            movie.set_speed(speed);
            if film.paused {
                movie.pause();
            }
            Play::Movie(movie)
        });
        let (next, old) = play.advance();
        self.dropped.extend(old);
        if play.shown().is_some() {
            self.dropped.extend(film.before.take().map(|b| b.0));
        }
        if play.failed() && Some(doc.id) != item.film().map(|sent| sent.id) {
            // (`inappPlaybackFailed`: of no use, the sent file goes on.)
            self.play_sent();
            self.tick_in(16, cx);
            return;
        }
        if !paused_by_line {
            self.follow_speed(cx);
        }
        match next {
            Some(wait) if wait.as_millis() <= 16 => window.request_animation_frame(),
            Some(wait) => self.tick_in(wait.as_millis() as u64, cx),
            None => {}
        }
    }

    /// The ring over what is on its way: how much of it came, and whether it shows.
    fn loading(&mut self, item: &Item, key: &str) -> Option<f32> {
        let total = item.bytes().max(1) as f32;
        if let Some(film) = self.film.as_mut().filter(|f| f.sent == key) {
            let total = film.chosen.size.max(1) as f32;
            let waits = match &film.play {
                Some(play) => play.waits_long(&mut film.waits),
                None => !self.failed.contains(&film.key),
            };
            let loaded = film.file.as_ref().map_or(0, |f| f.loaded());
            return waits.then_some(loaded as f32 / total);
        }
        let loaded = self.progress.get(key).copied().unwrap_or(0) as f32;
        (self.wanted.contains(key)).then_some(loaded / total)
    }

    /// The picture turned and mirrored as it is looked at.
    fn turned_image(&mut self, key: &str, image: Arc<RenderImage>) -> Arc<RenderImage> {
        let (rotation, flip) = (self.rotation(), self.flip);
        if rotation == 0 && flip == (false, false) {
            return image;
        }
        let source = image.id;
        if let Some(t) = &self.turned
            && t.key == key
            && t.source == source
            && (t.rotation, t.flip) == (rotation, flip)
        {
            return t.image.clone();
        }
        let Some(rgba) = pixels(&image) else {
            return image;
        };
        let mut rgba = match rotation {
            90 => image::imageops::rotate90(&rgba),
            180 => image::imageops::rotate180(&rgba),
            270 => image::imageops::rotate270(&rgba),
            _ => rgba,
        };
        if flip.0 {
            image::imageops::flip_horizontal_in_place(&mut rgba);
        }
        if flip.1 {
            image::imageops::flip_vertical_in_place(&mut rgba);
        }
        let turned = Turned {
            key: key.to_string(),
            source,
            rotation,
            flip,
            image: new_image(rgba),
        };
        let image = turned.image.clone();
        if let Some(old) = self.turned.replace(turned) {
            self.dropped.push(old.image);
        }
        image
    }

    fn footer(&mut self, cx: &gpui::App) -> Option<Footer> {
        let item = self.current()?.clone();
        if self.from.is_none() {
            let main = self.main.upgrade();
            // `originalSender`; a user's name over their photos, none over a chat's.
            self.from = Some(match &item.message {
                Some(message) => match &message.forwarded {
                    Some(f) => (f.name.clone(), f.author.as_ref().and_then(|a| a.key)),
                    None => {
                        let name =
                            main.map(|m| m.read(cx).message_author_name(item.peer, message, cx));
                        let key: Option<PeerKey> = message.author.key;
                        (name.unwrap_or_default(), key)
                    }
                },
                None if item.peer.kind == PeerKind::User => {
                    let name = main.and_then(|m| {
                        m.read(cx)
                            .person_item(item.peer, cx)
                            .map(|i| i.name.clone())
                    });
                    (name.unwrap_or_default(), Some(item.peer))
                }
                None => Default::default(),
            });
        }
        // `updateHeader`.
        let file = item.film().map(|doc| match doc.name.as_str() {
            "" => "File".to_string(),
            name => name.to_string(),
        });
        let header = match (self.number(), file) {
            (Some((n, total)), Some(file)) => format!("{file} {n} of {total}"),
            (Some((n, total)), None) => format!("Photo {n} of {total}"),
            (None, Some(file)) => file,
            (None, None) if item.message.is_some() => "Single Photo".to_string(),
            (None, None) if item.peer.kind == PeerKind::User => "Profile Photo".to_string(),
            (None, None) => {
                let main = self.main.upgrade();
                let chat = main.and_then(|m| m.read(cx).chat_item(item.peer).cloned());
                match chat {
                    Some(c) if c.extra.community.is_some() => "Community Photo",
                    Some(c) if c.kind == ChatKind::Channel => "Channel Photo",
                    _ => "Group Photo",
                }
                .to_string()
            }
        };
        Some(Footer {
            header,
            name: self.from.as_ref().map(|f| f.0.clone()).unwrap_or_default(),
            date: match item.date {
                0 => String::new(),
                date => crate::ui::media_list::date_time(date),
            },
            date_left: 0.,
        })
    }

    /// How visible a control is (`controlOpacity`).
    fn control_opacity(&self, over: Over) -> f32 {
        let normal = if self.place.windowed { 0.9 } else { 0.6 };
        let level = self.level(over);
        level + (1. - level) * normal
    }

    /// Places the controls for this size of the window; returns the footer's elements.
    fn place_controls(
        &mut self,
        (w, h): (f32, f32),
        footer: Option<&mut Footer>,
        window: &Window,
    ) -> [f32; 3] {
        let menu = self.speed_menu_place();
        let bar = (self.bar.as_ref()).map(|bar| menu.into_iter().chain(bar.list()));
        if self.full_video {
            let mut places: Vec<_> = bar.into_iter().flatten().collect();
            places.push((Over::Video, rect(0., 0., w, h)));
            self.places = Places(places);
            return [0.; 3];
        }
        let mut places = Vec::new();
        let title = lg(TITLE_BUTTON);
        for (i, over) in [Over::Close, Over::Resize, Over::Minimize]
            .into_iter()
            .enumerate()
        {
            let x = w - title * (i + 1) as f32;
            places.push((over, rect(x, 0., title, lg(TITLE_HEIGHT))));
        }
        places.extend(bar.into_iter().flatten());
        let (bw, bh) = (lg(BUTTON.0), lg(BUTTON.1));
        let mut buttons = vec![Over::More, Over::Rotate];
        if self.can_save() {
            buttons.push(Over::Save);
        }
        for (i, over) in buttons.into_iter().enumerate() {
            places.push((over, rect(w - bw * (i + 1) as f32, h - bh, bw, bh)));
        }
        let mut widths = [0.; 3];
        if let Some(f) = footer {
            let most = (w / 3.).floor();
            let left = lg(TEXT_LEFT);
            let line = f32::from(scale::font(13.).line_height());
            let header = text_width(window, &f.header, 13., FontWeight::SEMIBOLD).min(most);
            let name = text_width(window, &f.name, 13., FontWeight::NORMAL).min(most);
            let date = text_width(window, &f.date, 13., FontWeight::NORMAL);
            widths = [header, name, date];
            if self.has_overview() {
                places.push((Over::Header, rect(left, h - lg(HEADER_TOP), header, line)));
            }
            let top = h - lg(TEXT_TOP);
            let mut x = left;
            if name > 0. {
                if self.from.as_ref().is_some_and(|f| f.1.is_some()) {
                    places.push((Over::Name, rect(x, top, name, line)));
                }
                x += name
                    + 2. * lg(TEXT_SKIP)
                    + text_width(window, "\u{2022}", 13., FontWeight::NORMAL);
            }
            f.date_left = x;
            if self.current().is_some_and(|i| i.id > 0) {
                places.push((Over::Date, rect(x, top, date, line)));
            }
        }
        let nav = lg(NAV_WIDTH);
        let (top, height) = (lg(HEADER_TOP), (h - 2. * lg(HEADER_TOP)).max(0.));
        places.push((Over::Left, rect(0., top, nav, height)));
        places.push((Over::Right, rect(w - nav, top, nav, height)));
        if self.movie().is_some()
            && let Some(g) = &self.geometry
        {
            let (x, y, cw, ch) = g.rect();
            places.push((Over::Video, rect(x, y, cw, ch)));
        }
        self.places = Places(places);
        widths
    }

    fn title_buttons(&self, p: &Palette, window: &Window) -> Vec<AnyElement> {
        let fullscreen = !self.place.windowed;
        let over_bg = over_background(p.mediaview_bg);
        let list = [
            (
                Over::Minimize,
                Icon::ViewerMinimize,
                Icon::ViewerMinimizeShadow,
            ),
            if fullscreen {
                (Over::Resize, Icon::ViewerRestore, Icon::ViewerRestoreShadow)
            } else {
                (
                    Over::Resize,
                    Icon::ViewerMaximize,
                    Icon::ViewerMaximizeShadow,
                )
            },
            (Over::Close, Icon::ViewerClose, Icon::ViewerCloseShadow),
        ];
        list.into_iter()
            .filter_map(|(over, icon, shadow)| {
                let b = self.places.of(over)?;
                let level = self.level(over);
                let mut bg: gpui::Hsla = c(over_bg).into();
                bg.a = 0.2775 * level;
                let button = div()
                    .absolute()
                    .left(b.origin.x)
                    .top(b.origin.y)
                    .w(b.size.width)
                    .h(b.size.height)
                    .bg(bg)
                    .child(div().absolute().top_0().left_0().child(icons::icon(
                        shadow,
                        p.window_shadow_fg,
                        window,
                    )))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .opacity(self.control_opacity(over))
                            .child(icons::icon(icon, p.mediaview_control_fg, window)),
                    );
                Some(button.into_any_element())
            })
            .collect()
    }

    /// An icon in the middle of its place, with a circle under it while the mouse is
    /// there (`paintControls`).
    fn control(
        &self,
        over: Over,
        icon: Icon,
        shadow: Option<Icon>,
        p: &Palette,
        window: &Window,
    ) -> Option<AnyElement> {
        let b = self.places.of(over)?;
        let circle = lg(BUTTON_OVER);
        let level = self.level(over);
        let mut bg: gpui::Hsla = c(over_background(p.mediaview_bg)).into();
        bg.a = 0.2775 * level;
        let middle = || {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
        };
        let element = div()
            .absolute()
            .left(b.origin.x)
            .top(b.origin.y)
            .w(b.size.width)
            .h(b.size.height)
            .child(middle().child(div().size(gpui::px(circle)).rounded_full().bg(bg)))
            .children(shadow.map(|s| middle().child(icons::icon(s, p.window_shadow_fg, window))))
            .child(
                middle()
                    .opacity(self.control_opacity(over))
                    .child(icons::icon(icon, p.mediaview_control_fg, window)),
            );
        Some(element.into_any_element())
    }

    fn footer_elements(
        &self,
        footer: &Footer,
        [header, name, date]: [f32; 3],
        h: f32,
        p: &Palette,
    ) -> Vec<AnyElement> {
        let fg = p.mediaview_control_fg;
        let line = |text: &str, x: f32, top: f32, width: f32, over: Over, active: bool| {
            let level = if active { self.level(over) } else { 0. };
            let opacity = if active {
                self.control_opacity(over)
            } else {
                self.control_opacity(Over::None)
            };
            div()
                .absolute()
                .left(gpui::px(x))
                .top(gpui::px(top))
                // (A little more: rounding must not cut it.)
                .w(gpui::px(width + 1.))
                .h(scale::font(13.).line_height())
                .text_color(c(fg))
                .child(
                    div()
                        .size_full()
                        .opacity(opacity)
                        .when(over == Over::Header, |d| {
                            d.font_weight(FontWeight::SEMIBOLD)
                        })
                        .child(one_line(text.to_string()).middle()),
                )
                .when(level > 0., |d| {
                    d.child(
                        div()
                            .absolute()
                            .left_0()
                            .top(scale::px(15.))
                            .w(gpui::px(width))
                            .h(scale::px(1.))
                            .opacity(level)
                            .bg(c(fg)),
                    )
                })
                .into_any_element()
        };
        let left = lg(TEXT_LEFT);
        let top = h - lg(TEXT_TOP);
        let mut out = vec![line(
            &footer.header,
            left,
            h - lg(HEADER_TOP),
            header,
            Over::Header,
            self.has_overview(),
        )];
        if name > 0. {
            let known = self.places.of(Over::Name).is_some();
            out.push(line(&footer.name, left, top, name, Over::Name, known));
        }
        if !footer.date.is_empty() {
            let at = footer.date_left;
            if name > 0. {
                let x = left + name + lg(TEXT_SKIP);
                let width = at - lg(TEXT_SKIP) - x;
                out.push(line("\u{2022}", x, top, width, Over::None, false));
            }
            let known = self.places.of(Over::Date).is_some();
            out.push(line(&footer.date, at, top, date, Over::Date, known));
        }
        out
    }

    /// The caption over the picture's lower part (`refreshCaptionGeometry`).
    fn caption_element(
        &mut self,
        (w, h): (f32, f32),
        available: f32,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let item = self.current()?.clone();
        let message = item.message.clone().filter(|m| !m.text.is_empty())?;
        let (px, py) = (lg(CAPTION_PADDING.0), lg(CAPTION_PADDING.1));
        let most = (available - 2. * px).max(1.);
        let measured = self.caption.measured.get_or_insert_with(|| {
            let rich = crate::rich_text::prepare(&message.text, &message.entities);
            Rc::new(Measured::new(Rc::new(rich), window))
        });
        let width = measured.natural_width(0.).ceil().min(most);
        let layout = match &self.caption.layout {
            Some((at, layout)) if *at == width => layout.clone(),
            _ => {
                let layout = Rc::new(measured.layout(width, (0., 0.)));
                self.caption.layout = Some((width, layout.clone()));
                layout
            }
        };
        // Whole lines, up to a quarter of the window.
        let line = f32::from(scale::font(13.).line_height());
        let lines = ((h / 4. / line).floor() * line).max(line);
        let shown = layout.height.min(lines);
        let hidden = layout.height - shown;
        self.caption.scroll = self.caption.scroll.clamp(0., hidden.max(0.));
        let bottom = if let Some(bar) = &self.bar {
            bar.top() - lg(CAPTION_MARGIN)
        } else if self.thumbs.is_empty() {
            h - lg(CAPTION_MARGIN)
        } else {
            h - lg(thumbs::HEIGHT) - 2. * lg(thumbs::PADDING)
        };
        let text_w = layout.real_width.ceil().min(width).max(1.);
        let (box_w, box_h) = (text_w + 2. * px, shown + 2. * py);
        let (x, y) = (((w - box_w) / 2.).round(), bottom - box_h);
        let fg = p.mediaview_caption_fg;
        let link = p.mediaview_text_link_fg;
        let select = p.msg_out_bg_selected;
        let colors = TextColors {
            fg,
            link,
            mono: fg,
            select_bg: select,
            select_fg: fg,
            select_link: link,
            select_mono: fg,
            spoiler: fg,
            select_spoiler: fg,
            quote: fg,
            dark: true,
            syntax: [fg; 8],
            article: ArticleColors::of(false, p),
            copy_hint: false,
            full_width_selection: false,
        };
        let state = TextState {
            hovered_link: self.caption.hovered,
            pressed_link: self.caption.pressed,
            revealed: self.caption.revealed,
            ..Default::default()
        };
        let view = cx.entity().downgrade();
        let text = RichText::new(
            "viewer-caption",
            layout,
            colors,
            state,
            false,
            move |event, window, cx| {
                let _ = view.update(cx, |this, cx| this.caption_event(event, window, cx));
            },
        );
        let element = div()
            .id("viewer-caption-box")
            .absolute()
            .left(gpui::px(x))
            .top(gpui::px(y))
            .w(gpui::px(box_w))
            .h(gpui::px(box_h))
            .px(gpui::px(px))
            .py(gpui::px(py))
            .rounded(scale::px(CAPTION_RADIUS))
            .bg(c(p.mediaview_caption_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(hidden > 0., |d| {
                d.on_scroll_wheel(cx.listener(move |this, e: &gpui::ScrollWheelEvent, _, cx| {
                    let dy = match e.delta {
                        ScrollDelta::Lines(l) => l.y * line,
                        ScrollDelta::Pixels(p) => p.y.into(),
                    };
                    this.caption.scroll = (this.caption.scroll - dy).clamp(0., hidden);
                    this.activate_controls(cx);
                    cx.stop_propagation();
                    cx.notify();
                }))
            })
            .child(
                div()
                    .w(gpui::px(text_w))
                    .h(gpui::px(shown))
                    .overflow_hidden()
                    .child(
                        div()
                            .mt(gpui::px(-self.caption.scroll))
                            .w(gpui::px(text_w))
                            .child(text),
                    ),
            );
        Some(element.into_any_element())
    }

    fn caption_event(&mut self, event: TextEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            TextEvent::Down { hit, .. } => self.caption.pressed = hit.link,
            TextEvent::Move { hit, inside, .. } => {
                let over = if inside { hit.link } else { None };
                if self.caption.hovered == over {
                    return;
                }
                self.caption.hovered = over;
            }
            TextEvent::Up { hit, inside } => {
                let pressed = self.caption.pressed.take();
                if !inside {
                    return;
                }
                if hit.spoiler && self.caption.revealed.is_none() {
                    self.caption.revealed = Some(Instant::now());
                } else if pressed.is_some() && pressed == hit.link {
                    let link = (self.caption.layout.as_ref())
                        .zip(pressed)
                        .and_then(|((_, l), id)| l.rich().link(id).cloned());
                    if let Some(link) = link {
                        self.caption_link(link, hit, window, cx);
                    }
                }
            }
            TextEvent::DownOutside | TextEvent::Context { .. } => return,
        }
        cx.notify();
    }

    fn caption_link(
        &mut self,
        link: Link,
        hit: crate::rich_text::Hit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Link::Code(code) = link {
            cx.write_to_clipboard(ClipboardItem::new_string(code));
            return;
        }
        let Some(item) = self.current() else { return };
        let key = (item.peer, item.id);
        let Some((_, layout)) = self.caption.layout.clone() else {
            return;
        };
        let close = !self.place.windowed;
        self.leave(close, window, cx, move |main, window, cx| {
            main.activate_link(key, link, &hit, &layout, window, cx);
            cx.notify();
        });
    }

    /// The album's pictures (`GroupThumbs`).
    fn thumb_elements(&mut self, (w, h): (f32, f32), cx: &mut Context<Self>) -> Vec<AnyElement> {
        let height = lg(thumbs::HEIGHT);
        let top = h - lg(thumbs::PADDING) - height;
        let placed: Vec<_> = (self.thumbs.placed())
            .map(|t| (*t.key, t.left, t.width, t.full, t.opacity, t.dying))
            .collect();
        placed
            .into_iter()
            .map(|(key, left, width, full, opacity, dying)| {
                let x = (w / 2.).floor() + left;
                let image = self.small(key, full, cx);
                let paint = canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let Some(image) = image else { return };
                        let own = image.size(0);
                        // Cut at the sides.
                        let part = (width / full.max(1.)).min(1.);
                        let cut = ((own.width.0 as f32 * part).round() as i32).max(1);
                        let source = Bounds::new(
                            point(
                                gpui::DevicePixels((own.width.0 - cut) / 2),
                                gpui::DevicePixels(0),
                            ),
                            size(gpui::DevicePixels(cut), own.height),
                        );
                        let _ = window.paint_image_cropped(
                            bounds,
                            Corners::default(),
                            image,
                            0,
                            source,
                        );
                    },
                )
                .size_full();
                div()
                    .absolute()
                    .left(gpui::px(x))
                    .top(gpui::px(top))
                    .w(gpui::px(width))
                    .h(gpui::px(height))
                    .opacity(opacity)
                    .when(!dying, |d| {
                        d.cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if this.pressed.is_some() {
                                        return;
                                    }
                                    cx.stop_propagation();
                                    let at = this.items.iter().position(|i| i.key() == key);
                                    if let Some(at) = at
                                        && at != this.index
                                    {
                                        this.show(at);
                                    }
                                    this.activate_controls(cx);
                                    cx.notify();
                                }),
                            )
                    })
                    .child(paint)
                    .into_any_element()
            })
            .collect()
    }

    /// A picture at the row's height, made once of the best one known.
    fn small(&mut self, key: (i32, usize), full: f32, cx: &gpui::App) -> Option<Arc<RenderImage>> {
        let item = self.items.iter().find(|i| i.key() == key).cloned();
        let Some(item) = item else {
            return self.small.get(&key).map(|s| s.1.clone());
        };
        let (image, _) = self.still(&item, cx)?;
        if let Some((source, small)) = self.small.get(&key)
            && *source == image.id
        {
            return Some(small.clone());
        }
        let scale = scale::get();
        let (w, h) = (
            (full * scale).round().max(1.),
            (lg(thumbs::HEIGHT) * scale).round().max(1.),
        );
        let rgba = pixels(&image)?;
        // Fills its place, cut from the middle.
        let (iw, ih) = (rgba.width() as f32, rgba.height() as f32);
        let by = (iw / w).min(ih / h);
        let (cw, ch) = ((w * by).max(1.), (h * by).max(1.));
        let part = image::imageops::crop_imm(
            &rgba,
            ((iw - cw) / 2.) as u32,
            ((ih - ch) / 2.) as u32,
            cw as u32,
            ch as u32,
        )
        .to_image();
        let small = new_image(image::imageops::resize(
            &part,
            w as u32,
            h as u32,
            image::imageops::FilterType::Triangle,
        ));
        if let Some((_, old)) = self.small.insert(key, (image.id, small.clone())) {
            self.dropped.push(old);
        }
        Some(small)
    }

    /// Which pictures stand in the row now.
    fn update_thumbs(&mut self, available: f32) {
        let range = items::together(&self.items, self.index);
        if range.len() < 2 {
            self.thumbs.clear();
        } else {
            let limit = thumbs::limit(available, lg);
            let from = range.start.max(self.index.saturating_sub(limit));
            let till = range.end.min(self.index + limit + 1);
            let list: Vec<_> = (self.items[from..till].iter())
                .map(|i| (i.key(), i.size()))
                .collect();
            self.thumbs.show(&list, self.index - from, lg);
        }
        let dropped = &mut self.dropped;
        let keep: HashMap<(i32, usize), ()> = self.thumbs.placed().map(|t| (*t.key, ())).collect();
        self.small.retain(|key, (_, image)| {
            let kept = keep.contains_key(key);
            if !kept {
                dropped.push(image.clone());
            }
            kept
        });
    }

    /// "Image was saved to your Downloads folder".
    fn toast_element(
        &mut self,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (since, path) = self.saved.as_ref().map(|s| (s.since, s.path.clone()))?;
        let ms = since.elapsed().as_secs_f32() * 1000.;
        let (show, stay, hide) = TOAST_MS;
        let opacity = if ms < show {
            ms / show
        } else if ms < show + stay {
            1.
        } else {
            1. - (ms - show - stay) / hide
        };
        if opacity <= 0. && ms > show {
            self.saved = None;
            return None;
        }
        if ms < show || ms >= show + stay {
            window.request_animation_frame();
        } else {
            self.tick_in((show + stay - ms) as u64 + 5, cx);
        }
        let text = scale::font(16.);
        let element = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .opacity(opacity)
            .child(
                div()
                    .relative()
                    .flex()
                    .pl(scale::px(55.))
                    .pr(scale::px(29.))
                    .pt(scale::px(19.))
                    .pb(scale::px(20.))
                    .rounded(scale::px(6.))
                    .bg(c(p.mediaview_save_msg_bg))
                    .text_color(c(p.mediaview_save_msg_fg))
                    .text_size(text.size)
                    .line_height(text.line_height())
                    .whitespace_nowrap()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .absolute()
                            .left(scale::px(23.))
                            .top(scale::px(21.))
                            .child(icons::icon(
                                Icon::ViewerSaved,
                                p.mediaview_save_msg_fg,
                                window,
                            )),
                    )
                    .child("Image was saved to your\u{a0}")
                    .child(
                        div()
                            .id("viewer-saved-folder")
                            .text_color(c(p.mediaview_text_link_fg))
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .on_click(move |_, _, cx| cx.reveal_path(&path))
                            .child("Downloads"),
                    )
                    .child("\u{a0}folder"),
            );
        Some(element.into_any_element())
    }

    /// Asks for a frame later: for what stands still meanwhile.
    pub(super) fn tick_in(&mut self, ms: u64, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(ms))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.ticking = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn menu_element(
        &mut self,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.menu.as_ref().is_some_and(|m| m.gone()) {
            self.menu = None;
            self.activate_controls(cx);
        }
        let menu = self.menu.as_ref()?;
        if menu.animating() {
            window.request_animation_frame();
        }
        // `mediaviewPopupMenu`.
        let colors = MenuColors {
            bg: p.group_call_menu_bg,
            bg_over: p.group_call_menu_bg_over,
            ripple: p.group_call_menu_bg_ripple,
            fg: p.group_call_members_fg,
            fg_over: p.group_call_members_fg,
            sub: p.group_call_member_not_joined_status,
            sub_over: p.group_call_member_not_joined_status,
            disabled: p.group_call_member_not_joined_status,
            icon: p.mediaview_menu_fg,
            separator: p.group_call_menu_bg_over,
            attention: p.attention_button_fg,
            attention_over: p.attention_button_fg_over,
            check: p.media_player_active_fg,
        };
        let area = Bounds::new(Point::default(), window.viewport_size());
        let view = cx.entity().downgrade();
        Some(crate::popup_menu::render(
            menu,
            &colors,
            area,
            window,
            None,
            move |event, window, cx| {
                let _ = view.update(cx, |this, cx| this.menu_event(event, window, cx));
            },
        ))
    }

    fn menu_event(&mut self, event: MenuEvent, window: &mut Window, cx: &mut Context<Self>) {
        let area = Bounds::new(Point::default(), window.viewport_size());
        let action = (self.menu.as_mut()).and_then(|m| m.handle(event, area, window));
        if let Some(MenuAction::MediaView(act)) = action {
            self.act(act, window, cx);
        }
        cx.notify();
    }

    /// The picture itself with its shadows, and the ring while it loads.
    fn picture_elements(
        &mut self,
        shown: Shown,
        controls: f32,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(item) = self.current().cloned() else {
            return Vec::new();
        };
        let Some(key) = item.file().map(|f| f.key()) else {
            return Vec::new();
        };
        self.play_film(&item, window, cx);
        let mut out = Vec::new();
        let rotation = self.rotation();
        let (x, y, w, h) = shown.rect;
        // As it lies after its turn.
        let lying = if rotation % 180 == 0 {
            (x, y, w, h)
        } else {
            (x + (w - h) / 2., y + (h - w) / 2., h, w)
        };
        let extra = (shown.angle - rotation as f32 + 180.).rem_euclid(360.) - 180.;
        if let Some((image, _)) = self.best(&item, cx) {
            // (A frame is turned as it is painted: each one anew costs too much.)
            let live = cfg!(windows) && item.film().is_some();
            let (image, lies, extra) = if live {
                (image, (x, y, w, h), shown.angle)
            } else {
                (self.turned_image(&key, image), lying, extra)
            };
            let bounds = rect(lies.0, lies.1, lies.2, lies.3);
            let paint = canvas(
                |_, _, _| {},
                move |area, _, window, _| {
                    // (In a layer: a turned one is larger than its rectangle.)
                    window.paint_layer(area, |window| {
                        let _ = if extra.abs() > 0.01 {
                            window.paint_image_turned(bounds, image, Radians(extra.to_radians()))
                        } else {
                            window.paint_image(bounds, Corners::default(), image, 0, false)
                        };
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full();
            out.push(paint.into_any_element());
        }
        // `paintTransformedVideoFrame`... `_topShadowCache`, `_bottomShadowTexture`:
        // only over the picture.
        if extra.abs() <= 0.01 && controls > 0. {
            let view = window.viewport_size();
            let (vw, vh) = (f32::from(view.width), f32::from(view.height));
            let scale = window.scale_factor();
            let color = p.window_shadow_fg;
            let content = rect(lying.0, lying.1, lying.2, lying.3);
            let corner = icons::tinted_image(Icon::ViewerShadowTop, color, scale);
            let bottom = icons::tinted_image(Icon::ViewerShadowBottom, color, scale);
            let paint = canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let mask = gpui::ContentMask { bounds: content };
                    window.with_content_mask(Some(mask), |window| {
                        if let Some((image, w, h, pad)) = corner {
                            let b = rect(vw - w - pad, -pad, w + 2. * pad, h + 2. * pad);
                            let _ = window.paint_image(b, Corners::default(), image, 0, false);
                        }
                        if let Some((image, w, h, pad)) = bottom {
                            // One column, stretched.
                            let own = (pad * scale).round() as i32;
                            let source = Bounds::new(
                                point(gpui::DevicePixels(own), gpui::DevicePixels(own)),
                                size(
                                    gpui::DevicePixels((w * scale).round().max(1.) as i32),
                                    gpui::DevicePixels((h * scale).round() as i32),
                                ),
                            );
                            let b = rect(0., vh - h, vw, h);
                            let _ =
                                window.paint_image_cropped(b, Corners::default(), image, 0, source);
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full();
            out.push(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .opacity(controls)
                    .child(paint)
                    .into_any_element(),
            );
        }
        let loading = self.loading(&item, &key);
        if loading.is_some() {
            self.tick_in(33, cx);
        }
        if let Some(old) = self.ring.take() {
            self.dropped.push(old);
        }
        if let Some(loaded) = loading.filter(|_| self.since.elapsed() > RING_AFTER) {
            let side = lg(RING.0);
            let ring = ring_image((side * window.scale_factor()).round(), loaded, p.radial_fg);
            self.ring = ring.clone();
            out.push(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(gpui::px(side))
                            .rounded_full()
                            .bg(c(p.radial_bg))
                            .children(ring.map(|image| {
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        let _ = window.paint_image(
                                            bounds,
                                            Corners::default(),
                                            image,
                                            0,
                                            false,
                                        );
                                    },
                                )
                                .size_full()
                            })),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    fn animating(&self) -> bool {
        self.controls.animating()
            || self.speed_turn.animating()
            || self.levels.values().any(|l| l.animating())
            || self.moving.as_ref().is_some_and(|m| m.1.animating())
            || self.thumbs.animating()
            || (self.caption.revealed).is_some_and(|t| t.elapsed() < Duration::from_millis(250))
    }

    fn cursor(&self) -> CursorStyle {
        let dragging = self
            .pressed
            .as_ref()
            .is_some_and(|p| p.dragging == Some(true));
        if !self.controls_shown && self.menu.is_none() && !self.speed_menu_open() {
            CursorStyle::None
        } else if dragging && self.geometry.is_some_and(|g| g.draggable()) {
            CursorStyle::ClosedHand
        } else if !matches!(self.over, Over::None | Over::Bar) {
            CursorStyle::PointingHand
        } else {
            CursorStyle::Arrow
        }
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for image in std::mem::take(&mut self.dropped) {
            let _ = window.drop_image(image);
        }
        let root = div().size_full().font_family("Open Sans");
        if self.main.upgrade().is_none() {
            window.remove_window();
            return root.into_any_element();
        }
        let dark = (self.main.upgrade()).is_some_and(|m| m.read(cx).is_dark());
        let p = tdr_theme::palette(dark);
        let view = window.viewport_size();
        let (w, h) = (f32::from(view.width), f32::from(view.height));
        let Some(item) = self.current().cloned() else {
            return root.bg(c(p.mediaview_bg)).into_any_element();
        };
        // Where the picture stands.
        let row = items::together(&self.items, self.index).len() > 1;
        let under = if row && !self.full_video {
            lg(thumbs::HEIGHT) + 2. * lg(thumbs::PADDING)
        } else {
            0.
        };
        let reserve = if self.has_bar() {
            under + controls::taken()
        } else {
            0.
        };
        let own = item.size();
        let own = (lg(own.0), lg(own.1));
        let own = if self.rotation() % 180 == 0 {
            own
        } else {
            (own.1, own.0)
        };
        match &mut self.geometry {
            Some(g) => {
                let reserve = if self.full_video { 0. } else { reserve };
                if g.resized((w, h), reserve) {
                    self.moving = None;
                    self.thumbs_stale = true;
                }
            }
            None if self.full_video => self.geometry = Some(Geometry::whole((w, h), own)),
            None => self.geometry = Some(Geometry::new((w, h), own, reserve)),
        }
        self.place_bar(w, h - under, window);
        let mut footer = self.footer(cx);
        let widths = self.place_controls((w, h), footer.as_mut(), window);
        let margin = lg(CAPTION_MARGIN);
        let date_right = footer.as_ref().map_or(0., |f| f.date_left + widths[2]);
        let edge = date_right.max(lg(TEXT_LEFT) + widths[0]) + margin;
        let available = (w - 2. * edge).max(lg(160. + 22.));
        if std::mem::take(&mut self.thumbs_stale) {
            self.update_thumbs(available);
        }
        self.thumbs.trim();
        let controls = self.controls.value();
        let pictures = match self.shown() {
            Some(shown) => {
                let around = if self.full_video { 0. } else { controls };
                self.picture_elements(shown, around, p, window, cx)
            }
            None => Vec::new(),
        };
        let mut over = Vec::new();
        if controls > 0. && !self.full_video {
            if self.can_step(-1) {
                over.extend(self.control(
                    Over::Left,
                    Icon::ViewerPrev,
                    Some(Icon::ViewerPrevShadow),
                    p,
                    window,
                ));
            }
            if self.can_step(1) {
                over.extend(self.control(
                    Over::Right,
                    Icon::ViewerNext,
                    Some(Icon::ViewerNextShadow),
                    p,
                    window,
                ));
            }
            over.extend(self.control(Over::More, Icon::MenuDots, None, p, window));
            over.extend(self.control(Over::Rotate, Icon::ViewerRotate, None, p, window));
            over.extend(self.control(Over::Save, Icon::ViewerSave, None, p, window));
            if let Some(footer) = &footer {
                over.extend(self.footer_elements(footer, widths, h, p));
            }
            let caption_width = available - 2. * margin;
            over.extend(self.caption_element((w, h), caption_width, p, window, cx));
            over.extend(self.thumb_elements((w, h), cx));
            over.extend(self.title_buttons(p, window));
        }
        // (It hides with the others over a full screen video only.)
        let bar = self.bar_element(p, window);
        let bar_opacity = if self.full_video { controls } else { 1. };
        let speed_menu = self.speed_menu_element(p, window, cx);
        let boost = self.boost_element(w, p, window);
        let toast = self.toast_element(p, window, cx);
        let menu = self.menu_element(p, window, cx);
        if self.animating() {
            window.request_animation_frame();
        }
        let text = scale::font(13.);
        root.id("media-viewer")
            .relative()
            .overflow_hidden()
            .text_size(text.size)
            .line_height(text.line_height())
            .bg(c(if self.full_video {
                p.mediaview_video_bg
            } else {
                p.mediaview_bg
            }))
            .cursor(self.cursor())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e, window, cx| this.key_pressed(e, window, cx)))
            .on_key_up(cx.listener(|this, e, _, cx| this.key_released(e, cx)))
            .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, _, cx| {
                this.mouse_moved(e.position, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                    this.mouse_pressed(e.position, e.click_count, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseUpEvent, window, cx| {
                    this.mouse_released(e.position, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, _, _, cx| {
                    this.zoom(Geometry::zoom_reset);
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, e: &gpui::MouseUpEvent, window, cx| {
                    if f32::from(e.position.y) > lg(TITLE_HEIGHT) && this.menu.is_none() {
                        this.open_menu(Some(e.position), window, cx);
                    }
                }),
            )
            .on_scroll_wheel(cx.listener(|this, e: &gpui::ScrollWheelEvent, _, cx| {
                let lines = match e.delta {
                    ScrollDelta::Lines(l) => l.y,
                    ScrollDelta::Pixels(p) => f32::from(p.y) / 40.,
                };
                this.wheel(e.position, lines, e.modifiers.control, cx);
            }))
            .children(pictures)
            .when(self.place.windowed, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(gpui::px(w - 3. * lg(TITLE_BUTTON)))
                        .h(scale::px(TITLE_HEIGHT))
                        .window_control_area(WindowControlArea::Drag),
                )
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .opacity(controls)
                    .children(over),
            )
            .children(bar.filter(|_| bar_opacity > 0.).map(|bar| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .opacity(bar_opacity)
                    .child(bar)
            }))
            .children(speed_menu)
            .children(boost)
            .children(toast)
            .children(menu)
            .into_any_element()
    }
}
