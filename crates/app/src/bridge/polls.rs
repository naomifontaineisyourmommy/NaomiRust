//! Polls on the screen: what is known of each, wherever its message is (a chat, a
//! profile, the search), votes and the results as they change.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use tdr_api::Client;
use tdr_data::PollUpdate;
use tdr_data::media::{MediaView, PollView};
use tdr_data::tdr_storage::PeerKey;
use tdr_data::tdr_tl::enums;
use tokio::sync::mpsc;
use tracing::debug;

use super::{Command, MessageItem, Update};

type Raw = Option<(i32, Vec<u8>)>;

#[derive(Debug, Clone)]
pub enum Request {
    /// No options: the vote is taken back.
    Vote {
        peer: PeerKey,
        id: i32,
        poll: i64,
        options: Vec<Vec<u8>>,
    },
    /// How it goes now, for a poll on the screen.
    Refresh { peer: PeerKey, id: i32, hash: i64 },
    AddAnswer {
        peer: PeerKey,
        id: i32,
        poll: i64,
        text: String,
    },
    /// "Stop poll".
    Close { peer: PeerKey, id: i32, poll: i64 },
    /// What the server says, the poll whose request is over (the loop's own).
    Got(Arc<enums::Updates>, Option<i64>),
}

impl Request {
    pub fn peer(&self) -> Option<PeerKey> {
        match self {
            Request::Vote { peer, .. }
            | Request::Refresh { peer, .. }
            | Request::AddAnswer { peer, .. }
            | Request::Close { peer, .. } => Some(*peer),
            Request::Got(..) => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Answer {
    Changed(Box<PollView>),
    /// A vote or another request is over, with the server's error.
    Done(i64, Option<String>),
}

struct Known {
    media: enums::MessageMedia,
    at: HashSet<(PeerKey, i32)>,
}

fn polls() -> &'static Mutex<HashMap<i64, Known>> {
    static POLLS: OnceLock<Mutex<HashMap<i64, Known>>> = OnceLock::new();
    POLLS.get_or_init(Default::default)
}

/// A message's media goes to the window: a poll is remembered with its place, and its
/// answers get our order.
pub fn seen(mut view: MediaView, raw: &Raw, at: (PeerKey, i32), me: i64) -> MediaView {
    if let MediaView::Poll(poll) = &mut view {
        poll.sort_for(me);
        if let Some(media) = tdr_data::polls::raw_of(raw) {
            let mut polls = polls().lock().unwrap();
            let places = polls.remove(&poll.id).map(|k| k.at).unwrap_or_default();
            let mut known = Known { media, at: places };
            known.at.insert(at);
            polls.insert(poll.id, known);
        }
    }
    view
}

/// New results: what the window draws now, and the messages to write them into.
pub fn changed(update: &PollUpdate, me: i64) -> Option<(PollView, Vec<(PeerKey, i32)>)> {
    let mut polls = polls().lock().unwrap();
    let known = polls.get_mut(&update.id)?;
    if !update.apply(&mut known.media) {
        return None;
    }
    let mut view = tdr_data::polls::view(&known.media)?;
    view.sort_for(me);
    Some((view, known.at.iter().copied().collect()))
}

/// Asks the server beside the data loop; its answer comes back as [`Request::Got`].
pub fn ask(
    client: Client,
    input: Option<enums::InputPeer>,
    request: Request,
    back: mpsc::UnboundedSender<Command>,
    tx: mpsc::UnboundedSender<Update>,
) {
    let Some(input) = input else { return };
    tokio::spawn(async move {
        use tdr_data::polls as api;
        let (poll, answer) = match request {
            Request::Vote {
                id, poll, options, ..
            } => (Some(poll), api::vote(&client, input, id, options).await),
            Request::Refresh { id, hash, .. } => {
                (None, api::results(&client, input, id, hash).await)
            }
            Request::AddAnswer { id, poll, text, .. } => {
                (Some(poll), api::add_answer(&client, input, id, text).await)
            }
            Request::Close { id, poll, .. } => {
                let media = (polls().lock().unwrap().get(&poll)).map(|k| k.media.clone());
                let Some(media) = media else { return };
                (Some(poll), api::close(&client, input, id, &media).await)
            }
            Request::Got(..) => return,
        };
        match answer {
            Ok(updates) => {
                let _ = back.send(Command::Poll(Request::Got(Arc::new(updates), poll)));
            }
            Err(e) => {
                debug!("poll: {e}");
                if let Some(poll) = poll {
                    let _ = tx.send(Update::Poll(Answer::Done(poll, Some(e.to_string()))));
                }
            }
        }
    });
}

/// The demo's polls take votes too: what is said, and the messages changed.
pub fn demo(request: &Request, sent: &mut HashMap<PeerKey, Vec<MessageItem>>) -> Vec<Answer> {
    let mut shown: HashMap<i64, PollView> = (sent.values().flatten())
        .filter_map(|m| match m.media_view.as_deref()? {
            MediaView::Poll(poll) => Some((poll.id, poll.clone())),
            _ => None,
        })
        .collect();
    let answers = demo_answers(request, &mut shown);
    for m in sent.values_mut().flatten() {
        if let Some(MediaView::Poll(poll)) = m.media_view.as_deref()
            && let Some(now) = shown.get(&poll.id).filter(|now| *now != poll)
        {
            m.media_view = Some(Arc::new(MediaView::Poll(now.clone())));
        }
    }
    answers
}

fn demo_answers(request: &Request, shown: &mut HashMap<i64, PollView>) -> Vec<Answer> {
    let (id, options) = match request {
        Request::Vote { poll, options, .. } => (*poll, options.clone()),
        Request::AddAnswer { poll, text, .. } => {
            let Some(view) = shown.get_mut(poll) else {
                return vec![Answer::Done(*poll, None)];
            };
            view.answers.push(tdr_data::media::PollAnswerView {
                option: vec![100 + view.answers.len() as u8],
                text: text.clone(),
                ..Default::default()
            });
            return vec![
                Answer::Changed(Box::new(view.clone())),
                Answer::Done(*poll, None),
            ];
        }
        Request::Close { poll, .. } => {
            let Some(view) = shown.get_mut(poll) else {
                return Vec::new();
            };
            view.closed = true;
            return vec![Answer::Changed(Box::new(view.clone()))];
        }
        _ => return Vec::new(),
    };
    let Some(view) = shown.get_mut(&id) else {
        return vec![Answer::Done(id, None)];
    };
    let (was, now) = (view.voted, !options.is_empty());
    for (i, a) in view.answers.iter_mut().enumerate() {
        let on = options.contains(&a.option);
        a.voters += i32::from(on) - i32::from(a.chosen);
        a.chosen = on;
        // The quiz's right answer is known after the vote.
        if view.quiz && now {
            a.correct = i == 1;
        }
    }
    view.voted = now;
    view.total_voters += i32::from(now) - i32::from(was);
    vec![
        Answer::Changed(Box::new(view.clone())),
        Answer::Done(id, None),
    ]
}
