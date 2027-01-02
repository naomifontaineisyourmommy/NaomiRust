//! Which file of a video plays (`Media::VideoQuality`, `DocumentData::chooseQuality`): the
//! one sent or one of those the server made of it, chosen by hand or by the download's speed
//! (`Streaming::Document::checkForQualitySwitch`).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use tdr_data::media::DocRef;

/// `kInitialVideoQuality`: it starts in SD.
const INITIAL: u32 = 480;
/// `kSwitchQualityUpPreloadedThreshold`, `kSwitchQualityUpSpeedMultiplier`.
const UP_AHEAD: f64 = 4.;
const UP_SPEED: f64 = 1.2;
/// `kInitialStatsWait`: the speed is that of the last seconds.
const STATS: Duration = Duration::from_secs(5);
/// What came so soon may be from the cache: it says nothing of the speed.
const SETTLES: Duration = Duration::from_millis(500);
const MEASURED: Duration = Duration::from_secs(1);

/// `Media::VideoQuality`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality {
    /// Chosen by hand: it stays. Otherwise the speed decides.
    pub manual: bool,
    pub height: u32,
    /// The file as it was sent.
    pub original: bool,
}

impl Default for Quality {
    fn default() -> Self {
        Self::auto(INITIAL)
    }
}

impl Quality {
    pub fn auto(height: u32) -> Self {
        Self {
            manual: false,
            height,
            original: false,
        }
    }

    /// For the settings file.
    pub fn encode(self) -> u32 {
        (self.height << 2) | (u32::from(self.original) << 1) | u32::from(self.manual)
    }

    pub fn decode(value: u32) -> Self {
        match value >> 2 {
            height @ 0..=4320 => Self {
                manual: value & 1 != 0,
                height,
                original: value & 2 != 0,
            },
            _ => Self::default(),
        }
    }

    /// The text on the settings button (`SettingsButton::prepareFrame`).
    pub fn badge(self) -> &'static str {
        match self.height {
            0 => "",
            2001.. => "4K",
            1001.. => "FHD",
            701.. => "HD",
            _ => "SD",
        }
    }
}

fn height(doc: &DocRef) -> u32 {
    doc.w.min(doc.h).max(0) as u32
}

/// `resolveVideoQuality` of the sent file: one whose size says little of it counts as the
/// best of the others (`ResolveAttributeVsTranscodeQuality`).
fn sent_height(doc: &DocRef) -> u32 {
    let own = height(doc);
    let best = doc.qualities.iter().map(height).max().unwrap_or(0);
    if best > 0 && (own < best || own * 2 > best * 3) {
        best
    } else {
        own
    }
}

/// The files there are with their heights, the sent one first; none without others.
fn files(doc: &DocRef) -> impl Iterator<Item = (&DocRef, u32)> {
    let sent = (!doc.qualities.is_empty()).then(|| (doc, sent_height(doc)));
    sent.into_iter()
        .filter(|(_, height)| *height > 0)
        .chain(doc.qualities.iter().map(|q| (q, height(q))))
}

/// `playbackControlsQualities`: what the menu offers.
pub fn offered(doc: &DocRef) -> Vec<Quality> {
    let mut out: Vec<Quality> = Vec::new();
    for (file, _) in files(doc) {
        let quality = Quality {
            manual: true,
            height: height(file),
            original: file.id == doc.id,
        };
        if quality.height > 0 && !out.contains(&quality) {
            out.push(quality);
        }
    }
    out
}

/// `chooseQuality`: the nearest to the height asked for, the smaller file of two.
pub fn choose(doc: &DocRef, asked: Quality) -> &DocRef {
    if asked.original || asked.height == 0 {
        return doc;
    }
    files(doc)
        .min_by_key(|(file, height)| {
            let sent = file.id == doc.id;
            (height.abs_diff(asked.height), sent, file.size)
        })
        .map_or(doc, |(file, _)| file)
}

/// `playbackControlsCurrentQuality`: what plays now.
pub fn current(doc: &DocRef, chosen: &DocRef, asked: Quality) -> Quality {
    Quality {
        manual: asked.manual,
        height: height(chosen),
        original: chosen.id == doc.id,
    }
}

/// How fast a file comes.
#[derive(Default)]
pub struct Speed {
    since: Option<Instant>,
    seen: VecDeque<(Instant, usize)>,
}

impl Speed {
    /// So much of it is here. Returns bytes in a second, once it can be told.
    pub fn measure(&mut self, now: Instant, loaded: usize) -> Option<f64> {
        let since = *self.since.get_or_insert(now);
        if now - since < SETTLES {
            return None;
        }
        while (self.seen.front()).is_some_and(|(at, _)| now - *at > STATS) {
            self.seen.pop_front();
        }
        // (A frame is no reason to remember.)
        if (self.seen.back()).is_none_or(|(at, _)| now - *at >= Duration::from_millis(100)) {
            self.seen.push_back((now, loaded));
        }
        let (at, before) = *self.seen.front()?;
        let passed = now - at;
        let came = loaded.saturating_sub(before);
        (passed >= MEASURED && came > 0).then(|| came as f64 / passed.as_secs_f64())
    }
}

