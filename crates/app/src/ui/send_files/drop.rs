//! Files dragged over the window: the areas that take them over the chat and over the
//! "Send files" box (`DragArea`, `SetupDragArea`), and pasted ones.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{DragMoveEvent, ExternalPaths, FileDropEvent};

use super::*;
use crate::anim::{self, Simple};
use crate::clipboard::Pasted;
use crate::text_input::PasteFiles;

/// dragFont, dragSubfont, dragPadding, dragHeight, dragIconSkip and its icons' size.
const DRAG_FONT: f32 = 27.;
const DRAG_SUBFONT: f32 = 19.;
const DRAG_PADDING: (f32, f32) = (20., 10.);
const DRAG_HEIGHT: f32 = 72.;
const DRAG_ICON: f32 = 64. + 4.;
/// boxDuration.
const DURATION: f32 = 200.;
/// `Images::kReadBytesLimit`.
const SMALL_IMAGE: u64 = tdr_attach::photo::READ_BYTES_LIMIT;

/// `MimeDataState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dragged {
    Photos,
    Media,
    Files,
    Folder,
}

/// An area taking files.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    title: &'static str,
    about: &'static str,
    icon: Icon,
    /// Pictures go as photos or not (`overrideSendImagesAsPhotos`).
    photos: Option<bool>,
}

#[derive(Default)]
pub(super) struct DropUi {
    paths: Vec<PathBuf>,
    /// The areas and how much each one is lit (`_a_in`).
    areas: Vec<(Area, Simple)>,
    /// Over the box, not over the chat.
    in_box: bool,
    /// The size of what they lie over.
    size: (f32, f32),
    photos_first: bool,
    shown: Option<Simple>,
}

fn extension(path: &Path) -> String {
    path.extension()
        .map_or_else(String::new, |e| e.to_string_lossy().to_lowercase())
}

/// Pictures we read (animated ones are no photos).
fn is_photo(extension: &str) -> bool {
    matches!(extension, "jpg" | "jpeg" | "jfif" | "png" | "webp" | "bmp")
}

/// `DetectNameType`: images and videos.
fn is_media(extension: &str) -> bool {
    const ALL: &str = " afdesign ai avif bmp dng gif heic icns ico jfif jpeg jpg jpg-large jxl \
        nef png png-large psd qoi raw sketch svg tga tif tiff webp \
        3g2 3gp 3gpp aep avi flv h264 m4s m4v mkv mov mp4 mpeg mpg ogv srt tgs tgv vob webm wmv ";
    !extension.is_empty() && ALL.contains(&format!(" {extension} "))
}

/// `ComputeMimeDataState`.
fn dragged(paths: &[PathBuf]) -> Option<Dragged> {
    if paths.is_empty() {
        return None;
    }
    let (mut photos, mut media) = (true, true);
    for path in paths {
        let info = std::fs::metadata(path).ok()?;
        if info.is_dir() {
            return (paths.len() == 1).then_some(Dragged::Folder);
        }
        if info.len() > file_size_limit(true) {
            return None;
        }
        let extension = extension(path);
        photos &= info.len() <= SMALL_IMAGE && is_photo(&extension);
        media &= is_media(&extension);
    }
    Some(if photos {
        Dragged::Photos
    } else if media {
        Dragged::Media
    } else {
        Dragged::Files
    })
}

/// `SetupDragArea`: the areas over the chat, or the only one over the box that sends
/// pictures as photos or not.
fn areas(what: Dragged, in_box: Option<bool>) -> Vec<Area> {
    let area = |title, about, icon, photos| Area {
        title,
        about,
        icon,
        photos,
    };
    let (files, media) = (Icon::DragFiles, Icon::DragMedia);
    let quick = "to send them in a quick way";
    let documents = "to send them as documents";
    match (what, in_box) {
        (Dragged::Folder, _) => {
            let about = "to send all its files";
            vec![area("Drop folder here", about, files, Some(false))]
        }
        (Dragged::Files, _) => vec![area("Drop files here", documents, files, None)],
        (Dragged::Photos, Some(true)) => vec![area("Drop images here", quick, media, None)],
        (Dragged::Media, Some(true)) => vec![area("Drop photos and videos", quick, media, None)],
        (_, Some(false)) => vec![area("Drop files here", documents, files, None)],
        (Dragged::Photos, None) => {
            let about = "to send them without compression";
            vec![
                area("Drop images here", about, files, Some(false)),
                area("Drop photos here", quick, media, Some(true)),
            ]
        }
        (Dragged::Media, None) => {
            let about = "to send them as media files";
            vec![
                area("Drop files here", documents, files, Some(false)),
                area("Drop photos and videos", about, media, Some(true)),
            ]
        }
    }
}

