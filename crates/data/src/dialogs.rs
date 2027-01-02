//! The chat list: loading, folders, the archive, pinned chats, joining and leaving.

use super::*;

/// `messages.getDialogs` offsets: the last chat of the previous page.
#[derive(Clone)]
pub(super) struct DialogsCursor {
    pub(super) date: i32,
    pub(super) id: i32,
    pub(super) peer: enums::InputPeer,
}

pub(super) const FILTERS_META: &str = "dialog_filters";

/// The folders kept in the cache by [`Sync::dialog_filters`] (`None`: never loaded, or
/// cached by another layer).
pub fn cached_dialog_filters(store: &Storage) -> Option<Vec<filters::FilterEntry>> {
    let blob = store.meta(FILTERS_META).ok().flatten()?;
    let layer = i32::from_le_bytes(blob.get(..4)?.try_into().ok()?);
    let answer = tdr_tl::from_stored::<enums::messages::DialogFilters>(layer, &blob[4..])?;
    Some(filter_entries(&answer))
}

pub(super) fn filter_entries(answer: &enums::messages::DialogFilters) -> Vec<filters::FilterEntry> {
    let enums::messages::DialogFilters::DialogFilters(answer) = answer;
    {
        let mut list: Vec<filters::FilterEntry> = answer
            .filters
            .iter()
            .map(|f| match filters::ChatFilter::from_tl(f) {
                Some(f) => filters::FilterEntry::Folder(f),
                None => filters::FilterEntry::All,
            })
            .collect();
        if !list.contains(&filters::FilterEntry::All) {
            list.insert(0, filters::FilterEntry::All);
        }
        list
    }
}

/// The chat list entry an update names (not a folder).
pub(super) fn dialog_peer_key(peer: &enums::DialogPeer) -> Option<PeerKey> {
    match peer {
        enums::DialogPeer::DialogPeer(d) => Some(convert::peer_key(&d.peer)),
        enums::DialogPeer::Community(c) => Some(PeerKey::channel(c.community_id)),
        enums::DialogPeer::Folder(_) => None,
    }
}

