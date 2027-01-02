//! What a message's menu does on the server: deleting
//! (`Histories::deleteMessages`), editing (`Api::EditTextMessage`) and
//! forwarding (`ApiWrap::forwardMessages`).

use tdr_storage::{PeerKey, PeerKind};
use tdr_tl::{enums, functions, types};

use crate::send_files::{OutMedia, known_media};
use crate::{Applied, OutEntity, Result, Sync, convert, describe, out_entity, tdr_crypto_random};

/// `MaxSelectedItems`, and the most ids in one request.
pub const MAX_SELECTED: usize = 100;

/// Messages to forward (`Data::ResolvedForwardDraft`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutForward {
    pub from: PeerKey,
    pub ids: Vec<i32>,
    /// Without the senders' names (`ForwardOptions::NoSenderNames`).
    pub drop_author: bool,
    /// And without the captions (`ForwardOptions::NoNamesAndCaptions`).
    pub drop_captions: bool,
}

/// What an edit changes besides the text.
#[derive(Debug, Clone, Default)]
pub struct MediaChange {
    /// A file uploaded for it, in place of what it has.
    pub media: Option<OutMedia>,
    /// Its own media goes under a spoiler, or comes out.
    pub spoiler: Option<bool>,
    /// The caption goes above the media, or under it.
    pub invert: Option<bool>,
}

impl Sync {
    /// Deletes messages: here at once, then on the server (`revoke`: for
    /// everyone; channels and supergroups always do). `shown` is told between
    /// the two. Not deleted by the server, they come back.
    pub async fn delete_messages(
        &mut self,
        peer: PeerKey,
        ids: &[i32],
        revoke: bool,
        shown: impl FnOnce(&Self, &Applied),
    ) -> Result<Applied> {
        let mut applied = Applied::default();
        let channel = peer.kind == PeerKind::Channel;
        let input = convert::input_peer(peer, self.store.access_hash(peer)?);
        if ids.is_empty() || input.is_none() {
            return Ok(applied);
        }
        self.store.write(|w| {
            w.delete_messages(peer, ids)?;
            if !w.fix_deleted_top(peer)? {
                applied.lost_tops.push(peer);
            }
            Ok(())
        })?;
        applied.deleted = ids.len();
        if channel {
            applied.deleted_channel_messages = ids.iter().map(|&id| (peer, id)).collect();
        }
        shown(self, &applied);
        for part in ids.chunks(MAX_SELECTED) {
            let update: enums::Update = match (channel, &input) {
                (true, Some(enums::InputPeer::Channel(c))) => {
                    let enums::messages::AffectedMessages::AffectedMessages(a) = self
                        .client
                        .invoke(&functions::channels::DeleteMessages {
                            channel: types::InputChannel {
                                channel_id: c.channel_id,
                                access_hash: c.access_hash,
                            }
                            .into(),
                            id: part.to_vec(),
                        })
                        .await?;
                    types::UpdateDeleteChannelMessages {
                        channel_id: peer.id,
                        messages: part.to_vec(),
                        pts: a.pts,
                        pts_count: a.pts_count,
                    }
                    .into()
                }
                (true, _) => break,
                (false, _) => {
                    let enums::messages::AffectedMessages::AffectedMessages(a) = self
                        .client
                        .invoke(&functions::messages::DeleteMessages {
                            revoke,
                            id: part.to_vec(),
                        })
                        .await?;
                    types::UpdateDeleteMessages {
                        messages: part.to_vec(),
                        pts: a.pts,
                        pts_count: a.pts_count,
                    }
                    .into()
                }
            };
            let more = self
                .feed(
                    types::UpdateShort {
                        update,
                        date: self.client.server_time(),
                    }
                    .into(),
                )
                .await?;
            applied.merge(more);
        }
        Ok(applied)
    }

