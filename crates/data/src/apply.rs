//! What updates do to the cache.

use super::*;

pub(super) fn new_message(
    w: &tdr_storage::Writer<'_>,
    row: MessageRow,
    applied: &mut Applied,
) -> tdr_storage::Result<()> {
    w.put_message(&row)?;
    w.message_arrived(&row)?;
    if convert::unread_mention(&row) {
        w.mention_arrived(row.peer)?;
    }
    applied.new_messages.push(row);
    Ok(())
}

pub(super) fn apply_item(
    w: &tdr_storage::Writer<'_>,
    item: &Item,
    self_id: i64,
    applied: &mut Applied,
    reset_common: &mut bool,
) -> tdr_storage::Result<()> {
    match item {
        Item::Users(users) => {
            for row in users.iter().filter_map(convert::user_row) {
                w.put_peer(&row)?;
            }
        }
        Item::Chats(chats) => {
            for row in chats.iter().filter_map(convert::chat_row) {
                w.put_peer(&row)?;
            }
        }
        Item::NewMessages(messages) => {
            for row in messages.iter().filter_map(convert::message_row) {
                new_message(w, row, applied)?;
            }
        }
        Item::ShortMessage(m) => new_message(w, convert::short_message_row(m, self_id), applied)?,
        Item::ShortChatMessage(m) => new_message(w, convert::short_chat_message_row(m), applied)?,
        Item::ResetCommon => *reset_common = true,
        Item::ResetChannel {
            channel_id,
            dialog,
            messages,
        } => {
            let peer = PeerKey::channel(*channel_id);
            if std::env::var_os("TDR_THREAD_LOG").is_some() {
                eprintln!(
                    "[thread] cache reset of {peer:?}: {} messages kept",
                    messages.len()
                );
            }
            w.delete_all_messages(peer)?;
            for row in messages.iter().filter_map(convert::message_row) {
                w.put_message(&row)?;
            }
            if let enums::Dialog::Dialog(d) = dialog {
                let top_date = messages
                    .iter()
                    .filter_map(convert::message_row)
                    .find(|m| m.id == d.top_message)
                    .map_or(0, |m| m.date);
                w.put_dialog(&DialogRow {
                    peer,
                    top_message: d.top_message,
                    top_date,
                    pinned: d.pinned,
                    folder_id: d.folder_id.unwrap_or(0),
                    unread_count: d.unread_count,
                    pts: d.pts,
                    read_inbox_max_id: d.read_inbox_max_id,
                    read_outbox_max_id: d.read_outbox_max_id,
                    mute_until: convert::mute_until(&d.notify_settings),
                    unread_mentions: d.unread_mentions_count,
                    unread_mark: d.unread_mark,
                    unread_reactions: d.unread_reactions_count,
                })?;
            }
        }
        Item::Update(u) => apply_update(w, u, self_id, applied)?,
    }
    Ok(())
}

