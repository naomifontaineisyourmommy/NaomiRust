//! Histories of chats and threads, pinned messages, topics, what is read.

use super::*;

/// `messages.getMessagesViews` (`ViewsManager`): posts seen, their counters back.
pub async fn fetch_message_views(
    client: &Client,
    peer: enums::InputPeer,
    ids: Vec<i32>,
) -> Result<enums::messages::MessageViews> {
    Ok(client
        .invoke(&functions::messages::GetMessagesViews {
            peer,
            id: ids,
            increment: true,
        })
        .await?)
}

/// A forum's topic (`forumTopic`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Topic {
    pub id: i32,
    pub title: String,
    /// `icon_color` (`ForumTopicIcons`), and its custom emoji instead.
    pub icon_color: i32,
    pub icon_emoji: Option<i64>,
    pub top_message: i32,
    pub unread: i32,
    pub pinned: bool,
    pub closed: bool,
    pub hidden: bool,
    pub muted: bool,
    /// Muted or not by its own setting; else as its forum is.
    pub own_mute: bool,
    /// Read up to this message; 0 or 1: never opened.
    pub read_inbox: i32,
    /// We created it.
    pub my: bool,
}

pub(super) fn pinned_key(peer: PeerKey) -> String {
    format!("pinned:{}:{}", peer.kind as i64, peer.id)
}

pub(super) fn topics_key(peer: PeerKey) -> String {
    format!("topics:{}:{}", peer.kind as i64, peer.id)
}

pub(super) fn topic_of(topic: &enums::ForumTopic, now: i32) -> Option<Topic> {
    let enums::ForumTopic::ForumTopic(f) = topic else {
        return None;
    };
    Some(Topic {
        id: f.id,
        title: f.title.clone(),
        icon_color: f.icon_color,
        icon_emoji: f.icon_emoji_id,
        top_message: f.top_message,
        unread: f.unread_count,
        pinned: f.pinned,
        closed: f.closed,
        hidden: f.hidden,
        muted: convert::mute_until(&f.notify_settings).is_some_and(|u| u > now),
        own_mute: convert::mute_until(&f.notify_settings).is_some(),
        read_inbox: f.read_inbox_max_id,
        my: f.my,
    })
}

/// The forum's topics as the server last listed them (its first page),
/// `None` when never loaded or unreadable by this layer.
pub fn cached_topics(store: &Storage, peer: PeerKey) -> Option<Vec<Topic>> {
    let raw = store.meta(&topics_key(peer)).ok()??;
    if raw.len() < 4 {
        return None;
    }
    let layer = i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i32);
    let mut out = Vec::new();
    let mut at = 4;
    while at + 4 <= raw.len() {
        let len = u32::from_le_bytes([raw[at], raw[at + 1], raw[at + 2], raw[at + 3]]) as usize;
        at += 4;
        let bytes = raw.get(at..at + len)?;
        at += len;
        let topic = tdr_tl::from_stored::<enums::ForumTopic>(layer, bytes)?;
        out.extend(topic_of(&topic, now));
    }
    Some(out)
}

/// The chat's pinned messages as last loaded (oldest first), from the cache:
/// the bar shows at once when a chat is opened. `None`: never loaded.
pub fn cached_pinned(store: &Storage, peer: PeerKey) -> Option<Vec<MessageRow>> {
    let raw = store.meta(&pinned_key(peer)).ok()??;
    Some(
        raw.as_chunks::<4>()
            .0
            .iter()
            .filter_map(|c| store.message(peer, i32::from_le_bytes(*c)).ok().flatten())
            .collect(),
    )
}

/// See [`Sync::history`].
#[derive(Debug)]
pub struct History {
    /// Newest first.
    pub messages: Vec<MessageRow>,
    /// How many came from the cache without a request.
    pub from_cache: usize,
    /// How many were loaded from the server.
    pub fetched: usize,
}

pub(super) const HISTORY_PAGE: usize = 100;