/// The areas' heights under each other: the one not used last time is a third of the
/// place where its icon still fits. `line`: the height of the small text.
fn heights(full: f32, count: usize, photos_first: bool, line: f32) -> Vec<f32> {
    if count < 2 {
        return vec![full; count];
    }
    let minimal = lg(DRAG_HEIGHT) + 2. * lg(DRAG_PADDING.1).max(line + lg(10.));
    let third = (full / 3.).floor();
    let first = if third < minimal + lg(DRAG_ICON) {
        (full / 2.).floor()
    } else if photos_first {
        third
    } else {
        full - third
    };
    vec![first, full - first]
}

/// `FolderFilesForSending`: a folder's files, then those of its folders, by name.
fn folder_files(folder: &Path) -> Vec<PathBuf> {
    let list = |folder: &Path| {
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(entry.path()),
                Ok(kind) if kind.is_file() => files.push(entry.path()),
                _ => {}
            }
        }
        let name = |p: &PathBuf| p.to_string_lossy().to_lowercase();
        files.sort_by_key(name);
        folders.sort_by_key(name);
        (files, folders)
    };
    let (mut files, folders) = list(folder);
    for folder in folders {
        files.extend(list(&folder).0);
    }
    files
}

/// The only folder of `paths` as its files.
fn unfold(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    match paths.as_slice() {
        [folder] if folder.is_dir() => folder_files(folder),
        _ => paths,
    }
}

impl MainView {
    /// `canWriteMessage` and something may be sent.
    fn takes_files(&self) -> bool {
        let Some(chat) = self.selected.and_then(|peer| self.chat_item(peer)) else {
            return false;
        };
        chat.compose == crate::bridge::Compose::Field
            && !self.record.active()
            && self.render_topic_closed().is_none()
            && restrict::nothing_allowed(&chat.rights.send).is_none()
    }

    /// Files dragged over the chat or the box are followed.
    pub(in crate::ui) fn follow_files<E: InteractiveElement>(
        element: E,
        in_box: bool,
        cx: &mut Context<Self>,
    ) -> E {
        element.on_drag_move(
            cx.listener(move |this, e: &DragMoveEvent<ExternalPaths>, _, cx| {
                let paths = e.drag(cx).paths().to_vec();
                this.files_dragged(in_box, paths, e.event.position, e.bounds);
                cx.notify();
            }),
        )
    }

    fn files_dragged(
        &mut self,
        in_box: bool,
        paths: Vec<PathBuf>,
        at: gpui::Point<Pixels>,
        bounds: Bounds<Pixels>,
    ) {
        let box_way = (self.send_files.open.as_ref())
            .filter(|b| !b.sent && self.send_files_shown())
            .map(|b| b.way.images_as_photos);
        let takes = if in_box {
            box_way.is_some()
        } else {
            !self.layers.any() && self.takes_files()
        };
        if !takes || !bounds.contains(&at) {
            if self.send_files.drop.in_box == in_box {
                self.hide_drop_areas();
            }
            return;
        }
        // (The mouse doesn't leave the message under it while files are dragged.)
        self.corner_clear();
        let photos_first = self.send_way().images_as_photos;
        let d = &mut self.send_files.drop;
        d.size = (bounds.size.width.into(), bounds.size.height.into());
        d.photos_first = photos_first;
        if d.in_box != in_box || d.paths != paths {
            // A message takes one file only.
            let one = paths.len() == 1 && !paths[0].is_dir();
            let takes = one || (self.editing.is_none() && !self.send_files.replacing());
            let found = dragged(&paths)
                .filter(|_| takes)
                .map(|what| areas(what, box_way.filter(|_| in_box)));
            let dim = Simple::new(0., 0., 0., anim::linear);
            d.areas = (found.unwrap_or_default().into_iter())
                .map(|area| (area, dim))
                .collect();
            (d.paths, d.in_box, d.shown) = (paths, in_box, None);
        }
        let now = d.shown.map_or(0., |s| s.value());
        if d.shown.is_none_or(|s| s.to() < 1.) {
            d.shown = Some(Simple::new(now, 1., DURATION, anim::linear));
        }
        let at = at - bounds.origin;
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let line = scale::font(DRAG_SUBFONT).height;
        let (px, py) = (lg(DRAG_PADDING.0), lg(DRAG_PADDING.1));
        let mut top = 0.;
        let all = heights(d.size.1, d.areas.len(), photos_first, line);
        for ((_, lit), h) in d.areas.iter_mut().zip(all) {
            let over = x >= px && x < d.size.0 - px && y >= top + py && y < top + h - py;
            let to = f32::from(u8::from(over));
            if lit.to() != to {
                *lit = Simple::new(lit.value(), to, DURATION, anim::linear);
            }
            top += h;
        }
    }

