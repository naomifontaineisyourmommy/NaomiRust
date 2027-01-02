//! The media viewer's pages: a chat's photos and videos around one of them
//! (`SharedMediaWithLastSlice`), with their place among all.

use tdr_api::Client;
use tdr_storage::{MessageRow, PeerRow};
use tdr_tl::{enums, functions};

use crate::media::{PhotoRef, photo_ref};
use crate::{Result, convert};

/// `kIdsLimit`: messages asked for at once, half on each side.
pub const PAGE: i32 = 48;

/// What the viewer pages through (`SharedMediaType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Photo,
    PhotoVideo,
    Gif,
}

impl Kind {
    fn tl(self) -> enums::MessagesFilter {
        match self {
            Kind::Photo => enums::MessagesFilter::InputMessagesFilterPhotos,
            Kind::PhotoVideo => enums::MessagesFilter::InputMessagesFilterPhotoVideo,
            Kind::Gif => enums::MessagesFilter::InputMessagesFilterGif,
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
    let request = search(peer, topic, kind.tl(), (id, -PAGE / 2));
    Ok(slice(client.invoke(&request).await?))
}

fn search(
    peer: enums::InputPeer,
    topic: Option<i32>,
    filter: enums::MessagesFilter,
    (offset_id, add_offset): (i32, i32),
) -> functions::messages::Search {
    functions::messages::Search {
        peer,
        q: String::new(),
        from_id: None,
        saved_peer_id: None,
        saved_reaction: None,
        top_msg_id: topic,
        filter,
        min_date: 0,
        max_date: 0,
        offset_id,
        add_offset,
        limit: PAGE,
        max_id: 0,
        min_id: 0,
        hash: 0,
    }
}

/// A photo somebody has or had as their userpic.
#[derive(Debug, Clone)]
pub struct Portrait {
    pub photo: PhotoRef,
    pub date: i32,
    /// The message about it (groups and channels only).
    pub id: i32,
}

/// Photos of a profile, the newest first, and how many there are in all.
#[derive(Debug, Clone, Default)]
pub struct Portraits {
    pub list: Vec<Portrait>,
    pub total: usize,
}

fn portrait(photo: &enums::Photo, id: i32) -> Option<Portrait> {
    let date = match photo {
        enums::Photo::Photo(p) => p.date,
        enums::Photo::Empty(_) => return None,
    };
    let photo = photo_ref(photo)?;
    Some(Portrait { photo, date, id })
}

/// A user's photos after the newest `known` ones.
pub async fn user_photos(client: &Client, user: enums::InputUser, known: i32) -> Result<Portraits> {
    let answer = client
        .invoke(&functions::photos::GetUserPhotos {
            user_id: user,
            offset: known,
            max_id: 0,
            limit: PAGE,
        })
        .await?;
    let (photos, total) = match &answer {
        enums::photos::Photos::Photos(p) => (&p.photos, known as usize + p.photos.len()),
        enums::photos::Photos::Slice(p) => (&p.photos, p.count.max(0) as usize),
    };
    Ok(Portraits {
        list: photos.iter().filter_map(|p| portrait(p, 0)).collect(),
        total,
    })
}

/// A group's or a channel's photos, from the messages about them older than `before`
/// (0: the newest).
pub async fn chat_photos(
    client: &Client,
    peer: enums::InputPeer,
    before: i32,
) -> Result<Portraits> {
    use enums::messages::Messages;
    let filter = enums::MessagesFilter::InputMessagesFilterChatPhotos;
    let request = search(peer, None, filter, (before, 0));
    let (messages, total) = match client.invoke(&request).await? {
        Messages::Messages(m) => {
            let total = m.messages.len() as i32;
            (m.messages, total)
        }
        Messages::Slice(m) => (m.messages, m.count),
        Messages::ChannelMessages(m) => (m.messages, m.count),
        Messages::NotModified(_) => (Vec::new(), 0),
    };
    Ok(Portraits {
        list: messages.iter().filter_map(chat_portrait).collect(),
        total: total.max(0) as usize,
    })
}

fn chat_portrait(message: &enums::Message) -> Option<Portrait> {
    let enums::Message::Service(m) = message else {
        return None;
    };
    match &m.action {
        enums::MessageAction::ChatEditPhoto(a) => portrait(&a.photo, m.id),
        _ => None,
    }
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
