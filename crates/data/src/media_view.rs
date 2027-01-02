//! The media viewer's pages: a chat's photos and videos around one of them
//! (`SharedMediaWithLastSlice`), with their place among all.

use tdr_api::Client;
use tdr_storage::{MessageRow, PeerRow};
use tdr_tl::{enums, functions};

use crate::{Result, convert};

/// `kIdsLimit`: messages asked for at once, half on each side.
pub const PAGE: i32 = 48;

/// What the viewer pages through (`SharedMediaType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Photo,
    PhotoVideo,
}

impl Kind {
    fn tl(self) -> enums::MessagesFilter {
        match self {
            Kind::Photo => enums::MessagesFilter::InputMessagesFilterPhotos,
            Kind::PhotoVideo => enums::MessagesFilter::InputMessagesFilterPhotoVideo,
        }
    }
}

/// A part of the list, the newest first.
#[derive(Debug, Default)]
pub struct Slice {
    pub rows: Vec<MessageRow>,
    /// How many there are in all.
    pub total: i32,
    /// How many are newer than the first of `rows`.
    pub newer: Option<i32>,
    pub peers: Vec<PeerRow>,
}

/// The media around message `id` (`messages.search` with the message in the middle).
pub async fn around(
    client: &Client,
    peer: enums::InputPeer,
    topic: Option<i32>,
    kind: Kind,
    id: i32,
) -> Result<Slice> {
    let answer = client
        .invoke(&functions::messages::Search {
            peer,
            q: String::new(),
            from_id: None,
            saved_peer_id: None,
            saved_reaction: None,
            top_msg_id: topic,
            filter: kind.tl(),
            min_date: 0,
            max_date: 0,
            offset_id: id,
            add_offset: -PAGE / 2,
            limit: PAGE,
            max_id: 0,
            min_id: 0,
            hash: 0,
        })
        .await?;
    Ok(slice(answer))
}

fn slice(answer: enums::messages::Messages) -> Slice {
    use enums::messages::Messages;
    let (messages, chats, users, total, newer) = match answer {
        // All of them in one answer.
        Messages::Messages(m) => {
            let total = m.messages.len() as i32;
            (m.messages, m.chats, m.users, total, Some(0))
        }
        Messages::Slice(m) => (m.messages, m.chats, m.users, m.count, m.offset_id_offset),
        Messages::ChannelMessages(m) => (m.messages, m.chats, m.users, m.count, m.offset_id_offset),
        Messages::NotModified(_) => return Slice::default(),
    };
    // Everything came: the place is known even when it is not told.
    let whole = messages.len() as i32 >= total;
    Slice {
        rows: messages.iter().filter_map(convert::message_row).collect(),
        total,
        newer: newer.or(whole.then_some(0)),
        peers: users
            .iter()
            .filter_map(convert::user_row)
            .chain(chats.iter().filter_map(convert::chat_row))
            .collect(),
    }
}
