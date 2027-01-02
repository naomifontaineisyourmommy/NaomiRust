//! The bar under a video (`Media::View::PlaybackControls`): playing, seeking, volume and
//! the full screen. The mouse finds its parts in [`super::view::Places`].

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, Bounds, Context, FontWeight, IntoElement, ParentElement, Pixels, Point,
    RenderImage, Styled, Window, canvas, div, point, size,
};
use tdr_theme::{Color, Palette};

use super::movie::Movie;
use super::{Over, Viewer};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::scale::{self, lg};
use crate::ui::media::format_duration;
use crate::ui::{c, text_width};

/// `mediaviewControllerSize`, `mediaviewControllerRadius`, `mediaviewCaptionPadding.bottom()`.
const SIZE: (f32, f32) = (480., 72.);
const RADIUS: f32 = 9.;
const SKIP: f32 = 6.;
/// `mediaviewPlaybackTop`, `mediaviewPlayProgress*`.
const PLAYBACK_TOP: f32 = 49.;
const TIME_TOP: f32 = 46.;
const TIME_LEFT: f32 = 4.;
const TIME_SKIP: f32 = 10.;
const TIME_FONT: f32 = 12.;
/// `mediaviewPlayback`: the line and its handle.
const LINE: f32 = 3.;
const HANDLE: f32 = 12.;
/// `mediaviewPlayButton*`.
const PLAY: f32 = 40.;
const PLAY_TOP: f32 = 2.;
const PLAY_ICON: f32 = 8.;
/// `mediaviewPipButton`, `mediaviewVolumeToggle` and where they stand.
const BUTTON: f32 = 32.;
const BUTTON_ICON: f32 = 4.;
const BUTTONS_TOP: f32 = 6.;
const BUTTONS_RIGHT: f32 = 8.;
const BUTTONS_SKIP: f32 = 4.;
const VOLUME_LEFT: f32 = 6.;
const VOLUME_SKIP: f32 = 3.;
const VOLUME_WIDTH: f32 = 75.;
/// A wait shorter than this shows no ring.
const WAIT: Duration = Duration::from_millis(300);

/// What plays: a GIF round and round, or a video.
pub enum Play {
    Loop(crate::video::Player),
    Movie(Movie),
}

impl Play {
    pub fn shown(&self) -> Option<(Arc<RenderImage>, (u32, u32))> {
        match self {
            Play::Loop(player) => player.shown(),
            Play::Movie(movie) => movie.shown(),
        }
    }

    pub fn advance(&mut self) -> (Option<Duration>, Vec<Arc<RenderImage>>) {
        match self {
            Play::Loop(player) => player.advance(false),
            Play::Movie(movie) => movie.advance(),
        }
    }

    pub fn failed(&self) -> bool {
        match self {
            Play::Loop(player) => player.failed(),
            Play::Movie(movie) => movie.failed(),
        }
    }

    fn waits(&self) -> bool {
        match self {
            Play::Loop(player) => player.shown().is_none() || player.buffering(),
            Play::Movie(movie) => movie.shown().is_none() || (movie.playing() && movie.waits()),
        }
    }

    /// It waits for a while already. `since`: when it began to.
    pub fn waits_long(&self, since: &mut Option<std::time::Instant>) -> bool {
        if self.failed() || !self.waits() {
            *since = None;
            return false;
        }
        since.get_or_insert_with(std::time::Instant::now).elapsed() >= WAIT
    }
}

/// What the mouse holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slide {
    /// It goes on when let go, if it played (`pausedBySeek`).
    Seek {
        to: f32,
        played: bool,
    },
    Volume,
    /// The line of the speed in its menu.
    Speed,
}

/// Where the parts of the bar are, from the window's corner.
#[derive(Clone, Debug)]
pub struct Places {
    bar: Bounds<Pixels>,
    play: Bounds<Pixels>,
    seek: Bounds<Pixels>,
    sound: Bounds<Pixels>,
    volume: Bounds<Pixels>,
    full: Bounds<Pixels>,
    pip: Bounds<Pixels>,
    speed: Bounds<Pixels>,
    /// The time played and the time left, with their widths.
    times: [(String, f32); 2],
}

