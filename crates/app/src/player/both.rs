//! A song and a voice message at once: who sounds and which bars there are. By default
//! as `Media::Player::Instance` and `Widget` have it, one bar for both; with "Separate
//! bars for music and voice messages" each has its own. No sound or window here.

use super::Kind;

/// What a track does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum State {
    #[default]
    Gone,
    /// Played to its end, its bar is still there.
    Stopped,
    Paused,
    Runs,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Both {
    /// Our setting: two bars, and only one of the two sounds.
    pub separate: bool,
    pub voice: State,
    pub song: State,
    /// The voice message paused the song: it goes on after it (`resumeOnVoiceEnd`).
    pub resume: bool,
    /// The one that sounded last: for the media keys.
    pub last: Kind,
}

impl Both {
    pub fn of(&self, kind: Kind) -> State {
        match kind {
            Kind::Voice => self.voice,
            Kind::Song => self.song,
        }
    }

    /// `Instance::pauseSongForVoice`.
    fn hold_song(&mut self) {
        if self.song == State::Runs {
            self.song = State::Paused;
            self.resume = true;
        }
    }

    fn hold_voice(&mut self) {
        if self.separate && self.voice == State::Runs {
            self.voice = State::Paused;
        }
    }

    /// Another track starts.
    pub fn start(&mut self, kind: Kind) {
        match kind {
            Kind::Voice => {
                self.hold_song();
                self.voice = State::Runs;
            }
            Kind::Song => {
                self.hold_voice();
                self.song = State::Runs;
                self.resume = false;
            }
        }
        self.last = kind;
    }

    /// The same one goes on (`Instance::play(type)`).
    pub fn play(&mut self, kind: Kind) {
        if self.of(kind) == State::Gone {
            return;
        }
        match kind {
            Kind::Voice => {
                // (The original leaves a song that runs under it quiet.)
                if self.separate {
                    self.hold_song();
                }
                self.voice = State::Runs;
            }
            Kind::Song => {
                self.hold_voice();
                self.song = State::Runs;
                self.resume = false;
            }
        }
        self.last = kind;
    }

    /// By the user.
    pub fn pause(&mut self, kind: Kind) {
        match kind {
            Kind::Voice if self.voice == State::Runs => self.voice = State::Paused,
            Kind::Song => {
                self.resume = false;
                if self.song == State::Runs {
                    self.song = State::Paused;
                }
            }
            Kind::Voice => {}
        }
    }

    /// It is over: closed, or the last one was played to its end.
    pub fn over(&mut self, kind: Kind) {
        match kind {
            Kind::Voice => {
                self.voice = State::Gone;
                if std::mem::take(&mut self.resume) && self.song != State::Gone {
                    self.song = State::Runs;
                    self.last = Kind::Song;
                }
            }
            Kind::Song => {
                self.song = State::Gone;
                self.resume = false;
            }
        }
        if self.of(self.last) == State::Gone {
            self.last = match self.last {
                Kind::Voice => Kind::Song,
                Kind::Song => Kind::Voice,
            };
        }
    }

    /// The songs ended and no other follows: the original keeps its bar.
    pub fn songs_ended(&mut self) {
        if self.separate {
            self.over(Kind::Song);
        }
    }

    /// The bar with `kind` in it is closed (`Widget::stopAndClose`).
    pub fn close(&mut self, kind: Kind) {
        let song = matches!(self.song, State::Paused | State::Runs);
        if self.separate || (kind == Kind::Voice && song) {
            self.over(kind);
        } else {
            self.resume = false;
            self.over(Kind::Voice);
            self.over(Kind::Song);
        }
    }

    /// The setting was changed: nothing starts to sound by that.
    pub fn switch(&mut self, separate: bool) {
        self.separate = separate;
        if separate && self.voice == State::Runs {
            self.hold_song();
        }
    }

    /// The bars, from above (`Widget::checkForTypeChange`).
    pub fn bars(&self) -> Vec<Kind> {
        let there = |kind: &Kind| self.of(*kind) != State::Gone;
        if self.separate {
            [Kind::Song, Kind::Voice]
                .into_iter()
                .filter(there)
                .collect()
        } else {
            let one = [Kind::Voice, Kind::Song].into_iter().find(there);
            one.into_iter().collect()
        }
    }

