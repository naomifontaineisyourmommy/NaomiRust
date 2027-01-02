//! Message reactions (tdesktop's `Data::Reactions`): the reactions the server
//! offers (`messages.getAvailableReactions`), the top and recent ones (the
//! order of the selector), and sending ours (`messages.sendReaction`).

use super::*;
use tdr_api::Client;
use tdr_tl::{enums, functions};

use crate::Result;
use crate::describe::ReactionKey;
use crate::emoji_sets::{EmojiDocument, emoji_document};

/// An emoji reaction of the server's list (`Data::Reaction`) with the
/// animations it is drawn with.
#[derive(Debug, Clone)]
pub struct Available {
    pub emoticon: String,
    pub title: String,
    pub premium: bool,
    /// Not offered for new reactions any more (`inactive`).
    pub inactive: bool,
    /// The icon in message reactions (its first frame) and the selector
    /// (`centerIcon`; older reactions have only `selectAnimation`).
    pub center: Option<EmojiDocument>,
    pub select: Option<EmojiDocument>,
    pub appear: Option<EmojiDocument>,
    pub activate: Option<EmojiDocument>,
    pub effect: Option<EmojiDocument>,
    pub around: Option<EmojiDocument>,
}

impl Available {
    /// Every document it has (to be downloaded like custom emoji).
    pub fn documents(&self) -> impl Iterator<Item = &EmojiDocument> {
        [
            &self.center,
            &self.select,
            &self.appear,
            &self.activate,
            &self.effect,
            &self.around,
        ]
        .into_iter()
        .flatten()
    }
}

/// `messages.getAvailableReactions`, with all their documents as sent (to be
/// downloaded like custom emoji).
pub async fn available(client: &Client) -> Result<(Vec<Available>, Vec<enums::Document>)> {
    let answer = client
        .invoke(&functions::messages::GetAvailableReactions { hash: 0 })
        .await?;
    let enums::messages::AvailableReactions::AvailableReactions(list) = answer else {
        return Ok((Vec::new(), Vec::new()));
    };
    let raw: Vec<enums::Document> = list
        .reactions
        .iter()
        .flat_map(|r| {
            let enums::AvailableReaction::AvailableReaction(r) = r;
            [
                Some(&r.select_animation),
                Some(&r.appear_animation),
                Some(&r.activate_animation),
                Some(&r.effect_animation),
                r.center_icon.as_ref(),
                r.around_animation.as_ref(),
            ]
            .into_iter()
            .flatten()
            .cloned()
        })
        .collect();
    let list = list
        .reactions
        .iter()
        .map(|r| {
            let enums::AvailableReaction::AvailableReaction(r) = r;
            Available {
                emoticon: r.reaction.clone(),
                title: r.title.clone(),
                premium: r.premium,
                inactive: r.inactive,
                center: r.center_icon.as_ref().and_then(emoji_document),
                select: emoji_document(&r.select_animation),
                appear: emoji_document(&r.appear_animation),
                activate: emoji_document(&r.activate_animation),
                effect: emoji_document(&r.effect_animation),
                around: r.around_animation.as_ref().and_then(emoji_document),
            }
        })
        .collect();
    Ok((list, raw))
}

fn keys(answer: enums::messages::Reactions) -> Vec<ReactionKey> {
    match answer {
        enums::messages::Reactions::Reactions(r) => {
            r.reactions.iter().filter_map(ReactionKey::of).collect()
        }
        enums::messages::Reactions::NotModified => Vec::new(),
    }
}

/// `messages.getTopReactions` (`kTopReactionsLimit`).
pub async fn top(client: &Client) -> Result<Vec<ReactionKey>> {
    Ok(keys(
        client
            .invoke(&functions::messages::GetTopReactions { limit: 14, hash: 0 })
            .await?,
    ))
}

/// `messages.getRecentReactions` (`kRecentReactionsLimit`).
pub async fn recent(client: &Client) -> Result<Vec<ReactionKey>> {
    Ok(keys(
        client
            .invoke(&functions::messages::GetRecentReactions { limit: 40, hash: 0 })
            .await?,
    ))
}

/// `messages.sendReaction` with all our reactions to the message (none: ours
/// are taken back).
pub async fn send(
    client: &Client,
    peer: enums::InputPeer,
    msg_id: i32,
    chosen: &[ReactionKey],
    add_to_recent: bool,
) -> Result<enums::Updates> {
    Ok(client
        .invoke(&functions::messages::SendReaction {
            big: false,
            add_to_recent,
            peer,
            msg_id,
            reaction: Some(chosen.iter().map(ReactionKey::tl).collect()),
        })
        .await?)
}