    fn hide_drop_areas(&mut self) {
        let d = &mut self.send_files.drop;
        if let Some(shown) = d.shown.filter(|s| s.to() > 0.) {
            d.shown = Some(Simple::new(shown.value(), 0., DURATION, anim::linear));
            d.paths.clear();
        }
    }

    /// The areas over the chat or the box, while files are dragged.
    pub(in crate::ui) fn render_drop_areas(
        &mut self,
        in_box: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.send_files.drop.in_box != in_box {
            return None;
        }
        // Dropped past the areas, or taken out of the window.
        if !cx.has_active_drag() {
            self.hide_drop_areas();
        }
        let p = self.palette();
        let d = &mut self.send_files.drop;
        let shown = d.shown?;
        let taking = shown.to() > 0.;
        if !shown.animating() && !taking {
            *d = DropUi::default();
            return None;
        }
        if shown.animating() || d.areas.iter().any(|(_, lit)| lit.animating()) {
            window.request_animation_frame();
        }
        let (font, subfont) = (scale::font(DRAG_FONT), scale::font(DRAG_SUBFONT));
        let (px_, py) = (lg(DRAG_PADDING.0), lg(DRAG_PADDING.1));
        let me = cx.weak_entity();
        // Nothing is painted anew by itself when the files leave the window.
        let watch = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                window.on_mouse_event(move |_: &FileDropEvent, _, _, cx| {
                    let _ = me.update(cx, |this, cx| {
                        this.hide_drop_areas();
                        cx.notify();
                    });
                });
            },
        );
        let mut root = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .opacity(shown.value())
            .child(watch);
        let mut top = 0.;
        let all = heights(d.size.1, d.areas.len(), d.photos_first, subfont.height);
        let width = d.size.0;
        let places: Vec<_> = (d.areas.iter().copied()).zip(all).collect();
        for (n, ((area, lit), h)) in places.into_iter().enumerate() {
            let color = super::super::mix(
                c(p.window_sub_text_fg),
                c(p.window_active_text_fg),
                lit.value(),
                1.,
            );
            let minimal = lg(DRAG_HEIGHT) + 2. * py.max(subfont.height + lg(10.));
            let with_icon = h >= minimal + lg(DRAG_ICON);
            let shift = if with_icon { lg(DRAG_ICON) / 2. } else { 0. };
            let text_top = ((h - lg(DRAG_HEIGHT)) / 2. + shift).round() - py;
            let line = |top: f32, font: scale::Font| {
                div()
                    .absolute()
                    .left_0()
                    .top(gpx(top))
                    .w_full()
                    .flex()
                    .justify_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color)
            };
            let glyph = with_icon.then(|| {
                div()
                    .absolute()
                    .left_0()
                    .top(gpx(text_top - lg(DRAG_ICON)))
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(icon(area.icon, p.window_sub_text_fg, window))
            });
            let card = div()
                .id(("drop-area", n))
                .absolute()
                .left(gpx(px_))
                .top(gpx(top + py))
                .w(gpx((width - 2. * px_).max(0.)))
                .h(gpx((h - 2. * py).max(0.)))
                .overflow_hidden()
                .rounded(px(super::super::layers::BOX_RADIUS))
                .bg(c(p.box_bg))
                .shadow(super::super::layers::box_shadow())
                .children(glyph)
                .child(line(text_top, font).child(area.title))
                .child(line(text_top + lg(DRAG_HEIGHT) - subfont.height, subfont).child(area.about))
                .when(taking, |card| {
                    card.occlude().on_drop(cx.listener(
                        move |this, files: &ExternalPaths, window, cx| {
                            window.activate_window();
                            let paths = files.paths().to_vec();
                            this.send_files.drop = DropUi::default();
                            this.take_files(Some(in_box), paths, area.photos, cx);
                            cx.notify();
                        },
                    ))
                });
            root = root.child(card);
            top += h;
        }
        Some(root.into_any_element())
    }

    /// Dropped or pasted files come into the box or open it.
    fn take_files(
        &mut self,
        in_box: Option<bool>,
        paths: Vec<PathBuf>,
        photos: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let Some(pick) = self.pick_for_new(in_box) else {
            return;
        };
        let paths = unfold(paths);
        if (pick == Pick::Edit || self.send_files.replacing()) && paths.len() != 1 {
            return;
        }
        if !paths.is_empty() {
            self.send_files.photos = photos.filter(|_| pick == Pick::Open);
            self.send_files.insert.clear();
            self.read_files(pick, paths, cx);
        }
    }

    /// Whether new files are added to the box or open it (`None`: not now).
    fn pick_for_new(&mut self, in_box: Option<bool>) -> Option<Pick> {
        if in_box.unwrap_or_else(|| self.send_files_shown()) {
            return Some(Pick::Add);
        }
        if self.editing.is_some() {
            return self.may_edit_media().then_some(Pick::Edit);
        }
        self.may_attach().then_some(Pick::Open)
    }

    /// Files and pictures pasted into a field go to the box.
    pub(in crate::ui) fn take_pasted_files(field: &Entity<TextInput>, cx: &mut Context<Self>) {
        field.update(cx, |f, _| f.take_files());
        cx.subscribe(field, |this: &mut Self, _, e: &PasteFiles, cx| {
            match e.0.clone() {
                Pasted::Files(paths) => this.take_files(None, paths, None, cx),
                Pasted::Picture { bytes, dib, text } => this.take_picture_of(bytes, dib, text, cx),
            }
            cx.notify();
        })
        .detach();
    }

    /// `confirmSendingFiles` of a picture; the text beside it is inserted when the box is
    /// closed without sending.
    fn take_picture_of(
        &mut self,
        bytes: Arc<[u8]>,
        dib: bool,
        text: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(pick) = self.pick_for_new(None) else {
            return;
        };
        if pick == Pick::Open {
            self.send_files.photos = None;
            self.send_files.insert = text.unwrap_or_default();
        }
        let Some((of, width, large)) = self.start_reading(pick, 1) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    let bytes = if dib {
                        tdr_attach::png_of_dib(&bytes).map(Arc::from)
                    } else {
                        Some(bytes)
                    };
                    let file = tdr_attach::prepare_content(bytes?, width, large);
                    Some(chosen(file))
                })
                .await;
            let read = read.ok_or_else(|| PrepareError::Empty("image".into()));
            let _ = this.update(cx, |this, cx| {
                this.files_read(pick, of, vec![read], 0, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragged_files_are_told_by_their_names() {
        let folder = std::env::temp_dir().join(format!("tdr-drop-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("inner")).unwrap();
        let file = |name: &str| {
            let path = folder.join(name);
            std::fs::write(&path, b"x").unwrap();
            path
        };
        let (photo, video) = (file("b.JPG"), file("a.mp4"));
        let (text, inner) = (file("c.txt"), file("inner/0.txt"));
        let of =
            |paths: &[&PathBuf]| dragged(&paths.iter().map(|p| (*p).clone()).collect::<Vec<_>>());
        assert_eq!(of(&[&photo]), Some(Dragged::Photos));
        assert_eq!(of(&[&photo, &video]), Some(Dragged::Media));
        assert_eq!(of(&[&photo, &text]), Some(Dragged::Files));
        assert_eq!(of(&[&folder]), Some(Dragged::Folder));
        assert_eq!(of(&[&folder, &text]), None);
        assert_eq!(of(&[&folder.join("missing")]), None);
        assert_eq!(unfold(vec![folder.clone()]), [video, photo, text, inner]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_area_used_last_time_is_larger() {
        let all = |full, photos| heights(full, 2, photos, 26.);
        assert_eq!(all(900., true), [300., 600.]);
        assert_eq!(all(900., false), [600., 300.]);
        // No place for the icon in a third.
        assert_eq!(all(500., true), [250., 250.]);
        assert_eq!(heights(500., 1, true, 26.), [500.]);
    }
}