    /// Deletes a private chat's messages sent from `from` till `till` (excluded):
    /// `Histories::deleteMessagesByDates`.
    pub async fn delete_days(
        &mut self,
        peer: PeerKey,
        (from, till): (i32, i32),
        revoke: bool,
    ) -> Result<Applied> {
        let mut applied = Applied::default();
        let input = convert::input_peer(peer, self.store.access_hash(peer)?);
        let Some(input) = input.filter(|_| peer.kind == PeerKind::User) else {
            return Ok(applied);
        };
        loop {
            let enums::messages::AffectedHistory::AffectedHistory(a) = self
                .client
                .invoke(&functions::messages::DeleteHistory {
                    just_clear: true,
                    revoke,
                    peer: input.clone(),
                    max_id: 0,
                    min_date: Some(from - 1),
                    max_date: Some(till),
                })
                .await?;
            let ids = self.store.write(|w| {
                let ids = w.messages_between(peer, from, till)?;
                w.delete_messages(peer, &ids)?;
                if !w.fix_deleted_top(peer)? {
                    applied.lost_tops.push(peer);
                }
                Ok(ids)
            })?;
            applied.deleted += ids.len();
            let update = types::UpdateDeleteMessages {
                messages: ids,
                pts: a.pts,
                pts_count: a.pts_count,
            };
            let more = self
                .feed(
                    types::UpdateShort {
                        update: update.into(),
                        date: self.client.server_time(),
                    }
                    .into(),
                )
                .await?;
            applied.merge(more);
            // The server deletes in parts.
            if a.offset <= 0 {
                return Ok(applied);
            }
        }
    }

    /// Changes a message's text or a media's caption (`messages.editMessage`).
    /// Formatting the message field does not know (links, mentions by name,
    /// a code block's language) stays on the parts that were not changed.
    pub async fn edit_message(
        &mut self,
        peer: PeerKey,
        id: i32,
        text: &str,
        entities: &[OutEntity],
        change: MediaChange,
    ) -> Result<Applied> {
        let Some(input) = convert::input_peer(peer, self.store.access_hash(peer)?) else {
            return Ok(Applied::default());
        };
        let old = self
            .store
            .message(peer, id)?
            .and_then(|row| describe::parse::<enums::Message>(&row.raw));
        let mut out: Vec<enums::MessageEntity> = entities.iter().map(out_entity).collect();
        let mut invert_media = false;
        let mut media = change.media;
        // Its own media is sent again only when its spoiler changes.
        let own = change.spoiler.filter(|_| media.is_none());
        if let Some(enums::Message::Message(m)) = old {
            invert_media = m.invert_media;
            if let (Some(spoiler), Some(own)) = (own, &m.media) {
                media = known_media(own, spoiler);
            }
            let kept = kept_entities(&m.message, text, m.entities.as_deref().unwrap_or_default());
            for e in kept {
                match e {
                    // The field has the block, without its language.
                    enums::MessageEntity::Pre(e) => {
                        if let Some(enums::MessageEntity::Pre(own)) = out.iter_mut().find(|o| {
                            matches!(o, enums::MessageEntity::Pre(o)
                                if o.offset == e.offset && o.length == e.length)
                        }) {
                            own.language = e.language;
                        }
                    }
                    enums::MessageEntity::MentionName(e) => {
                        let user = PeerKey::user(e.user_id);
                        if let Some(access_hash) = self.store.access_hash(user)? {
                            out.push(
                                types::InputMessageEntityMentionName {
                                    offset: e.offset,
                                    length: e.length,
                                    user_id: types::InputUser {
                                        user_id: e.user_id,
                                        access_hash,
                                    }
                                    .into(),
                                }
                                .into(),
                            );
                        }
                    }
                    e => out.push(e),
                }
            }
        }
        let mut request = functions::messages::EditMessage {
            transcribed: false,
            transcription_timestamps: None,
            no_webpage: false,
            invert_media: change.invert.unwrap_or(invert_media),
            peer: input,
            id,
            message: Some(text.to_string()),
            media: media.map(|m| m.0),
            reply_markup: None,
            entities: (!out.is_empty()).then_some(out),
            schedule_date: None,
            schedule_repeat_period: None,
            quick_reply_shortcut_id: None,
            rich_message: None,
        };
        let updates = match self
            .client
            .invoke(&request)
            .await
            .map_err(crate::Error::from)
        {
            // The cached message is asked for again, once.
            Err(e) if own.is_some() && crate::media::is_file_reference_error(&e) => {
                self.fetch_messages(peer, &[id]).await?;
                let fresh = self
                    .store
                    .message(peer, id)?
                    .and_then(|row| describe::parse::<enums::Message>(&row.raw));
                if let Some(enums::Message::Message(m)) = fresh
                    && let (Some(spoiler), Some(fresh)) = (own, &m.media)
                {
                    request.media = known_media(fresh, spoiler).map(|m| m.0);
                }
                self.client.invoke(&request).await?
            }
            answer => answer?,
        };
        self.feed(updates).await
    }

