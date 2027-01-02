//! Picture in picture (`Media::View::Pip`): the video goes on in a small window over all
//! the others, which never takes the focus. Where it stands is [`super::pip_place`]'s.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, AnyWindowHandle, AppContext, Bounds, Context, Corners, CursorStyle, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point,
    Radians, Render, RenderImage, Styled, WeakEntity, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions, canvas, div, point, size,
};
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Palette;
use tokio::sync::mpsc::UnboundedSender;

use super::controls::mix;
use super::film::{self, Film, Shot, Shower, Step};
use super::movie::Movie;
use super::pip_place::{self as place};
use super::pip_place::{BOTTOM, CENTER, Frame, LEFT, Move, RIGHT, Rect, Saved, Screen, TOP};
use super::quality::{self, Quality};
use super::view::{RING, ring_image};
use super::{Feed, Going, Item, Opening};
use crate::anim::{Simple, ease_out_circ, linear};
use crate::bridge::Command;
use crate::icons::{self, Icon, icon};
use crate::scale::{self, lg};
use crate::stream::StreamFile;
use crate::ui::media::format_duration;
use crate::ui::{MainView, c, text_width};

/// `roundRadiusLarge`.
const RADIUS: f32 = 6.;
/// `pipControlSkip`, `pipPlaybackWidth`, `pipPlaybackWide`, `pipPlaybackSkip`,
/// `pipPlaybackTextSkip`, `pipPlaybackFont`, `mediaviewVolumeWidth`.
const SKIP: f32 = 6.;
const LINE: f32 = 2.;
const LINE_WIDE: f32 = 4.;
const LINE_SKIP: f32 = 4.;
const TEXT_SKIP: f32 = 6.;
const FONT: f32 = 11.;
const VOLUME_WIDTH: f32 = 75.;
/// `fadeWrapDuration`, `slideWrapDuration`.
const FADE_MS: f32 = 200.;
const SLIDE_MS: f32 = 150.;
/// `QApplication::startDragDistance`.
const DRAG_DISTANCE: i32 = 10;

/// `_showAsPip`: videos open so, until one is enlarged.
static INSTEAD: AtomicBool = AtomicBool::new(false);

pub fn instead() -> bool {
    INSTEAD.load(Ordering::Relaxed)
}

pub fn set_instead(instead: bool) {
    INSTEAD.store(instead, Ordering::Relaxed);
}

fn place_path(demo: bool) -> PathBuf {
    crate::data_dir().join(if demo {
        "media-pip-demo.txt"
    } else {
        "media-pip.txt"
    })
}

/// `OverState`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Part {
    #[default]
    None,
    Close,
    Enlarge,
    Playback,
    Sound,
    Volume,
    Other,
}

impl Part {
    /// `ResolveShownOver`: the volume's line lights up with its button.
    fn shown(self) -> Part {
        match self {
            Part::Volume => Part::Sound,
            part => part,
        }
    }
}

/// Where the controls are, from the video's corner.
#[derive(Clone, Copy, Debug)]
struct Places {
    size: (f32, f32),
    close: Bounds<Pixels>,
    enlarge: Bounds<Pixels>,
    sound: Bounds<Pixels>,
    /// Nothing in a narrow window.
    volume: Bounds<Pixels>,
    playback: Bounds<Pixels>,
}

fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(gpui::px(x), gpui::px(y)),
        size(gpui::px(w), gpui::px(h)),
    )
}

/// What of a part is drawn, and what of it is dragged along.
fn inside(b: Bounds<Pixels>, skip: f32) -> Bounds<Pixels> {
    let skip = gpui::px(lg(skip));
    let less = |v: Pixels| (v - skip * 2.).max(gpui::px(0.));
    Bounds::new(
        b.origin + point(skip, skip),
        size(less(b.size.width), less(b.size.height)),
    )
}

impl Places {
    fn new((w, h): (f32, f32), icons: [(f32, f32); 3]) -> Places {
        let skip = 2. * lg(SKIP);
        let [close, enlarge, sound] = icons.map(|(w, h)| (w + skip, h + skip));
        let line = 2. * lg(LINE_SKIP) + lg(LINE_WIDE);
        let fits = lg(VOLUME_WIDTH) + skip + close.0 + enlarge.0 + sound.0 < w;
        let volume = if fits {
            lg(VOLUME_WIDTH) + 2. * lg(LINE_SKIP)
        } else {
            0.
        };
        Places {
            size: (w, h),
            close: bounds(w - close.0, 0., close.0, close.1),
            enlarge: bounds(w - close.0 - enlarge.0, 0., enlarge.0, enlarge.1),
            sound: bounds(0., 0., sound.0, sound.1),
            volume: bounds(sound.0, ((sound.1 - line) / 2.).round(), volume, line),
            playback: bounds(0., h - line, w, line),
        }
    }

