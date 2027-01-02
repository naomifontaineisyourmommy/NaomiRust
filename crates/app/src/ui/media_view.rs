//! The media viewer (`Media::View::OverlayWidget`): a window of its own over everything,
//! with one picture, its neighbours in the chat, zoom, rotation, caption and menu.
//!
//! The window's view is [`Viewer`]; it holds the main view weakly and asks it for what is
//! not the viewer's own (a message, a profile, forwarding). Nothing of the main view may
//! be read while it is updated: its answers only store what came and ask for a repaint.

mod clipboard;
mod controls;
mod geometry;
mod items;
#[cfg_attr(not(windows), allow(dead_code))]
mod movie;
mod quality;
mod speed;
mod thumbs;
mod view;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, FocusHandle, Pixels, Point, RenderImage,
    TitlebarOptions, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle,
    WindowOptions, point, size,
};
use tdr_data::media::{DocRef, FileLoc, PhotoRef};
use tdr_data::media_view::{Kind, Portrait};
use tdr_data::tdr_storage::{PeerKey, PeerKind};
use tokio::sync::mpsc::UnboundedSender;

use super::MainView;
use crate::anim::{Simple, linear};
use crate::bridge::Command;
use crate::bridge::media_view::{self as data, Answer, Request};
use crate::icons::Icon;
use crate::popup_menu::{Entry, MenuAction, PopupMenu};
use crate::scale::lg;
use controls::{Play, Slide};
use geometry::{Geometry, Shown};
use items::Item;
pub(super) use items::page_is_photo;
use quality::Quality;
use thumbs::Thumbs;

/// `kPreloadCount`: neighbours loaded ahead.
const PRELOAD: usize = 3;
/// `kIdsPreloadAfter`: a page more is asked for this near to the end of the known ones.
const PAGE_AHEAD: usize = 28;
/// `mediaviewOverDuration`, `mediaviewShowDuration`, `mediaviewHideDuration`,
/// `mediaviewWaitHide`.
const OVER_MS: f32 = 150.;
const SHOW_MS: f32 = 200.;
const HIDE_MS: f32 = 600.;
const WAIT_HIDE_MS: u64 = 1100;
/// `kFrameStepThrottleMs`.
const FRAME_STEP: Duration = Duration::from_millis(150);
/// `widgetFadeDuration`: zooming and turning.
const MOVE_MS: f32 = 200.;
/// `mediaviewDeltaFromLastAction`, `QApplication::startDragDistance`.
const SINCE_ACTION: f32 = 5.;
const DRAG_DISTANCE: f32 = 10.;
/// `mediaviewTitleButton.height`.
const TITLE_HEIGHT: f32 = 32.;
/// The saved-to-Downloads note: how long it comes, stays and goes.
const TOAST_MS: (f32, f32, f32) = (200., 2000., 2500.);
/// A picture on its way for less than this shows no ring.
const RING_AFTER: Duration = Duration::from_millis(120);

/// What the viewer's menu does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ViewAct {
    GoTo,
    Copy,
    Forward,
    Delete,
    SaveAs,
    ViewAll,
}

/// What is under the mouse (`OverlayWidget::Over`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
enum Over {
    #[default]
    None,
    Left,
    Right,
    Header,
    Name,
    Date,
    Save,
    Rotate,
    More,
    Minimize,
    Resize,
    Close,
    /// A video's picture, and the bar under it with its parts.
    Video,
    Play,
    Seek,
    Sound,
    Volume,
    FullVideo,
    Speed,
    SpeedMenu,
    Bar,
}

/// The window's state between runs (`mediaViewPosition`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
    windowed: bool,
    bounds: Option<(f32, f32, f32, f32)>,
}

impl Placement {
    fn decode(text: &str) -> Option<Self> {
        let v: Vec<f32> = text
            .split_whitespace()
            .map(|s| s.parse().ok())
            .collect::<Option<_>>()?;
        let [x, y, w, h, windowed] = v[..] else {
            return None;
        };
        let fits = v.iter().all(|v| v.is_finite()) && w >= 300. && h >= 240.;
        Some(Self {
            windowed: windowed != 0.,
            bounds: fits.then_some((x, y, w, h)),
        })
    }

    fn encode(&self) -> String {
        let (x, y, w, h) = self.bounds.unwrap_or_default();
        format!("{x} {y} {w} {h} {}\n", u8::from(self.windowed))
    }
}

/// The viewer as the main view knows it.
#[derive(Default)]
pub(super) struct MediaViewUi {
    window: Option<WindowHandle<Viewer>>,
}

/// Whose media is paged through.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Feed {
    Chat {
        peer: PeerKey,
        topic: Option<i32>,
        kind: Kind,
    },
    /// Somebody's profile photos.
    Portraits(PeerKey),
}

/// The GIF or the video shown.
struct Film {
    /// The item's own file.
    sent: String,
    /// What plays: it, or the same in another quality.
    chosen: DocRef,
    key: String,
    /// Where it begins.
    from: Duration,
    paused: bool,
    /// The last frame of the quality before, until the first one comes.
    before: Option<(Arc<RenderImage>, (u32, u32))>,
    speed: quality::Speed,
    file: Option<Arc<crate::stream::StreamFile>>,
    play: Option<Play>,
    /// It waits for the download since then.
    waits: Option<Instant>,
    /// The bridge was asked for it.
    asked: bool,
}

/// What to show.
struct Opening {
    items: Vec<Item>,
    index: usize,
    feed: Option<Feed>,
}

struct Picture {
    image: Arc<RenderImage>,
    size: (u32, u32),
    /// At its full size, not the chat's smaller one.
    full: bool,
}

struct Press {
    at: Point<Pixels>,
    start: (f32, f32),
    /// `Some(true)`: it drags the picture; `Some(false)`: it began beside it.
    dragging: Option<bool>,
}

struct Turned {
    key: String,
    source: gpui::ImageId,
    rotation: i32,
    flip: (bool, bool),
    image: Arc<RenderImage>,
}

struct Saved {
    since: Instant,
    path: PathBuf,
}

pub(super) struct Viewer {
    main: WeakEntity<MainView>,
    main_window: Option<AnyWindowHandle>,
    commands: UnboundedSender<Command>,
    demo: bool,
    focus: FocusHandle,
    place: Placement,

