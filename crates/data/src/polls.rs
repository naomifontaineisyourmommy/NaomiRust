//! Polls (`PollData`, `Api::Polls`): votes, results as they change, who voted.

use std::collections::HashMap;

use tdr_api::Client;
use tdr_storage::{PeerKey, PeerRow};
use tdr_tl::{enums, functions, types};

use crate::Result;
use crate::convert;

/// `kFirstPage`, `kPerPage` of the results' lists.
const VOTES_FIRST: i32 = 15;
const VOTES_PAGE: i32 = 50;

/// `PollData::applyResults` (and the poll itself, when it came). `true`: changed.
pub(crate) fn merge(
    media: &mut enums::MessageMedia,
    poll: Option<&enums::Poll>,
    results: &enums::PollResults,
) -> bool {
    let enums::MessageMedia::Poll(m) = media else {
        return false;
    };
    let mut changed = false;
    if let Some(poll) = poll
        && m.poll != *poll
    {
        m.poll = poll.clone();
        changed = true;
    }
    let enums::PollResults::PollResults(new) = results;
    let enums::PollResults::PollResults(old) = &mut m.results;
    let mut merged = new.clone();
    // A `min` list doesn't tell what we chose.
    merged.min = new.min && old.min;
    let old_voters = |option: &[u8]| {
        (old.results.iter().flatten()).find_map(|v| {
            let enums::PollAnswerVoters::PollAnswerVoters(v) = v;
            (*v.option == *option).then_some(v)
        })
    };
    if new.min {
        for enums::PollAnswerVoters::PollAnswerVoters(v) in merged.results.iter_mut().flatten() {
            if let Some(was) = old_voters(&v.option) {
                v.chosen = was.chosen;
                v.correct |= was.correct;
            }
        }
        merged.can_view_stats |= old.can_view_stats;
    }
    if merged.results.is_none() && !(!new.min && new.total_voters == Some(0)) {
        merged.results = old.results.clone();
    }
    merged.total_voters = merged.total_voters.or(old.total_voters);
    merged.recent_voters = merged.recent_voters.or_else(|| old.recent_voters.clone());
    if merged.solution.is_none() {
        merged.solution = old.solution.clone();
        merged.solution_entities = old.solution_entities.clone();
    }
    if merged.solution_media.is_none() {
        merged.solution_media = old.solution_media.clone();
    }
    if *old != merged {
        *old = merged;
        changed = true;
    }
    changed
}

/// The poll of a message.
pub(crate) fn media_of(message: &mut enums::Message) -> Option<&mut enums::MessageMedia> {
    match message {
        enums::Message::Message(m) => {
            (m.media.as_mut()).filter(|m| matches!(m, enums::MessageMedia::Poll(_)))
        }
        _ => None,
    }
}

/// A cached message's poll as the server sent it.
pub fn raw_of(raw: &Option<(i32, Vec<u8>)>) -> Option<enums::MessageMedia> {
    let mut message = crate::describe::parse::<enums::Message>(raw)?;
    media_of(&mut message).cloned()
}

/// The poll in `media`.
pub fn view(media: &enums::MessageMedia) -> Option<crate::media::PollView> {
    match crate::media::media_view(media)? {
        crate::media::MediaView::Poll(poll) => Some(poll),
        _ => None,
    }
}

impl crate::PollUpdate {
    /// Writes it into a poll. `true`: something changed.
    pub fn apply(&self, media: &mut enums::MessageMedia) -> bool {
        merge(media, self.poll.as_ref(), &self.results)
    }
}

/// `Polls::close`: the message is edited to have a closed poll.
pub async fn close(
    client: &Client,
    peer: enums::InputPeer,
    id: i32,
    media: &enums::MessageMedia,
) -> Result<enums::Updates> {
    let enums::MessageMedia::Poll(m) = media else {
        return Err(crate::Error::Unsupported("not a poll"));
    };
    let enums::Poll::Poll(mut poll) = m.poll.clone();
    poll.closed = true;
    let media = types::InputMediaPoll {
        poll: enums::Poll::Poll(poll),
        correct_answers: None,
        attached_media: None,
        solution: None,
        solution_entities: None,
        solution_media: None,
    };
    Ok(client
        .invoke(&functions::messages::EditMessage {
            no_webpage: false,
            invert_media: false,
            transcribed: false,
            peer,
            id,
            message: None,
            transcription_timestamps: None,
            media: Some(media.into()),
            reply_markup: None,
            entities: None,
            schedule_date: None,
            schedule_repeat_period: None,
            quick_reply_shortcut_id: None,
            rich_message: None,
        })
        .await?)
}

/// `messages.sendVote`; no options take the vote back.
pub async fn vote(
    client: &Client,
    peer: enums::InputPeer,
    id: i32,
    options: Vec<Vec<u8>>,
) -> Result<enums::Updates> {
    Ok(client
        .invoke(&functions::messages::SendVote {
            peer,
            msg_id: id,
            options: options.into_iter().map(Into::into).collect(),
        })
        .await?)
}

/// `messages.getPollResults`: how a poll goes now.
pub async fn results(
    client: &Client,
    peer: enums::InputPeer,
    id: i32,
    hash: i64,
) -> Result<enums::Updates> {
    Ok(client
        .invoke(&functions::messages::GetPollResults {
            peer,
            msg_id: id,
            poll_hash: hash,
        })
        .await?)
}

/// `messages.addPollAnswer`: an option of ours in a poll that takes them.
pub async fn add_answer(
    client: &Client,
    peer: enums::InputPeer,
    id: i32,
    text: String,
) -> Result<enums::Updates> {
    let answer = types::InputPollAnswer {
        text: types::TextWithEntities {
            text,
            entities: Vec::new(),
        }
        .into(),
        media: None,
    };
    Ok(client
        .invoke(&functions::messages::AddPollAnswer {
            peer,
            msg_id: id,
            answer: answer.into(),
        })
        .await?)
}