    /// Forwards messages to a chat (or into its thread `top_id`).
    pub async fn forward_messages(
        &mut self,
        to: PeerKey,
        forward: &OutForward,
        top_id: Option<i32>,
    ) -> Result<Applied> {
        let mut applied = Applied::default();
        let from_peer = convert::input_peer(forward.from, self.store.access_hash(forward.from)?);
        let to_peer = convert::input_peer(to, self.store.access_hash(to)?);
        let (Some(from_peer), Some(to_peer)) = (from_peer, to_peer) else {
            return Err(crate::Error::Unsupported("this chat"));
        };
        let mut ids = forward.ids.clone();
        ids.sort_unstable();
        for part in ids.chunks(MAX_SELECTED) {
            let updates = self
                .client
                .invoke(&functions::messages::ForwardMessages {
                    silent: false,
                    background: false,
                    with_my_score: false,
                    drop_author: forward.drop_author,
                    drop_media_captions: forward.drop_captions,
                    noforwards: false,
                    allow_paid_floodskip: false,
                    from_ephemeral: false,
                    from_peer: from_peer.clone(),
                    id: part.to_vec(),
                    random_id: part
                        .iter()
                        .map(|_| i64::from_le_bytes(tdr_crypto_random()))
                        .collect(),
                    to_peer: to_peer.clone(),
                    top_msg_id: top_id,
                    reply_to: None,
                    schedule_date: None,
                    schedule_repeat_period: None,
                    send_as: self.send_as_input(to)?,
                    quick_reply_shortcut: None,
                    effect: None,
                    video_timestamp: None,
                    allow_paid_stars: None,
                    suggested_post: None,
                })
                .await?;
            applied.merge(self.feed(updates).await?);
        }
        Ok(applied)
    }
}

/// The entities of `old` that the message field can't hold and that lie in
/// the start or the end the two texts share, at their places in `new`
/// (offsets are UTF-16).
fn kept_entities(
    old: &str,
    new: &str,
    entities: &[enums::MessageEntity],
) -> Vec<enums::MessageEntity> {
    use enums::MessageEntity as E;
    let old: Vec<u16> = old.encode_utf16().collect();
    let new: Vec<u16> = new.encode_utf16().collect();
    let most = old.len().min(new.len());
    let head = (0..most).take_while(|&i| old[i] == new[i]).count();
    let tail = (0..most - head)
        .take_while(|&i| old[old.len() - 1 - i] == new[new.len() - 1 - i])
        .count();
    let shift = new.len() as i32 - old.len() as i32;
    // Where a range went, if all of it is unchanged.
    let place = |offset: i32, length: i32| {
        if offset + length <= head as i32 {
            Some(offset)
        } else if offset >= (old.len() - tail) as i32 {
            Some(offset + shift)
        } else {
            None
        }
    };
    entities
        .iter()
        .filter_map(|e| {
            let mut e = e.clone();
            let (offset, length) = match &mut e {
                E::TextUrl(e) => (&mut e.offset, e.length),
                E::MentionName(e) => (&mut e.offset, e.length),
                E::FormattedDate(e) => (&mut e.offset, e.length),
                E::Pre(e) if !e.language.is_empty() => (&mut e.offset, e.length),
                _ => return None,
            };
            *offset = place(*offset, length)?;
            Some(e)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(offset: i32, length: i32) -> enums::MessageEntity {
        types::MessageEntityTextUrl {
            offset,
            length,
            url: "https://example.com".into(),
        }
        .into()
    }

    #[test]
    fn links_stay_on_unchanged_text() {
        // Two links, the text between them edited.
        let old = "one middle two";
        let entities = [link(0, 3), link(11, 3)];
        assert_eq!(
            kept_entities(old, "one 😀 other two", &entities),
            [link(0, 3), link(13, 3)]
        );
        assert_eq!(kept_entities(old, old, &entities), entities);
        // The first one's text changed: only the second stays.
        assert_eq!(
            kept_entities(old, "on middle two", &entities),
            [link(10, 3)]
        );
        assert!(kept_entities(old, "", &entities).is_empty());
    }

    #[test]
    fn formatting_of_the_field_is_not_doubled() {
        let bold = types::MessageEntityBold {
            offset: 0,
            length: 3,
        };
        assert!(kept_entities("one", "one", &[bold.into()]).is_empty());
    }
}