    /// `computeState`.
    fn over(&self, at: Point<Pixels>) -> Part {
        if !bounds(0., 0., self.size.0, self.size.1).contains(&at) {
            return Part::None;
        }
        [
            (Part::Close, self.close),
            (Part::Enlarge, self.enlarge),
            (Part::Playback, self.playback),
            (Part::Sound, self.sound),
            (Part::Volume, self.volume),
        ]
        .into_iter()
        .find(|(_, b)| b.contains(&at))
        .map_or(Part::Other, |(part, _)| part)
    }

    /// Which part of a line is left of the mouse.
    fn along(&self, part: Part, at: Point<Pixels>) -> f32 {
        let line = match part {
            Part::Volume => inside(self.volume, LINE_SKIP),
            _ => inside(self.playback, LINE_SKIP),
        };
        let width = f32::from(line.size.width).max(1.);
        (f32::from(at.x - line.origin.x) / width).clamp(0., 1.)
    }
}

/// From one place to another.
type Slide = ((i32, i32), (i32, i32), Simple);

/// The mouse went down here (on the screen), over these sides.
struct Press {
    at: (i32, i32),
    sides: u8,
}

pub struct Pip {
    main: WeakEntity<MainView>,
    main_window: AnyWindowHandle,
    commands: UnboundedSender<Command>,
    demo: bool,
    hwnd: Option<isize>,

    /// What the viewer showed, to go back to it.
    items: Vec<Item>,
    index: usize,
    feed: Option<Feed>,
    item: Item,
    film: Option<Film>,
    quality: Quality,
    rotation: i32,
    speed: f64,
    volume: f32,
    last_volume: f32,
    /// Until the first frame.
    poster: Option<Shot>,

    frame: Frame,
    /// The window stands so, or will in a moment.
    placed: Rect,
    /// It slides to its place.
    sliding: Option<Slide>,
    sides: u8,
    press: Option<Press>,

    places: Option<Places>,
    over: Part,
    pressed: Option<Part>,
    /// `_lastHandledPress`: the first of two clicks.
    handled: Option<Part>,
    /// The line held, and whether it played before.
    seeking: Option<(f32, bool)>,
    controls: Simple,
    levels: HashMap<Part, Simple>,

    ring: Option<Arc<RenderImage>>,
    dropped: Vec<Arc<RenderImage>>,
    since: Instant,
    ticking: bool,
}

impl MainView {
    /// `switchToPip`: in place of the one before.
    pub(super) fn open_pip(
        &mut self,
        opening: Opening,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(handle) = self.media_view.pip.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        let Some(item) = opening.items.get(opening.index).cloned() else {
            return;
        };
        let Some(doc) = item.film().cloned() else {
            return;
        };
        let going = opening.going.unwrap_or_else(|| {
            let quality = film::first_quality(&doc);
            Going {
                film: Film::new(&doc, quality),
                quality,
                rotation: 0,
            }
        });
        let screens = screens();
        let factor = scale::get();
        let parent = window.bounds().center();
        let parent = (
            (f32::from(parent.x) * factor) as i32,
            (f32::from(parent.y) * factor) as i32,
        );
        let Some(parent) = place::screen_at(&screens, parent) else {
            return;
        };
        let demo = self.accounts.read(cx).is_demo();
        let saved = std::fs::read_to_string(place_path(demo))
            .ok()
            .and_then(|text| Saved::decode(&text));
        let frame = Frame::new(
            turned((doc.w, doc.h), going.rotation),
            saved,
            &screens,
            parent,
        );
        let placed = frame.outer();
        let volume = crate::app_settings::video_volume();
        let pip = Pip {
            main: cx.entity().downgrade(),
            main_window: window.window_handle(),
            commands: self.commands.clone(),
            demo,
            hwnd: None,
            poster: self.pip_poster(&item),
            items: opening.items,
            index: opening.index,
            feed: opening.feed,
            item,
            film: Some(going.film),
            quality: going.quality,
            rotation: going.rotation,
            speed: crate::app_settings::video_speed(),
            volume,
            last_volume: if volume > 0. { volume } else { 0.9 },
            frame,
            placed,
            sliding: None,
            sides: CENTER,
            press: None,
            places: None,
            over: Part::None,
            pressed: None,
            handled: None,
            seeking: None,
            controls: Simple::new(0., 0., 0., linear),
            levels: HashMap::new(),
            ring: None,
            dropped: Vec::new(),
            since: Instant::now(),
            ticking: false,
        };
        // (A new window is drawn at once: it reads this view, which is being updated.)
        cx.defer(move |cx| {
            let main = pip.main.clone();
            let logical = |v: i32| v as f32 / factor;
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds(
                    logical(placed.x),
                    logical(placed.y),
                    logical(placed.w),
                    logical(placed.h),
                ))),
                // (Without one GPUI keeps a strip of every side for itself.)
                titlebar: Some(Default::default()),
                // Shown by `put`, without taking the focus.
                focus: false,
                show: false,
                kind: WindowKind::PopUp,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                // (See `tray_menu::open`.)
                window_background: WindowBackgroundAppearance::Opaque,
                app_id: Some("naomirust-desktop".into()),
                ..Default::default()
            };
            let opened = cx.open_window(options, move |window, cx| {
                cx.new(|cx| {
                    if let Some(main) = pip.main.upgrade() {
                        // Another account is shown.
                        window
                            .observe_release(&main, cx, |_, window, _| window.remove_window())
                            .detach();
                    }
                    pip
                })
            });
            let handle = match opened {
                Ok(handle) => handle,
                Err(e) => return tracing::warn!("picture in picture: {e}"),
            };
            let _ = main.update(cx, |main, _| main.media_view.pip = Some(handle));
            let hwnd = handle.update(cx, |pip, window, _| {
                pip.hwnd = prepare(window);
                pip.hwnd
            });
            if let Ok(Some(hwnd)) = hwnd {
                // (Not now: Windows' messages about it come back into the app.)
                cx.spawn(async move |cx| {
                    // (The first frame may have asked for another size.)
                    let now = handle.update(cx, |pip, _, _| pip.placed);
                    put(hwnd, now.unwrap_or(placed));
                    let _ = handle.update(cx, |_, window, cx| window.update_scale_factor(cx));
                })
                .detach();
            }
        });
    }

    /// `staticContent`: the chat's picture of it, or the blurred one.
    fn pip_poster(&self, item: &Item) -> Option<Shot> {
        let doc = item.film()?;
        let chat = (doc.thumb()).and_then(|t| self.chat_picture(&doc.thumb_file(t).key()));
        chat.or_else(|| {
            let jpeg = tdr_data::media::expand_inline_bytes(item.stripped()?)?;
            let small = image::load_from_memory(&jpeg).ok()?.to_rgba8();
            let image = crate::ui::media::blur_rgba(small, true);
            let size = image.size(0);
            Some((image, (size.width.0 as u32, size.height.0 as u32)))
        })
    }

    pub(super) fn in_pip(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Pip, &mut Window, &mut Context<Pip>),
    ) {
        if let Some(handle) = self.media_view.pip {
            let told = handle.update(cx, |pip, window, cx| {
                f(pip, window, cx);
                cx.notify();
            });
            if told.is_err() {
                self.media_view.pip = None;
            }
        }
    }

    /// Messages are deleted: a video of theirs goes with them.
    pub(in crate::ui) fn media_view_deleted(
        &mut self,
        peer: PeerKey,
        ids: &[i32],
        cx: &mut Context<Self>,
    ) {
        self.in_pip(cx, |pip, window, _| {
            if pip.item.peer == peer && ids.contains(&pip.item.id) {
                window.remove_window();
            }
        });
    }
}

