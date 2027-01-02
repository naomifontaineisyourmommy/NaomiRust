//! What plays in the window, without the window: the row of songs or voice messages and
//! what comes after what in it (`Media::Player::Instance`), the player's settings.

use std::sync::Arc;

use tdr_data::media::{DocKind, DocRef, MediaView};

use crate::bridge::MessageItem;

pub mod both;
pub mod settings;

/// `Instance::validateShuffleData`: so many songs are shuffled.
const SHUFFLE_LIMIT: usize = 10_000;
/// The row goes on loading when the track is this close to its end (`kIdsPreloadAfter`).
const PRELOAD: usize = 28;
/// `kMinLengthForChangeablePlaybackSpeed`, seconds.
const LONG: f64 = 20. * 60.;

pub fn document(item: &MessageItem) -> Option<&DocRef> {
    match item.media_view.as_deref() {
        Some(MediaView::Document { doc, .. }) => Some(doc),
        _ => None,
    }
}

/// `AudioMsgId::Type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Song,
    Voice,
}

impl Kind {
    /// What of a chat is in such a row.
    pub fn of(doc: &DocRef) -> Option<Kind> {
        match doc.kind {
            DocKind::Audio => Some(Kind::Song),
            DocKind::Voice | DocKind::Round => Some(Kind::Voice),
            _ => None,
        }
    }
}

