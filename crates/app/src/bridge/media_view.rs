//! The media viewer between the server and its window: the chat's media around the
//! shown one, asked for on the profiles' thread ([`super::profile::reader`]), and
//! pictures at their full size, decoded on the files' thread ([`super::files`]).

use std::path::PathBuf;
use std::sync::Arc;

use gpui::RenderImage;
use tdr_api::Client;
use tdr_data::media::{FileLoc, MediaView};
use tdr_data::media_view::{self, Kind, Slice};
use tdr_data::profile;
use tdr_data::tdr_storage::{PeerKey, Storage};
use tokio::sync::mpsc;
use tracing::debug;

use super::{MessageItem, Update};

#[derive(Debug, Clone)]
pub enum Request {
    /// The chat's media around the message `id`.
    Around {
        peer: PeerKey,
        topic: Option<i32>,
        kind: Kind,
        id: i32,
    },
    /// A picture at its full size (the chat's are decoded smaller).
    Picture(FileLoc, Option<(PeerKey, i32)>),
}

#[derive(Debug)]
pub struct Got {
    peer: PeerKey,
    id: i32,
    found: Option<Slice>,
}

#[derive(Debug, Clone)]
pub enum Answer {
    /// The oldest first; `first`: the place of the first one among `total`.
    Around {
        peer: PeerKey,
        id: i32,
        list: Vec<Arc<MessageItem>>,
        first: Option<usize>,
        total: usize,
    },
    /// Nothing came for this message.
    NotFound { peer: PeerKey, id: i32 },
    Picture {
        key: String,
        image: Arc<RenderImage>,
        size: (u32, u32),
    },
}

/// The request as something to wait for; the cache is read at once.
pub fn run(
    request: Request,
    store: &Storage,
    client: Client,
) -> impl std::future::Future<Output = Option<Got>> + Send + 'static {
    let input = match &request {
        Request::Around { peer, .. } => profile::input_peer(store, *peer),
        Request::Picture(..) => None,
    };
    async move {
        let Request::Around {
            peer,
            topic,
            kind,
            id,
        } = request
        else {
            return None;
        };
        let found = media_view::around(&client, input?, topic, kind, id)
            .await
            .map_err(|e| debug!("media viewer: {e}"))
            .ok();
        Some(Got { peer, id, found })
    }
}

/// What came, and the people it names.
pub fn answer(got: Got, store: &Storage) -> (Answer, Vec<tdr_data::tdr_storage::PeerRow>) {
    let Got { peer, id, found } = got;
    let Some(mut found) = found else {
        return (Answer::NotFound { peer, id }, Vec::new());
    };
    let total = found.total.max(0) as usize;
    let first = place(found.newer, found.rows.len(), total);
    found.rows.reverse();
    let list = super::message_items(store, peer, &found.rows)
        .into_iter()
        .map(Arc::new)
        .collect();
    let answer = Answer::Around {
        peer,
        id,
        list,
        first,
        total,
    };
    (answer, found.peers)
}

/// The place of the oldest of `count` messages with `newer` ones after them, counted
/// from the oldest of all `total`.
fn place(newer: Option<i32>, count: usize, total: usize) -> Option<usize> {
    total.checked_sub(usize::try_from(newer?).ok()? + count)
}

/// Where the viewer saves pictures (the demo has a folder of its own).
pub fn folder(demo: bool) -> PathBuf {
    if demo {
        super::demo::demo_downloads_folder()
    } else {
        crate::downloads::default_folder()
    }
}

/// Nine this morning: when the demo's chat with media begins.
fn demo_morning() -> i32 {
    use chrono::{Local, NaiveTime, TimeZone};
    let day = Local::now().date_naive();
    let time = NaiveTime::from_hms_opt(9, 0, 0).unwrap_or_default();
    Local
        .from_local_datetime(&day.and_time(time))
        .earliest()
        .map_or(0, |t| t.timestamp() as i32)
}