/// `FlipSizeByRotation`.
fn turned((w, h): (i32, i32), rotation: i32) -> (i32, i32) {
    if rotation % 180 == 0 { (w, h) } else { (h, w) }
}

impl Pip {
    // ----- What plays -----

    /// The file came.
    pub(super) fn came(&mut self, key: &str, file: &Arc<StreamFile>) {
        if let Some(film) = &mut self.film
            && film.key == key
            && film.file.is_none()
        {
            film.file = Some(file.clone());
        }
    }

    /// The file did not come.
    pub(super) fn not_loaded(&mut self, key: &str, window: &mut Window, _: &mut Context<Self>) {
        let waits = (self.film.as_ref()).is_some_and(|f| f.key == key && f.file.is_none());
        if waits && !self.play_sent() {
            window.remove_window();
        }
    }

    /// Another quality can't be played: the sent file goes on. `false`: it is that one.
    fn play_sent(&mut self) -> bool {
        let Some(doc) = self.item.film().cloned() else {
            return false;
        };
        if self.film.as_ref().is_none_or(|f| f.key == f.sent) {
            return false;
        }
        self.quality = film::sent_quality(&doc);
        let film = self.film.take();
        self.film = film.map(|f| f.switched(doc, &mut self.dropped));
        true
    }

    fn movie(&self) -> Option<&Movie> {
        self.film.as_ref()?.movie()
    }

    fn movie_mut(&mut self) -> Option<&mut Movie> {
        self.film.as_mut()?.movie_mut()
    }