/// What the switch is decided by.
#[derive(Clone, Copy, Debug)]
pub struct Course {
    /// Bytes in a second.
    pub coming: f64,
    /// It stands and waits for the download.
    pub waits: bool,
    /// Bytes here after what plays, and whether they are all till the end.
    pub ahead: (usize, bool),
    /// Seconds.
    pub length: f64,
    pub speed: f64,
}

/// `checkSwitchToHigherQuality`, `checkSwitchToLowerQuality`: the height to go on with.
pub fn switch(doc: &DocRef, playing: &DocRef, course: Course) -> Option<u32> {
    if course.length <= 0. || course.coming <= 0. {
        return None;
    }
    let size = playing.size;
    let second = |bytes: i64| bytes.max(0) as f64 / course.length;
    let (ahead, whole) = course.ahead;
    let others = || files(doc).filter(|(file, _)| file.id != playing.id);
    if !course.waits {
        let enough = whole || ahead as f64 >= second(size) * UP_AHEAD;
        return others()
            .filter(|(file, _)| {
                file.size > size
                    && course.coming >= second(file.size) * course.speed.max(0.1) * UP_SPEED
            })
            .max_by_key(|(file, _)| file.size)
            .filter(|_| enough)
            .map(|(_, height)| height);
    }
    others()
        .filter(|(file, _)| file.size < size)
        .max_by_key(|(file, _)| file.size)
        .map(|(_, height)| height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(id: i64, (w, h): (i32, i32), size: i64) -> DocRef {
        DocRef {
            id,
            w,
            h,
            size,
            ..crate::bridge::media_view::demo_video()
        }
    }

    fn film() -> DocRef {
        DocRef {
            qualities: vec![
                video(2, (1280, 720), 6_000_000),
                video(3, (854, 480), 3_000_000),
                video(4, (640, 360), 1_500_000),
            ],
            ..video(1, (1920, 1080), 20_000_000)
        }
    }

    #[test]
    fn the_nearest_is_chosen() {
        let doc = film();
        let id = |asked| choose(&doc, asked).id;
        assert_eq!(id(Quality::default()), 3);
        assert_eq!(id(Quality::auto(700)), 2);
        assert_eq!(id(Quality::auto(5000)), 1);
        let offered = offered(&doc);
        let heights: Vec<u32> = offered.iter().map(|q| q.height).collect();
        assert_eq!(heights, [1080, 720, 480, 360]);
        assert!(offered[0].original && !offered[1].original);
        assert!(offered.iter().all(|q| id(*q) > 0 && q.manual));
        assert_eq!(id(offered[0]), 1);
        assert_eq!(
            current(&doc, &doc.qualities[1], Quality::default()).height,
            480
        );
    }

    #[test]
    fn one_file_has_no_choice() {
        let doc = video(1, (1280, 720), 5);
        assert!(offered(&doc).is_empty());
        assert_eq!(choose(&doc, Quality::default()).id, 1);
    }

    #[test]
    fn a_small_sent_one_counts_as_the_best() {
        let doc = DocRef {
            qualities: vec![video(2, (1280, 720), 5)],
            ..video(1, (640, 360), 9)
        };
        // Both are 720 then: the one made by the server is taken.
        assert_eq!(choose(&doc, Quality::auto(720)).id, 2);
        assert_eq!(offered(&doc)[0].height, 360);
    }

    #[test]
    fn it_survives_the_settings() {
        for quality in offered(&film()).into_iter().chain([Quality::default()]) {
            assert_eq!(Quality::decode(quality.encode()), quality);
        }
        assert_eq!(Quality::decode(0), Quality::auto(0));
        let first = crate::app_settings::video_quality();
        assert_eq!(Quality::decode(first), Quality::default());
        assert_eq!(Quality::decode(u32::MAX), Quality::default());
    }

    #[test]
    fn the_speed_switches_it() {
        let doc = film();
        let course = Course {
            coming: 100_000.,
            waits: false,
            ahead: (400_000, false),
            length: 100.,
            speed: 1.,
        };
        let playing = &doc.qualities[1];
        // 720p needs 60 kB a second, the original 200.
        assert_eq!(switch(&doc, playing, course), Some(720));
        let twice = Course {
            speed: 2.,
            ..course
        };
        assert_eq!(switch(&doc, playing, twice), None);
        let fast = Course {
            coming: 1_000_000.,
            ..course
        };
        assert_eq!(switch(&doc, playing, fast), Some(1080));
        let little = Course {
            ahead: (10_000, false),
            ..fast
        };
        assert_eq!(switch(&doc, playing, little), None);
        let waits = Course {
            waits: true,
            ..course
        };
        assert_eq!(switch(&doc, playing, waits), Some(360));
        assert_eq!(switch(&doc, &doc.qualities[2], waits), None);
    }

    #[test]
    fn the_speed_is_measured_over_seconds() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut speed = Speed::default();
        assert_eq!(speed.measure(at(0), 0), None);
        // (From the cache.)
        assert_eq!(speed.measure(at(100), 5_000_000), None);
        assert_eq!(speed.measure(at(600), 5_000_000), None);
        assert_eq!(speed.measure(at(1000), 5_100_000), None);
        let bytes = speed.measure(at(2600), 5_400_000).unwrap();
        assert!((bytes - 200_000.).abs() < 1.);
    }
}