impl Places {
    /// The bar above `bottom` in a window `w` wide.
    fn new(w: f32, bottom: f32, times: [(String, f32); 2]) -> Places {
        let width = lg(SIZE.0).min(w - 2. * lg(SKIP)).max(0.);
        let left = ((w - width) / 2.).round();
        let top = bottom - lg(SIZE.1) - lg(SKIP);
        let at = |x: f32, y: f32, w: f32, h: f32| {
            Bounds::new(
                point(gpui::px(left + x), gpui::px(top + y)),
                size(gpui::px(w), gpui::px(h)),
            )
        };
        let (play, button) = (lg(PLAY), lg(BUTTON));
        let (edge, skip) = (lg(TIME_LEFT), lg(TIME_SKIP));
        let line = (width - 2. * edge - 4. * skip - times[0].1 - times[1].1).max(0.);
        let volume = lg(VOLUME_LEFT) + button + lg(VOLUME_SKIP);
        let volume_top = lg(BUTTONS_TOP) + (button - lg(HANDLE)) / 2.;
        Places {
            bar: at(0., 0., width, lg(SIZE.1)),
            play: at(((width - play) / 2.).round(), lg(PLAY_TOP), play, play),
            seek: at(
                edge + 2. * skip + times[0].1,
                lg(PLAYBACK_TOP),
                line,
                lg(HANDLE),
            ),
            sound: at(lg(VOLUME_LEFT), lg(BUTTONS_TOP), button, button),
            volume: at(volume, volume_top, lg(VOLUME_WIDTH), lg(HANDLE)),
            speed: at(
                width - lg(BUTTONS_RIGHT) - button,
                lg(BUTTONS_TOP),
                button,
                button,
            ),
            pip: at(
                width - lg(BUTTONS_RIGHT) - 2. * button - lg(BUTTONS_SKIP),
                lg(BUTTONS_TOP),
                button,
                button,
            ),
            full: at(
                width - lg(BUTTONS_RIGHT) - 3. * button - 2. * lg(BUTTONS_SKIP),
                lg(BUTTONS_TOP),
                button,
                button,
            ),
            times,
        }
    }

    pub fn top(&self) -> f32 {
        self.bar.origin.y.into()
    }

    pub fn speed(&self) -> Bounds<Pixels> {
        self.speed
    }

    pub fn list(&self) -> [(Over, Bounds<Pixels>); 8] {
        [
            (Over::Play, self.play),
            (Over::Seek, self.seek),
            (Over::Sound, self.sound),
            (Over::Volume, self.volume),
            (Over::FullVideo, self.full),
            (Over::Pip, self.pip),
            (Over::Speed, self.speed),
            (Over::Bar, self.bar),
        ]
    }

    /// Which part of a line is left of the mouse.
    pub fn part(&self, over: Over, at: Point<Pixels>) -> f32 {
        let line = match over {
            Over::Volume => self.volume,
            _ => self.seek,
        };
        let width = f32::from(line.size.width).max(1.);
        (f32::from(at.x - line.origin.x) / width).clamp(0., 1.)
    }
}

/// How much of the window the bar takes from below, with its margins.
pub fn taken() -> f32 {
    lg(SIZE.1) + 2. * lg(SKIP)
}