    /// `false`: it can't be played, the window goes.
    fn play(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(film) = &mut self.film else {
            return false;
        };
        let view = window.viewport_size();
        let by = Shower {
            main: &self.main,
            commands: &self.commands,
            volume: self.volume,
            speed: self.speed,
            side: f32::from(view.width.max(view.height)) * window.scale_factor(),
            // (As the original: the music goes on beside it.)
            exclusive: false,
        };
        let next = match film.advance(&self.item, &by, &mut self.dropped, cx) {
            Step::In(next) => next,
            Step::Failed => {
                if film.lost() {
                    let main = self.main.clone();
                    cx.defer(move |cx| {
                        let _ = main.update(cx, |main, cx| {
                            main.show_toast(crate::stream::LOST, None);
                            cx.notify();
                        });
                    });
                }
                self.tick_in(16, cx);
                return self.play_sent();
            }
        };
        let asked = (self.item.film())
            .filter(|_| self.seeking.is_none())
            .and_then(|doc| {
                let height = film.follow_speed(doc, self.quality, self.speed)?;
                let quality = Quality::auto(height);
                Some((quality, quality::choose(doc, quality).clone()))
            });
        if let Some((quality, chosen)) = asked {
            self.quality = quality;
            crate::app_settings::set_video_quality(quality.encode());
            let film = self.film.take();
            self.film = film.map(|f| f.switched(chosen, &mut self.dropped));
        }
        match next {
            Some(wait) if wait.as_millis() <= 16 => window.request_animation_frame(),
            Some(wait) => self.tick_in(wait.as_millis() as u64, cx),
            None => {}
        }
        true
    }

    /// `playbackPauseResume`.
    fn toggle(&mut self) {
        match self.movie_mut() {
            Some(movie) => movie.toggle(),
            None => {
                if let Some(film) = &mut self.film {
                    film.paused = !film.paused;
                }
            }
        }
    }

    fn playing(&self) -> bool {
        match (self.movie(), &self.film) {
            (Some(movie), _) => movie.playing() || matches!(self.seeking, Some((_, true))),
            (None, Some(film)) => !film.paused,
            (None, None) => false,
        }
    }

    fn times(&self) -> (Duration, Duration) {
        let Some(movie) = self.movie() else {
            let length = self.item.film().map_or(0., |d| d.duration);
            return (Duration::ZERO, Duration::from_secs_f64(length.max(0.)));
        };
        let length = movie.length();
        match self.seeking {
            Some((to, _)) => (length.mul_f32(to), length),
            None => (movie.position(), length),
        }
    }

    fn set_volume(&mut self, volume: f32) {
        self.volume = volume;
        if volume > 0. {
            self.last_volume = volume;
        }
        if let Some(movie) = self.movie() {
            movie.set_volume(f64::from(volume));
        }
    }

