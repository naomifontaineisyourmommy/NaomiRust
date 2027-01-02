//! What the player asks for: the songs and voice messages the window hasn't loaded.

use std::collections::HashMap;
use std::sync::Arc;

use tdr_api::Client;
use tdr_data::media::{DocKind, DocRef, FileLoc};
use tdr_data::search::{FoundMessages, MediaFilter, PageAt};
use tdr_data::tdr_storage::PeerKey;
use tokio::sync::mpsc;

use super::{Command, MessageItem, Sync, Update, demo_document, message_items};
use crate::player::{Kind, Side};

/// A place in a row of songs or voice messages: a chat, its thread, a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub peer: PeerKey,
    pub root: Option<i32>,
    pub id: i32,
}

/// A page of a row, on one side of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    pub place: Place,
    pub kind: Kind,
    pub side: Side,
}

impl Page {
    fn has(&self, item: &MessageItem) -> bool {
        match self.side {
            Side::Older => item.id < self.place.id,
            Side::Newer => item.id > self.place.id,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Request {
    /// More of the row (`validatePlaylist`).
    More(Page),
    /// It came (the data loop's own).
    Found(Page, Arc<FoundMessages>),
}

#[derive(Debug, Clone)]
pub enum Answer {
    /// Empty at the end of the row, or when the server failed.
    More(Page, Vec<MessageItem>),
}

pub(super) fn handle(
    request: Request,
    sync: &mut Sync,
    client: &Client,
    commands: &mpsc::UnboundedSender<Command>,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<()> {
    match request {
        Request::More(page) => {
            let place = page.place;
            let Some(input) = sync.input_peer(place.peer) else {
                let _ = tx.send(Update::Player(Answer::More(page, Vec::new())));
                return Ok(());
            };
            let (client, commands) = (client.clone(), commands.clone());
            tokio::spawn(async move {
                let filter = match page.kind {
                    Kind::Song => MediaFilter::Music,
                    Kind::Voice => MediaFilter::RoundVoice,
                };
                let at = match page.side {
                    Side::Older => PageAt::Older(place.id),
                    Side::Newer => PageAt::Newer(place.id),
                };
                let found =
                    tdr_data::profile::media(&client, input, place.root, filter, "", at).await;
                let found = found.unwrap_or_else(|e| {
                    tracing::debug!("more to play: {e}");
                    FoundMessages::default()
                });
                let found = Request::Found(page, Arc::new(found));
                let _ = commands.send(Command::Player(found));
            });
        }
        Request::Found(page, found) => {
            sync.store_peers(&found.peers)?;
            let mut list = message_items(sync.store(), page.place.peer, &found.rows);
            list.retain(|m| page.has(m));
            let _ = tx.send(Update::Player(Answer::More(page, list)));
        }
    }
    Ok(())
}

pub(super) fn demo(
    request: Request,
    sent: &HashMap<PeerKey, Vec<MessageItem>>,
    tx: &mpsc::UnboundedSender<Update>,
) {
    if let Request::More(page) = request {
        let all = sent.get(&page.place.peer).into_iter().flatten();
        let list = all.filter(|m| page.has(m)).cloned().collect();
        let _ = tx.send(Update::Player(Answer::More(page, list)));
    }
}

/// The demo's voice messages by their ids: ours or not, seconds, played once. Those
/// not ours weren't listened to.
const VOICES: [(i64, bool, f64, bool); 4] = [
    (9_401, false, 4., false),
    (9_402, false, 9., false),
    (9_403, false, 6., true),
    (9_404, true, 75., false),
];
/// The demo's round videos below them: ours or not, played once.
const ROUNDS: [(i64, bool, bool); 3] = [
    (9_411, false, false),
    (9_412, true, false),
    (9_413, false, true),
];
const ROUND_SECONDS: f64 = 12.;

/// It comes this long after it was asked for.
const SLOW: (i64, std::time::Duration) = (9_404, std::time::Duration::from_millis(2500));

pub(super) fn demo_voices() -> impl Iterator<Item = (bool, DocRef)> {
    let voices = VOICES.into_iter().map(|(id, out, duration, once)| {
        let waveform = (0..100).map(|i: i64| {
            let slow = ((i as f64 * 0.21 + id as f64).sin() + 1.) * 9.;
            (slow as i64 + (i * (id % 17 + 5)) % 13) as u8
        });
        let doc = DocRef {
            id,
            kind: DocKind::Voice,
            duration,
            size: (duration * 4_000.) as i64,
            mime: "audio/ogg".into(),
            waveform: waveform.collect(),
            once,
            ..demo_document()
        };
        (out, doc)
    });
    let rounds = ROUNDS.into_iter().map(|(id, out, once)| {
        let doc = DocRef {
            id,
            kind: DocKind::Round,
            duration: ROUND_SECONDS,
            size: ROUND.len() as i64,
            mime: "video/mp4".into(),
            w: 240,
            h: 240,
            once,
            ..demo_document()
        };
        (out, doc)
    });
    voices.chain(rounds)
}

/// Every round video of the demo: a picture counting the seconds, with a soft tone.
const ROUND: &[u8] = include_bytes!("player/round.mp4");

pub(super) fn demo_unread(out: bool, doc: &DocRef) -> bool {
    let round = ROUNDS.iter().any(|r| r.0 == doc.id);
    !out && (round || VOICES.iter().any(|v| v.0 == doc.id))
}

/// The demo's songs: in Daniel's chat, and those of Alice's profile.
fn demo_song(id: i64) -> Option<f64> {
    Some(match id {
        532 => 248.,
        560..=569 => 99. + (id - 560) as f64 * 10.,
        7_700..=7_709 => 184. + 17. * (id - 7_700) as f64,
        // (In the list of a chat's music made for the player.)
        id => SONGS.iter().find(|s| s.0 == id)?.3,
    })
}

/// More songs of Daniel's chat: performer, title, seconds.
const SONGS: [(i64, &str, &str, f64); 7] = [
    (9_421, "The Demos", "Morning Ferry", 7.),
    (9_422, "The Demos", "Second Wind", 205.),
    (9_423, "Night Train", "Harbour Lights", 231.),
    (
        9_424,
        "Night Train",
        "A Song with a Name Too Long for the Player's Bar",
        187.,
    ),
    (9_425, "Paper Boats", "Slow River", 312.),
    (9_426, "Paper Boats", "An Hour by the Sea", 3_725.),
    (9_427, "", "Untitled", 64.),
];

pub(super) fn demo_songs() -> impl Iterator<Item = DocRef> {
    SONGS
        .into_iter()
        .map(|(id, performer, title, duration)| DocRef {
            id,
            kind: DocKind::Audio,
            duration,
            size: (duration * 32_000.) as i64,
            mime: "audio/mpeg".into(),
            name: format!("{title}.mp3"),
            performer: performer.into(),
            title: title.into(),
            ..demo_document()
        })
}

/// The sound of a demo's voice message or song: a soft tone coming and going every second.
pub(super) fn demo_file(loc: &FileLoc) -> Option<Arc<crate::stream::StreamFile>> {
    const RATE: u32 = 8_000;
    if let FileLoc::Demo { id, .. } = loc
        && (matches!(id, 522 | 523) || ROUNDS.iter().any(|r| r.0 == *id))
    {
        return Some(crate::stream::StreamFile::complete(ROUND.to_vec()));
    }
    let FileLoc::Demo { id, w: 0, .. } = loc else {
        return None;
    };
    let seconds = match *id {
        533 => 12.,
        id => (VOICES.iter().find(|v| v.0 == id).map(|v| v.2)).or_else(|| demo_song(id))?,
    };
    let count = (seconds * f64::from(RATE)) as u32;
    let mut wav = Vec::with_capacity(44 + count as usize * 2);
    wav.extend(b"RIFF");
    wav.extend((36 + count * 2).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1u16, 1].map(u16::to_le_bytes).as_flattened());
    wav.extend([RATE, RATE * 2].map(u32::to_le_bytes).as_flattened());
    wav.extend([2u16, 16].map(u16::to_le_bytes).as_flattened());
    wav.extend(b"data");
    wav.extend((count * 2).to_le_bytes());
    for i in 0..count {
        let t = f64::from(i) / f64::from(RATE);
        let loud = (t * std::f64::consts::PI).sin().abs() * 3_000.;
        let value = (t * 220. * std::f64::consts::TAU).sin() * loud;
        wav.extend((value as i16).to_le_bytes());
    }
    if *id != SLOW.0 {
        return Some(crate::stream::StreamFile::complete(wav));
    }
    let file = crate::stream::StreamFile::new(wav.len());
    let later = file.clone();
    std::thread::spawn(move || {
        std::thread::sleep(SLOW.1);
        for (n, part) in wav.chunks(tdr_data::media::DOWNLOAD_PART).enumerate() {
            later.put(n, part);
        }
    });
    Some(file)
}

/// Messages listened to stay so when the demo sends the chat again.
pub(super) fn demo_read(sent: &mut HashMap<PeerKey, Vec<MessageItem>>, peer: PeerKey, ids: &[i32]) {
    for m in sent.get_mut(&peer).into_iter().flatten() {
        m.media_unread &= !ids.contains(&m.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use tdr_audio::{Options, Output, Player};

    /// The demo's sound plays (into nothing) and ends where it says.
    #[test]
    fn a_demo_voice_plays() {
        let loc = FileLoc::Demo {
            id: 9_401,
            w: 0,
            h: 0,
        };
        let player = Player::file(
            demo_file(&loc).unwrap(),
            Options {
                from: Duration::from_millis(3_700),
                output: Some(Output::Silent),
                exclusive: false,
                ..Options::default()
            },
        );
        let since = Instant::now();
        while !player.ended() && since.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(player.ended() && player.error().is_none());
        assert_eq!(player.duration().map(|d| d.as_secs()), Some(4));
    }

    /// The demo's round video has a sound as long as its picture.
    #[test]
    fn a_demo_round_has_sound() {
        let loc = FileLoc::Demo {
            id: ROUNDS[0].0,
            w: 0,
            h: 0,
        };
        let options = Options {
            from: Duration::from_millis(11_700),
            output: Some(Output::Silent),
            exclusive: false,
            ..Options::default()
        };
        let player = Player::file(demo_file(&loc).unwrap(), options);
        let since = Instant::now();
        while !player.ended() && since.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(player.ended() && player.error().is_none());
        let length = player.duration().unwrap().as_secs_f64();
        assert!((length - ROUND_SECONDS).abs() < 0.2, "{length}");
    }
}
