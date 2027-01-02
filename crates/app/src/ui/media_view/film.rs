//! The GIF or the video that plays, whatever window shows it: the viewer or the picture
//! in picture, which take it from each other as it goes on.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{App, RenderImage, WeakEntity};
use tdr_data::media::DocRef;
use tokio::sync::mpsc::UnboundedSender;

use super::controls::Play;
use super::items::Item;
use super::movie::Movie;
use super::quality::{self, Quality};
use crate::bridge::Command;
use crate::stream::StreamFile;
use crate::ui::MainView;

/// A GIF is decoded at most this big (`kMaxDisplayImageSize`), a video at the window's
/// size or this one.
const FILM_SIDE_MAX: i32 = 4096;
const MOVIE_SIDE: f32 = 1920.;

pub type Shot = (Arc<RenderImage>, (u32, u32));

pub struct Film {
    /// The item's own file.
    pub sent: String,
    /// What plays: it, or the same in another quality.
    pub chosen: DocRef,
    pub key: String,
    /// Where it begins.
    from: Duration,
    pub paused: bool,
    /// The last frame of the quality before, until the first one comes.
    before: Option<Shot>,
    speed: quality::Speed,
    pub file: Option<Arc<StreamFile>>,
    pub play: Option<Play>,
    /// It waits for the download since then.
    waits: Option<Instant>,
    /// The bridge was asked for it.
    asked: bool,
    told: bool,
}

/// Who shows it, and how.
pub struct Shower<'a> {
    pub main: &'a WeakEntity<MainView>,
    pub commands: &'a UnboundedSender<Command>,
    pub volume: f32,
    pub speed: f64,
    /// The window's larger side, device pixels.
    pub side: f32,
    /// It and the music or a voice message pause each other.
    pub exclusive: bool,
}

/// When to look at it again.
pub enum Step {
    In(Option<Duration>),
    /// It can't be played.
    Failed,
}

/// `initialPlaybackVideoQuality`: what is here already plays as it was sent.
pub fn first_quality(doc: &DocRef) -> Quality {
    if crate::downloads::known(&doc.file().key()) {
        sent_quality(doc)
    } else {
        Quality::decode(crate::app_settings::video_quality())
    }
}

pub fn sent_quality(doc: &DocRef) -> Quality {
    Quality {
        manual: true,
        height: doc.w.min(doc.h).max(0) as u32,
        original: true,
    }
}

impl Film {
    pub fn new(doc: &DocRef, quality: Quality) -> Film {
        let chosen = quality::choose(doc, quality).clone();
        Film {
            sent: doc.file().key(),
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
            told: false,
        }
    }

    /// The same goes on from another file; the picture waits for its first one.
    pub fn switched(mut self, chosen: DocRef, dropped: &mut Vec<Arc<RenderImage>>) -> Film {
        let key = chosen.file().key();
        if self.key == key {
            return self;
        }
        if let Some(play) = self.play.take() {
            if let Play::Movie(movie) = &play
                && !movie.failed()
            {
                (self.from, self.paused) = (movie.position(), !movie.playing());
            }
            if let Some(frame) = play.shown() {
                dropped.extend(self.before.replace(frame).map(|b| b.0));
            }
        }
        Film {
            key,
            chosen,
            speed: quality::Speed::default(),
            file: None,
            waits: None,
            asked: false,
            told: false,
            ..self
        }
    }

    pub fn shown(&self) -> Option<Shot> {
        let frame = self.play.as_ref().and_then(Play::shown);
        frame.or_else(|| self.before.clone())
    }

    /// Nobody shows it anymore.
    pub fn let_go(self) -> Option<Arc<RenderImage>> {
        let shown = self.play.as_ref().and_then(Play::shown);
        shown.or(self.before).map(|s| s.0)
    }

    pub fn movie(&self) -> Option<&Movie> {
        match self.play.as_ref()? {
            Play::Movie(movie) if !movie.failed() => Some(movie),
            _ => None,
        }
    }

    pub fn movie_mut(&mut self) -> Option<&mut Movie> {
        match self.play.as_mut()? {
            Play::Movie(movie) if !movie.failed() => Some(movie),
            _ => None,
        }
    }

    /// Its saved file can't be read anymore: to be told once.
    pub fn lost(&mut self) -> bool {
        let lost = self.failed() && self.file.as_ref().is_some_and(|f| f.lost());
        lost && !std::mem::replace(&mut self.told, true)
    }

    pub fn failed(&self) -> bool {
        self.play.as_ref().is_some_and(Play::failed)
    }

    /// How much came, while it waits for more.
    pub fn loading(&mut self) -> Option<f32> {
        let waits = match &self.play {
            Some(play) => play.waits_long(&mut self.waits),
            None => true,
        };
        let loaded = self.file.as_ref().map_or(0, |f| f.loaded());
        waits.then_some(loaded as f32 / self.chosen.size.max(1) as f32)
    }

    /// Plays: asks for its file once, then goes on with its frames.
    pub fn advance(
        &mut self,
        item: &Item,
        by: &Shower,
        dropped: &mut Vec<Arc<RenderImage>>,
        cx: &App,
    ) -> Step {
        let doc = &self.chosen;
        if self.file.is_none() {
            // The chat may have it already.
            self.file = (by.main.upgrade()).and_then(|m| m.read(cx).playing_file(&self.key));
        }
        let Some(file) = self.file.clone() else {
            if !std::mem::replace(&mut self.asked, true) {
                let _ = by.commands.send(Command::StreamVideo {
                    loc: doc.file(),
                    origin: Some((item.peer, item.id)),
                    size: doc.size.max(0) as usize,
                });
            }
            return Step::In(Some(Duration::from_millis(33)));
        };
        let play = self.play.get_or_insert_with(|| {
            let side = doc.w.max(doc.h).clamp(2, FILM_SIDE_MAX) as u32;
            if !item.is_video() {
                return Play::Loop(crate::video::Player::start(file, side));
            }
            let side = side.min(by.side.max(MOVIE_SIDE) as u32);
            let length = Duration::from_secs_f64(doc.duration.max(0.));
            let mut movie = Movie::start(file, length, side, self.from, by.exclusive);
            movie.set_volume(f64::from(by.volume));
            movie.set_speed(by.speed);
            if self.paused {
                movie.pause();
            }
            Play::Movie(movie)
        });
        if let Play::Movie(movie) = play {
            movie.set_exclusive(by.exclusive);
        }
        let (next, old) = play.advance();
        dropped.extend(old);
        if play.shown().is_some() {
            dropped.extend(self.before.take().map(|b| b.0));
        }
        if play.failed() {
            Step::Failed
        } else {
            Step::In(next)
        }
    }

    /// The speed of the download asks for another quality: its height.
    pub fn follow_speed(&mut self, doc: &DocRef, asked: Quality, speed: f64) -> Option<u32> {
        if asked.manual || doc.qualities.is_empty() {
            return None;
        }
        let (Some(file), Some(play)) = (&self.file, &self.play) else {
            return None;
        };
        if file.is_complete() {
            return None;
        }
        let coming = self.speed.measure(Instant::now(), file.loaded())?;
        let course = quality::Course {
            coming,
            waits: play.waits_long(&mut self.waits),
            ahead: file.ahead(),
            length: self.chosen.duration,
            speed,
        };
        let height = quality::switch(doc, &self.chosen, course);
        height.filter(|h| *h != asked.height)
    }
}