    items: Vec<Item>,
    index: usize,
    feed: Option<Feed>,
    /// The place of `items[0]` among all `total`, once known.
    first: Option<usize>,
    total: usize,
    /// Pages asked for, by the message in their middle.
    asked: HashSet<i32>,
    since: Instant,

    pictures: HashMap<String, Picture>,
    wanted: HashSet<String>,
    failed: HashSet<String>,
    progress: HashMap<String, usize>,
    blurred: HashMap<i64, Option<Arc<RenderImage>>>,
    turned: Option<Turned>,
    film: Option<Film>,
    /// Where the bar under a video is.
    bar: Option<controls::Places>,
    slide: Option<Slide>,
    volume: f32,
    last_volume: f32,
    /// `_fullScreenVideo`: nothing but the video.
    full_video: bool,
    speed: f64,
    speed_menu: Option<speed::Menu>,
    /// How far its button turned.
    speed_turn: Simple,
    boost: speed::Boost,
    quality: Quality,
    stepped: Option<Instant>,
    /// Images to take out of the window's atlas.
    dropped: Vec<Arc<RenderImage>>,

    /// By the photo: kept while the viewer is open (`PhotoData::setRotation`).
    rotations: HashMap<i64, i32>,
    flip: (bool, bool),
    geometry: Option<Geometry>,
    /// Where the picture was, while it goes to its new place.
    moving: Option<(Shown, Simple)>,
    thumbs: Thumbs<(i32, usize)>,
    thumbs_stale: bool,
    /// Their pictures, each with the image it was made of.
    small: HashMap<(i32, usize), (gpui::ImageId, Arc<RenderImage>)>,
    /// The loading ring's last frame.
    ring: Option<Arc<RenderImage>>,
    /// A later frame is asked for.
    ticking: bool,

    controls: Simple,
    controls_shown: bool,
    hide_timer: usize,
    over: Over,
    down: Over,
    levels: HashMap<Over, Simple>,
    pressed: Option<Press>,
    last_action: Option<Point<Pixels>>,
    last_mouse: Option<Point<Pixels>>,
    wheel: f32,
    menu: Option<PopupMenu>,
    saved: Option<Saved>,
    caption: view::Caption,
    places: view::Places,
    /// Whose it is, looked up once for a picture.
    from: Option<(String, Option<PeerKey>)>,
}

fn placement_path(demo: bool) -> PathBuf {
    crate::data_dir().join(if demo {
        "media-view-demo.txt"
    } else {
        "media-view.txt"
    })
}