/// `AudioMsgId::changeablePlaybackSpeed`.
pub fn speed_changes(doc: &DocRef) -> bool {
    Kind::of(doc) == Some(Kind::Voice) || doc.duration >= LONG
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    None,
    One,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    #[default]
    Default,
    Reverse,
    Shuffle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rules {
    pub repeat: Repeat,
    pub order: Order,
}

/// One of a row.
#[derive(Debug, Clone)]
pub struct Track {
    /// The message, or a place in a profile's list (below zero).
    pub id: i32,
    pub doc: Arc<DocRef>,
    pub item: Option<Arc<MessageItem>>,
    /// Whose voice message it is.
    pub from: String,
}

impl Track {
    /// A round video, or a message to be played once, ends the row (`jumpByItem` refuses
    /// the latter; round videos play with their sound from the next stage on).
    fn playable(&self) -> bool {
        self.doc.kind != DocKind::Round && !self.doc.once
    }
}

/// Which way the row is loaded further.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Older,
    Newer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Edge {
    /// There may be more.
    #[default]
    Open,
    Asked,
    End,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Go {
    /// To this one.
    To(i32),
    /// More of the row has to come first.
    Wait,
    End,
}

/// A chat's songs or voice messages around the one played (older ones first), or a
/// profile's songs as they are listed.
#[derive(Debug, Clone, Default)]
pub struct Queue {
    tracks: Vec<Track>,
    older: Edge,
    newer: Edge,
    /// `ShuffleData::playedIds` and the place in them.
    played: Vec<i32>,
    at: usize,
}

impl Queue {
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    pub fn get(&self, id: i32) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    /// A chat's: `more` are put in their places.
    pub fn merge(&mut self, more: impl IntoIterator<Item = Track>) -> bool {
        let before = self.tracks.len();
        for track in more {
            match self.tracks.binary_search_by_key(&track.id, |t| t.id) {
                Ok(at) => self.tracks[at] = track,
                Err(at) => self.tracks.insert(at, track),
            }
        }
        self.tracks.len() > before
    }

    /// A profile's, whole as far as it is known.
    pub fn set_profile(&mut self, tracks: Vec<Track>, more: bool) {
        self.tracks = tracks;
        self.older = Edge::End;
        self.newer = if more { Edge::Open } else { Edge::End };
    }

    pub fn remove(&mut self, ids: &[i32]) {
        self.tracks.retain(|t| !ids.contains(&t.id));
        let passed = self.played.iter().take(self.at);
        let gone = passed.filter(|id| ids.contains(id)).count();
        self.played.retain(|id| !ids.contains(id));
        self.at -= gone;
    }

    fn edge(&mut self, side: Side) -> &mut Edge {
        match side {
            Side::Older => &mut self.older,
            Side::Newer => &mut self.newer,
        }
    }

    /// The end of the row the next page is asked from, when it has to be.
    pub fn wants(&mut self, id: i32, rules: Rules) -> Vec<(Side, i32)> {
        let whole = rules.order == Order::Shuffle || rules.repeat == Repeat::All;
        let at = self.place(id);
        let len = self.tracks.len();
        let (Some(first), Some(last)) = (self.tracks.first(), self.tracks.last()) else {
            return Vec::new();
        };
        let ends = [
            (Side::Older, first.id, at < PRELOAD),
            (Side::Newer, last.id, len - at <= PRELOAD),
        ];
        let mut out = Vec::new();
        for (side, from, close) in ends {
            let edge = self.edge(side);
            if *edge != Edge::Open {
                continue;
            }
            if len >= SHUFFLE_LIMIT && whole {
                *edge = Edge::End;
            } else if whole || close {
                *edge = Edge::Asked;
                out.push((side, from));
            }
        }
        out
    }

    /// A page came: nothing new in it is the end.
    pub fn came(&mut self, side: Side, tracks: Vec<Track>) {
        let grown = self.merge(tracks);
        *self.edge(side) = if grown { Edge::Open } else { Edge::End };
    }

    /// Where `id` is, or would be.
    fn place(&self, id: i32) -> usize {
        let at = self.tracks.iter().position(|t| t.id == id);
        at.unwrap_or_else(|| self.tracks.partition_point(|t| t.id < id))
    }

    /// `previousAvailable`, `nextAvailable`.
    pub fn can(&self, id: i32, forward: bool, rules: Rules) -> bool {
        if rules.order == Order::Shuffle {
            return if forward {
                self.at + 1 < self.played.len()
                    || self.fresh().next().is_some()
                    || (rules.repeat == Repeat::All && self.tracks.len() > 1)
            } else {
                self.at > 0
            };
        }
        match self.near(id, forward, rules) {
            Go::To(_) => true,
            Go::Wait => rules.repeat == Repeat::All,
            Go::End => false,
        }
    }

    fn near(&self, id: i32, forward: bool, rules: Rules) -> Go {
        let newer = forward == (rules.order != Order::Reverse);
        let at = self.place(id);
        let here = self.tracks.get(at).is_some_and(|t| t.id == id);
        let next = if newer {
            self.tracks.get(at + usize::from(here))
        } else {
            at.checked_sub(1).and_then(|i| self.tracks.get(i))
        };
        let (edge, other, wrapped) = if newer {
            (self.newer, self.older, self.tracks.first())
        } else {
            (self.older, self.newer, self.tracks.last())
        };
        let found = match next {
            Some(track) => Some(track),
            None if edge != Edge::End => return Go::Wait,
            None if rules.repeat != Repeat::All => None,
            None if other != Edge::End => return Go::Wait,
            None => wrapped.filter(|t| t.id != id),
        };
        match found.filter(|t| t.playable()) {
            Some(track) => Go::To(track.id),
            None => Go::End,
        }
    }

    /// Those not played since the songs were shuffled.
    fn fresh(&self) -> impl Iterator<Item = &Track> {
        self.tracks.iter().filter(|t| !self.played.contains(&t.id))
    }

    /// `Instance::moveInPlaylist`. `random`: 0..1.
    pub fn go(&mut self, id: i32, forward: bool, rules: Rules, random: f32) -> Go {
        if rules.order != Order::Shuffle {
            self.played.clear();
            self.at = 0;
            return self.near(id, forward, rules);
        }
        self.shuffled(id);
        if !forward {
            let Some(at) = self.at.checked_sub(1) else {
                return Go::End;
            };
            self.at = at;
            return Go::To(self.played[at]);
        }
        if let Some(next) = self.played.get(self.at + 1) {
            self.at += 1;
            return Go::To(*next);
        }
        let mut left: Vec<i32> = self.fresh().map(|t| t.id).collect();
        if left.is_empty() {
            if rules.repeat != Repeat::All {
                return Go::End;
            }
            // All over again, not with the same one.
            self.played.clear();
            left = (self.tracks.iter().map(|t| t.id).filter(|t| *t != id)).collect();
        }
        let chosen = (random.clamp(0., 1.) * left.len() as f32) as usize;
        let Some(next) = left.get(chosen.min(left.len().saturating_sub(1))) else {
            return Go::End;
        };
        self.played.push(*next);
        self.at = self.played.len() - 1;
        Go::To(*next)
    }

    /// The song played now has its place among those played.
    pub fn shuffled(&mut self, id: i32) {
        if self.played.get(self.at) != Some(&id) {
            self.played.truncate(self.at + 1);
            self.played.retain(|t| *t != id);
            self.played.push(id);
            self.at = self.played.len() - 1;
        }
    }
}

/// `FormatPlayedText`.
pub fn played_text(seconds: f64, duration: f64) -> String {
    let text = |s: f64| crate::ui::format_duration(s.max(0.) as i64);
    format!("{} / {}", text(seconds), text(duration))
}

/// When a voice message was sent, after its sender's name (`FormatVoiceName`).
pub fn voice_date(date: i32) -> String {
    let Some(day) = crate::present::day_of(date) else {
        return String::new();
    };
    let time = crate::present::message_time(date);
    let today = chrono::Local::now().date_naive();
    match (today - day).num_days() {
        0 => format!("today at {time}"),
        1 => format!("yesterday at {time}"),
        _ => format!("{} at {time}", crate::present::day_divider(day, today)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::StreamFile;
    use std::sync::atomic::AtomicBool;
    use tdr_audio::Source;

    fn tracks(kind: Kind) -> Vec<Track> {
        let all = crate::bridge::demo_media_history(0);
        (all.into_iter())
            .filter(|m| document(m).is_some_and(|d| Kind::of(d) == Some(kind)))
            .map(|m| Track {
                id: m.id,
                doc: Arc::new(document(&m).unwrap().clone()),
                item: Some(Arc::new(m)),
                from: String::new(),
            })
            .collect()
    }

    fn song(id: i32) -> Track {
        Track {
            id,
            ..tracks(Kind::Song)[0].clone()
        }
    }

    /// Whole, with these ids.
    fn whole(ids: std::ops::RangeInclusive<i32>) -> Queue {
        let mut queue = Queue::default();
        queue.merge(ids.map(song));
        queue.came(Side::Older, Vec::new());
        queue.came(Side::Newer, Vec::new());
        queue
    }

    fn rules(order: Order, repeat: Repeat) -> Rules {
        Rules { repeat, order }
    }

    #[test]
    fn voice_messages_one_after_another() {
        let all = tracks(Kind::Voice);
        let mut queue = Queue::default();
        queue.merge(all.clone());
        let next = |queue: &mut Queue, id| queue.go(id, true, Rules::default(), 0.);
        let first = (all.windows(2))
            .find(|w| w.iter().all(|t| t.playable()))
            .unwrap();
        assert_eq!(next(&mut queue, first[0].id), Go::To(first[1].id));
        // A round video and one to be played once end the row.
        for stop in all.iter().filter(|t| !t.playable()) {
            assert_eq!(next(&mut queue, stop.id - 1), Go::End);
        }
        // After the last one more may come.
        assert_eq!(next(&mut queue, all.last().unwrap().id), Go::Wait);
        queue.came(Side::Newer, Vec::new());
        assert_eq!(next(&mut queue, all.last().unwrap().id), Go::End);
    }

    #[test]
    fn songs_both_ways_and_around() {
        let mut queue = whole(1..=3);
        let plain = Rules::default();
        assert_eq!(queue.go(1, true, plain, 0.), Go::To(2));
        assert_eq!(queue.go(2, false, plain, 0.), Go::To(1));
        assert_eq!(queue.go(3, true, plain, 0.), Go::End);
        assert!(!queue.can(1, false, plain) && queue.can(1, true, plain));
        let back = rules(Order::Reverse, Repeat::None);
        assert_eq!(queue.go(3, true, back, 0.), Go::To(2));
        assert_eq!(queue.go(1, true, back, 0.), Go::End);
        let around = rules(Order::Default, Repeat::All);
        assert_eq!(queue.go(3, true, around, 0.), Go::To(1));
        assert_eq!(queue.go(1, false, around, 0.), Go::To(3));
        // The only one has nowhere to go.
        assert_eq!(whole(5..=5).go(5, true, around, 0.), Go::End);
        // The one played was deleted.
        queue.remove(&[2]);
        assert_eq!(queue.go(2, true, plain, 0.), Go::To(3));
        assert_eq!(queue.go(2, false, plain, 0.), Go::To(1));
    }

    #[test]
    fn shuffled_songs_play_each_once() {
        let mut queue = whole(1..=5);
        let once = rules(Order::Shuffle, Repeat::None);
        let (mut at, mut heard) = (3, vec![3]);
        while let Go::To(next) = queue.go(at, true, once, 0.7) {
            assert!(!heard.contains(&next));
            heard.push(next);
            at = next;
        }
        assert_eq!(heard.len(), 5);
        assert!(!queue.can(at, true, once) && queue.can(at, false, once));
        // Back the same way, and there again.
        assert_eq!(queue.go(at, false, once, 0.), Go::To(heard[3]));
        assert_eq!(queue.go(heard[3], true, once, 0.), Go::To(heard[4]));
        // Around: anything but the one that ended.
        let around = rules(Order::Shuffle, Repeat::All);
        assert!(matches!(queue.go(at, true, around, 0.99), Go::To(next) if next != at));
    }

    #[test]
    fn asks_for_more_only_when_needed() {
        let mut queue = Queue::default();
        queue.merge((1..=100).map(song));
        let plain = Rules::default();
        assert_eq!(queue.wants(50, plain), []);
        assert_eq!(queue.wants(95, plain), [(Side::Newer, 100)]);
        // Once.
        assert_eq!(queue.wants(95, plain), []);
        queue.came(Side::Newer, (101..=110).map(song).collect());
        assert_eq!(queue.wants(95, plain), [(Side::Newer, 110)]);
        // Shuffled: everything.
        let all = rules(Order::Shuffle, Repeat::None);
        assert_eq!(queue.wants(50, all), [(Side::Older, 1)]);
    }

    #[test]
    fn long_songs_change_their_speed() {
        let doc = |seconds| DocRef {
            duration: seconds,
            ..(*song(1).doc).clone()
        };
        assert!(!speed_changes(&doc(200.)) && speed_changes(&doc(1200.)));
        assert!(speed_changes(&tracks(Kind::Voice)[0].doc));
    }

    #[test]
    fn reads_what_was_downloaded() {
        let source = StreamFile::complete(vec![1, 2, 3, 4]);
        let mut buf = [0; 3];
        assert_eq!(
            source.read_at(2, &mut buf, &AtomicBool::new(false)),
            Some(2)
        );
        assert_eq!(buf, [3, 4, 0]);
        assert!(Source::is_complete(&*source));
    }

    #[test]
    fn gives_up_once_cancelled() {
        let source = StreamFile::new(10);
        let mut buf = [0; 3];
        assert_eq!(source.read_at(0, &mut buf, &AtomicBool::new(true)), None);
        assert!(!Source::is_complete(&*source));
    }

    #[test]
    fn played_of_the_whole() {
        assert_eq!(played_text(3.9, 12.), "00:03 / 00:12");
        assert_eq!(played_text(-1., 3700.), "00:00 / 1:01:40");
    }
}