/// One of our Saved Messages tags (`savedReactionTag`): its name, if given,
/// and how many messages have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedTag {
    pub key: ReactionKey,
    pub title: Option<String>,
    pub count: i32,
}

/// `messages.getSavedReactionTags`: the tags we used, most used first.
pub async fn saved_tags(client: &Client) -> Result<Vec<SavedTag>> {
    let answer = client
        .invoke(&functions::messages::GetSavedReactionTags {
            peer: None,
            hash: 0,
        })
        .await?;
    Ok(match answer {
        enums::messages::SavedReactionTags::SavedReactionTags(t) => t
            .tags
            .iter()
            .filter_map(|t| {
                let enums::SavedReactionTag::SavedReactionTag(t) = t;
                Some(SavedTag {
                    key: ReactionKey::of(&t.reaction)?,
                    title: t.title.clone().filter(|t| !t.is_empty()),
                    count: t.count,
                })
            })
            .collect(),
        enums::messages::SavedReactionTags::NotModified => Vec::new(),
    })
}

/// `messages.getDefaultTagReactions`: the tags offered to everyone.
pub async fn default_tags(client: &Client) -> Result<Vec<ReactionKey>> {
    Ok(keys(
        client
            .invoke(&functions::messages::GetDefaultTagReactions { hash: 0 })
            .await?,
    ))
}

impl Sync {
    /// Sends a text message and records it in the cache.
    /// `HistoryItem::toggleReaction`: our reaction `key` to a message is chosen
    /// (in place of ours without Premium, beside them with it, up to three) or
    /// taken back. The message shows it at once (`reactionsWithLocal`), then
    /// `messages.sendReaction` sends all ours.
    /// Returns what [`Sync::send_reaction`] sends then (`None`: nothing).
    pub async fn toggle_reaction(
        &mut self,
        peer: PeerKey,
        msg_id: i32,
        key: &describe::ReactionKey,
    ) -> Result<Option<(Vec<describe::ReactionKey>, bool)>> {
        let premium = self
            .store
            .peer(PeerKey::user(self.self_id))?
            .map(|p| describe::peer_info(&p).premium)
            .unwrap_or(false);
        let mut row = self.store.message(peer, msg_id)?;
        // Cached without its blob (a compact update before the fix) or with
        // one this layer can't read: asked for again first, else nothing is sent.
        let readable = |r: &tdr_storage::MessageRow| {
            r.raw.as_ref().is_some_and(|(layer, bytes)| {
                tdr_tl::from_stored::<enums::Message>(*layer, bytes).is_some()
            })
        };
        if row.as_ref().is_some_and(|r| !readable(r)) {
            self.fetch_messages(peer, &[msg_id]).await?;
            row = self.store.message(peer, msg_id)?;
        }
        // Not in the cache yet (found by a search in a profile).
        if row.is_none() {
            self.fetch_messages(peer, &[msg_id]).await?;
            row = self.store.message(peer, msg_id)?;
        }
        let Some(row) = row else {
            return Ok(None);
        };
        let Some((layer, bytes)) = &row.raw else {
            return Ok(None);
        };
        let Some(mut message) = tdr_tl::from_stored::<enums::Message>(*layer, bytes) else {
            return Ok(None);
        };
        let slot = match &mut message {
            enums::Message::Message(m) => &mut m.reactions,
            enums::Message::Service(m) => &mut m.reactions,
            enums::Message::Empty(_) => return Ok(None),
        };
        let mut r = match slot.take() {
            Some(enums::MessageReactions::MessageReactions(r)) => *r,
            None => types::MessageReactions {
                min: false,
                can_see_list: false,
                reactions_as_tags: false,
                results: Vec::new(),
                recent_reactions: None,
                top_reactors: None,
            },
        };
        let tl = key.tl();
        // Ours, in the order we chose them.
        let mut chosen: Vec<(i32, enums::Reaction)> = r
            .results
            .iter()
            .filter_map(|c| {
                let enums::ReactionCount::ReactionCount(c) = c;
                c.chosen_order.map(|o| (o, c.reaction.clone()))
            })
            .collect();
        chosen.sort_by_key(|(o, _)| *o);
        let mut chosen: Vec<enums::Reaction> = chosen.into_iter().map(|(_, r)| r).collect();
        let adding = !chosen.contains(&tl);
        if adding {
            let limit = if premium { 3 } else { 1 };
            chosen.push(tl.clone());
            while chosen.len() > limit {
                chosen.remove(0);
            }
        } else {
            chosen.retain(|c| *c != tl);
        }
        // The local copy: counts, our order and our recent entry.
        let me: enums::Peer = types::PeerUser {
            user_id: self.self_id,
        }
        .into();
        for c in &mut r.results {
            let enums::ReactionCount::ReactionCount(c) = c;
            let now_mine = chosen.contains(&c.reaction);
            if c.chosen_order.is_some() && !now_mine {
                c.count -= 1;
                c.chosen_order = None;
            }
        }
        for (order, reaction) in chosen.iter().enumerate() {
            let order = order as i32 + 1;
            match r.results.iter_mut().find_map(|c| {
                let enums::ReactionCount::ReactionCount(c) = c;
                (c.reaction == *reaction).then_some(c)
            }) {
                Some(c) => {
                    if c.chosen_order.is_none() {
                        c.count += 1;
                    }
                    c.chosen_order = Some(order);
                }
                None => r.results.push(
                    types::ReactionCount {
                        chosen_order: Some(order),
                        reaction: reaction.clone(),
                        count: 1,
                    }
                    .into(),
                ),
            }
        }
        r.results.retain(|c| {
            let enums::ReactionCount::ReactionCount(c) = c;
            c.count > 0
        });
        if let Some(recent) = &mut r.recent_reactions {
            recent.retain(|p| {
                let enums::MessagePeerReaction::MessagePeerReaction(p) = p;
                !(p.peer_id == me && !chosen.contains(&p.reaction))
            });
            if adding {
                recent.insert(
                    0,
                    types::MessagePeerReaction {
                        big: false,
                        unread: false,
                        my: true,
                        peer_id: me.clone(),
                        date: row.date,
                        reaction: tl.clone(),
                    }
                    .into(),
                );
            }
        }
        *slot = (!r.results.is_empty()).then(|| r.into());
        if let Some(local) = convert::message_row(&message) {
            self.store.write(|w| w.put_message(&local))?;
        }
        let keys: Vec<describe::ReactionKey> = chosen
            .iter()
            .filter_map(describe::ReactionKey::of)
            .collect();
        Ok(Some((keys, adding)))
    }

