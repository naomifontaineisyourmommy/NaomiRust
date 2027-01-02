//! The player in the system's overlay and by the media keys
//! (`SystemMediaControlsManager`).

use std::sync::{Arc, Mutex};

use gpui::{Context, Window};

use super::{Kind, MainView, Playing};
use crate::player::{settings, voice_date};
use crate::system_media::{self, Controls, Cover, Pressed};

#[derive(Default)]
pub(super) struct System {
    controls: Option<Controls>,
    /// It was tried to make them.
    asked: bool,
    /// What was pressed since the view was woken.
    pressed: Arc<Mutex<Vec<Pressed>>>,
}

/// The demo isn't a player of the system, unless it is asked for (`--media-keys`).
fn wanted() -> bool {
    !crate::device_settings::demo() || std::env::args().any(|a| a == "--media-keys")
}

impl MainView {
    /// What the keys act on (`ActivePlayerType`); with our two bars the one that sounded
    /// last.
    fn system_kind(&self) -> Option<Kind> {
        let there = |kind: Kind| {
            let playing = match kind {
                Kind::Voice => &self.player.voice,
                Kind::Song => &self.player.song,
            };
            playing.as_ref().is_some_and(|p| !p.stopped())
        };
        let both = [Kind::Voice, Kind::Song];
        let last = (self.player.last)
            .filter(|kind| crate::app_settings::separate_players() && there(*kind));
        last.or_else(|| both.into_iter().find(|kind| there(*kind)))
    }

    /// Before a frame: the overlay's buttons need a window.
    pub(super) fn system_tick(&mut self, window: &Window) {
        let played = self.player.voice.is_some() || self.player.song.is_some();
        if played && !std::mem::replace(&mut self.player.system.asked, true) && wanted() {
            let (pressed, wake) = (self.player.system.pressed.clone(), self.player.wake.clone());
            self.player.system.controls = Controls::new(window, move |what| {
                pressed.lock().unwrap_or_else(|e| e.into_inner()).push(what);
                if let Some(view) = &*wake.lock().unwrap_or_else(|e| e.into_inner()) {
                    let _ = view.send(());
                }
            });
        }
        self.system_sync();
    }

    /// Tells the system what plays. (Also of a window that isn't drawn.)
    pub(super) fn system_sync(&mut self) {
        if self.player.system.controls.is_none() {
            return;
        }
        let playing = self.system_kind().and_then(|kind| match kind {
            Kind::Voice => self.player.voice.as_ref(),
            Kind::Song => self.player.song.as_ref(),
        });
        let shown = playing.map(|playing| self.system_shows(playing));
        if let Some(controls) = &mut self.player.system.controls {
            controls.show(shown);
        }
    }

    fn system_shows(&self, playing: &Playing) -> system_media::Playing {
        let (track, rules) = (&playing.track, settings::rules(playing.kind));
        let doc = &track.doc;
        let (title, artist) = match playing.kind {
            Kind::Song => song_names(&doc.name, &doc.title, &doc.performer),
            Kind::Voice => match &track.item {
                Some(item) => (voice_date(item.date), track.from.clone()),
                None => ("Voice message".into(), String::new()),
            },
        };
        let cover = (playing.kind == Kind::Song).then(|| doc.thumb()).flatten();
        let cover = cover.and_then(|thumb| self.media_picture(&doc.thumb_file(thumb)));
        system_media::Playing {
            title,
            artist,
            paused: playing.paused(),
            next: playing.queue.can(track.id, true, rules),
            previous: playing.queue.can(track.id, false, rules),
            cover: cover.map(|(image, _)| Cover { key: doc.id, image }),
        }
    }

    /// The player was woken: maybe by a media key.
    pub(super) fn system_pressed(&mut self, cx: &mut Context<Self>) {
        let pressed = std::mem::take(
            &mut *(self.player.system.pressed.lock()).unwrap_or_else(|e| e.into_inner()),
        );
        for what in pressed {
            let Some(kind) = self.system_kind() else {
                return;
            };
            match what {
                Pressed::Play => self.pause(kind, false),
                Pressed::Pause => self.pause(kind, true),
                Pressed::Stop => self.player_close(kind, cx),
                Pressed::Next => self.step(kind, true, cx),
                Pressed::Previous => self.step(kind, false, cx),
            }
        }
    }
}

/// `ComputeComposedName`: the title and the performer.
fn song_names(file: &str, title: &str, performer: &str) -> (String, String) {
    let known = |name: &str| {
        if name.is_empty() {
            "Unknown Track".to_string()
        } else {
            name.to_string()
        }
    };
    if title.is_empty() && performer.is_empty() {
        (known(file), String::new())
    } else {
        (known(title), performer.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_a_song() {
        let names = |f, t, p| {
            let (title, performer) = song_names(f, t, p);
            format!("{title}|{performer}")
        };
        assert_eq!(names("a.mp3", "", ""), "a.mp3|");
        assert_eq!(names("", "", ""), "Unknown Track|");
        assert_eq!(names("a.mp3", "", "Band"), "Unknown Track|Band");
        assert_eq!(names("a.mp3", "Song", "Band"), "Song|Band");
    }
}