    /// `closeAndContinue`: back in the viewer.
    fn enlarge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(film) = self.film.take() else {
            return;
        };
        set_instead(false);
        let opening = Opening {
            items: std::mem::take(&mut self.items),
            index: self.index,
            feed: self.feed.take(),
            going: Some(Going {
                film,
                quality: self.quality,
                rotation: self.rotation,
            }),
        };
        window.remove_window();
        let (main, handle) = (self.main.clone(), self.main_window);
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = main.update(cx, |main, cx| main.show_media_view(opening, window, cx));
            });
        });
    }

    // ----- Where it stands -----

    /// The window goes where the frame is, a moment later.
    fn put(&mut self, cx: &mut Context<Self>) {
        let outer = self.frame.outer();
        if self.placed == outer {
            return;
        }
        self.placed = outer;
        if let Some(hwnd) = self.hwnd {
            cx.spawn(async move |_, _| put(hwnd, outer)).detach();
        }
        cx.notify();
    }

    fn follow(&mut self, to: Move) {
        match to {
            Move::Put => self.sliding = None,
            Move::Slide(to) => {
                if self.sliding.as_ref().is_some_and(|s| s.1 == to) {
                    return;
                }
                let from = (self.frame.inner.x, self.frame.inner.y);
                let t = Simple::new(0., 1., SLIDE_MS, ease_out_circ);
                self.sliding = Some((from, to, t));
            }
        }
    }

    /// `updatePositionAnimated`.
    fn slide(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((from, to, t)) = &self.sliding else {
            return;
        };
        let (at, going) = (t.value(), t.animating());
        let between = |a: i32, b: i32| a + ((b - a) as f32 * at).round() as i32;
        let (x, y) = if going {
            (between(from.0, to.0), between(from.1, to.1))
        } else {
            *to
        };
        (self.frame.inner.x, self.frame.inner.y) = (x, y);
        if going {
            window.request_animation_frame();
        } else {
            self.sliding = None;
            self.frame.landed(&screens());
            self.save();
        }
        self.put(cx);
    }

    /// `pipSaveGeometry`.
    fn save(&self) {
        if self.frame.dragging() {
            return;
        }
        let Some(screen) = self.frame.screen(&screens()) else {
            return;
        };
        let text = self.frame.saved(screen).encode();
        if let Err(e) = tdr_api::write_atomic(&place_path(self.demo), text.as_bytes()) {
            tracing::warn!("picture in picture's place: {e}");
        }
    }

    // ----- The mouse -----

    /// From the video's corner.
    fn in_video(&self, at: Point<Pixels>) -> Point<Pixels> {
        let [left, top, ..] = self.frame.padding();
        at - point(scale::dpx(left as f32), scale::dpx(top as f32))
    }

    fn set_over(&mut self, over: Part) {
        if self.over == over {
            return;
        }
        let was = self.lit();
        let shown = self.over != Part::None;
        self.over = over;
        let show = over != Part::None;
        if shown != show {
            let to = f32::from(u8::from(show));
            self.controls = Simple::new(self.controls.value(), to, FADE_MS, linear);
        }
        self.light(was);
    }

    /// What is lit: the pressed part, or the one under the mouse.
    fn lit(&self) -> Part {
        self.pressed.unwrap_or(self.over).shown()
    }

    fn light(&mut self, was: Part) {
        let now = self.lit();
        if was != now {
            for (part, to) in [(was, 0.), (now, 1.)] {
                let from = (self.levels.get(&part)).map_or(1. - to, Simple::value);
                self.levels
                    .insert(part, Simple::new(from, to, FADE_MS, linear));
            }
        }
    }

    fn level(&self, part: Part) -> f32 {
        let part = part.shown();
        let rest = f32::from(u8::from(self.lit() == part));
        self.levels.get(&part).map_or(rest, Simple::value)
    }

    fn update_sides(&mut self, at: Point<Pixels>) {
        let factor = scale::get();
        let at = (
            (f32::from(at.x) * factor).floor() as i32,
            (f32::from(at.y) * factor).floor() as i32,
        );
        self.sides = self.frame.sides_at(at);
    }

    fn held_moved(&mut self, at: Point<Pixels>) {
        let (Some(places), Some(pressed)) = (self.places, self.pressed) else {
            return;
        };
        let to = places.along(pressed, at);
        match (pressed, &mut self.seeking) {
            (Part::Playback, Some(seeking)) => seeking.0 = to,
            (Part::Volume, _) => self.set_volume(to),
            _ => {}
        }
    }

    fn mouse_moved(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let inner = self.in_video(at);
        let over = self.places.map_or(Part::None, |p| p.over(inner));
        self.set_over(over);
        self.held_moved(inner);
        cx.notify();
        let Some(press) = &self.press else {
            self.update_sides(at);
            return;
        };
        if matches!(self.pressed, Some(Part::Playback | Part::Volume)) {
            return;
        }
        let Some(cursor) = cursor() else { return };
        let by = (cursor.0 - press.at.0, cursor.1 - press.at.1);
        let screens = screens();
        if !self.frame.dragging() {
            if by.0.abs() + by.1.abs() <= DRAG_DISTANCE {
                return;
            }
            self.frame.start_drag(press.sides, &screens);
        }
        let to = self.frame.drag(cursor, by, &screens);
        self.follow(to);
        self.put(cx);
    }

    fn mouse_pressed(
        &mut self,
        at: Point<Pixels>,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let inner = self.in_video(at);
        let over = self.places.map_or(Part::None, |p| p.over(inner));
        self.set_over(over);
        cx.notify();
        if clicks == 2 && over == Part::Other && self.handled == Some(Part::Other) {
            // `handleDoubleClick`: the first click paused or resumed it.
            self.toggle();
            self.enlarge(window, cx);
            return;
        }
        let was = self.lit();
        self.pressed = Some(over);
        self.light(was);
        self.update_sides(at);
        self.press = cursor().map(|at| Press {
            at,
            sides: self.sides,
        });
        if over == Part::Playback
            && let Some(movie) = self.movie_mut()
        {
            let played = movie.playing();
            movie.pause();
            self.seeking = Some((0., played));
        }
        self.held_moved(inner);
    }

    fn mouse_released(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let inner = self.in_video(at);
        self.held_moved(inner);
        let was = self.lit();
        let pressed = self.pressed.take();
        self.press = None;
        let over = self.places.map_or(Part::None, |p| p.over(inner));
        let dragged = self.frame.dragging();
        if dragged {
            let to = self.sliding.as_ref().map(|s| s.1);
            let at = cursor().unwrap_or_default();
            let to = self.frame.finish_drag(at, to, &screens());
            self.follow(to);
            if self.sliding.is_none() {
                self.save();
            }
            self.put(cx);
            self.update_sides(at_window(at, self.placed));
        }
        self.light(was);
        match pressed {
            Some(Part::Playback) => {
                let seeking = self.seeking.take();
                if let (Some((to, played)), Some(movie)) = (seeking, self.movie_mut()) {
                    let again = played || movie.finished();
                    movie.seek(movie.length().mul_f32(to));
                    if again {
                        movie.play();
                    }
                }
            }
            Some(Part::Volume) => crate::app_settings::set_video_volume(self.volume),
            Some(part) if !dragged && part == over => {
                self.handled = Some(part);
                match part {
                    Part::Close => window.remove_window(),
                    Part::Enlarge => self.enlarge(window, cx),
                    Part::Sound => {
                        let to = if self.volume > 0. {
                            0.
                        } else {
                            self.last_volume
                        };
                        self.set_volume(to);
                        crate::app_settings::set_video_volume(to);
                    }
                    Part::Other => self.toggle(),
                    Part::None | Part::Playback | Part::Volume => {}
                }
            }
            _ => self.handled = None,
        }
    }

    fn cursor(&self) -> CursorStyle {
        match self.sides {
            CENTER => CursorStyle::PointingHand,
            LEFT | RIGHT => CursorStyle::ResizeLeftRight,
            TOP | BOTTOM => CursorStyle::ResizeUpDown,
            sides if sides == LEFT | TOP || sides == RIGHT | BOTTOM => {
                CursorStyle::ResizeUpLeftDownRight
            }
            _ => CursorStyle::ResizeUpRightDownLeft,
        }
    }

    // ----- How it is drawn -----

    fn tick_in(&mut self, ms: u64, cx: &mut Context<Self>) {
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

    fn corners(&self) -> Corners<Pixels> {
        let attached = self.frame.attached();
        let corner = |sides: u8| {
            if attached & sides != 0 {
                gpui::px(0.)
            } else {
                scale::px(RADIUS)
            }
        };
        Corners {
            top_left: corner(LEFT | TOP),
            top_right: corner(RIGHT | TOP),
            bottom_right: corner(RIGHT | BOTTOM),
            bottom_left: corner(LEFT | BOTTOM),
        }
    }

    fn picture(&self) -> Option<AnyElement> {
        let film = self.film.as_ref().and_then(Film::shown);
        let (image, _) = film.or_else(|| self.poster.clone())?;
        let (corners, rotation) = (self.corners(), self.rotation);
        Some(
            canvas(
                |_, _, _| {},
                move |area, _, window, _| {
                    window.paint_layer(area, |window| {
                        let _ = if rotation == 0 {
                            window.paint_image(area, corners, image, 0, false)
                        } else {
                            // As it lay before its turn.
                            let (w, h) = (area.size.width, area.size.height);
                            let (w, h) = if rotation % 180 == 0 { (w, h) } else { (h, w) };
                            let center = area.center();
                            let lying = Bounds::new(
                                point(center.x - w / 2., center.y - h / 2.),
                                size(w, h),
                            );
                            let angle = Radians((rotation as f32).to_radians());
                            window.paint_image_turned(lying, image, angle)
                        };
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    fn controls_elements(&self, p: &Palette, window: &Window) -> Vec<AnyElement> {
        let Some(places) = self.places else {
            return Vec::new();
        };
        let (fg, over_fg) = (
            p.mediaview_pip_controls_fg,
            p.mediaview_pip_controls_fg_over,
        );
        let button = |part: Part, at: Point<Pixels>, glyph: Icon| {
            let level = self.level(part);
            let side = |color, opacity: f32| {
                (opacity > 0.).then(|| {
                    div()
                        .absolute()
                        .left(at.x)
                        .top(at.y)
                        .opacity(opacity)
                        .child(icon(glyph, color, window))
                })
            };
            // (The brighter one covers the other.)
            div()
                .children(side(fg, if level < 1. { 1. } else { 0. }))
                .children(side(over_fg, level))
                .into_any_element()
        };
        let line = |part: Part, line: Bounds<Pixels>, value: f32, below: bool| {
            let level = self.level(part);
            let whole = f32::from(line.size.height);
            let height = lg(LINE) + (whole - lg(LINE)) * level;
            let top = if below {
                whole - height
            } else {
                (whole - height) / 2.
            };
            let played = mix(c(fg), c(p.mediaview_pip_playback_active), level);
            let rest = c(p.mediaview_pip_playback_inactive);
            canvas(
                |_, _, _| {},
                move |area, _, window, _| {
                    let bar = Bounds::new(
                        point(area.origin.x, area.origin.y + gpui::px(top)),
                        size(area.size.width, gpui::px(height)),
                    );
                    let done = (area.size.width * value).round();
                    let parts = [(gpui::px(0.), done, played), (done, area.size.width, rest)];
                    for (from, till, color) in parts {
                        if till <= from {
                            continue;
                        }
                        let clip = Bounds::new(
                            point(bar.origin.x + from, bar.origin.y),
                            size(till - from, bar.size.height),
                        );
                        window.with_content_mask(
                            Some(gpui::ContentMask { bounds: clip }),
                            |window| {
                                let radius = gpui::px(height / 2.);
                                window.paint_quad(gpui::fill(bar, color).corner_radii(radius));
                            },
                        );
                    }
                },
            )
            .absolute()
            .left(line.origin.x)
            .top(line.origin.y)
            .w(line.size.width)
            .h(line.size.height)
            .into_any_element()
        };
        let play = if self.playing() {
            Icon::PipPause
        } else {
            Icon::PipPlay
        };
        let (w, h) = places.size;
        let middle = point(
            gpui::px(((w - icons::icon_width(play, window)) / 2.).round()),
            gpui::px(((h - icons::icon_height(play, window)) / 2.).round()),
        );
        let sound = if self.volume <= 0. {
            Icon::PlayerVolumeOff
        } else if self.volume < 0.5 {
            Icon::PlayerVolumeSmall
        } else {
            Icon::PlayerVolumeOn
        };
        let (at, length) = self.times();
        let value = if length.is_zero() {
            0.
        } else {
            (at.as_secs_f32() / length.as_secs_f32()).clamp(0., 1.)
        };
        let playback = inside(places.playback, LINE_SKIP);
        let font = scale::font(FONT);
        let (at, length) = (at.as_secs() as i64, length.as_secs() as i64);
        let text = |text: String| {
            div()
                .absolute()
                .top(playback.origin.y - font.line_height())
                .text_size(font.size)
                .line_height(font.line_height())
                .whitespace_nowrap()
                .text_color(c(over_fg))
                .child(text)
        };
        let left = format!("\u{2212}{}", format_duration((length - at).max(0)));
        let left_w = text_width(window, &left, FONT, gpui::FontWeight::NORMAL).ceil();
        let mut out = vec![
            button(Part::Other, middle, play),
            button(
                Part::Close,
                inside(places.close, SKIP).origin,
                Icon::PipClose,
            ),
            button(
                Part::Enlarge,
                inside(places.enlarge, SKIP).origin,
                Icon::PipEnlarge,
            ),
            button(Part::Sound, inside(places.sound, SKIP).origin, sound),
            line(Part::Playback, playback, value, true),
            text(format_duration(at))
                .left(scale::px(TEXT_SKIP))
                .into_any_element(),
            text(left)
                .left(gpui::px(w - lg(TEXT_SKIP) - left_w))
                .into_any_element(),
        ];
        let volume = inside(places.volume, LINE_SKIP);
        if volume.size.width > gpui::px(0.) {
            out.push(line(Part::Volume, volume, self.volume, false));
        }
        out
    }

    fn ring_element(&mut self, p: &Palette, window: &Window) -> Option<AnyElement> {
        self.dropped.extend(self.ring.take());
        let loaded = self.film.as_mut()?.loading()?;
        if self.since.elapsed() < super::RING_AFTER {
            return None;
        }
        let side = lg(RING.0);
        let ring = ring_image((side * window.scale_factor()).round(), loaded, p.radial_fg)?;
        self.ring = Some(ring.clone());
        Some(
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
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    let none = Corners::default();
                                    let _ = window.paint_image(bounds, none, ring, 0, false);
                                },
                            )
                            .size_full(),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The mouse held goes out of the window: its events are taken past the hitboxes.
    fn mouse_area(cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.entity();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let this = entity.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() {
                        this.update(cx, |this, cx| this.mouse_moved(e.position, cx));
                    }
                });
                let this = entity.clone();
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase.bubble() && e.button == MouseButton::Left {
                        this.update(cx, |this, cx| {
                            this.mouse_pressed(e.position, e.click_count, window, cx)
                        });
                    }
                });
                let this = entity.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase.bubble() && e.button == MouseButton::Left {
                        this.update(cx, |this, cx| this.mouse_released(e.position, window, cx));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }
}

/// A point of the screen from a window's corner.
fn at_window(at: (i32, i32), window: Rect) -> Point<Pixels> {
    point(
        scale::dpx((at.0 - window.x) as f32),
        scale::dpx((at.1 - window.y) as f32),
    )
}

impl Render for Pip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for image in std::mem::take(&mut self.dropped) {
            let _ = window.drop_image(image);
        }
        let root = div().size_full().relative().font_family("Open Sans");
        let Some(main) = self.main.upgrade() else {
            window.remove_window();
            return root.into_any_element();
        };
        let p = tdr_theme::palette(main.read(cx).is_dark());
        if !self.play(window, cx) {
            window.remove_window();
            return root.into_any_element();
        }
        // (The mouse left the window.)
        if !window.is_window_hovered() && self.pressed.is_none() {
            self.set_over(Part::None);
        }
        let real = (self.film.as_ref().and_then(Film::shown)).map(|s| s.1);
        if let Some((w, h)) = real.filter(|_| !self.frame.dragging()) {
            let ratio = turned((w as i32, h as i32), self.rotation);
            if self.frame.set_ratio(ratio, &screens()) {
                self.put(cx);
            }
        }
        self.slide(window, cx);
        let inner = self.frame.inner;
        let [left, top, ..] = self.frame.padding();
        let logical = |v: i32| scale::dpx(v as f32);
        let whole = (f32::from(logical(inner.w)), f32::from(logical(inner.h)));
        let of = |glyph| {
            (
                icons::icon_width(glyph, window),
                icons::icon_height(glyph, window),
            )
        };
        self.places = Some(Places::new(
            whole,
            [
                of(Icon::PipClose),
                of(Icon::PipEnlarge),
                of(Icon::PlayerVolumeOff),
            ],
        ));
        let shown = self.controls.value();
        let moves = self.controls.animating() || self.levels.values().any(Simple::animating);
        if moves {
            window.request_animation_frame();
        }
        let ring = self.ring_element(p, window);
        if ring.is_some() {
            self.tick_in(33, cx);
        }
        let corners = self.corners();
        let round = || {
            div()
                .rounded_tl(corners.top_left)
                .rounded_tr(corners.top_right)
                .rounded_br(corners.bottom_right)
                .rounded_bl(corners.bottom_left)
        };
        // `mediaviewPipShadow`.
        let shadow = gpui::BoxShadow {
            color: gpui::hsla(0., 0., 0., 0.3),
            offset: point(gpui::px(0.), scale::px(1.)),
            blur_radius: scale::px(8.),
            spread_radius: gpui::px(0.),
        };
        let controls = (shown > 0.).then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .opacity(shown)
                .children(self.controls_elements(p, window))
        });
        let fade = (shown > 0.).then(|| {
            round()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .opacity(shown)
                .bg(c(p.radial_bg))
        });
        root.cursor(self.cursor())
            .child(
                round()
                    .absolute()
                    .left(logical(left))
                    .top(logical(top))
                    .w(logical(inner.w))
                    .h(logical(inner.h))
                    .shadow(vec![shadow])
                    .children(self.picture())
                    .children(fade)
                    .children(ring)
                    .children(controls),
            )
            .child(Self::mouse_area(cx))
            .into_any_element()
    }
}