impl Sync {
    /// Loads messages by id (`ApiWrap::requestMessageData`: `channels.getMessages`
    /// or `messages.getMessages`), e.g. the replied ones, into the cache without
    /// touching its history segments. Returns the ids that exist.
    pub async fn fetch_messages(&mut self, peer: PeerKey, ids: &[i32]) -> Result<Vec<i32>> {
        let id: Vec<enums::InputMessage> = ids
            .iter()
            .map(|&id| enums::InputMessage::ID(types::InputMessageID { id }))
            .collect();
        let answer = if peer.kind == PeerKind::Channel {
            let Some(access_hash) = self.store.access_hash(peer)? else {
                return Ok(Vec::new());
            };
            self.client
                .invoke(&functions::channels::GetMessages {
                    channel: types::InputChannel {
                        channel_id: peer.id,
                        access_hash,
                    }
                    .into(),
                    id,
                })
                .await?
        } else {
            self.client
                .invoke(&functions::messages::GetMessages { id })
                .await?
        };
        let (messages, chats, users) = match answer {
            enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::ChannelMessages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::NotModified(_) => return Ok(Vec::new()),
        };
        let rows: Vec<MessageRow> = messages.iter().filter_map(convert::message_row).collect();
        let peers: Vec<_> = users
            .iter()
            .filter_map(convert::user_row)
            .chain(chats.iter().filter_map(convert::chat_row))
            .collect();
        self.store.write(|w| {
            for p in &peers {
                w.put_peer(p)?;
            }
            for m in &rows {
                w.put_message(m)?;
            }
            Ok(())
        })?;
        Ok(rows
            .iter()
            .filter(|m| m.peer == peer)
            .map(|m| m.id)
            .collect())
    }