    /// Our reactions to a message, already in the cache, go to the server.
    pub async fn send_reaction(
        &mut self,
        peer: PeerKey,
        msg_id: i32,
        keys: &[describe::ReactionKey],
        adding: bool,
    ) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Applied::default());
        };
        let updates = reactions::send(&self.client, input, msg_id, keys, adding).await?;
        self.feed(updates).await
    }

    /// The first of the chat's messages with unseen reactions
    /// (`UnreadThings::requestReactions`: `kFirstRequestLimit` from the
    /// oldest), stored; the server's count replaces ours.
    pub async fn unread_reactions(&mut self, peer: PeerKey) -> Result<Vec<i32>> {
        const LIMIT: i32 = 10;
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Vec::new());
        };
        let answer = self
            .client
            .invoke(&functions::messages::GetUnreadReactions {
                peer: input,
                top_msg_id: None,
                saved_peer_id: None,
                offset_id: 1,
                add_offset: -LIMIT,
                limit: LIMIT,
                max_id: 0,
                min_id: 0,
            })
            .await?;
        let (messages, chats, users, count) = match answer {
            enums::messages::Messages::Messages(m) => {
                let count = m.messages.len() as i32;
                (m.messages, m.chats, m.users, count)
            }
            enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users, m.count),
            enums::messages::Messages::ChannelMessages(m) => {
                (m.messages, m.chats, m.users, m.count)
            }
            enums::messages::Messages::NotModified(_) => return Ok(Vec::new()),
        };
        let rows: Vec<MessageRow> = messages.iter().filter_map(convert::message_row).collect();
        self.store_loaded(&rows, &users, &chats)?;
        self.store.write(|w| w.set_unread_reactions(peer, count))?;
        let mut ids: Vec<i32> = rows.iter().map(|m| m.id).collect();
        ids.sort_unstable();
        Ok(ids)
    }
}