impl MainView {
    /// A click on a photo of a message: the viewer with the chat's media. `false`: it is
    /// not one the viewer shows.
    pub(super) fn open_media_view(
        &mut self,
        loc: &FileLoc,
        origin: (PeerKey, i32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.selected != Some(origin.0) {
            return false;
        }
        let Some(message) = self.messages.iter().find(|m| m.id == origin.1) else {
            return false;
        };
        let key = loc.key();
        let is_it = |i: &Item| i.id == origin.1 && i.file().is_some_and(|f| f.key() == key);
        let message = Arc::new(message.clone());
        let opening = if let Some(item) = items::chat_item(origin.0, &message) {
            let kind = item.kind();
            let items: Vec<Item> = (self.messages.iter())
                .filter(|m| m.media_view.is_some())
                .filter_map(|m| items::chat_item(origin.0, &Arc::new(m.clone())))
                .filter(|i| i.kind() == kind)
                .collect();
            let topic = (self.thread.as_ref())
                .filter(|t| matches!(t.kind, super::threads::ThreadKind::Topic { .. }))
                .and_then(|t| t.root);
            items.iter().position(is_it).map(|index| Opening {
                items,
                index,
                feed: Some(Feed::Chat {
                    peer: origin.0,
                    topic,
                    kind,
                }),
            })
        } else {
            let items = items::inner_items(origin.0, &message);
            items.iter().position(is_it).map(|index| Opening {
                items,
                index,
                feed: None,
            })
        };
        let Some(opening) = opening else {
            return false;
        };
        self.show_media_view(opening, window, cx);
        true
    }

    /// The same for a message of a list (a profile's media, what was found): its
    /// neighbours come from the server.
    pub(super) fn open_found_media(
        &mut self,
        message: &Arc<crate::bridge::MessageItem>,
        (peer, topic): (PeerKey, Option<i32>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(item) = items::chat_item(peer, message) else {
            return false;
        };
        let kind = item.kind();
        let opening = Opening {
            items: vec![item],
            index: 0,
            feed: Some(Feed::Chat { peer, topic, kind }),
        };
        self.show_media_view(opening, window, cx);
        true
    }

    /// Somebody's userpic (`SessionController::openPhoto` with a peer).
    pub(super) fn open_portrait(
        &mut self,
        peer: PeerKey,
        photo: PhotoRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let portrait = Portrait {
            photo,
            date: 0,
            id: 0,
        };
        let opening = Opening {
            items: vec![items::portrait_item(peer, portrait, 0)],
            index: 0,
            feed: Some(Feed::Portraits(peer)),
        };
        self.show_media_view(opening, window, cx);
    }

    /// A video asked for by the viewer, maybe by the chat too.
    pub(super) fn media_view_stream(
        &mut self,
        key: &str,
        file: &Arc<crate::stream::StreamFile>,
        cx: &mut Context<Self>,
    ) {
        self.in_media_view(cx, |viewer, _| {
            if let Some(film) = &mut viewer.film
                && film.key == key
                && film.file.is_none()
            {
                film.file = Some(file.clone());
            }
        });
    }

    fn show_media_view(&mut self, opening: Opening, window: &mut Window, cx: &mut Context<Self>) {
        let mut opening = Some(opening);
        if let Some(handle) = self.media_view.window {
            let shown = handle.update(cx, |viewer, window, cx| {
                if let Some(opening) = opening.take() {
                    viewer.open(opening);
                }
                window.activate_window();
                cx.notify();
            });
            if shown.is_ok() {
                return;
            }
            self.media_view.window = None;
        }
        let Some(opening) = opening else { return };
        let demo = self.accounts.read(cx).is_demo();
        let place = std::fs::read_to_string(placement_path(demo))
            .ok()
            .and_then(|text| Placement::decode(&text))
            .unwrap_or(Placement {
                windowed: false,
                bounds: None,
            });
        let main = cx.entity().downgrade();
        let main_window = Some(window.window_handle());
        let commands = self.commands.clone();
        let display = window.display(cx).map(|d| (d.id(), d.bounds()));
        // (A new window is drawn at once: it reads this view, which is being updated.)
        cx.defer(move |cx| {
            let weak = main.clone();
            let opened = open_window(place, display, cx, move |window, cx| {
                // Another account is shown: its view goes, and the viewer with it.
                if let Some(main) = weak.upgrade() {
                    window
                        .observe_release(&main, cx, |_, window, _| window.remove_window())
                        .detach();
                }
                Viewer {
                    main: weak,
                    main_window,
                    commands,
                    demo,
                    focus: cx.focus_handle(),
                    place,
                    items: Vec::new(),
                    index: 0,
                    feed: None,
                    first: None,
                    total: 0,
                    asked: HashSet::new(),
                    since: Instant::now(),
                    pictures: HashMap::new(),
                    wanted: HashSet::new(),
                    failed: HashSet::new(),
                    progress: HashMap::new(),
                    blurred: HashMap::new(),
                    turned: None,
                    film: None,
                    bar: None,
                    slide: None,
                    volume: crate::app_settings::video_volume(),
                    last_volume: match crate::app_settings::video_volume() {
                        0. => 0.9,
                        volume => volume,
                    },
                    full_video: false,
                    speed: crate::app_settings::video_speed(),
                    speed_menu: None,
                    speed_turn: Simple::new(0., 0., 0., linear),
                    boost: speed::Boost::default(),
                    quality: Quality::default(),
                    stepped: None,
                    dropped: Vec::new(),
                    rotations: HashMap::new(),
                    flip: (false, false),
                    geometry: None,
                    moving: None,
                    thumbs: Thumbs::default(),
                    thumbs_stale: true,
                    small: HashMap::new(),
                    ring: None,
                    ticking: false,
                    controls: Simple::new(1., 1., 0., linear),
                    controls_shown: true,
                    hide_timer: 0,
                    over: Over::None,
                    down: Over::None,
                    levels: HashMap::new(),
                    pressed: None,
                    last_action: None,
                    last_mouse: Some(window.mouse_position()),
                    wheel: 0.,
                    menu: None,
                    saved: None,
                    caption: view::Caption::default(),
                    places: view::Places::default(),
                    from: None,
                }
            });
            match opened {
                Ok(handle) => {
                    let _ = handle.update(cx, |viewer, window, cx| {
                        window.focus(&viewer.focus);
                        viewer.open(opening);
                        viewer.activate_controls(cx);
                        window.activate_window();
                        cx.notify();
                    });
                    let _ = main.update(cx, |this, _| this.media_view.window = Some(handle));
                }
                Err(e) => tracing::warn!("media viewer: {e}"),
            }
        });
    }

    /// The viewer, if it is open. It must not look at this view meanwhile.
    fn in_media_view(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Viewer, &mut Context<Viewer>),
    ) {
        if let Some(handle) = self.media_view.window {
            let told = handle.update(cx, |viewer, _, cx| {
                f(viewer, cx);
                cx.notify();
            });
            if told.is_err() {
                self.media_view.window = None;
            }
        }
    }

    pub(super) fn media_view_answered(&mut self, answer: Answer, cx: &mut Context<Self>) {
        self.in_media_view(cx, |viewer, _| viewer.answered(answer));
    }

    /// A file is coming, or did not come (`None`).
    pub(super) fn media_view_loading(
        &mut self,
        key: &str,
        loaded: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.in_media_view(cx, |viewer, _| {
            let film = viewer.film.as_ref().is_some_and(|f| f.key == key);
            if film || viewer.wanted.contains(key) {
                match loaded {
                    Some(loaded) => {
                        viewer.progress.insert(key.to_string(), loaded);
                    }
                    None => {
                        viewer.wanted.remove(key);
                        viewer.failed.insert(key.to_string());
                    }
                }
            }
        });
    }
}

fn open_window(
    place: Placement,
    display: Option<(gpui::DisplayId, Bounds<Pixels>)>,
    cx: &mut App,
    make: impl FnOnce(&mut Window, &mut Context<Viewer>) -> Viewer + 'static,
) -> gpui::Result<WindowHandle<Viewer>> {
    let logical = |v: f32| gpui::px(v);
    let screen = display.as_ref().map(|d| d.1);
    // `mediaviewDefaultLeft`, `...Top`, `...Width`, `...Height`.
    let (left, top) = screen.map_or((0., 0.), |s| (s.origin.x.into(), s.origin.y.into()));
    let default = (left + lg(160.), top + lg(120.), lg(800.), lg(600.));
    let on_screen = |b: &(f32, f32, f32, f32)| {
        let grip = Bounds::new(
            point(logical(b.0), logical(b.1)),
            size(logical(200.), logical(24.)),
        );
        cx.displays().iter().any(|d| d.bounds().intersects(&grip))
    };
    let (x, y, w, h) = place
        .bounds
        .filter(|b| place.windowed && on_screen(b))
        .unwrap_or(default);
    let bounds = Bounds::new(point(logical(x), logical(y)), size(logical(w), logical(h)));
    let options = WindowOptions {
        window_bounds: Some(if place.windowed {
            WindowBounds::Windowed(bounds)
        } else {
            WindowBounds::Fullscreen(bounds)
        }),
        display_id: display.map(|d| d.0),
        window_min_size: Some(size(gpui::px(lg(480.)), gpui::px(lg(360.)))),
        titlebar: Some(TitlebarOptions {
            title: Some("Media viewer".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        // (See `tray_menu::open`: what is behind shows through.)
        window_background: WindowBackgroundAppearance::Opaque,
        app_id: Some("naomirust-desktop".into()),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        #[cfg(windows)]
        crate::tray_menu::no_frame(window);
        cx.new(|cx| make(window, cx))
    })
}

impl Viewer {
    // ----- What is shown -----

    fn open(&mut self, opening: Opening) {
        let same = (self.items.get(self.index))
            .zip(opening.items.get(opening.index))
            .is_some_and(|(a, b)| a.peer == b.peer && a.media_id() == b.media_id());
        if same && self.feed == opening.feed {
            return;
        }
        self.items = opening.items;
        self.feed = opening.feed;
        self.first = self.feed.is_none().then_some(0);
        self.total = if self.feed.is_none() {
            self.items.len()
        } else {
            0
        };
        self.asked.clear();
        self.thumbs.clear();
        self.show(opening.index);
    }

    fn show(&mut self, index: usize) {
        self.index = index.min(self.items.len().saturating_sub(1));
        self.since = Instant::now();
        self.flip = (false, false);
        self.geometry = None;
        self.moving = None;
        self.pressed = None;
        self.slide = None;
        self.full_video = false;
        self.from = None;
        self.caption = view::Caption::default();
        self.thumbs_stale = true;
        self.load_pages();
        self.load_pictures();
        self.start_film();
    }

    /// The GIF or the video shown now plays; another one is let go.
    fn start_film(&mut self) {
        let doc = (self.current()).and_then(|i| i.film()).cloned();
        let sent = doc.as_ref().map(|doc| doc.file().key());
        if self.film.as_ref().map(|f| &f.sent) == sent.as_ref() {
            return;
        }
        self.stop_boost();
        self.hide_speed_menu();
        if let Some(film) = self.film.take() {
            let shown = film.play.and_then(|p| p.shown());
            self.dropped.extend(shown.or(film.before).map(|s| s.0));
        }
        if let (Some(doc), Some(sent)) = (doc, sent) {
            // `initialPlaybackVideoQuality`: what is here already plays as it was sent.
            self.quality = if crate::downloads::known(&sent) {
                Quality {
                    manual: true,
                    height: doc.w.min(doc.h).max(0) as u32,
                    original: true,
                }
            } else {
                Quality::decode(crate::app_settings::video_quality())
            };
            let chosen = quality::choose(&doc, self.quality).clone();
            self.film = Some(Film {
                sent,
                key: chosen.file().key(),
                chosen,
                from: Duration::ZERO,
                paused: false,
                before: None,
                speed: quality::Speed::default(),
                file: None,
                play: None,
                waits: None,
                asked: false,
            });
        }
    }

    /// `applyVideoQuality`: the same video goes on from another file.
    fn set_quality(&mut self, quality: Quality, cx: &mut Context<Self>) {
        if self.quality == quality {
            return;
        }
        self.quality = quality;
        crate::app_settings::set_video_quality(quality.encode());
        let doc = (self.current()).and_then(|i| i.film());
        if let Some(chosen) = doc.map(|doc| quality::choose(doc, quality).clone()) {
            self.play_file(chosen);
            cx.notify();
        }
    }

    /// The file as it was sent, when another quality can't be played.
    fn play_sent(&mut self) {
        if let Some(doc) = self.current().and_then(|i| i.film()).cloned() {
            self.quality = Quality {
                manual: true,
                height: doc.w.min(doc.h).max(0) as u32,
                original: true,
            };
            self.play_file(doc);
        }
    }

    fn play_file(&mut self, chosen: DocRef) {
        let key = chosen.file().key();
        let Some(film) = self.film.take_if(|f| f.key != key) else {
            return;
        };
        let (mut from, mut paused, mut before) = (film.from, film.paused, film.before);
        if let Some(play) = film.play {
            if let Play::Movie(movie) = &play
                && !movie.failed()
            {
                (from, paused) = (movie.position(), !movie.playing());
            }
            if let Some(frame) = play.shown() {
                self.dropped.extend(before.replace(frame).map(|b| b.0));
            }
        }
        self.film = Some(Film {
            sent: film.sent,
            key,
            chosen,
            from,
            paused,
            before,
            speed: quality::Speed::default(),
            file: None,
            play: None,
            waits: None,
            asked: false,
        });
    }

    /// Without a quality chosen by hand the speed of the download decides.
    fn follow_speed(&mut self, cx: &mut Context<Self>) {
        let speed = self.playing_speed();
        if self.quality.manual {
            return;
        }
        let Some(doc) = self.current().and_then(|i| i.film()).cloned() else {
            return;
        };
        let Some(film) = self.film.as_mut().filter(|_| !doc.qualities.is_empty()) else {
            return;
        };
        let (Some(file), Some(play)) = (&film.file, &film.play) else {
            return;
        };
        if file.is_complete() {
            return;
        }
        let Some(coming) = film.speed.measure(Instant::now(), file.loaded()) else {
            return;
        };
        let course = quality::Course {
            coming,
            waits: play.waits_long(&mut film.waits),
            ahead: file.ahead(),
            length: film.chosen.duration,
            speed,
        };
        let height = quality::switch(&doc, &film.chosen, course);
        if let Some(height) = height.filter(|h| *h != self.quality.height) {
            self.set_quality(Quality::auto(height), cx);
        }
    }

    fn current(&self) -> Option<&Item> {
        self.items.get(self.index)
    }

    fn can_step(&self, delta: i32) -> bool {
        (self.index as i32 + delta) >= 0 && self.index as i32 + delta < self.items.len() as i32
    }

    /// `moveToNext`.
    fn step(&mut self, delta: i32) -> bool {
        if !self.can_step(delta) {
            return false;
        }
        self.show((self.index as i32 + delta) as usize);
        true
    }

    /// Asks for what is beyond the known ones once their end is near.
    fn load_pages(&mut self) {
        let (peer, topic, kind) = match self.feed {
            Some(Feed::Chat { peer, topic, kind }) => (peer, topic, kind),
            Some(Feed::Portraits(peer)) => return self.load_portraits(peer),
            None => return,
        };
        let mut ids = Vec::new();
        if self.first.is_none() {
            ids.extend(self.current().map(|i| i.id));
        }
        if let Some(first) = self.first {
            if first > 0 && self.index < PAGE_AHEAD {
                ids.extend(self.items.first().map(|i| i.id));
            }
            if first + self.items.len() < self.total && self.items.len() - self.index <= PAGE_AHEAD
            {
                ids.extend(self.items.last().map(|i| i.id));
            }
        }
        for id in ids {
            if self.asked.insert(id) {
                let _ = self.commands.send(Command::MediaView(Request::Around {
                    peer,
                    topic,
                    kind,
                    id,
                }));
            }
        }
    }

    /// The same for profile photos: a user's end is the last one, a chat's the first.
    fn load_portraits(&mut self, peer: PeerKey) {
        let known = self.portraits_known();
        let user = peer.kind == PeerKind::User;
        let left = if user {
            self.items.len() - self.index
        } else {
            self.index
        };
        let more = match self.first {
            None => true,
            Some(first) if user => first + self.items.len() < self.total && left <= PAGE_AHEAD,
            Some(first) => first > 0 && left <= PAGE_AHEAD,
        };
        let known = if self.first.is_none() { 0 } else { known };
        if more && self.asked.insert(known as i32) {
            let before = if known == 0 {
                0
            } else {
                self.items.first().map_or(0, |i| i.id)
            };
            let request = Request::Portraits {
                peer,
                known,
                before,
            };
            let _ = self.commands.send(Command::MediaView(request));
        }
    }

    /// How many came from the server (the shown one may be none of them).
    fn portraits_known(&self) -> usize {
        (self.items.iter()).filter(|i| i.part != usize::MAX).count()
    }

    /// The shown picture and its neighbours; those farther away are let go.
    fn load_pictures(&mut self) {
        let from = self.index.saturating_sub(PRELOAD);
        let till = (self.index + PRELOAD + 1).min(self.items.len());
        let together = items::together(&self.items, self.index);
        let mut near: Vec<usize> = (from..till).chain(together).collect();
        near.sort_by_key(|i| i.abs_diff(self.index));
        near.dedup();
        near.truncate(2 * PRELOAD + 1 + 10);
        let mut keep = HashSet::new();
        for i in near {
            let item = &self.items[i];
            if item.film().is_some() {
                continue;
            }
            let Some(loc) = item.file() else { continue };
            let key = loc.key();
            keep.insert(key.clone());
            let have = self.pictures.get(&key).is_some_and(|p| p.full);
            if !have && !self.failed.contains(&key) && self.wanted.insert(key) {
                let origin = (item.message.is_some()).then_some((item.peer, item.id));
                let request = Request::Picture(loc, origin);
                let _ = self.commands.send(Command::MediaView(request));
            }
        }
        let dropped = &mut self.dropped;
        self.pictures.retain(|key, p| {
            let kept = keep.contains(key);
            if !kept {
                dropped.push(p.image.clone());
            }
            kept
        });
    }

    fn answered(&mut self, answer: Answer) {
        match answer {
            Answer::Picture { key, image, size } => {
                self.wanted.remove(&key);
                self.progress.remove(&key);
                let picture = Picture {
                    image,
                    size,
                    full: true,
                };
                if let Some(old) = self.pictures.insert(key, picture) {
                    self.dropped.push(old.image);
                }
            }
            // Asked for again at the next step.
            Answer::NotFound { peer, id } => {
                if matches!(self.feed, Some(Feed::Chat { peer: p, .. }) if p == peer) {
                    self.asked.remove(&id);
                }
            }
            Answer::Portraits {
                peer,
                known,
                list,
                total,
            } => {
                if self.feed != Some(Feed::Portraits(peer)) {
                    return;
                }
                if list.is_empty() {
                    return;
                }
                let came = (known, list);
                self.index = items::merge_portraits(&mut self.items, self.index, peer, came);
                let own = self.items.len() - self.portraits_known();
                self.total = total.max(self.items.len() - own) + own;
                self.first = Some(if peer.kind == PeerKind::User {
                    0
                } else {
                    self.total - self.items.len()
                });
                self.thumbs_stale = true;
                self.load_pages();
                self.load_pictures();
            }
            Answer::Around {
                peer,
                kind,
                id,
                list,
                first,
                total,
            } => {
                let ours = |f: &Feed| matches!(f, Feed::Chat { peer: p, kind: k, .. } if (*p, *k) == (peer, kind));
                if !self.feed.as_ref().is_some_and(ours) {
                    return;
                }
                // Where the message it was asked for stands among all.
                let place = (list.iter().position(|m| m.id == id)).zip(first);
                let Some(shown) = self.current().map(Item::key) else {
                    return;
                };
                let came = (list.iter())
                    .filter_map(|m| items::chat_item(peer, m))
                    .collect();
                if !items::merge(&mut self.items, came) {
                    return;
                }
                let at = |key: (i32, usize)| self.items.iter().position(|i| i.key() == key);
                self.index = at(shown).unwrap_or(0);
                if let Some((place, first)) = place
                    && let Some(own) = at((id, 0))
                {
                    self.first = (first + place).checked_sub(own);
                    self.total = total;
                }
                self.thumbs_stale = true;
                self.load_pages();
                self.load_pictures();
            }
        }
    }

    /// The message's number among all, from 1, and how many there are.
    fn number(&self) -> Option<(usize, usize)> {
        let n = self.first? + self.index;
        (self.total > 1 && n < self.total).then_some((n + 1, self.total))
    }

    // ----- Zoom and rotation -----

    fn rotation(&self) -> i32 {
        self.current()
            .and_then(|i| self.rotations.get(&i.media_id()))
            .copied()
            .unwrap_or(0)
    }

    /// Where the picture is drawn now.
    fn shown(&self) -> Option<Shown> {
        let to = self.geometry?.shown(self.rotation());
        Some(match &self.moving {
            Some((from, t)) if t.animating() => geometry::between(*from, to, t.value()),
            _ => to,
        })
    }

    fn zoom(&mut self, change: impl FnOnce(&mut Geometry) -> bool) {
        if self.full_video {
            return;
        }
        let from = self.shown();
        if let Some(g) = &mut self.geometry
            && change(g)
        {
            self.moving = from.map(|f| (f, Simple::new(0., 1., MOVE_MS, linear)));
        }
    }

    /// `playbackControlsRotate`: a quarter to the left, fitted anew.
    fn rotate(&mut self) {
        let from = self.shown();
        let Some(id) = self.current().map(Item::media_id) else {
            return;
        };
        let rotation = (self.rotation() + 270) % 360;
        self.rotations.insert(id, rotation);
        self.geometry = None;
        self.moving = from.map(|f| (f, Simple::new(0., 1., MOVE_MS, linear)));
    }

    // ----- Controls -----

    fn level(&self, over: Over) -> f32 {
        if over == Over::None {
            return 0.;
        }
        let rest = f32::from(u8::from(self.over == over));
        self.levels.get(&over).map_or(rest, Simple::value)
    }

    fn set_over(&mut self, over: Over) {
        if self.over == over {
            return;
        }
        for (what, to) in [(self.over, 0.), (over, 1.)] {
            if what != Over::None {
                let from = self.level(what);
                self.levels
                    .insert(what, Simple::new(from, to, OVER_MS, linear));
            }
        }
        self.over = over;
    }

    fn show_controls(&mut self, shown: bool) {
        if self.controls_shown != shown {
            self.controls_shown = shown;
            let (to, ms) = if shown { (1., SHOW_MS) } else { (0., HIDE_MS) };
            self.controls = Simple::new(self.controls.value(), to, ms, linear);
        }
    }

    /// `activateControls`: shown, and hidden again after a while without the mouse.
    fn activate_controls(&mut self, cx: &mut Context<Self>) {
        self.show_controls(true);
        self.hide_timer += 1;
        let timer = self.hide_timer;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(WAIT_HIDE_MS))
                .await;
            let _ = this.update(cx, |this, cx| {
                let held = this.pressed.is_some() || this.slide.is_some() || this.speed_menu_open();
                if this.hide_timer == timer && this.menu.is_none() && !held {
                    this.show_controls(false);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ----- The mouse -----

    fn mouse_moved(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        // (Windows tells of moves when something under the mouse changes too.)
        if self.last_mouse == Some(at) {
            return;
        }
        self.last_mouse = Some(at);
        self.bar_dragged(at);
        self.boost_moved(at.x);
        self.update_over(at);
        self.speed_menu_moved(at);
        if self
            .last_action
            .is_some_and(|l| distance(at, l) >= SINCE_ACTION)
        {
            self.last_action = None;
        }
        if let (Some(press), Some(g)) = (&mut self.pressed, &mut self.geometry) {
            if press.dragging.is_none() && distance(at, press.at) >= DRAG_DISTANCE {
                let from = (press.at.x.into(), press.at.y.into());
                press.dragging = Some(g.contains(from));
            }
            if press.dragging == Some(true) {
                g.drag_to(
                    press.start.0 + f32::from(at.x - press.at.x),
                    press.start.1 + f32::from(at.y - press.at.y),
                );
                self.moving = None;
            }
        }
        self.activate_controls(cx);
        cx.notify();
    }

    fn update_over(&mut self, at: Point<Pixels>) {
        if self.pressed.is_none() && self.slide.is_none() {
            let over = self.places.over(at);
            let over = match over {
                Over::Left if !self.can_step(-1) => Over::None,
                Over::Right if !self.can_step(1) => Over::None,
                Over::Save if !self.can_save() => Over::None,
                over => over,
            };
            self.set_over(over);
        }
    }

    fn mouse_pressed(&mut self, at: Point<Pixels>, clicks: usize, cx: &mut Context<Self>) {
        self.update_over(at);
        self.down = Over::None;
        // `handleDoubleClick`: its first click paused or resumed it.
        let twice = clicks == 2 && self.over == Over::Video;
        if twice {
            self.stop_boost();
            self.toggle_full_video(cx);
            self.toggle_playing(cx);
        }
        if twice || self.bar_pressed(self.over, at) {
            self.activate_controls(cx);
            cx.notify();
            return;
        }
        let stepped = match self.over {
            Over::Left => self.step(-1),
            Over::Right => self.step(1),
            _ => false,
        };
        if stepped {
            self.last_action = Some(at);
        } else if matches!(self.over, Over::None | Over::Left | Over::Right) {
            let start = self.geometry.map_or((0., 0.), |g| {
                let (x, y, ..) = g.rect();
                (x, y)
            });
            self.pressed = Some(Press {
                at,
                start,
                dragging: None,
            });
        } else {
            self.down = self.over;
            if self.over == Over::Video {
                self.boost_held(Some(at.x), cx);
            }
        }
        self.activate_controls(cx);
        cx.notify();
    }

    fn mouse_released(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.bar_released(at, cx) {
            self.update_over(at);
            self.activate_controls(cx);
            cx.notify();
            return;
        }
        let pressed = self.pressed.take();
        self.update_over(at);
        let mut down = std::mem::take(&mut self.down);
        // (Held longer it sped the video up.)
        if down == Over::Video && !self.boost_released(true) && self.movie().is_some() {
            down = Over::None;
        }
        if down != Over::None && down == self.over {
            self.control_clicked(down, window, cx);
        } else if let Some(press) = pressed
            && press.dragging.is_none()
            && !self.place.windowed
            && f32::from(at.y) > lg(TITLE_HEIGHT)
            && (self.last_action).is_none_or(|l| distance(at, l) >= SINCE_ACTION)
        {
            self.close(window, cx);
            return;
        }
        self.activate_controls(cx);
        cx.notify();
    }

    fn control_clicked(&mut self, over: Over, window: &mut Window, cx: &mut Context<Self>) {
        match over {
            Over::None | Over::Left | Over::Right => {}
            Over::Seek | Over::Volume | Over::Bar | Over::SpeedMenu => {}
            Over::Speed => self.show_speed_menu(),
            Over::Video | Over::Play => self.toggle_playing(cx),
            Over::Sound => {
                self.toggle_sound();
                crate::app_settings::set_video_volume(self.volume);
            }
            Over::FullVideo => self.toggle_full_video(cx),
            Over::Header => self.act(ViewAct::ViewAll, window, cx),
            Over::Name => {
                if let Some((_, Some(peer))) = self.from.clone() {
                    self.leave(!self.place.windowed, window, cx, move |main, _, cx| {
                        main.show_peer_info(peer, cx);
                    });
                }
            }
            Over::Date => self.act(ViewAct::GoTo, window, cx),
            Over::Save => self.save(cx),
            Over::Rotate => self.rotate(),
            Over::More => self.open_menu(None, window, cx),
            Over::Minimize => window.minimize_window(),
            Over::Resize => self.toggle_windowed(window),
            Over::Close => self.close(window, cx),
        }
    }

    fn wheel(&mut self, at: Point<Pixels>, lines: f32, control: bool, cx: &mut Context<Self>) {
        self.wheel += lines;
        if self.wheel.abs() < 1. {
            return;
        }
        let up = std::mem::take(&mut self.wheel) > 0.;
        if control {
            let anchor = Some((at.x.into(), at.y.into()));
            self.zoom(|g| {
                if up {
                    g.zoom_in(anchor)
                } else {
                    g.zoom_out(anchor)
                }
            });
        } else {
            self.step(if up { -1 } else { 1 });
            self.activate_controls(cx);
        }
        cx.notify();
    }

    // ----- Keys -----

    /// A video's keys (`handleKeyPress`, `filterApplicationEvent`); `false`: not one.
    fn video_key(&mut self, e: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if !self.has_bar() || self.menu.is_some() {
            return false;
        }
        let m = &e.keystroke.modifiers;
        let (control, other) = (m.control, m.control || m.alt);
        match e.keystroke.key.as_str() {
            "enter" if other => self.toggle_full_video(cx),
            "f" | "а" if control => self.toggle_full_video(cx),
            "k" | "л" if !other => self.toggle_playing(cx),
            "space" if e.is_held => {}
            // (A short one pauses as it goes up.)
            "space" if !other => self.boost_held(None, cx),
            "j" | "о" if !other => self.seek_by(-10, cx),
            "l" | "д" if !other => self.seek_by(10, cx),
            key @ ("." | "ю" | "," | "б")
                if !other && self.movie().is_some_and(|m| !m.playing()) =>
            {
                let soon = self.stepped.is_some_and(|t| t.elapsed() < FRAME_STEP);
                if !(e.is_held && soon) {
                    self.stepped = Some(Instant::now());
                    if let Some(movie) = self.movie_mut() {
                        movie.step(matches!(key, "." | "ю"));
                    }
                    self.activate_controls(cx);
                }
            }
            "escape" if self.full_video => self.toggle_full_video(cx),
            "left" if self.full_video && !control => self.seek_by(-5, cx),
            "right" if self.full_video && !control => self.seek_by(5, cx),
            key if self.full_video && !control => {
                if let Ok(tenth @ 0..=9) = key.parse::<u8>() {
                    self.seek_to(f32::from(tenth) / 10., cx);
                }
            }
            _ if self.full_video => {}
            "enter" => self.toggle_playing(cx),
            _ => return false,
        }
        true
    }

    fn key_released(&mut self, e: &gpui::KeyUpEvent, cx: &mut Context<Self>) {
        if e.keystroke.key == "space" && self.has_bar() {
            if self.boost_released(false) {
                self.toggle_playing(cx);
            }
            cx.notify();
        }
    }

    fn key_pressed(&mut self, e: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.video_key(e, cx) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let key = e.keystroke.key.as_str();
        if key == "escape" {
            match &mut self.menu {
                Some(menu) if !menu.hiding() => menu.hide(),
                _ => {
                    self.close(window, cx);
                    return;
                }
            }
        } else if e.keystroke.modifiers.control {
            match key {
                "c" | "с" => self.copy(cx),
                "s" | "ы" => self.act(ViewAct::SaveAs, window, cx),
                "+" | "=" | "*" | "]" | "ъ" => self.zoom(|g| g.zoom_in(None)),
                "-" | "_" => self.zoom(|g| g.zoom_out(None)),
                _ => return,
            }
        } else {
            match key {
                "left" => {
                    self.step(-1);
                }
                "right" => {
                    self.step(1);
                }
                "h" | "р" => self.flip.0 = !self.flip.0,
                "v" | "м" => self.flip.1 = !self.flip.1,
                _ => return,
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    // ----- Actions -----

    /// The picture at its full size, or the frame of what plays.
    fn full_picture(&self) -> Option<Arc<RenderImage>> {
        if let Some(film) = &self.film {
            return film.play.as_ref()?.shown().map(|s| s.0);
        }
        let key = self.current()?.file()?.key();
        let full = self.pictures.get(&key).filter(|p| p.full);
        full.map(|p| p.image.clone())
    }

    fn can_save(&self) -> bool {
        let Some(item) = self.current() else {
            return false;
        };
        !item.restricted() && (item.film().is_some() || self.full_picture().is_some())
    }

    /// The pictures have a page of their own in the profile (`computeOverviewType`).
    fn has_overview(&self) -> bool {
        matches!(
            self.feed,
            Some(Feed::Chat {
                kind: Kind::PhotoVideo,
                ..
            })
        )
    }

    /// Does something in the main window, closing the viewer first if `close`.
    fn leave(
        &mut self,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
    ) {
        let (main, handle) = (self.main.clone(), self.main_window);
        if close {
            self.close(window, cx);
        }
        // (Not now: the main view may look at this one.)
        cx.defer(move |cx| {
            let Some(handle) = handle else { return };
            let _ = handle.update(cx, |_, window, cx| {
                window.activate_window();
                let _ = main.update(cx, |main, cx| f(main, window, cx));
            });
        });
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remember_place(window);
        window.remove_window();
        let handle = self.main_window;
        cx.defer(move |cx| {
            if let Some(handle) = handle {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
            }
        });
    }

    /// `savePosition`.
    fn remember_place(&mut self, window: &Window) {
        if self.place.windowed
            && let WindowBounds::Windowed(b) = window.window_bounds()
        {
            self.place.bounds = Some((
                b.origin.x.into(),
                b.origin.y.into(),
                b.size.width.into(),
                b.size.height.into(),
            ));
        }
        let path = placement_path(self.demo);
        if let Err(e) = tdr_api::write_atomic(&path, self.place.encode().as_bytes()) {
            tracing::warn!("media viewer's place: {e}");
        }
    }

    /// `toggleFullScreen`.
    fn toggle_windowed(&mut self, window: &mut Window) {
        self.remember_place(window);
        self.place.windowed = !self.place.windowed;
        window.toggle_fullscreen();
        self.set_over(Over::None);
        let path = placement_path(self.demo);
        let _ = tdr_api::write_atomic(&path, self.place.encode().as_bytes());
    }

    fn open_menu(
        &mut self,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entries = self.entries(cx);
        if entries.is_empty() {
            return;
        }
        // `mediaviewDropdownMenu` keeps 10 px around it for its shadow.
        let corner = window.viewport_size();
        let gap = gpui::px(lg(10.));
        let corner = point(corner.width - gap, corner.height - gap);
        self.menu = Some(PopupMenu::new(entries, true, at.unwrap_or(corner)));
        cx.notify();
    }

    /// `fillContextMenuActions`.
    fn entries(&self, cx: &App) -> Vec<Entry> {
        let Some(item) = self.current() else {
            return Vec::new();
        };
        let act = |label: &str, icon, act| Entry::action(label, icon, MenuAction::MediaView(act));
        let allowed = !item.restricted();
        let message = item.message.as_ref().filter(|m| m.id > 0);
        let mut e = Vec::new();
        if item.id > 0 {
            e.push(act("Go To Message", Icon::MenuShowInChat, ViewAct::GoTo));
        }
        if allowed && self.full_picture().is_some() {
            let label = match item.film() {
                Some(_) => "Copy Frame",
                None => "Copy",
            };
            e.push(act(label, Icon::MenuCopy, ViewAct::Copy));
        }
        if allowed && message.is_some() {
            e.push(act("Forward", Icon::MenuForward, ViewAct::Forward));
        }
        let can_delete = (self.main.upgrade().zip(message))
            .is_some_and(|(main, m)| main.read(cx).row_can_delete(item.peer, m));
        if can_delete {
            e.push(act("Delete", Icon::MenuDelete, ViewAct::Delete));
        }
        if allowed {
            e.push(act("Save As...", Icon::MenuDownload, ViewAct::SaveAs));
        }
        if self.has_overview() {
            let label = if item.is_video() {
                "View all files"
            } else {
                "View all photos"
            };
            e.push(act(label, Icon::MenuAllMedia, ViewAct::ViewAll));
        }
        e
    }

    fn act(&mut self, act: ViewAct, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.current().cloned() else {
            return;
        };
        match act {
            // (A user's photo is in no message.)
            ViewAct::GoTo if item.id <= 0 => {}
            ViewAct::GoTo => self.leave(true, window, cx, move |main, window, cx| {
                main.layers.hide_all();
                main.show_message(item.peer, item.id, window, cx);
                cx.notify();
            }),
            ViewAct::Copy => self.copy(cx),
            ViewAct::Forward => self.leave(true, window, cx, move |main, window, cx| {
                if let Some(message) = &item.message {
                    main.forward_items(item.peer, vec![(**message).clone()], window, cx);
                }
            }),
            ViewAct::Delete => self.leave(true, window, cx, move |main, _, cx| {
                if let Some(message) = &item.message {
                    main.delete_found_message(item.peer, message, cx);
                }
                cx.notify();
            }),
            ViewAct::SaveAs => self.save_as(&item, cx),
            ViewAct::ViewAll => {
                if self.has_overview() {
                    let close = !self.place.windowed;
                    self.leave(close, window, cx, move |main, _, cx| {
                        main.show_photos_of(item.peer, item.is_video(), cx);
                    });
                }
            }
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if self.current().is_none_or(Item::restricted) {
            return;
        }
        let Some(image) = self.full_picture() else {
            return;
        };
        let made = cx
            .background_executor()
            .spawn(async move { clipboard::prepare(&image) });
        cx.spawn(async move |_, cx| {
            if let Some(copied) = made.await {
                let _ = cx.update(|cx| clipboard::write(copied, cx));
            }
        })
        .detach();
    }

    /// `downloadMedia`: into the Downloads folder, with a note about it.
    fn save(&mut self, cx: &mut Context<Self>) {
        if !self.can_save() {
            return;
        }
        let Some((item, loc)) = self.current().and_then(|i| Some((i, i.file()?))) else {
            return;
        };
        let folder = data::folder(self.demo);
        let _ = std::fs::create_dir_all(&folder);
        let name = item.file_name();
        // (A file's download shows in the main window.)
        let film = item.film().is_some();
        let path = free_path(&folder, &name);
        let _ = self.commands.send(Command::Download {
            loc,
            origin: (item.peer, item.id),
            save_as: Some(path.clone()),
        });
        self.saved = (!film).then(|| Saved {
            since: Instant::now(),
            path,
        });
        cx.notify();
    }

    fn save_as(&mut self, item: &Item, cx: &mut Context<Self>) {
        if item.restricted() {
            return;
        }
        let Some(loc) = item.file() else { return };
        let folder = data::folder(self.demo);
        let _ = std::fs::create_dir_all(&folder);
        let name = item.file_name();
        let chosen = cx.prompt_for_new_path(&folder, Some(&name));
        let origin = (item.peer, item.id);
        let commands = self.commands.clone();
        cx.spawn(async move |_, _| {
            if let Ok(Ok(Some(path))) = chosen.await {
                let _ = commands.send(Command::Download {
                    loc,
                    origin,
                    save_as: Some(path),
                });
            }
        })
        .detach();
    }
}

fn distance(a: Point<Pixels>, b: Point<Pixels>) -> f32 {
    f32::from(a.x - b.x).abs() + f32::from(a.y - b.y).abs()
}

/// `name` in `folder`, or "name (2)" when it is taken (`filedialogNextFilename`).
fn free_path(folder: &Path, name: &str) -> PathBuf {
    let first = folder.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    (2..)
        .map(|n| folder.join(format!("{stem} ({n}).{ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_survives() {
        let place = Placement {
            windowed: true,
            bounds: Some((10., -20., 800., 600.)),
        };
        assert_eq!(Placement::decode(&place.encode()), Some(place));
        let full = Placement {
            windowed: false,
            bounds: None,
        };
        assert_eq!(Placement::decode(&full.encode()), Some(full));
        assert_eq!(Placement::decode("1 2 3"), None);
    }
}