impl Sync {
    /// Kept chats we are not in (kept before this rule, or left since) leave the list.
    pub(super) fn prune_kept_left(&mut self) -> Result<()> {
        let left: Vec<PeerKey> = self
            .store
            .kept_dialogs()?
            .into_iter()
            .filter(|&key| key.kind != PeerKind::User)
            .filter(|&key| {
                self.store
                    .peer(key)
                    .ok()
                    .flatten()
                    .is_some_and(|p| describe::peer_info(&p).left)
            })
            .collect();
        if !left.is_empty() {
            self.store.write(|w| {
                for key in &left {
                    w.delete_dialog(*key)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    pub async fn request_dialog_entry(&mut self, peer: PeerKey) -> Result<bool> {
        if self.listed.contains(&peer) {
            return Ok(false);
        }
        self.load_dialog_entry(peer).await
    }

    /// The chat's entry from the server (`messages.getPeerDialogs`), stored;
    /// false when there is no such chat any more.
    pub async fn load_dialog_entry(&mut self, peer: PeerKey) -> Result<bool> {
        self.load_dialog_entries(&[peer]).await
    }

    /// The same for several chats at once; false when none came.
    pub async fn load_dialog_entries(&mut self, peers: &[PeerKey]) -> Result<bool> {
        let input: Vec<enums::InputDialogPeer> = peers
            .iter()
            .filter_map(|p| self.input_dialog_peer(*p))
            .collect();
        if input.is_empty() {
            return Ok(false);
        }
        let enums::messages::PeerDialogs::PeerDialogs(answer) = self
            .client
            .invoke(&functions::messages::GetPeerDialogs { peers: input })
            .await?;
        let message_rows: Vec<MessageRow> = answer
            .messages
            .iter()
            .filter_map(convert::message_row)
            .collect();
        let peer_rows: Vec<_> = answer
            .users
            .iter()
            .filter_map(convert::user_row)
            .chain(answer.chats.iter().filter_map(convert::chat_row))
            .collect();
        let rows: Vec<DialogRow> = answer
            .dialogs
            .iter()
            .filter_map(|d| match d {
                enums::Dialog::Dialog(d) => Some(d),
                _ => None,
            })
            .map(|d| {
                let key = convert::peer_key(&d.peer);
                DialogRow {
                    peer: key,
                    top_message: d.top_message,
                    top_date: message_rows
                        .iter()
                        .find(|m| m.peer == key && m.id == d.top_message)
                        .map_or(0, |m| m.date),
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
                }
            })
            .collect();
        if rows.is_empty() {
            // No such chat any more.
            if let [peer] = peers {
                self.store.write(|w| w.delete_dialog(*peer))?;
            }
            return Ok(false);
        }
        // A group or channel we are not in is stored too (its history is read
        // through its row) but stays out of the list (`shouldBeInChatList`, see
        // `bridge::in_chat_list`).
        self.store.write(|w| {
            for p in &peer_rows {
                w.put_peer(p)?;
            }
            for m in &message_rows {
                w.put_message(m)?;
            }
            for d in &rows {
                w.put_dialog(d)?;
                w.set_kept(d.peer, true)?;
            }
            Ok(())
        })?;
        Ok(!rows.is_empty())
    }

    /// The whole chat list has been loaded from the server in this session.
    pub fn dialogs_complete(&self) -> bool {
        self.dialogs_complete
    }

    /// How many chats from the top of the list are confirmed by the server in this
    /// session (the cache below them may be stale).
    pub fn dialogs_loaded(&self) -> usize {
        self.dialogs_loaded
    }

    /// The next page of the chat list (tdesktop loads it as the list is scrolled down).
    /// Returns how many chats came.
    pub async fn load_more_dialogs(&mut self) -> Result<usize> {
        if self.dialogs_complete {
            return Ok(0);
        }
        self.load_dialogs_page(0).await
    }

    /// "Move to main menu" / "Move to chat list" of the archive's menu: the
    /// account's `archiveInMainMenu`, kept with its cache.
    pub fn set_archive_in_menu(&mut self, in_menu: bool) -> Result<()> {
        self.store
            .write(|w| w.set_meta_i64(ARCHIVE_IN_MENU_KEY, in_menu.into()))?;
        Ok(())
    }

    /// Joins a channel or supergroup (`ApiWrap::joinChannel`: `channels.joinChannel`).
    /// `Err` carries the server's error type for the window's message
    /// (`INVITE_REQUEST_SENT`, `CHANNELS_TOO_MUCH`, ...).
    pub async fn join(&mut self, peer: PeerKey) -> Result<std::result::Result<Applied, String>> {
        let Some(access_hash) = self.store.access_hash(peer)? else {
            return Ok(Err("CHANNEL_PRIVATE".into()));
        };
        let answer = self
            .client
            .invoke(&functions::channels::JoinChannel {
                for_news: false,
                channel: types::InputChannel {
                    channel_id: peer.id,
                    access_hash,
                }
                .into(),
            })
            .await;
        match answer {
            Ok(enums::messages::ChatInviteJoinResult::Ok(ok)) => {
                let mut applied = self.feed(ok.updates).await?;
                applied.pinned_changed = true;
                Ok(Ok(applied))
            }
            // A bot's web view before joining: not supported yet.
            Ok(_) => Ok(Err("WEBVIEW".into())),
            Err(ApiError::Rpc(e)) => Ok(Err(e.message.clone())),
            Err(e) => Err(e.into()),
        }
    }

    /// Leaves a group or channel ("Leave group", "Leave channel", "Delete and
    /// leave" of a basic group; `ApiWrap::deleteConversation`): `channels.leaveChannel`,
    /// or `messages.deleteChatUser` for ourselves and the history deleted.
    pub async fn leave(&mut self, peer: PeerKey) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let updates = match peer.kind {
            PeerKind::Channel => {
                let Some(access_hash) = access_hash else {
                    return Ok(Applied::default());
                };
                self.client
                    .invoke(&functions::channels::LeaveChannel {
                        channel: types::InputChannel {
                            channel_id: peer.id,
                            access_hash,
                        }
                        .into(),
                    })
                    .await?
            }
            PeerKind::Chat => {
                let updates = self
                    .client
                    .invoke(&functions::messages::DeleteChatUser {
                        revoke_history: false,
                        chat_id: peer.id,
                        user_id: enums::InputUser::InputUserSelf,
                    })
                    .await?;
                let mut applied = self.feed(updates).await?;
                if let Some(input) = convert::input_peer(peer, None) {
                    let _ = self
                        .client
                        .invoke(&functions::messages::DeleteHistory {
                            just_clear: false,
                            revoke: false,
                            peer: input,
                            max_id: 0,
                            min_date: None,
                            max_date: None,
                        })
                        .await?;
                }
                self.store.write(|w| w.delete_dialog(peer))?;
                applied.pinned_changed = true;
                return Ok(applied);
            }
            PeerKind::User => return Ok(Applied::default()),
        };
        let mut applied = self.feed(updates).await?;
        applied.pinned_changed = true;
        Ok(applied)
    }

    /// The archive was loaded to its end in this session.
    pub fn archive_complete(&self) -> bool {
        self.archive_complete
    }

    /// The next page of the archive (folder 1; `messages.getDialogs` with its
    /// `folder_id`, as tdesktop's `requestDialogs(folder)`), from its top the first
    /// time. Returns how many chats came.
    pub async fn load_more_archive(&mut self) -> Result<usize> {
        if self.archive_complete {
            return Ok(0);
        }
        self.load_dialogs_page(ARCHIVE_FOLDER).await
    }

    /// The user dragged the pinned chats of the main list into `order`: stored, then
    /// sent as tdesktop's `ApiWrap::savePinnedOrder` does.
    pub async fn reorder_pinned(&mut self, order: Vec<PeerKey>) -> Result<()> {
        self.store.write(|w| w.set_pinned_order(0, &order))?;
        let mut input: Vec<enums::InputDialogPeer> = order
            .iter()
            .filter_map(|&peer| self.input_dialog_peer(peer))
            .collect();
        // `force` unpins whatever the order leaves out: only send it when nothing is
        // missing.
        let complete = input.len() == order.len();
        for (index, extra) in &self.pinned_extra {
            input.insert((*index).min(input.len()), extra.clone());
        }
        self.client
            .invoke(&functions::messages::ReorderPinnedDialogs {
                force: complete,
                folder_id: 0,
                order: input,
            })
            .await?;
        Ok(())
    }

    /// A chat list entry for the requests: a community has its own kind.
    pub(super) fn input_dialog_peer(&self, peer: PeerKey) -> Option<enums::InputDialogPeer> {
        let input = self.input_peer(peer)?;
        let community = self
            .store
            .peer(peer)
            .ok()
            .flatten()
            .is_some_and(|p| describe::peer_info(&p).community.is_some());
        Some(match input {
            enums::InputPeer::Channel(c) if community => {
                enums::InputDialogPeer::Community(Box::new(types::InputDialogPeerCommunity {
                    community: enums::InputChannel::InputChannel(types::InputChannel {
                        channel_id: c.channel_id,
                        access_hash: c.access_hash,
                    }),
                }))
            }
            peer => {
                enums::InputDialogPeer::InputDialogPeer(Box::new(types::InputDialogPeer { peer }))
            }
        })
    }

    /// Default mute settings of private chats, groups and channels (chats without their
    /// own setting follow them). Later changes come as `updateNotifySettings`.
    pub(super) async fn load_notify_defaults(&mut self) -> Result<()> {
        let get = |peer| functions::account::GetNotifySettings { peer };
        let (users, chats, broadcasts) = (
            get(enums::InputNotifyPeer::InputNotifyUsers),
            get(enums::InputNotifyPeer::InputNotifyChats),
            get(enums::InputNotifyPeer::InputNotifyBroadcasts),
        );
        let (users, chats, broadcasts) = tokio::join!(
            self.client.invoke(&users),
            self.client.invoke(&chats),
            self.client.invoke(&broadcasts),
        );
        let (users, chats, broadcasts) = (users?, chats?, broadcasts?);
        self.store.write(|w| {
            for (key, settings) in [
                (MUTE_USERS, &users),
                (MUTE_CHATS, &chats),
                (MUTE_BROADCASTS, &broadcasts),
            ] {
                w.set_meta_i64(key, convert::mute_until(settings).unwrap_or(0).into())?;
            }
            Ok(())
        })?;
        Ok(())
    }

    /// Loads the chat list from the top until `limit` chats came (or its end).
    pub(super) async fn load_dialogs(&mut self, limit: usize) -> Result<usize> {
        self.dialogs_cursor = None;
        self.dialogs_complete = false;
        self.dialogs_loaded = 0;
        let mut loaded = 0;
        while loaded < limit && !self.dialogs_complete {
            loaded += self.load_dialogs_page(0).await?;
        }
        Ok(loaded)
    }

    /// One page of the chat list after `dialogs_cursor`. The cache may hold chats from
    /// earlier sessions that are no longer in the list or have moved: every page
    /// replaces the cached chats in the range of dates it covers, so the part of the
    /// list loaded in this session is exact.
    pub(super) async fn load_dialogs_page(&mut self, folder: i32) -> Result<usize> {
        let request = self.dialogs_page_request(folder);
        let page = self.client.invoke(&request).await?;
        self.apply_dialogs_page(folder, page)
    }

    /// The next page of the whole list, the archive after the chats: a task
    /// asks for it, [`Self::apply_page`] takes the answer.
    pub fn next_page_request(&self) -> Option<(i32, functions::messages::GetDialogs)> {
        let folder = match (self.dialogs_complete, self.archive_complete) {
            (false, _) => 0,
            (true, false) => ARCHIVE_FOLDER,
            (true, true) => return None,
        };
        Some((folder, self.dialogs_page_request(folder)))
    }

    /// The answer to [`Self::next_page_request`]; dropped when the list went
    /// on without it.
    pub fn apply_page(
        &mut self,
        folder: i32,
        request: &functions::messages::GetDialogs,
        page: enums::messages::Dialogs,
    ) -> Result<()> {
        let now = self.dialogs_page_request(folder);
        let complete = if folder == ARCHIVE_FOLDER {
            self.archive_complete
        } else {
            self.dialogs_complete
        };
        let same = (now.offset_date, now.offset_id) == (request.offset_date, request.offset_id);
        if same && !complete {
            self.apply_dialogs_page(folder, page)?;
        }
        Ok(())
    }

    pub(super) fn dialogs_page_request(&self, folder: i32) -> functions::messages::GetDialogs {
        let archive = folder == ARCHIVE_FOLDER;
        let cursor = if archive {
            &self.archive_cursor
        } else {
            &self.dialogs_cursor
        };
        let (offset_date, offset_id, offset_peer) = match cursor {
            Some(c) => (c.date, c.id, c.peer.clone()),
            None => (0, 0, enums::InputPeer::Empty),
        };
        functions::messages::GetDialogs {
            exclude_pinned: false,
            folder_id: archive.then_some(folder),
            offset_date,
            offset_id,
            offset_peer,
            limit: DIALOGS_PAGE,
            hash: 0,
        }
    }

    pub(super) fn apply_dialogs_page(
        &mut self,
        folder: i32,
        page: enums::messages::Dialogs,
    ) -> Result<usize> {
        let archive = folder == ARCHIVE_FOLDER;
        let cursor = if archive {
            &self.archive_cursor
        } else {
            &self.dialogs_cursor
        };
        let first = cursor.is_none();
        let offset_date = cursor.as_ref().map_or(0, |c| c.date);
        let (dialogs, messages, chats, users, slice, total) = match page {
            enums::messages::Dialogs::Dialogs(d) => {
                let total = d.dialogs.len() as i64;
                (d.dialogs, d.messages, d.chats, d.users, false, total)
            }
            enums::messages::Dialogs::Slice(d) => {
                let total = i64::from(d.count);
                (d.dialogs, d.messages, d.chats, d.users, true, total)
            }
            enums::messages::Dialogs::NotModified(_) => {
                if archive {
                    self.archive_complete = true;
                } else {
                    self.dialogs_complete = true;
                }
                return Ok(0);
            }
        };
        let message_rows: Vec<MessageRow> =
            messages.iter().filter_map(convert::message_row).collect();
        let peer_rows: Vec<_> = users
            .iter()
            .filter_map(convert::user_row)
            .chain(chats.iter().filter_map(convert::chat_row))
            .collect();
        let hash_of = |key: PeerKey| {
            peer_rows
                .iter()
                .find(|p| p.key == key)
                .and_then(|p| p.access_hash)
        };
        let mut rows = Vec::new();
        let mut communities: Vec<DialogRow> = Vec::new();
        // The first page starts with every pinned entry, in order.
        let mut pinned_order = Vec::new();
        let mut pinned_extra = Vec::new();
        for d in &dialogs {
            let d = match d {
                enums::Dialog::Dialog(d) => d,
                enums::Dialog::Folder(f) => {
                    if f.pinned {
                        let enums::Folder::Folder(folder) = &f.folder;
                        pinned_extra.push((
                            pinned_order.len() + pinned_extra.len(),
                            enums::InputDialogPeer::Folder(types::InputDialogPeerFolder {
                                folder_id: folder.id,
                            }),
                        ));
                    }
                    continue;
                }
                enums::Dialog::Community(c) => {
                    // Its place comes from its chats (`Data::CommunityInfo`), the
                    // server knows whether it is pinned or muted.
                    let peer = PeerKey::channel(c.community_id);
                    if c.pinned {
                        pinned_order.push(peer);
                    }
                    communities.push(DialogRow {
                        peer,
                        top_message: 0,
                        top_date: 0,
                        pinned: c.pinned,
                        folder_id: 0,
                        unread_count: 0,
                        pts: None,
                        read_inbox_max_id: 0,
                        read_outbox_max_id: 0,
                        mute_until: convert::mute_until(&c.notify_settings),
                        unread_mentions: 0,
                        unread_mark: false,
                        unread_reactions: 0,
                    });
                    continue;
                }
            };
            let peer = convert::peer_key(&d.peer);
            let top_date = message_rows
                .iter()
                .find(|m| m.peer == peer && m.id == d.top_message)
                .map_or(0, |m| m.date);
            if peer.kind == PeerKind::Channel
                && let Some(pts) = d.pts
            {
                self.engine.set_channel_pts(peer.id, pts);
            }
            if let Some(draft) = &d.draft {
                self.dialog_drafts
                    .push((peer, convert::cloud_draft(draft), true));
            }
            if d.pinned {
                pinned_order.push(peer);
            }
            rows.push(DialogRow {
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
            });
        }
        let complete = !slice || dialogs.len() < DIALOGS_PAGE as usize || rows.is_empty();
        // The page's range of dates among unpinned chats: (its oldest, the cursor).
        let oldest = rows.iter().filter(|r| !r.pinned).map(|r| r.top_date).min();
        let after = if complete { None } else { oldest };
        let before = (!first).then_some(offset_date);
        let prune = complete || oldest.is_some();
        let keep: Vec<PeerKey> = rows.iter().chain(&communities).map(|r| r.peer).collect();
        self.listed.extend(keep.iter().copied());
        let dirty = self.engine.take_dirty_channels();
        let removed = self.store.write(|w| {
            for p in &peer_rows {
                w.put_peer(p)?;
            }
            for m in &message_rows {
                w.put_message(m)?;
            }
            for d in rows.iter().chain(&communities) {
                w.put_dialog(d)?;
                // Listed after all: an ordinary chat again.
                w.set_kept(d.peer, false)?;
            }
            for (id, pts) in &dirty {
                w.set_channel_pts(*id, *pts)?;
            }
            if first {
                w.set_pinned_order(folder, &pinned_order)?;
            }
            // How many chats the archive has (`chatsList()->fullSize()`): "and N
            // more chats" on its row.
            if archive {
                w.set_meta_i64(ARCHIVE_COUNT_KEY, total)?;
            }
            if prune {
                w.prune_dialogs(folder, after, before, &keep)
            } else {
                Ok(0)
            }
        })?;
        if first && !archive {
            self.pinned_extra = pinned_extra;
        }
        if removed > 0 {
            debug!(removed, "stale chats dropped from the cached list");
        }
        // Continue after the last chat of this page.
        let next = rows.last().and_then(|last| {
            let peer = convert::input_peer(last.peer, hash_of(last.peer))?;
            Some(DialogsCursor {
                date: last.top_date,
                id: last.top_message,
                peer,
            })
        });
        let complete = complete || next.is_none();
        if archive {
            self.archive_complete = complete;
            self.archive_cursor = next;
        } else {
            self.dialogs_complete = complete;
            self.dialogs_loaded += rows.len();
            self.dialogs_cursor = next;
        }
        Ok(rows.len())
    }

    /// Mutes a chat forever or unmutes it (the channel's "Mute" / "Unmute" button,
    /// `Data::NotifySettings::update` with `MuteValue{ .forever }` / `.unmute`). The
    /// chat's other settings (previews, sound) are sent back as they are, as tdesktop
    /// sends its whole `NotifyPeerSettingsValue`.
    pub async fn set_muted(&mut self, peer: PeerKey, mute: bool) -> Result<()> {
        let Some(input) = self.input_peer(peer) else {
            return Ok(());
        };
        let community = self
            .is_community(peer)
            .then(|| self.input_community(peer))
            .flatten();
        let notify: enums::InputNotifyPeer = match community {
            Some(community) => types::InputNotifyCommunity { community }.into(),
            None => types::InputNotifyPeer { peer: input }.into(),
        };
        let mute_until = self.change_mute(notify, mute).await?;
        self.store
            .write(|w| w.set_mute_until(peer, Some(mute_until)))?;
        Ok(())
    }

    pub async fn set_topic_muted(&mut self, peer: PeerKey, topic: i32, mute: bool) -> Result<()> {
        let Some(input) = self.input_peer(peer) else {
            return Ok(());
        };
        let notify = types::InputNotifyForumTopic {
            peer: input,
            top_msg_id: topic,
        };
        self.change_mute(notify.into(), mute).await?;
        Ok(())
    }

    /// Changes only the sound of the settings there are.
    pub(super) async fn change_mute(
        &mut self,
        notify: enums::InputNotifyPeer,
        mute: bool,
    ) -> Result<i32> {
        let enums::PeerNotifySettings::PeerNotifySettings(now) = self
            .client
            .invoke(&functions::account::GetNotifySettings {
                peer: notify.clone(),
            })
            .await?;
        let mute_until = if mute { i32::MAX } else { 0 };
        let settings = types::InputPeerNotifySettings {
            show_previews: now.show_previews,
            silent: now.silent,
            mute_until: Some(mute_until),
            sound: now.other_sound,
            stories_muted: now.stories_muted,
            stories_hide_sender: now.stories_hide_sender,
            stories_sound: now.stories_other_sound,
        };
        self.client
            .invoke(&functions::account::UpdateNotifySettings {
                peer: notify,
                settings: settings.into(),
            })
            .await?;
        Ok(mute_until)
    }

    /// The folders (`messages.getDialogFilters`), "All chats" where it stands; kept
    /// in the cache (the TL object with its layer) for the next start.
    pub async fn dialog_filters(&mut self) -> Result<Vec<filters::FilterEntry>> {
        let answer = self
            .client
            .invoke(&functions::messages::GetDialogFilters {})
            .await?;
        let mut blob = tdr_tl::LAYER.to_le_bytes().to_vec();
        blob.extend_from_slice(&tdr_tl::Serializable::to_bytes(&answer));
        self.store.write(|w| w.set_meta(FILTERS_META, &blob))?;
        Ok(filter_entries(&answer))
    }
}