// ----- The system's part -----

/// Without a frame, never taking the focus; its handle.
#[cfg(windows)]
fn prepare(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_CAPTION, WS_EX_NOACTIVATE,
    };
    crate::tray_menu::no_frame(window);
    let Ok(RawWindowHandle::Win32(handle)) =
        HasWindowHandle::window_handle(window).map(|h| h.as_raw())
    else {
        return None;
    };
    let hwnd = HWND(handle.hwnd.get() as *mut _);
    unsafe {
        // (Windows gives every window a caption: without it the window is all ours.)
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_CAPTION.0 as isize));
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as isize);
    }
    Some(handle.hwnd.get())
}

/// Shows the window there, over the others.
#[cfg(windows)]
fn put(hwnd: isize, r: Rect) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_TOPMOST, IsWindow, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos,
    };
    let hwnd = HWND(hwnd as *mut _);
    unsafe {
        // (It may be closed meanwhile.)
        if IsWindow(Some(hwnd)).as_bool() {
            let flags = SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_FRAMECHANGED;
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), r.x, r.y, r.w, r.h, flags);
        }
    }
}

/// Where the mouse is on the screen.
#[cfg(windows)]
fn cursor() -> Option<(i32, i32)> {
    let mut at = windows::Win32::Foundation::POINT::default();
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) }.ok()?;
    Some((at.x, at.y))
}