/// `MediaSlider::paintEvent`.
fn slider(
    (value, loaded): (f32, f32),
    over: f32,
    bounds: Bounds<Pixels>,
    p: &Palette,
) -> AnyElement {
    let (active, active_over) = (
        c(p.mediaview_playback_active),
        c(p.mediaview_playback_active_over),
    );
    let rest = c(p.mediaview_playback_inactive);
    let received = c(p.mediaview_playback_inactive_over);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let line = lg(LINE);
            let width = f32::from(bounds.size.width);
            let top = bounds.origin.y + (bounds.size.height - gpui::px(line)) / 2.;
            let mid = (width * value).round();
            let till = (width * loaded).round().max(mid);
            let whole = Bounds::new(
                point(bounds.origin.x, top),
                size(bounds.size.width, gpui::px(line)),
            );
            let mut part = |from: f32, till: f32, color: gpui::Rgba| {
                if till > from {
                    let clip = Bounds::new(
                        point(bounds.origin.x + gpui::px(from), bounds.origin.y),
                        size(gpui::px(till - from), bounds.size.height),
                    );
                    let mask = gpui::ContentMask { bounds: clip };
                    window.with_content_mask(Some(mask), |window| {
                        window
                            .paint_quad(gpui::fill(whole, color).corner_radii(gpui::px(line / 2.)));
                    });
                }
            };
            let played = mix(active, active_over, over);
            part(0., mid, played);
            part(mid, till, received);
            part(till, width, rest);
            // The handle grows under the mouse.
            let side = lg(HANDLE) * over;
            if side > 0. {
                let x = (mid - lg(HANDLE) / 2.).clamp(0., (width - lg(HANDLE)).max(0.))
                    + lg(HANDLE) / 2.;
                let center = point(
                    bounds.origin.x + gpui::px(x),
                    bounds.origin.y + bounds.size.height / 2.,
                );
                let half = gpui::px(side / 2.);
                let knob = Bounds::new(
                    point(center.x - half, center.y - half),
                    size(half * 2., half * 2.),
                );
                window.paint_quad(gpui::fill(knob, played).corner_radii(half));
            }
        },
    )
    .absolute()
    .left(bounds.origin.x)
    .top(bounds.origin.y)
    .w(bounds.size.width)
    .h(bounds.size.height)
    .into_any_element()
}

pub(super) fn mix(a: gpui::Rgba, b: gpui::Rgba, t: f32) -> gpui::Rgba {
    let m = |a: f32, b: f32| a + (b - a) * t;
    gpui::Rgba {
        r: m(a.r, b.r),
        g: m(a.g, b.g),
        b: m(a.b, b.b),
        a: m(a.a, b.a),
    }
}

impl Viewer {
    /// The video that plays, with the bar under it.
    pub(super) fn movie(&self) -> Option<&Movie> {
        self.film.as_ref()?.movie()
    }

    pub(super) fn movie_mut(&mut self) -> Option<&mut Movie> {
        self.film.as_mut()?.movie_mut()
    }

    /// The shown one is a video: it has the bar, also before its file comes.
    pub(super) fn has_bar(&self) -> bool {
        let failed = self.film.as_ref().is_some_and(super::Film::failed);
        self.current().is_some_and(super::Item::is_video) && !failed
    }

    /// Where it is and how long it is; while the line is held, where it is held.
    fn times(&self) -> (Duration, Duration) {
        let Some(movie) = self.movie() else {
            let length = (self.current().and_then(|i| i.film())).map_or(0., |d| d.duration);
            return (Duration::ZERO, Duration::from_secs_f64(length.max(0.)));
        };
        let length = movie.length();
        match self.slide {
            Some(Slide::Seek { to, .. }) => (length.mul_f32(to), length),
            _ => (movie.position(), length),
        }
    }

    fn time_texts(&self) -> [String; 2] {
        let (at, length) = self.times();
        let (at, length) = (at.as_secs() as i64, length.as_secs() as i64);
        [
            format_duration(at),
            format!("\u{2212}{}", format_duration((length - at).max(0))),
        ]
    }

    /// Places the bar above `bottom`.
    pub(super) fn place_bar(&mut self, w: f32, bottom: f32, window: &Window) {
        self.bar = self.has_bar().then(|| {
            let times = self.time_texts().map(|text| {
                let width = text_width(window, &text, TIME_FONT, FontWeight::SEMIBOLD);
                (text, width.ceil())
            });
            Places::new(w, bottom, times)
        });
    }