    /// The song is heard under the voice message, hardly (`Mixer::suppressSong`).
    pub fn quiet_song(&self) -> bool {
        self.voice == State::Runs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Kind::{Song, Voice};
    use State::{Gone, Paused, Runs, Stopped};

    /// A song plays.
    fn song(separate: bool) -> Both {
        let mut both = Both {
            separate,
            voice: Gone,
            song: Gone,
            resume: false,
            last: Voice,
        };
        both.start(Song);
        both
    }

    fn states(both: &Both) -> (State, State) {
        (both.song, both.voice)
    }

    #[test]
    fn one_bar_as_in_the_original() {
        let mut both = song(false);
        assert_eq!(both.bars(), [Song]);
        both.start(Voice);
        assert_eq!((states(&both), both.resume), ((Paused, Runs), true));
        assert_eq!(both.bars(), [Voice]);
        // The song from its message: both are heard, the song is quiet.
        both.play(Song);
        assert_eq!((states(&both), both.resume), ((Runs, Runs), false));
        assert!(both.quiet_song());
        assert_eq!(both.bars(), [Voice]);
        both.pause(Voice);
        assert_eq!(states(&both), (Runs, Paused));
        assert!(!both.quiet_song());
        assert_eq!(both.bars(), [Voice]);
        // Resumed, a voice message doesn't pause the song.
        both.play(Voice);
        assert_eq!(states(&both), (Runs, Runs));
        both.close(Voice);
        assert_eq!(states(&both), (Runs, Gone));
        assert_eq!(both.bars(), [Song]);
        both.close(Song);
        assert_eq!(both.bars(), []);
    }

    #[test]
    fn two_bars() {
        let mut both = song(true);
        both.start(Voice);
        assert_eq!((states(&both), both.resume), ((Paused, Runs), true));
        assert_eq!(both.bars(), [Song, Voice]);
        both.play(Song);
        assert_eq!((states(&both), both.resume), ((Runs, Paused), false));
        assert_eq!((both.bars(), both.last), (vec![Song, Voice], Song));
        both.play(Voice);
        assert_eq!((states(&both), both.resume), ((Paused, Runs), true));
        assert_eq!(both.last, Voice);
        both.close(Voice);
        assert_eq!(states(&both), (Runs, Gone));
        assert_eq!((both.bars(), both.last), (vec![Song], Song));
    }

    #[test]
    fn a_song_the_user_paused_stays_paused() {
        for separate in [false, true] {
            let mut both = song(separate);
            both.pause(Song);
            both.start(Voice);
            assert_eq!((states(&both), both.resume), ((Paused, Runs), false));
            both.close(Voice);
            assert_eq!(states(&both), (Paused, Gone));
            assert_eq!(both.bars(), [Song]);
            // Paused by the user after the voice message had paused it.
            both.play(Song);
            both.start(Voice);
            both.pause(Song);
            both.over(Voice);
            assert_eq!(states(&both), (Paused, Gone));
        }
    }

    #[test]
    fn a_voice_message_ends() {
        for separate in [false, true] {
            let mut both = song(separate);
            both.start(Voice);
            // The next one begins.
            both.start(Voice);
            assert_eq!((states(&both), both.resume), ((Paused, Runs), true));
            // A pause of the voice doesn't bring the song back, its end does.
            both.pause(Voice);
            assert_eq!(states(&both), (Paused, Paused));
            both.over(Voice);
            assert_eq!(states(&both), (Runs, Gone));
        }
    }

    #[test]
    fn a_song_over_a_voice_message() {
        let mut both = song(false);
        both.over(Song);
        both.start(Voice);
        both.start(Song);
        assert_eq!(states(&both), (Runs, Runs));
        let mut both = song(true);
        both.over(Song);
        both.start(Voice);
        both.start(Song);
        assert_eq!(states(&both), (Runs, Paused));
    }

    #[test]
    fn the_music_is_over() {
        // Closed: the paused voice message isn't resumed.
        let mut both = song(true);
        both.start(Voice);
        both.play(Song);
        both.close(Song);
        assert_eq!(states(&both), (Gone, Paused));
        assert_eq!((both.bars(), both.last), (vec![Voice], Voice));
        // Its queue ended.
        let mut both = song(true);
        both.start(Voice);
        both.play(Song);
        both.song = Stopped;
        both.songs_ended();
        assert_eq!(both.bars(), [Voice]);
        // The original keeps the bar of the last song, and closes it with the voice's.
        let mut both = song(false);
        both.song = Stopped;
        both.songs_ended();
        assert_eq!(both.bars(), [Song]);
        both.start(Voice);
        both.close(Voice);
        assert_eq!(both.bars(), []);
    }

    #[test]
    fn the_setting_changes_while_they_play() {
        let mut both = song(false);
        both.start(Voice);
        both.play(Song);
        both.switch(true);
        assert_eq!((states(&both), both.resume), ((Paused, Runs), true));
        assert_eq!(both.bars(), [Song, Voice]);
        both.play(Song);
        both.switch(false);
        assert_eq!(states(&both), (Runs, Paused));
        assert_eq!(both.bars(), [Voice]);
    }
}