/// Those who chose an option of a public poll.
#[derive(Debug, Clone, Default)]
pub struct Voters {
    /// Who and when.
    pub list: Vec<(PeerKey, i32)>,
    pub total: i32,
    pub next: Option<String>,
    pub peers: Vec<PeerRow>,
}

/// A page of [`Voters`] (`messages.getPollVotes`).
pub async fn voters(
    client: &Client,
    peer: enums::InputPeer,
    id: i32,
    option: &[u8],
    offset: Option<String>,
) -> Result<Voters> {
    let limit = if offset.is_some() {
        VOTES_PAGE
    } else {
        VOTES_FIRST
    };
    let enums::messages::VotesList::VotesList(a) = client
        .invoke(&functions::messages::GetPollVotes {
            peer,
            id,
            option: Some(option.to_vec().into()),
            offset,
            limit,
        })
        .await?;
    let list = (a.votes.iter())
        .map(|v| match v {
            enums::MessagePeerVote::MessagePeerVote(v) => (convert::peer_key(&v.peer), v.date),
            enums::MessagePeerVote::InputOption(v) => (convert::peer_key(&v.peer), v.date),
            enums::MessagePeerVote::Multiple(v) => (convert::peer_key(&v.peer), v.date),
        })
        .collect();
    Ok(Voters {
        list,
        total: a.count,
        next: a.next_offset.clone().filter(|n| !n.is_empty()),
        peers: (a.users.iter().filter_map(convert::user_row))
            .chain(a.chats.iter().filter_map(convert::chat_row))
            .collect(),
    })
}

/// `HashPollShuffleValue`: the order of a poll whose answers are mixed for everyone.
pub fn shuffle_value(user: i64, poll: i64, option: &[u8]) -> u32 {
    let mut bytes = user.to_string().into_bytes();
    bytes.extend_from_slice(option);
    bytes.extend_from_slice((poll as u64).to_string().as_bytes());
    let mut crc = flate2::Crc::new();
    crc.update(&bytes);
    crc.sum()
}

/// `CountNicePercent`: percents that make 100 where they can.
pub fn percents(votes: &[i32], total: i32) -> Vec<i32> {
    if total <= 0 || votes.iter().any(|v| *v > total) {
        return vec![0; votes.len()];
    }
    let total = i64::from(total);
    let mut out: Vec<i32> = Vec::with_capacity(votes.len());
    // Equal votes grow together: (remainder, percent) -> who.
    let mut groups: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let mut left = 100;
    for (i, v) in votes.iter().enumerate() {
        let whole = i64::from(*v) * 100;
        let percent = whole / total;
        groups
            .entry((whole - percent * total, percent))
            .or_default()
            .push(i);
        left -= percent;
        out.push(percent as i32);
    }
    if left > 0 && left <= votes.len() as i64 {
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_by_key(|((remainder, percent), _)| (-remainder, *percent));
        for ((remainder, _), who) in groups {
            if remainder == 0 {
                break;
            }
            if who.len() as i64 <= left {
                left -= who.len() as i64;
                for i in who {
                    out[i] += 1;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_percents() {
        assert_eq!(percents(&[3, 1], 4), [75, 25]);
        // Two thirds are rounded up, one third stays.
        assert_eq!(percents(&[1, 2], 3), [33, 67]);
        // Three equal parts stay equal.
        assert_eq!(percents(&[1, 1, 1], 3), [33, 33, 33]);
        assert_eq!(percents(&[0, 0], 0), [0, 0]);
        // Several answers allowed: no more than 100 each, not in sum.
        assert_eq!(percents(&[2, 2], 2), [100, 100]);
    }

    fn poll(chosen: bool, voters: i32) -> enums::MessageMedia {
        let text = |t: &str| {
            enums::TextWithEntities::from(types::TextWithEntities {
                text: t.into(),
                entities: Vec::new(),
            })
        };
        types::MessageMediaPoll {
            poll: types::Poll {
                id: 1,
                closed: false,
                public_voters: false,
                multiple_choice: false,
                quiz: false,
                open_answers: false,
                revoting_disabled: false,
                shuffle_answers: false,
                hide_results_until_close: false,
                creator: false,
                subscribers_only: false,
                question: text("?"),
                answers: Vec::new(),
                close_period: None,
                close_date: None,
                countries_iso2: None,
                hash: 0,
            }
            .into(),
            results: results_of(false, chosen, voters),
            attached_media: None,
        }
        .into()
    }

    fn results_of(min: bool, chosen: bool, voters: i32) -> enums::PollResults {
        types::PollResults {
            min,
            has_unread_votes: false,
            can_view_stats: false,
            results: Some(vec![
                types::PollAnswerVoters {
                    chosen,
                    correct: false,
                    option: vec![1].into(),
                    voters: Some(voters),
                    recent_voters: Some(Vec::new()),
                }
                .into(),
            ]),
            total_voters: Some(voters),
            recent_voters: None,
            solution: None,
            solution_entities: None,
            solution_media: None,
        }
        .into()
    }

    #[test]
    fn short_results_keep_our_vote() {
        let mut media = poll(true, 1);
        assert!(merge(&mut media, None, &results_of(true, false, 5)));
        let enums::MessageMedia::Poll(m) = &media else {
            panic!()
        };
        assert_eq!(m.results, results_of(false, true, 5));
        // The same again changes nothing; a whole answer takes the vote away.
        assert!(!merge(&mut media, None, &results_of(true, false, 5)));
        assert!(merge(&mut media, None, &results_of(false, false, 4)));
    }
}