    pub(super) fn bar_element(&self, p: &Palette, window: &Window) -> Option<AnyElement> {
        let places = self.bar.as_ref()?;
        let (at, length) = self.times();
        let share = |d: Duration| {
            if length.is_zero() {
                0.
            } else {
                (d.as_secs_f32() / length.as_secs_f32()).clamp(0., 1.)
            }
        };
        let file = self.film.as_ref().and_then(|f| f.file.as_ref());
        let loaded = file.map_or(0., |f| f.loaded() as f32 / f.size().max(1) as f32);
        // How much came, between the buttons.
        let percent = (loaded > 0. && loaded < 1.).then(|| {
            let text = format!("{}%", (loaded * 100.).round());
            let font = scale::font(TIME_FONT);
            let from = places.play.origin.x + places.play.size.width;
            div()
                .absolute()
                .left(from - places.bar.origin.x)
                .top(scale::px(PLAY_TOP))
                .w(places.full.origin.x - from)
                .h(scale::px(PLAY))
                .flex()
                .items_center()
                .justify_center()
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(p.mediaview_playback_progress_fg))
                .child(text)
        });
        let bar = places.bar;
        let inside = |b: Bounds<Pixels>| Bounds::new(b.origin - bar.origin, b.size);
        let held = |over: Over, slide: bool| if slide { 1. } else { self.level(over) };
        let button = |over: Over, b: Bounds<Pixels>, glyph: Icon, skip: f32| {
            let b = inside(b);
            let level = self.level(over);
            let side = |color: Color, opacity: f32| {
                (opacity > 0.).then(|| {
                    div()
                        .absolute()
                        .left(scale::px(skip))
                        .top(scale::px(skip))
                        .opacity(opacity)
                        .child(icon(glyph, color, window))
                })
            };
            div()
                .absolute()
                .left(b.origin.x)
                .top(b.origin.y)
                .w(b.size.width)
                .h(b.size.height)
                .children(side(p.mediaview_playback_icon_fg, 1. - level))
                .children(side(p.mediaview_playback_icon_fg_over, level))
        };
        let playing = self.movie().is_none_or(Movie::playing)
            || matches!(self.slide, Some(Slide::Seek { played: true, .. }));
        let volume = self.volume;
        let sound = if volume <= 0. {
            Icon::PlayerVolumeOff
        } else if volume < 0.5 {
            Icon::PlayerVolumeSmall
        } else {
            Icon::PlayerVolumeOn
        };
        let [passed, left] = places.times.clone();
        let font = scale::font(TIME_FONT);
        let edge = lg(TIME_LEFT) + lg(TIME_SKIP);
        let time = |(text, width): (String, f32)| {
            div()
                .absolute()
                .top(scale::px(TIME_TOP))
                .w(gpui::px(width + 1.))
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(p.mediaview_playback_progress_fg))
                .child(one_line(text))
        };
        let seeking = matches!(self.slide, Some(Slide::Seek { .. }));
        let turning = self.slide == Some(Slide::Volume);
        let line = share(at);
        Some(
            div()
                .absolute()
                .left(bar.origin.x)
                .top(bar.origin.y)
                .w(bar.size.width)
                .h(bar.size.height)
                .rounded(scale::px(RADIUS))
                .bg(c(p.mediaview_save_msg_bg))
                .child(button(
                    Over::Play,
                    places.play,
                    if playing {
                        Icon::PlayerPauseBig
                    } else {
                        Icon::PlayerPlayBig
                    },
                    PLAY_ICON,
                ))
                .children(percent)
                .child(button(Over::Sound, places.sound, sound, BUTTON_ICON))
                .child(button(
                    Over::FullVideo,
                    places.full,
                    if self.full_video {
                        Icon::PlayerMinimize
                    } else {
                        Icon::PlayerFullscreen
                    },
                    BUTTON_ICON,
                ))
                .child(button(Over::Pip, places.pip, Icon::PlayerPip, BUTTON_ICON))
                .child(self.speed_button(inside(places.speed), p, window))
                .child(time(passed).left(gpui::px(edge)))
                .child(time(left).right(gpui::px(edge - 1.)))
                .child(slider(
                    (line, loaded),
                    held(Over::Seek, seeking),
                    inside(places.seek),
                    p,
                ))
                .child(slider(
                    (volume, 0.),
                    held(Over::Volume, turning),
                    inside(places.volume),
                    p,
                ))
                .into_any_element(),
        )
    }

    // ----- What it does -----

    /// `playbackPauseResume`.
    pub(super) fn toggle_playing(&mut self, cx: &mut Context<Self>) {
        if let Some(movie) = self.movie_mut() {
            movie.toggle();
        }
        self.activate_controls(cx);
    }

    /// `seekRelativeTime`, seconds.
    pub(super) fn seek_by(&mut self, seconds: i64, cx: &mut Context<Self>) {
        if let Some(movie) = self.movie_mut() {
            let by = Duration::from_secs(seconds.unsigned_abs());
            let at = movie.position();
            movie.seek(if seconds < 0 {
                at.saturating_sub(by)
            } else {
                at + by
            });
        }
        self.activate_controls(cx);
    }

    /// `restartAtProgress`.
    pub(super) fn seek_to(&mut self, part: f32, cx: &mut Context<Self>) {
        if let Some(movie) = self.movie_mut() {
            movie.seek(movie.length().mul_f32(part.clamp(0., 1.)));
        }
        self.activate_controls(cx);
    }

    pub(super) fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0., 1.);
        if self.volume > 0. {
            self.last_volume = self.volume;
        }
        let volume = f64::from(self.volume);
        if let Some(movie) = self.movie_mut() {
            movie.set_volume(volume);
        }
    }

    /// `playbackControlsVolumeToggled`.
    pub(super) fn toggle_sound(&mut self) {
        let to = if self.volume > 0. {
            0.
        } else {
            self.last_volume
        };
        let last = self.last_volume;
        self.set_volume(to);
        self.last_volume = last;
    }

    /// `playbackToggleFullScreen`.
    pub(super) fn toggle_full_video(&mut self, cx: &mut Context<Self>) {
        if self.movie().is_none() && !self.full_video {
            return;
        }
        self.full_video = !self.full_video;
        self.geometry = None;
        self.moving = None;
        self.thumbs_stale = true;
        self.activate_controls(cx);
        cx.notify();
    }

    /// The mouse goes down over the bar; `false`: it is elsewhere.
    pub(super) fn bar_pressed(&mut self, over: Over, at: Point<Pixels>) -> bool {
        let Some(places) = self.bar.clone() else {
            return false;
        };
        match over {
            Over::Seek => {
                let played = self.movie().is_some_and(Movie::playing);
                let to = places.part(over, at);
                if let Some(movie) = self.movie_mut() {
                    movie.pause();
                    self.slide = Some(Slide::Seek { to, played });
                }
            }
            Over::Volume => {
                self.slide = Some(Slide::Volume);
                self.set_volume(places.part(over, at));
            }
            Over::SpeedMenu => {
                if self.speed_menu_pressed(at) {
                    self.slide = Some(Slide::Speed);
                }
            }
            Over::Bar => {}
            _ => return false,
        }
        true
    }

    /// The mouse moves with a line held.
    pub(super) fn bar_dragged(&mut self, at: Point<Pixels>) {
        let Some(places) = self.bar.clone() else {
            return;
        };
        match &mut self.slide {
            Some(Slide::Seek { to, .. }) => *to = places.part(Over::Seek, at),
            Some(Slide::Volume) => self.set_volume(places.part(Over::Volume, at)),
            Some(Slide::Speed) => self.speed_line_moved(at),
            None => {}
        }
    }

    /// The line is let go.
    pub(super) fn bar_released(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        match self.slide.take() {
            Some(Slide::Speed) => {
                self.speed_line_released();
                true
            }
            Some(Slide::Seek { to, played }) => {
                if let Some(movie) = self.movie_mut() {
                    // (`playbackControlsSeekFinished`: one at its end plays on too.)
                    let again = played || movie.finished();
                    movie.seek(movie.length().mul_f32(to));
                    if again {
                        movie.play();
                    }
                }
                true
            }
            Some(Slide::Volume) => {
                crate::app_settings::set_video_volume(self.volume);
                true
            }
            None => self.speed_menu_released(at, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_stands_in_the_middle() {
        let times = || [(String::new(), 30.), (String::new(), 36.)];
        let places = Places::new(1000., 700., times());
        let bar = places.bar;
        assert_eq!(f32::from(bar.origin.x), ((1000. - lg(480.)) / 2.).round());
        assert_eq!(f32::from(bar.origin.y + bar.size.height), 700. - lg(6.));
        for (_, part) in places.list() {
            assert!(bar.contains(&part.origin));
        }
        let seek = places.seek;
        let middle = seek.origin + point(seek.size.width / 2., gpui::px(0.));
        assert!((places.part(Over::Seek, middle) - 0.5).abs() < 0.01);
        assert_eq!(places.part(Over::Seek, Point::default()), 0.);
        // A narrow window has a narrow bar.
        let small = Places::new(300., 700., times());
        assert_eq!(f32::from(small.bar.size.width), 300. - 2. * lg(6.));
    }
}