    /// Marks incoming messages up to `max_id` as read (the user saw them), as tdesktop's
    /// `Histories::readInboxTill`: `messages.readHistory` (its pts goes through the
    /// update engine like any `updateReadHistoryInbox`) or `channels.readHistory`.
    pub async fn read_history(&mut self, peer: PeerKey, max_id: i32) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        if peer.kind == PeerKind::Channel {
            let Some(access_hash) = access_hash else {
                return Ok(Applied::default());
            };
            self.client
                .invoke(&functions::channels::ReadHistory {
                    channel: types::InputChannel {
                        channel_id: peer.id,
                        access_hash,
                    }
                    .into(),
                    max_id,
                })
                .await?;
            self.store.write(|w| w.set_read_inbox(peer, max_id, 0))?;
            return Ok(Applied {
                marks_changed: true,
                ..Default::default()
            });
        }
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Applied::default());
        };
        let enums::messages::AffectedMessages::AffectedMessages(affected) = self
            .client
            .invoke(&functions::messages::ReadHistory {
                peer: input,
                max_id,
            })
            .await?;
        let update = types::UpdateReadHistoryInbox {
            folder_id: None,
            peer: convert::peer_to_tl(peer),
            top_msg_id: None,
            max_id,
            still_unread_count: 0,
            pts: affected.pts,
            pts_count: affected.pts_count,
        };
        self.feed(
            types::UpdateShort {
                update: update.into(),
                date: self.client.server_time(),
            }
            .into(),
        )
        .await
    }

    /// The last `limit` messages of a chat: the cached segment first, older messages
    /// loaded from the server only if the cache does not have enough. For a channel its
    /// difference is fetched first (as tdesktop does when a channel is opened), since
    /// channel updates do not come through the common difference.
    /// One page of history around `offset_id` (`messages.getHistory` with
    /// `add_offset`), stored as plain messages (outside the cached segment). Newest
    /// first.
    pub async fn history_page(
        &mut self,
        peer: PeerKey,
        offset_id: i32,
        add_offset: i32,
        limit: i32,
    ) -> Result<Vec<MessageRow>> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Vec::new());
        };
        let answer = self
            .client
            .invoke(&functions::messages::GetHistory {
                peer: input,
                offset_id,
                offset_date: 0,
                add_offset,
                limit,
                max_id: 0,
                min_id: 0,
                hash: 0,
            })
            .await?;
        let (messages, chats, users) = match answer {
            enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::ChannelMessages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::NotModified(_) => return Ok(Vec::new()),
        };
        let mut rows: Vec<MessageRow> = messages.iter().filter_map(convert::message_row).collect();
        rows.sort_by_key(|m| std::cmp::Reverse(m.id));
        let peers: Vec<_> = users
            .iter()
            .filter_map(convert::user_row)
            .chain(chats.iter().filter_map(convert::chat_row))
            .collect();
        self.store.write(|w| {
            for p in &peers {
                w.put_peer(p)?;
            }
            for m in &rows {
                w.put_message(m)?;
            }
            Ok(())
        })?;
        Ok(rows)
    }

    /// A page of a thread (a topic, a post's comments; `messages.getReplies`)
    /// older than `offset_id` (0: its newest), newest first, with the thread's
    /// message count. The messages go to the cache.
    pub async fn replies_page(
        &mut self,
        peer: PeerKey,
        root: i32,
        offset_id: i32,
        add_offset: i32,
        limit: i32,
    ) -> Result<(Vec<MessageRow>, i32)> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok((Vec::new(), 0));
        };
        let answer = self
            .client
            .invoke(&functions::messages::GetReplies {
                peer: input,
                msg_id: root,
                offset_id,
                offset_date: 0,
                add_offset,
                limit,
                max_id: 0,
                min_id: 0,
                hash: 0,
            })
            .await?;
        self.thread_rows(answer)
    }

    /// What was forwarded to Saved Messages from a chat (`Data::SavedSublist`),
    /// likewise.
    pub async fn saved_page(
        &mut self,
        from: PeerKey,
        offset_id: i32,
        add_offset: i32,
        limit: i32,
    ) -> Result<(Vec<MessageRow>, i32)> {
        let access_hash = self.store.access_hash(from)?;
        let Some(peer) = convert::input_peer(from, access_hash) else {
            return Ok((Vec::new(), 0));
        };
        let answer = self
            .client
            .invoke(&functions::messages::GetSavedHistory {
                parent_peer: None,
                peer,
                offset_id,
                offset_date: 0,
                add_offset,
                limit,
                max_id: 0,
                min_id: 0,
                hash: 0,
            })
            .await?;
        self.thread_rows(answer)
    }

    pub(super) fn thread_rows(
        &mut self,
        answer: enums::messages::Messages,
    ) -> Result<(Vec<MessageRow>, i32)> {
        let (messages, chats, users, count) = match answer {
            enums::messages::Messages::Messages(m) => {
                let count = m.messages.len() as i32;
                (m.messages, m.chats, m.users, count)
            }
            enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users, m.count),
            enums::messages::Messages::ChannelMessages(m) => {
                (m.messages, m.chats, m.users, m.count)
            }
            enums::messages::Messages::NotModified(_) => return Ok((Vec::new(), 0)),
        };
        let mut rows: Vec<MessageRow> = messages.iter().filter_map(convert::message_row).collect();
        rows.sort_by_key(|m| std::cmp::Reverse(m.id));
        self.store_loaded(&rows, &users, &chats)?;
        Ok((rows, count))
    }

    /// A post's discussion (`messages.getDiscussionMessage`): the group and the
    /// root message there (the post's copy), newest first (an album has several).
    pub async fn discussion(
        &mut self,
        channel: PeerKey,
        post: i32,
    ) -> Result<Option<(PeerKey, Vec<MessageRow>)>> {
        let access_hash = self.store.access_hash(channel)?;
        let Some(input) = convert::input_peer(channel, access_hash) else {
            return Ok(None);
        };
        let enums::messages::DiscussionMessage::DiscussionMessage(d) = self
            .client
            .invoke(&functions::messages::GetDiscussionMessage {
                peer: input,
                msg_id: post,
            })
            .await?;
        let mut rows: Vec<MessageRow> =
            d.messages.iter().filter_map(convert::message_row).collect();
        rows.sort_by_key(|m| std::cmp::Reverse(m.id));
        self.store_loaded(&rows, &d.users, &d.chats)?;
        Ok(rows.first().map(|m| m.peer).map(|group| (group, rows)))
    }

    /// `ViewsManager::viewsIncrement`: shown posts are counted as viewed, and
    /// their views, forwards and comments come fresh.
    pub async fn message_views(&mut self, peer: PeerKey, ids: Vec<i32>) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Applied::default());
        };
        let answer = fetch_message_views(&self.client, input, ids.clone()).await?;
        self.apply_message_views(peer, &ids, answer)
    }

    /// The answer of [`fetch_message_views`] (asked for outside the data
    /// loop, so a slow server never holds it) written to the cache.
    pub fn apply_message_views(
        &mut self,
        peer: PeerKey,
        ids: &[i32],
        answer: enums::messages::MessageViews,
    ) -> Result<Applied> {
        let enums::messages::MessageViews::MessageViews(answer) = answer;
        self.store_loaded(&[], &answer.users, &answer.chats)?;
        let mut applied = Applied::default();
        self.store.write(|w| {
            for (id, views) in ids.iter().zip(&answer.views) {
                let enums::MessageViews::MessageViews(v) = views;
                if patch_message(w, peer, *id, |m| {
                    set_message_counters(m, v.views, v.forwards, v.replies.as_ref())
                })? {
                    applied.edited += 1;
                }
            }
            Ok(())
        })?;
        Ok(applied)
    }

    /// `RepliesList::sendReadTillRequest`: a thread (comments, a forum topic)
    /// read up to `max_id`.
    pub async fn read_discussion(&mut self, peer: PeerKey, root: i32, max_id: i32) -> Result<()> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(());
        };
        self.client
            .invoke(&functions::messages::ReadDiscussion {
                peer: input,
                msg_id: root,
                read_max_id: max_id,
            })
            .await?;
        Ok(())
    }

    /// `ApiWrap::markContentsRead`: messages seen with their unread
    /// reactions (or media, mentions): read here first, then on the server
    /// (`messages.readMessageContents`, `channels.readMessageContents`).
    pub async fn read_message_contents(&mut self, peer: PeerKey, ids: &[i32]) -> Result<Applied> {
        let mut applied = Applied::default();
        self.store.write(|w| {
            for id in ids {
                read_contents(w, peer, *id, &mut applied)?;
            }
            Ok(())
        })?;
        let access_hash = self.store.access_hash(peer)?;
        if peer.kind == PeerKind::Channel {
            let Some(enums::InputPeer::Channel(c)) = convert::input_peer(peer, access_hash) else {
                return Ok(applied);
            };
            self.client
                .invoke(&functions::channels::ReadMessageContents {
                    channel: types::InputChannel {
                        channel_id: c.channel_id,
                        access_hash: c.access_hash,
                    }
                    .into(),
                    id: ids.to_vec(),
                })
                .await?;
            return Ok(applied);
        }
        let enums::messages::AffectedMessages::AffectedMessages(affected) = self
            .client
            .invoke(&functions::messages::ReadMessageContents { id: ids.to_vec() })
            .await?;
        let update = types::UpdateReadMessagesContents {
            messages: ids.to_vec(),
            pts: affected.pts,
            pts_count: affected.pts_count,
            date: None,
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
        Ok(applied)
    }

    /// The chat's pinned messages (`messages.search` with
    /// `inputMessagesFilterPinned`), oldest first, stored.
    pub async fn pinned_messages(&mut self, peer: PeerKey) -> Result<Vec<MessageRow>> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Vec::new());
        };
        let answer = self
            .client
            .invoke(&functions::messages::Search {
                peer: input,
                q: String::new(),
                from_id: None,
                saved_peer_id: None,
                saved_reaction: None,
                top_msg_id: None,
                filter: enums::MessagesFilter::InputMessagesFilterPinned,
                min_date: 0,
                max_date: 0,
                offset_id: 0,
                add_offset: 0,
                limit: 100,
                max_id: 0,
                min_id: 0,
                hash: 0,
            })
            .await?;
        let (messages, chats, users) = match answer {
            enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::ChannelMessages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::NotModified(_) => return Ok(Vec::new()),
        };
        let mut rows: Vec<MessageRow> = messages.iter().filter_map(convert::message_row).collect();
        self.store_loaded(&rows, &users, &chats)?;
        rows.sort_by_key(|m| m.id);
        let ids: Vec<u8> = rows.iter().flat_map(|m| m.id.to_le_bytes()).collect();
        let key = pinned_key(peer);
        self.store.write(|w| w.set_meta(&key, &ids))?;
        Ok(rows)
    }

    /// Pins or unpins a message (`messages.updatePinnedMessage`): `silent`
    /// without notifying, `pm_oneside` only for us in a private chat.
    pub async fn update_pinned(
        &mut self,
        peer: PeerKey,
        id: i32,
        unpin: bool,
        silent: bool,
        pm_oneside: bool,
    ) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Applied::default());
        };
        let updates = self
            .client
            .invoke(&functions::messages::UpdatePinnedMessage {
                silent,
                unpin,
                pm_oneside,
                peer: input,
                id,
            })
            .await?;
        self.feed(updates).await
    }

    /// A forum's topics (`messages.getForumTopics`), as the server orders them
    /// (pinned first, then by their last message), with their last messages
    /// stored.
    pub async fn forum_topics(&mut self, peer: PeerKey, limit: i32) -> Result<Vec<Topic>> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Vec::new());
        };
        let enums::messages::ForumTopics::ForumTopics(t) = self
            .client
            .invoke(&functions::messages::GetForumTopics {
                peer: input,
                q: None,
                icon_emoji_id: None,
                closed: None,
                offset_date: 0,
                offset_id: 0,
                offset_topic: 0,
                limit,
            })
            .await?;
        let rows: Vec<MessageRow> = t.messages.iter().filter_map(convert::message_row).collect();
        self.store_loaded(&rows, &t.users, &t.chats)?;
        // Kept for the next opening (shown before the server answers).
        let mut raw = tdr_tl::LAYER.to_le_bytes().to_vec();
        for topic in &t.topics {
            let bytes = tdr_tl::Serializable::to_bytes(topic);
            raw.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            raw.extend_from_slice(&bytes);
        }
        let key = topics_key(peer);
        self.store.write(|w| w.set_meta(&key, &raw))?;
        let now = self.client.server_time();
        Ok(t.topics.iter().filter_map(|f| topic_of(f, now)).collect())
    }

    /// Stores what a request brought: its messages (no history segments change)
    /// and peers.
    pub(super) fn store_loaded(
        &mut self,
        rows: &[MessageRow],
        users: &[enums::User],
        chats: &[enums::Chat],
    ) -> Result<()> {
        let peers: Vec<_> = users
            .iter()
            .filter_map(convert::user_row)
            .chain(chats.iter().filter_map(convert::chat_row))
            .collect();
        self.store.write(|w| {
            for p in &peers {
                w.put_peer(p)?;
            }
            for m in rows {
                w.put_message(m)?;
            }
            Ok(())
        })?;
        Ok(())
    }

    /// A window of history around `id` for a message the cached segment does not
    /// reach (tdesktop's jump to a message): `None` when the segment has it.
    pub async fn history_around(
        &mut self,
        peer: PeerKey,
        id: i32,
        limit: i32,
    ) -> Result<Option<Vec<MessageRow>>> {
        if self.store.count_from(peer, id)?.is_some() {
            return Ok(None);
        }
        Ok(Some(self.history_page(peer, id, -limit / 2, limit).await?))
    }

    /// A window (newest first) that reached the newest messages joins the cached
    /// segment: the part below the segment continues it downwards.
    pub fn join_window(&mut self, peer: PeerKey, window: &[MessageRow]) -> Result<()> {
        let Some(from) = self.store.cached_from(peer)? else {
            return Ok(());
        };
        let older: Vec<MessageRow> = window.iter().filter(|m| m.id < from).cloned().collect();
        if older.is_empty() {
            return Ok(());
        }
        // Not fewer than asked for: this is not the start of the chat.
        self.store
            .write(|w| w.extend_history(peer, from, false, &older))?;
        Ok(())
    }

    pub async fn history(&mut self, peer: PeerKey, limit: usize) -> Result<History> {
        if peer.kind == PeerKind::Channel
            && let Some(pts) = self.engine.channel_pts(peer.id)
        {
            let out = Output {
                items: vec![],
                actions: vec![Action::GetChannelDifference {
                    channel_id: peer.id,
                    pts,
                }],
            };
            self.run(out).await?;
        }
        let cached = self.store.history(peer, limit)?;
        let from_cache = cached.messages.len();
        let mut fetched = 0;
        let mut have = cached.messages.len();
        let mut offset = cached.cached_from.unwrap_or(0);
        let mut complete = cached.complete;
        while have < limit && !complete {
            let access_hash = self.store.access_hash(peer)?;
            let Some(input) = convert::input_peer(peer, access_hash) else {
                break;
            };
            let page = (limit - have).min(HISTORY_PAGE);
            let answer = self
                .client
                .invoke(&functions::messages::GetHistory {
                    peer: input,
                    offset_id: offset,
                    offset_date: 0,
                    add_offset: 0,
                    limit: page as i32,
                    max_id: 0,
                    min_id: 0,
                    hash: 0,
                })
                .await?;
            // `messages.messages` is the whole history at once; otherwise only an
            // empty page says the start was reached (a short one may not).
            let (messages, chats, users, whole) = match answer {
                enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users, true),
                enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users, false),
                enums::messages::Messages::ChannelMessages(m) => {
                    (m.messages, m.chats, m.users, false)
                }
                enums::messages::Messages::NotModified(_) => break,
            };
            let start_reached = messages.is_empty() || (whole && messages.len() < page);
            let rows: Vec<MessageRow> = messages.iter().filter_map(convert::message_row).collect();
            let peers: Vec<_> = users
                .iter()
                .filter_map(convert::user_row)
                .chain(chats.iter().filter_map(convert::chat_row))
                .collect();
            // A chat without a row (a channel looked at, whose dialog the server
            // did not give): its newest message makes one, the history hangs on it.
            let newest = rows.iter().max_by_key(|m| m.id);
            let made_row = match newest {
                Some(top) if offset == 0 && !self.store.has_dialog(peer)? => Some(DialogRow {
                    peer,
                    top_message: top.id,
                    top_date: top.date,
                    pinned: false,
                    folder_id: 0,
                    unread_count: 0,
                    pts: None,
                    read_inbox_max_id: top.id,
                    read_outbox_max_id: 0,
                    mute_until: None,
                    unread_mentions: 0,
                    unread_mark: false,
                    unread_reactions: 0,
                }),
                // Nothing was ever written in it.
                None if offset == 0 && start_reached && !self.store.has_dialog(peer)? => {
                    Some(DialogRow {
                        peer,
                        top_message: 0,
                        top_date: 0,
                        pinned: false,
                        folder_id: 0,
                        unread_count: 0,
                        pts: None,
                        read_inbox_max_id: 0,
                        read_outbox_max_id: 0,
                        mute_until: None,
                        unread_mentions: 0,
                        unread_mark: false,
                        unread_reactions: 0,
                    })
                }
                _ => None,
            };
            let extend_from = made_row.as_ref().map_or(offset, |r| r.top_message);
            self.store.write(|w| {
                for p in &peers {
                    w.put_peer(p)?;
                }
                if let Some(row) = &made_row {
                    w.put_dialog(row)?;
                }
                w.extend_history(peer, extend_from, start_reached, &rows)
            })?;
            fetched += rows.len();
            have += rows.len();
            complete = start_reached;
            match rows.iter().map(|m| m.id).min() {
                Some(oldest) => offset = oldest,
                None => break,
            }
        }
        let messages = self.store.history(peer, limit)?.messages;
        Ok(History {
            messages,
            from_cache,
            fetched,
        })
    }

    /// Asks again for the last messages whose link previews never came. `true`: some
    /// are complete now.
    pub async fn finish_previews(&mut self, peer: PeerKey, limit: usize) -> Result<bool> {
        let ids: Vec<i32> = (self.store.history(peer, limit)?.messages.iter())
            .filter(|m| web_pages::unfinished(m))
            .map(|m| m.id)
            .take(100)
            .collect();
        if ids.is_empty() {
            return Ok(false);
        }
        Ok(!self.fetch_messages(peer, &ids).await?.is_empty())
    }

    /// Reloads the chat list if a `differenceTooLong` made it stale.
    pub async fn reload_if_stale(&mut self) -> Result<bool> {
        if self.store.meta_i64("dialogs_stale")? != Some(1) {
            return Ok(false);
        }
        self.store.write(|w| w.clear_dialogs())?;
        self.load_dialogs(INITIAL_DIALOGS).await?;
        self.store.write(|w| w.set_meta_i64("dialogs_stale", 0))?;
        Ok(true)
    }
}
