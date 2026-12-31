//! Saved Messages by the chats they came from (`Data::SavedMessages`).

use tdr_api::Client;
use tdr_storage::{MessageRow, PeerKey, PeerRow};
use tdr_tl::{enums, functions};

use crate::Result;
use crate::convert::{chat_row, input_peer, message_row, peer_key, user_row};

/// `PeerId::savedHiddenAuthorId`: stands for everyone who hid the name in forwards.
pub const HIDDEN_AUTHOR_ID: i64 = 2_666_000;

/// `kListFirstPerPage`, `kListPerPage`.
const FIRST_PAGE: i32 = 20;
const PAGE: i32 = 100;

/// The chats something was saved from, each with its last message, the pinned ones
/// first.
#[derive(Debug, Default)]
pub struct Sublists {
    pub list: Vec<(PeerKey, MessageRow)>,
    pub peers: Vec<PeerRow>,
}

impl Sublists {
    /// Adds a page; the date, the id and the chat the next one begins after.
    fn add(&mut self, answer: enums::messages::SavedDialogs) -> Option<(i32, i32, PeerKey)> {
        use enums::messages::SavedDialogs as S;
        let (dialogs, messages, chats, users, whole) = match answer {
            S::SavedDialogs(d) => (d.dialogs, d.messages, d.chats, d.users, true),
            S::Slice(d) => (d.dialogs, d.messages, d.chats, d.users, false),
            S::NotModified(_) => return None,
        };
        let peers = (users.iter().filter_map(user_row)).chain(chats.iter().filter_map(chat_row));
        for row in peers {
            if !self.peers.iter().any(|p| p.key == row.key) {
                self.peers.push(row);
            }
        }
        let rows: Vec<MessageRow> = messages.iter().filter_map(message_row).collect();
        let mut last = None;
        for dialog in &dialogs {
            let enums::SavedDialog::SavedDialog(d) = dialog else {
                continue;
            };
            let peer = peer_key(&d.peer);
            let Some(row) = rows.iter().find(|m| m.id == d.top_message) else {
                continue;
            };
            last = Some((row.date, row.id, peer));
            if !self.list.iter().any(|(p, _)| *p == peer) {
                self.list.push((peer, row.clone()));
            }
        }
        last.filter(|_| !whole)
    }
}

/// All of them (`messages.getPinnedSavedDialogs`, `messages.getSavedDialogs`).
pub async fn sublists(client: &Client) -> Result<Sublists> {
    let mut out = Sublists::default();
    let pinned = functions::messages::GetPinnedSavedDialogs {};
    out.add(client.invoke(&pinned).await?);
    let mut offset: Option<(i32, i32, PeerKey)> = None;
    loop {
        let before = out.list.len();
        let peer = offset.and_then(|(_, _, key)| {
            let hash = out.peers.iter().find(|p| p.key == key)?.access_hash;
            input_peer(key, hash)
        });
        let request = functions::messages::GetSavedDialogs {
            exclude_pinned: true,
            parent_peer: None,
            offset_date: offset.map_or(0, |o| o.0),
            offset_id: offset.map_or(0, |o| o.1),
            offset_peer: peer.unwrap_or(enums::InputPeer::Empty),
            limit: if offset.is_some() { PAGE } else { FIRST_PAGE },
            hash: 0,
        };
        offset = out.add(client.invoke(&request).await?);
        if offset.is_none() || out.list.len() == before {
            return Ok(out);
        }
    }
}