/// Photos older than the demo's history, known to the viewer only.
fn demo_older(history: &[MessageItem]) -> Vec<Arc<MessageItem>> {
    let sample = history.iter().find_map(|m| match m.media_view.as_deref() {
        Some(MediaView::Photo { photo, .. }) => Some((m, photo)),
        _ => None,
    });
    let Some((message, photo)) = sample else {
        return Vec::new();
    };
    (0..60)
        .map(|k| {
            let mut message = message.clone();
            message.id = 2000 + k;
            message.date -= (60 - k) * 7200;
            message.grouped_id = (40..50).contains(&k).then_some(4000);
            (message.text, message.entities) = match k % 3 {
                0 => (
                    "A long caption of an older photo, in many lines. ".repeat(12),
                    Vec::new(),
                ),
                1 => (format!("Photo of the day, {k}"), Vec::new()),
                _ => (String::new(), Vec::new()),
            };
            let mut photo = photo.clone();
            photo.id = 9000 + i64::from(k);
            for size in &mut photo.sizes {
                (size.w, size.h) = [(1280, 720), (640, 960), (320, 200)][(k % 3) as usize];
            }
            message.media_view = Some(Arc::new(MediaView::Photo {
                photo,
                spoiler: false,
            }));
            Arc::new(message)
        })
        .collect()
}

/// The demo's answers: the chat's photos and older ones.
pub fn demo(request: Request, tx: &mpsc::UnboundedSender<Update>) {
    let answer = match request {
        Request::Around { peer, id, kind, .. } => {
            let history = super::demo::demo_media_history(demo_morning());
            let mut all = demo_older(&history);
            all.extend(
                history
                    .iter()
                    .filter(|m| match m.media_view.as_deref() {
                        Some(MediaView::Photo { .. }) => true,
                        Some(MediaView::Document { doc, .. }) => {
                            kind == Kind::PhotoVideo && doc.kind == tdr_data::media::DocKind::Video
                        }
                        _ => false,
                    })
                    .cloned()
                    .map(Arc::new),
            );
            // As the server answers: a page around the message.
            let half = tdr_data::media_view::PAGE as usize / 2;
            let at = all.iter().position(|m| m.id >= id).unwrap_or(all.len());
            let from = at.saturating_sub(half);
            let total = all.len();
            let list = all[from..(at + half).min(total)].to_vec();
            Answer::Around {
                peer,
                id,
                first: Some(from),
                total,
                list,
            }
        }
        Request::Picture(loc, _) => {
            let key = loc.key();
            let FileLoc::Demo { id, w, h } = loc else {
                let _ = tx.send(Update::MediaFailed(key));
                return;
            };
            let tx = tx.clone();
            std::thread::spawn(move || {
                // One of them comes slowly, to see how it loads.
                if id == 502 {
                    for step in 1..=8 {
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        let _ = tx.send(Update::MediaProgress {
                            key: key.clone(),
                            loaded: (w * h / 8) as usize * step / 8,
                        });
                    }
                }
                let pixels = super::demo::demo_pixels(id, w.max(1) as u32, h.max(1) as u32);
                let (image, size) = super::files::render_image(pixels, FULL_SIDE_MAX);
                let _ = tx.send(Update::MediaView(Answer::Picture { key, image, size }));
            });
            return;
        }
    };
    let _ = tx.send(Update::MediaView(answer));
}

/// `kMaxDisplayImageSize`.
pub const FULL_SIDE_MAX: u32 = 4096;

/// A picture's file decoded at its full size.
pub fn picture(key: String, bytes: &[u8]) -> Update {
    match image::load_from_memory(bytes) {
        Ok(decoded) => {
            let (image, size) = super::files::render_image(decoded.to_rgba8(), FULL_SIDE_MAX);
            Update::MediaView(Answer::Picture { key, image, size })
        }
        Err(e) => {
            debug!("media viewer picture: {e}");
            Update::MediaFailed(key)
        }
    }
}

/// A message with a photo, for tests.
#[cfg(test)]
pub fn demo_message() -> MessageItem {
    super::demo::demo_media_history(0).remove(0)
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn places_count_from_the_oldest() {
        // The newest 48 of 100: the oldest of them is the 53rd.
        assert_eq!(place(Some(0), 48, 100), Some(52));
        assert_eq!(place(Some(52), 48, 100), Some(0));
        assert_eq!(place(None, 48, 100), None);
        // The server's counts do not fit together.
        assert_eq!(place(Some(60), 48, 100), None);
        assert_eq!(place(Some(-1), 1, 100), None);
    }
}