/// Rewrites a cached message's TL blob (the `HistoryItem` setters): `f`
/// changes it and says whether it did. Returns whether it was stored.
pub(super) fn patch_message(
    w: &tdr_storage::Writer<'_>,
    peer: PeerKey,
    id: i32,
    f: impl FnOnce(&mut enums::Message) -> bool,
) -> tdr_storage::Result<bool> {
    let Some(row) = w.message(peer, id)? else {
        return Ok(false);
    };
    let Some((layer, bytes)) = &row.raw else {
        return Ok(false);
    };
    let Some(mut message) = tdr_tl::from_stored::<enums::Message>(*layer, bytes) else {
        return Ok(false);
    };
    if !f(&mut message) {
        return Ok(false);
    }
    match convert::message_row(&message) {
        Some(row) => {
            w.put_message(&row)?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// `markMediaAndMentionRead`: a voice or round video played, a mention seen.
/// `HistoryItem::markContentsRead`: the media played, the mention and the
/// reactions seen (one fewer unread reaction for the chat).
pub(super) fn read_contents(
    w: &tdr_storage::Writer<'_>,
    peer: PeerKey,
    id: i32,
    applied: &mut Applied,
) -> tdr_storage::Result<()> {
    let mut reactions_read = false;
    let changed = patch_message(w, peer, id, |m| {
        let media = clear_media_unread(m);
        let reactions = match m {
            enums::Message::Message(m) => m.reactions.as_mut(),
            enums::Message::Service(m) => m.reactions.as_mut(),
            enums::Message::Empty(_) => None,
        };
        reactions_read = reactions.is_some_and(describe::mark_reactions_read);
        media || reactions_read
    })?;
    if reactions_read {
        w.add_unread_reactions(peer, -1)?;
        applied.marks_changed = true;
    }
    if changed {
        applied.edited += 1;
    }
    Ok(())
}

pub(super) fn patch_poll(
    w: &tdr_storage::Writer<'_>,
    peer: PeerKey,
    id: i32,
    poll: Option<&enums::Poll>,
    results: &enums::PollResults,
) -> tdr_storage::Result<bool> {
    patch_message(w, peer, id, |m| {
        polls::media_of(m).is_some_and(|m| polls::merge(m, poll, results))
    })
}

pub(super) fn clear_media_unread(m: &mut enums::Message) -> bool {
    let flag = match m {
        enums::Message::Message(m) => &mut m.media_unread,
        enums::Message::Service(m) => &mut m.media_unread,
        enums::Message::Empty(_) => return false,
    };
    std::mem::replace(flag, false)
}

/// A post's views, forwards and comments as the server counts them now
/// (`changeViewsCount`, `setForwardsCount`, `setReplies`).
pub(super) fn set_message_counters(
    m: &mut enums::Message,
    views: Option<i32>,
    forwards: Option<i32>,
    replies: Option<&enums::MessageReplies>,
) -> bool {
    let enums::Message::Message(m) = m else {
        return false;
    };
    let mut changed = false;
    if views.is_some_and(|v| m.views.is_none_or(|old| v > old)) {
        m.views = views;
        changed = true;
    }
    if forwards.is_some() && forwards != m.forwards {
        m.forwards = forwards;
        changed = true;
    }
    if let Some(replies) = replies
        && m.replies.as_ref() != Some(replies)
    {
        m.replies = Some(replies.clone());
        changed = true;
    }
    changed
}

pub(super) fn set_pinned_flag(m: &mut enums::Message, pinned: bool) -> bool {
    match m {
        enums::Message::Message(m) if m.pinned != pinned => {
            m.pinned = pinned;
            true
        }
        _ => false,
    }
}

pub(super) fn apply_update(
    w: &tdr_storage::Writer<'_>,
    u: &enums::Update,
    self_id: i64,
    applied: &mut Applied,
) -> tdr_storage::Result<()> {
    use enums::Update as U;
    match u {
        U::NewMessage(x) => {
            if let Some(row) = convert::message_row(&x.message) {
                new_message(w, row, applied)?;
            }
        }
        U::NewChannelMessage(x) => {
            if let Some(row) = convert::message_row(&x.message) {
                new_message(w, row, applied)?;
            }
        }
        U::EditMessage(x) => {
            if let Some(row) = convert::message_row(&x.message) {
                w.put_message(&row)?;
                applied.edited += 1;
            }
        }
        U::EditChannelMessage(x) => {
            if let Some(row) = convert::message_row(&x.message) {
                w.put_message(&row)?;
                applied.edited += 1;
            }
        }
        // `HistoryItem::updateReactions`: the cached message gets them (a `min`
        // list keeps which we chose).
        U::MessageReactions(x) => {
            let peer = convert::peer_key(&x.peer);
            // `HistoryItem::updateReactions`: a reaction we have not seen
            // counts the message among the chat's unread reactions.
            let mut unread = None;
            let changed = patch_message(w, peer, x.msg_id, |m| {
                let reactions = match m {
                    enums::Message::Message(m) => &mut m.reactions,
                    enums::Message::Service(m) => &mut m.reactions,
                    enums::Message::Empty(_) => return false,
                };
                let had = reactions.as_ref().is_some_and(describe::reactions_unread);
                let new = describe::reactions(&x.reactions, reactions.as_ref());
                unread = Some((had, describe::reactions_unread(&new)));
                *reactions = Some(new);
                true
            })?;
            match unread {
                Some((false, true)) => {
                    w.add_unread_reactions(peer, 1)?;
                    applied.marks_changed = true;
                }
                Some((true, false)) => {
                    w.add_unread_reactions(peer, -1)?;
                    applied.marks_changed = true;
                }
                Some(_) => {}
                // Not here: the count may have changed.
                None if describe::reactions_unread(&x.reactions) => {
                    applied.lost_tops.push(peer);
                }
                None => {}
            }
            if changed {
                applied.edited += 1;
            }
        }
        // Voices and round videos played, mentions seen (here or elsewhere,
        // also ours by the other side): their dots go away.
        U::ReadMessagesContents(x) => {
            for id in &x.messages {
                for peer in w.common_message_peers(*id)? {
                    read_contents(w, peer, *id, applied)?;
                }
            }
        }
        U::ChannelReadMessagesContents(x) => {
            let peer = PeerKey::channel(x.channel_id);
            for id in &x.messages {
                read_contents(w, peer, *id, applied)?;
            }
        }
        // `Session::processWebpage`: the preview of a sent link is ready.
        U::StarsBalance(x) => {
            let balance = stars::Amount::of(&x.balance);
            if !balance.ton {
                applied.stars_balance = Some(balance);
            }
        }
        U::WebPage(_) | U::ChannelWebPage(_) => {
            let webpage = match u {
                U::WebPage(x) => &x.webpage,
                U::ChannelWebPage(x) => &x.webpage,
                _ => return Ok(()),
            };
            if let Some(id) = web_pages::id_of(webpage) {
                for (peer, message) in web_pages::waiting(id) {
                    if patch_message(w, peer, message, |m| web_pages::put(m, webpage))? {
                        applied.edited += 1;
                    }
                }
                if !matches!(webpage, enums::WebPage::Pending(_)) {
                    web_pages::done(id);
                }
            }
        }
        U::ChannelMessageViews(x) => {
            let peer = PeerKey::channel(x.channel_id);
            if patch_message(w, peer, x.id, |m| {
                set_message_counters(m, Some(x.views), None, None)
            })? {
                applied.edited += 1;
            }
        }
        U::TranscribedAudio(x) => {
            applied
                .transcriptions
                .push((x.transcription_id, x.pending, x.text.clone()));
        }
        U::MessagePoll(x) => {
            if let Some((peer, id)) = x.peer.as_ref().zip(x.msg_id) {
                let peer = convert::peer_key(peer);
                if patch_poll(w, peer, id, x.poll.as_ref(), &x.results)? {
                    applied.edited += 1;
                }
            }
            applied.polls.push(PollUpdate {
                id: x.poll_id,
                poll: x.poll.clone(),
                results: x.results.clone(),
            });
        }
        U::ChannelMessageForwards(x) => {
            let peer = PeerKey::channel(x.channel_id);
            if patch_message(w, peer, x.id, |m| {
                set_message_counters(m, None, Some(x.forwards), None)
            })? {
                applied.edited += 1;
            }
        }
        // `setCommentsInboxReadTill`: the post's comments read this far.
        U::ReadChannelDiscussionInbox(x) => {
            let set_read = |m: &mut enums::Message| {
                let enums::Message::Message(m) = m else {
                    return false;
                };
                match &mut m.replies {
                    Some(enums::MessageReplies::MessageReplies(r))
                        if r.read_max_id.is_none_or(|old| old < x.read_max_id) =>
                    {
                        r.read_max_id = Some(x.read_max_id);
                        true
                    }
                    _ => false,
                }
            };
            if let (Some(channel), Some(post)) = (x.broadcast_id, x.broadcast_post)
                && patch_message(w, PeerKey::channel(channel), post, set_read)?
            {
                applied.edited += 1;
            }
        }
        // `Session::updatePinnedMessages` / `HistoryItem::setIsPinned`.
        U::PinnedMessages(x) => {
            let peer = convert::peer_key(&x.peer);
            for id in &x.messages {
                patch_message(w, peer, *id, |m| set_pinned_flag(m, x.pinned))?;
            }
            applied.edited += 1;
            if !applied.pinned_messages.contains(&peer) {
                applied.pinned_messages.push(peer);
            }
        }
        U::PinnedChannelMessages(x) => {
            let peer = PeerKey::channel(x.channel_id);
            for id in &x.messages {
                patch_message(w, peer, *id, |m| set_pinned_flag(m, x.pinned))?;
            }
            applied.edited += 1;
            if !applied.pinned_messages.contains(&peer) {
                applied.pinned_messages.push(peer);
            }
        }
        U::DeleteMessages(x) => {
            let tops = w.common_tops(&x.messages)?;
            w.delete_common_messages(&x.messages)?;
            applied.deleted += x.messages.len();
            (applied.deleted_common_messages).extend(&x.messages);
            for peer in tops {
                if !w.fix_deleted_top(peer)? {
                    applied.lost_tops.push(peer);
                }
            }
        }
        U::DeleteChannelMessages(x) => {
            let peer = PeerKey::channel(x.channel_id);
            w.delete_messages(peer, &x.messages)?;
            applied.deleted += x.messages.len();
            applied
                .deleted_channel_messages
                .extend(x.messages.iter().map(|&id| (peer, id)));
            if !w.fix_deleted_top(peer)? {
                applied.lost_tops.push(peer);
            }
        }
        // Everything up to a message, of a chat or of one of its topics.
        U::DeleteMessagesUpTo(x) => {
            let peer = convert::peer_key(&x.peer);
            let mut ids = w.messages_up_to(peer, x.max_id)?;
            if let Some(top) = x.top_msg_id {
                let mut of_topic = Vec::new();
                for id in ids {
                    let reply = w
                        .message(peer, id)?
                        .and_then(|m| describe::message_info(&m).reply);
                    if id == top || reply.is_some_and(|r| r.in_thread(top)) {
                        of_topic.push(id);
                    }
                }
                ids = of_topic;
            }
            w.delete_messages(peer, &ids)?;
            applied.deleted += ids.len();
            if peer.kind == PeerKind::Channel {
                applied
                    .deleted_channel_messages
                    .extend(ids.iter().map(|&id| (peer, id)));
            } else {
                applied.deleted_common_messages.extend(&ids);
            }
            if !w.fix_deleted_top(peer)? {
                applied.lost_tops.push(peer);
            }
        }
        // Login alerts and other notices: the server sends them as updates, the client
        // shows them as messages from "Telegram" (`Session::serviceNotification`).
        // Popups, forced log-outs and withdrawal notices are not messages.
        U::ServiceNotification(x)
            if !x.popup
                && !x.r#type.starts_with("AUTH_KEY_DROP_")
                && !x.r#type.starts_with("API_WITHDRAWAL_FEATURE_DISABLED_") =>
        {
            let peer = PeerKey::user(SERVICE_NOTIFICATIONS_ID);
            let date = x.inbox_date.unwrap_or_else(unix_now);
            if !w.has_local_message(peer, date, &x.message)? {
                // `Session::serviceNotification`: the account made up while it is
                // not loaded (no object, or no name).
                if !w.peer_loaded(peer)?
                    && let Some(row) =
                        convert::user_row(&convert::service_user(SERVICE_NOTIFICATIONS_ID))
                {
                    w.put_peer(&row)?;
                }
                let id = w.next_local_message_id()?;
                if let Some(row) = convert::service_message(SERVICE_NOTIFICATIONS_ID, id, date, x) {
                    new_message(w, row, applied)?;
                    applied.service_notification = true;
                }
            }
        }
        U::DraftMessage(x) if x.top_msg_id.is_none() && x.saved_peer_id.is_none() => {
            applied.cloud_drafts.push((
                convert::peer_key(&x.peer),
                convert::cloud_draft(&x.draft),
                false,
            ));
        }
        U::ReadHistoryInbox(x) if x.top_msg_id.is_none() => {
            w.set_read_inbox(convert::peer_key(&x.peer), x.max_id, x.still_unread_count)?;
            applied.marks_changed = true;
        }
        U::ReadChannelInbox(x) => {
            w.set_read_inbox(
                PeerKey::channel(x.channel_id),
                x.max_id,
                x.still_unread_count,
            )?;
            applied.marks_changed = true;
        }
        U::ReadHistoryOutbox(x) => {
            w.set_read_outbox(convert::peer_key(&x.peer), x.max_id)?;
            applied.marks_changed = true;
        }
        U::ReadChannelOutbox(x) => {
            w.set_read_outbox(PeerKey::channel(x.channel_id), x.max_id)?;
            applied.marks_changed = true;
        }
        U::NotifySettings(x) => {
            let mute = convert::mute_until(&x.notify_settings);
            match &x.peer {
                enums::NotifyPeer::NotifyPeer(p) => {
                    w.set_mute_until(convert::peer_key(&p.peer), mute)?;
                }
                enums::NotifyPeer::NotifyCommunity(c) => {
                    w.set_mute_until(PeerKey::channel(c.community_id), mute)?;
                }
                enums::NotifyPeer::NotifyUsers => {
                    w.set_meta_i64(MUTE_USERS, mute.unwrap_or(0).into())?
                }
                enums::NotifyPeer::NotifyChats => {
                    w.set_meta_i64(MUTE_CHATS, mute.unwrap_or(0).into())?
                }
                enums::NotifyPeer::NotifyBroadcasts => {
                    w.set_meta_i64(MUTE_BROADCASTS, mute.unwrap_or(0).into())?
                }
                _ => {}
            }
            applied.marks_changed = true;
        }
        U::UserStatus(x) => {
            if set_user_status(w, x.user_id, &x.status)? {
                applied.statuses_changed = true;
            }
            if x.user_id == self_id
                && matches!(
                    x.status,
                    enums::UserStatus::Offline(_) | enums::UserStatus::Empty
                )
            {
                applied.other_offline = true;
            }
        }
        U::UserEmojiStatus(x) => {
            if set_status_emoji(w, x.user_id, &x.emoji_status)? {
                applied.marks_changed = true;
            }
        }
        // Chats moved into the archive or out of it (`Session::processFolderPeers`):
        // a moved chat is no longer pinned there.
        U::FolderPeers(x) => {
            for f in &x.folder_peers {
                let enums::FolderPeer::FolderPeer(f) = f;
                w.set_dialog_folder(convert::peer_key(&f.peer), f.folder_id)?;
            }
            applied.pinned_changed = true;
        }
        U::DialogPinned(x) if x.folder_id.unwrap_or(0) == 0 => {
            if let Some(peer) = dialog_peer_key(&x.peer) {
                w.set_pinned(peer, x.pinned)?;
                applied.pinned_changed = true;
            }
        }
        U::PinnedDialogs(x) if x.folder_id.unwrap_or(0) == 0 => {
            // Without the order the next chat list refresh brings it.
            if let Some(order) = &x.order {
                let peers: Vec<PeerKey> = order.iter().filter_map(dialog_peer_key).collect();
                w.set_pinned_order(0, &peers)?;
                applied.pinned_changed = true;
            }
        }
        U::DialogUnreadMark(x) if x.saved_peer_id.is_none() => {
            if let enums::DialogPeer::DialogPeer(d) = &x.peer {
                w.set_unread_mark(convert::peer_key(&d.peer), x.unread)?;
                applied.marks_changed = true;
            }
        }
        U::StickerSets(_)
        | U::StickerSetsOrder(_)
        | U::NewStickerSet(_)
        | U::MoveStickerSetToTop(_)
        | U::RecentStickers
        | U::FavedStickers => applied.stickers_changed = true,
        U::SavedGifs => applied.gifs_changed = true,
        U::DialogFilter(_) | U::DialogFilterOrder(_) | U::DialogFilters => {
            applied.filters_changed = true;
        }
        U::Story(_) | U::ReadStories(_) => applied.stories.push(u.clone()),
        U::UserTyping(x) => {
            let user = PeerKey::user(x.user_id);
            let action = user_action(user, x.top_msg_id, user, &x.action, self_id);
            applied.send_actions.extend(action);
        }
        U::ChatUserTyping(x) => applied.send_actions.extend(user_action(
            PeerKey::chat(x.chat_id),
            None,
            convert::peer_key(&x.from_id),
            &x.action,
            self_id,
        )),
        U::ChannelUserTyping(x) => applied.send_actions.extend(user_action(
            PeerKey::channel(x.channel_id),
            x.top_msg_id,
            convert::peer_key(&x.from_id),
            &x.action,
            self_id,
        )),
        // The rest is not cached yet.
        _ => {}
    }
    Ok(())
}

/// `updateUserStatus`: the cached user gets the new status (tdesktop's
/// `UserData::setLastseen`). Returns whether a cached user changed.
pub(super) fn set_user_status(
    w: &tdr_storage::Writer<'_>,
    user_id: i64,
    status: &enums::UserStatus,
) -> tdr_storage::Result<bool> {
    change_user(w, user_id, |u| u.status = Some(status.clone()))
}

/// `updateUserEmojiStatus`: the same for what stands after the name.
pub(super) fn set_status_emoji(
    w: &tdr_storage::Writer<'_>,
    user_id: i64,
    status: &enums::EmojiStatus,
) -> tdr_storage::Result<bool> {
    let status = Some(status.clone()).filter(|s| !matches!(s, enums::EmojiStatus::Empty));
    change_user(w, user_id, |u| u.emoji_status = status)
}

/// Changes a cached user; whether there is one.
pub(super) fn change_user(
    w: &tdr_storage::Writer<'_>,
    user_id: i64,
    change: impl FnOnce(&mut types::User),
) -> tdr_storage::Result<bool> {
    let Some(row) = w.peer(PeerKey::user(user_id))? else {
        return Ok(false);
    };
    let Some(mut user) = describe::user(&row) else {
        return Ok(false);
    };
    let enums::User::User(u) = &mut user else {
        return Ok(false);
    };
    change(u);
    match convert::user_row(&user) {
        Some(mut updated) => {
            // Keep what the stored row knew (a status update carries no more).
            updated.is_min = row.is_min;
            w.put_peer(&updated)?;
            Ok(true)
        }
        None => Ok(false),
    }
}

impl Sync {
    /// Waits up to `timeout` for updates and applies them.
    pub async fn next(&mut self, timeout: Duration) -> Result<Applied> {
        let event = self.wait_event(timeout).await;
        self.process(event).await
    }

    /// Waits for the next event (or the next gap deadline). Cancel-safe: use it inside
    /// `select!` and pass the result to [`Sync::process`], which must not be cancelled.
    pub async fn wait_event(&self, timeout: Duration) -> Option<Event> {
        let wait = match self.engine.next_deadline() {
            Some(d) => d.saturating_duration_since(Instant::now()).min(timeout),
            None => timeout,
        };
        self.client.next_event(wait).await
    }

    /// Applies an event from [`Sync::wait_event`] (`None`: a timeout).
    pub async fn process(&mut self, event: Option<Event>) -> Result<Applied> {
        let out = match event {
            Some(Event::Update(bytes)) => match enums::Updates::from_bytes(&bytes) {
                Ok(u) => self.engine.feed(u, Instant::now()),
                Err(e) => {
                    debug!("not an Updates object: {e}");
                    Output::default()
                }
            },
            Some(Event::NewSession | Event::Reconnected) => self.engine.connection_restored(),
            Some(Event::ConnectionLost) | None => self.engine.poll(Instant::now()),
        };
        self.run(out).await
    }

    /// Feeds `Updates` returned by a request (e.g. `messages.sendMessage`).
    pub async fn feed(&mut self, updates: enums::Updates) -> Result<Applied> {
        let out = self.engine.feed(updates, Instant::now());
        self.run(out).await
    }

    /// One message of a private chat or a basic group (`messages.getMessages`),
    /// stored in the cache.
    pub(super) async fn fetch_message(
        &mut self,
        peer: PeerKey,
        id: i32,
    ) -> Result<Option<MessageRow>> {
        if peer.kind == PeerKind::Channel {
            return Ok(None);
        }
        let answer = self
            .client
            .invoke(&functions::messages::GetMessages {
                id: vec![enums::InputMessage::ID(types::InputMessageID { id })],
            })
            .await?;
        let messages = match answer {
            enums::messages::Messages::Messages(m) => m.messages,
            enums::messages::Messages::Slice(m) => m.messages,
            enums::messages::Messages::ChannelMessages(m) => m.messages,
            enums::messages::Messages::NotModified(_) => Vec::new(),
        };
        let Some(row) = messages.iter().filter_map(convert::message_row).next() else {
            return Ok(None);
        };
        self.store.write(|w| w.put_message(&row))?;
        Ok(Some(row))
    }

    /// Commits `out`, then performs its actions (and the ones they lead to).
    pub(super) async fn run(&mut self, out: Output) -> Result<Applied> {
        let mut actions = out.actions.clone();
        let mut applied = self.commit(out)?;
        while let Some(action) = (!actions.is_empty()).then(|| actions.remove(0)) {
            let next = match action {
                Action::GetDifference => self.get_difference().await,
                Action::GetChannelDifference { channel_id, pts } => {
                    self.get_channel_difference(channel_id, pts).await
                }
            };
            // A server error (-500 "No workers running"), a flood wait or a lost
            // connection is asked again after the gap timeout, as tdesktop's
            // `differenceFail`/`channelDifferenceFail`: it used to end the data
            // loop (the open chat then never loaded again). Only a dead session
            // goes up.
            let next = match next {
                Ok(next) => next,
                Err(Error::Api(ApiError::Rpc(e))) if e.code == 401 => {
                    return Err(Error::Api(ApiError::Rpc(e)));
                }
                Err(e) => {
                    warn!("{action:?}: {e}; asked again later");
                    continue;
                }
            };
            for a in &next.actions {
                if !actions.contains(a) {
                    actions.push(a.clone());
                }
            }
            applied.merge(self.commit(next)?);
        }
        // `Session::serviceNotification`: a chat not in the list yet is asked for
        // (`requestDialogEntry`), which brings the real "Telegram" account.
        let service = PeerKey::user(SERVICE_NOTIFICATIONS_ID);
        if applied.service_notification
            && !self.store.has_dialog(service)?
            && let Err(e) = self.request_dialog_entry(service).await
        {
            debug!("service notifications chat: {e}");
        }
        // After `differenceTooLong` the cached chat list is stale: reload it.
        match self.reload_if_stale().await {
            Ok(reloaded) => applied.reloaded |= reloaded,
            Err(Error::Api(ApiError::Rpc(e))) if e.code == 401 => {
                return Err(Error::Api(ApiError::Rpc(e)));
            }
            // Still stale: tried again after the next difference.
            Err(e) => warn!("chat list reload: {e}"),
        }
        self.apply_drafts(&mut applied)?;
        Ok(applied)
    }

    pub(super) async fn get_difference(&mut self) -> Result<Output> {
        let s = self.engine.state();
        let request = functions::updates::GetDifference {
            pts: s.pts,
            pts_limit: None,
            pts_total_limit: None,
            date: s.date,
            qts: s.qts,
            qts_limit: None,
        };
        match self.client.invoke(&request).await {
            Ok(diff) => Ok(self.engine.apply_difference(diff, Instant::now())),
            Err(e) => {
                self.engine.difference_failed(Instant::now());
                Err(e.into())
            }
        }
    }

    pub(super) async fn get_channel_difference(
        &mut self,
        channel_id: i64,
        pts: i32,
    ) -> Result<Output> {
        let Some(access_hash) = self.store.access_hash(PeerKey::channel(channel_id))? else {
            debug!(channel_id, "no access hash, not tracking this channel");
            self.engine.forget_channel(channel_id);
            return Ok(Output::default());
        };
        let request = functions::updates::GetChannelDifference {
            force: false,
            channel: types::InputChannel {
                channel_id,
                access_hash,
            }
            .into(),
            filter: enums::ChannelMessagesFilter::Empty,
            pts,
            limit: CHANNEL_DIFFERENCE_LIMIT,
        };
        match self.client.invoke(&request).await {
            Ok(diff) => {
                use enums::updates::ChannelDifference as D;
                self.channel_timeout = match &diff {
                    D::Empty(d) => d.timeout,
                    D::TooLong(d) => d.timeout,
                    D::ChannelDifference(d) => d.timeout,
                };
                Ok(self
                    .engine
                    .apply_channel_difference(channel_id, diff, Instant::now()))
            }
            Err(ApiError::Rpc(e)) if e.code == 400 || e.code == 403 || e.code == 406 => {
                // CHANNEL_PRIVATE, CHANNEL_INVALID, ...: we cannot follow it any more.
                warn!(channel_id, "{e}; not tracking this channel");
                self.engine.forget_channel(channel_id);
                Ok(Output::default())
            }
            Err(e) => {
                self.engine
                    .channel_difference_failed(channel_id, Instant::now());
                Err(e.into())
            }
        }
    }

    /// Writes `out.items` and the resulting state in one transaction.
    pub(super) fn commit(&mut self, out: Output) -> Result<Applied> {
        let state = to_storage(self.engine.state());
        let dirty = self.engine.take_dirty_channels();
        let self_id = self.self_id;
        let mut applied = Applied::default();
        let mut reset_common = false;
        self.store.write(|w| {
            for item in &out.items {
                apply_item(w, item, self_id, &mut applied, &mut reset_common)?;
            }
            w.set_update_state(state)?;
            for (id, pts) in &dirty {
                w.set_channel_pts(*id, *pts)?;
            }
            Ok(())
        })?;
        if reset_common {
            // Persisted, so an interrupted reload is retried on the next start.
            self.store.write(|w| w.set_meta_i64("dialogs_stale", 1))?;
        }
        Ok(applied)
    }

    /// Polls an open channel (`Updates::addActiveChat`: its difference every
    /// second, or as the server's `timeout` says). Returns when to poll again.
    pub async fn poll_channel(&mut self, peer: PeerKey) -> Result<(Applied, Duration)> {
        const WAIT: Duration = Duration::from_secs(1); // kWaitForChannelGetDifference
        let Some(pts) = (peer.kind == PeerKind::Channel)
            .then(|| self.engine.channel_pts(peer.id))
            .flatten()
        else {
            return Ok((Applied::default(), WAIT));
        };
        self.channel_timeout = None;
        let applied = self
            .run(Output {
                items: vec![],
                actions: vec![Action::GetChannelDifference {
                    channel_id: peer.id,
                    pts,
                }],
            })
            .await?;
        let wait = self
            .channel_timeout
            .filter(|t| *t > 0)
            .map_or(WAIT, |t| Duration::from_secs(t as u64));
        Ok((applied, wait))
    }

    /// A poll's new results for the messages it is in. `true`: something changed.
    pub fn apply_poll(&mut self, update: &PollUpdate, at: &[(PeerKey, i32)]) -> Result<bool> {
        Ok(self.store.write(|w| {
            let mut changed = false;
            for (peer, id) in at {
                changed |= patch_poll(w, *peer, *id, update.poll.as_ref(), &update.results)?;
            }
            Ok(changed)
        })?)
    }
}