/// The screens, the primary one first.
#[cfg(windows)]
fn screens() -> Vec<Screen> {
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    unsafe extern "system" fn found(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        list: LPARAM,
    ) -> windows::core::BOOL {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            let rect = |r: RECT| Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top);
            let screen = Screen {
                whole: rect(info.rcMonitor),
                work: rect(info.rcWork),
            };
            unsafe { (*(list.0 as *mut Vec<Screen>)).push(screen) };
        }
        true.into()
    }
    let mut list: Vec<Screen> = Vec::new();
    unsafe {
        let to = LPARAM(&raw mut list as isize);
        let _ = EnumDisplayMonitors(None, None, Some(found), to);
    }
    // (The primary one's corner is the origin.)
    list.sort_by_key(|s| (s.whole.x, s.whole.y) != (0, 0));
    list
}

#[cfg(not(windows))]
fn prepare(_: &Window) -> Option<isize> {
    None
}

#[cfg(not(windows))]
fn put(_: isize, _: Rect) {}

#[cfg(not(windows))]
fn cursor() -> Option<(i32, i32)> {
    None
}

#[cfg(not(windows))]
fn screens() -> Vec<Screen> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICONS: [(f32, f32); 3] = [(24., 24.); 3];

    #[test]
    fn the_controls_are_found() {
        let places = Places::new((320., 180.), ICONS);
        let at = |x: f32, y: f32| places.over(point(gpui::px(x), gpui::px(y)));
        assert_eq!(at(310., 10.), Part::Close);
        assert_eq!(at(310. - 24. - 2. * lg(SKIP), 10.), Part::Enlarge);
        assert_eq!(at(10., 10.), Part::Sound);
        assert_eq!(at(160., 90.), Part::Other);
        assert_eq!(at(160., 178.), Part::Playback);
        assert_eq!(at(-1., 90.), Part::None);
        let volume = inside(places.volume, LINE_SKIP);
        assert_eq!(f32::from(volume.size.width), lg(VOLUME_WIDTH));
        assert_eq!(places.over(volume.center()), Part::Volume);
        assert!((places.along(Part::Volume, volume.center()) - 0.5).abs() < 0.01);
        assert_eq!(places.along(Part::Playback, Point::default()), 0.);
    }

    #[test]
    fn a_narrow_one_has_no_volume_line() {
        let places = Places::new((120., 213.), ICONS);
        assert_eq!(f32::from(places.volume.size.width), 0.);
    }
}
