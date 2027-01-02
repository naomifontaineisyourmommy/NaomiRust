//! Sending: texts with their formatting, files, recorded messages, "typing...".

use super::*;

/// Formatting of a message being sent, in UTF-16 offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutEntity {
    pub offset: i32,
    pub length: i32,
    pub kind: OutKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutKind {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
    Pre(String),
    Blockquote,
    Spoiler,
    TextUrl(String),
    CustomEmoji(i64),
}

pub(super) fn out_entity(e: &OutEntity) -> enums::MessageEntity {
    let (offset, length) = (e.offset, e.length);
    match &e.kind {
        OutKind::Bold => types::MessageEntityBold { offset, length }.into(),
        OutKind::Italic => types::MessageEntityItalic { offset, length }.into(),
        OutKind::Underline => types::MessageEntityUnderline { offset, length }.into(),
        OutKind::Strike => types::MessageEntityStrike { offset, length }.into(),
        OutKind::Code => types::MessageEntityCode { offset, length }.into(),
        OutKind::Pre(language) => types::MessageEntityPre {
            offset,
            length,
            language: language.clone(),
        }
        .into(),
        OutKind::Blockquote => types::MessageEntityBlockquote {
            collapsed: false,
            offset,
            length,
        }
        .into(),
        OutKind::Spoiler => types::MessageEntitySpoiler { offset, length }.into(),
        OutKind::TextUrl(url) => types::MessageEntityTextUrl {
            offset,
            length,
            url: url.clone(),
        }
        .into(),
        OutKind::CustomEmoji(document_id) => types::MessageEntityCustomEmoji {
            offset,
            length,
            document_id: *document_id,
        }
        .into(),
    }
}

/// Random bytes for `random_id` (the server deduplicates sends by it).
pub(super) fn tdr_crypto_random() -> [u8; 8] {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("OS random number generator failed");
    b
}

/// What a sent message replies to (`FullReplyTo`): the message and, in a thread
/// (a topic, a post's comments), its root.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutReply {
    pub msg_id: i32,
    pub top_id: Option<i32>,
    /// A part of the message is replied to ("Quote & Reply").
    pub quote: Option<OutQuote>,
}

/// The quoted part of a message: its text, formatting and place in the
/// message's text (UTF-16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutQuote {
    pub text: String,
    pub entities: Vec<OutEntity>,
    pub offset: i32,
}

/// `ReplyToForMTP`.
pub(super) fn input_reply(r: OutReply) -> enums::InputReplyTo {
    let (text, entities, offset) = match r.quote {
        Some(q) => (
            Some(q.text),
            (!q.entities.is_empty()).then(|| q.entities.iter().map(out_entity).collect()),
            Some(q.offset),
        ),
        None => (None, None, None),
    };
    types::InputReplyToMessage {
        reply_to_msg_id: r.msg_id,
        top_msg_id: r.top_id,
        reply_to_peer_id: None,
        quote_text: text,
        quote_entities: entities,
        quote_offset: offset,
        monoforum_peer_id: None,
        todo_item_id: None,
        poll_option: None,
        quote_rich: None,
    }
    .into()
}

/// `kTimeOnce`: a view-once message's `ttl_seconds`.
pub const VIEW_ONCE: i32 = 0x7FFF_FFFF;

/// A recorded message to send.
#[derive(Debug, Clone)]
pub enum OutRecorded {
    /// Ogg Opus; `waveform` packed 5-bit (`documentWaveformEncode5bit`).
    Voice {
        ogg: Vec<u8>,
        duration_ms: u64,
        waveform: Vec<u8>,
        view_once: bool,
    },
    /// A square MP4.
    Round {
        mp4: Vec<u8>,
        duration_ms: u64,
        side: u32,
        view_once: bool,
    },
}

impl OutRecorded {
    /// The file's bytes and name.
    pub fn file(&self) -> (&[u8], &'static str) {
        match self {
            OutRecorded::Voice { ogg, .. } => (ogg, "audio.ogg"),
            OutRecorded::Round { mp4, .. } => (mp4, "video.mp4"),
        }
    }
}

/// An uploaded file, ready to be sent (`InputFile`).
#[derive(Debug, Clone)]
pub struct Uploaded(pub(super) enums::InputFile);

impl Uploaded {
    /// A file that was never uploaded (the demo's sends).
    pub fn demo() -> Self {
        Self(
            types::InputFile {
                id: 0,
                parts: 0,
                name: String::new(),
                md5_checksum: String::new(),
            }
            .into(),
        )
    }
}

/// `upload.saveFilePart` parts in flight at once (`FileUploader`'s
/// parallel requests).
pub(super) const UPLOAD_PARALLEL: usize = 4;

/// Uploads a file in 128 KB parts (`upload.saveFilePart`, or
/// `saveBigFilePart` past 10 MB, as `FileLoader`'s limits), several at a
/// time; `progress(bytes sent)` after each part.
pub async fn upload_file(
    client: &Client,
    bytes: &[u8],
    name: &str,
    progress: &(dyn Fn(usize) + Send + std::marker::Sync),
) -> Result<Uploaded> {
    const PART: usize = 128 * 1024;
    const BIG: usize = 10 * 1024 * 1024;
    let file_id = i64::from_le_bytes(tdr_crypto_random());
    let parts: Vec<Vec<u8>> = bytes.chunks(PART).map(<[u8]>::to_vec).collect();
    let total = parts.len().max(1) as i32;
    let big = bytes.len() > BIG;
    let mut pending = parts.into_iter().enumerate();
    let mut running = tokio::task::JoinSet::new();
    let mut sent = 0usize;
    loop {
        while running.len() < UPLOAD_PARALLEL
            && let Some((i, part)) = pending.next()
        {
            let client = client.clone();
            running.spawn(async move {
                let size = part.len();
                let result = if big {
                    client
                        .invoke(&functions::upload::SaveBigFilePart {
                            file_id,
                            file_part: i as i32,
                            file_total_parts: total,
                            bytes: part.into(),
                        })
                        .await
                } else {
                    client
                        .invoke(&functions::upload::SaveFilePart {
                            file_id,
                            file_part: i as i32,
                            bytes: part.into(),
                        })
                        .await
                };
                result.map(|_| size)
            });
        }
        let Some(done) = running.join_next().await else {
            break;
        };
        let size =
            done.map_err(|e| Error::Io(std::io::Error::other(format!("upload task: {e}"))))??;
        sent += size;
        progress(sent);
    }
    Ok(Uploaded(if big {
        types::InputFileBig {
            id: file_id,
            parts: total,
            name: name.to_string(),
        }
        .into()
    } else {
        types::InputFile {
            id: file_id,
            parts: total,
            name: name.to_string(),
            md5_checksum: String::new(),
        }
        .into()
    }))
}

/// What someone is doing in a chat (`Api::SendProgressType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendAction {
    Typing,
    RecordVideo,
    UploadVideo,
    RecordVoice,
    UploadVoice,
    RecordRound,
    UploadRound,
    UploadPhoto,
    UploadFile,
    ChooseLocation,
    ChooseContact,
    ChooseSticker,
    PlayGame,
}

/// `updateUserTyping`, `updateChatUserTyping`, `updateChannelUserTyping`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserAction {
    pub peer: PeerKey,
    /// The thread's first message, 0 outside of threads.
    pub root: i32,
    pub user: PeerKey,
    /// `None`: stopped.
    pub action: Option<SendAction>,
}

/// `Updates::handleSendActionUpdate`: `None` for what shows nothing here (a
/// group call's speakers, emoji interactions, bots' streamed drafts).
pub(super) fn user_action(
    peer: PeerKey,
    root: Option<i32>,
    user: PeerKey,
    action: &enums::SendMessageAction,
    self_id: i64,
) -> Option<UserAction> {
    use enums::SendMessageAction as A;
    let action = match action {
        A::SendMessageCancelAction => None,
        A::SendMessageTypingAction => Some(SendAction::Typing),
        A::SendMessageRecordVideoAction => Some(SendAction::RecordVideo),
        A::SendMessageUploadVideoAction(_) => Some(SendAction::UploadVideo),
        A::SendMessageRecordAudioAction => Some(SendAction::RecordVoice),
        A::SendMessageUploadAudioAction(_) => Some(SendAction::UploadVoice),
        A::SendMessageRecordRoundAction => Some(SendAction::RecordRound),
        A::SendMessageUploadRoundAction(_) => Some(SendAction::UploadRound),
        A::SendMessageUploadPhotoAction(_) => Some(SendAction::UploadPhoto),
        A::SendMessageUploadDocumentAction(_) => Some(SendAction::UploadFile),
        A::SendMessageGeoLocationAction => Some(SendAction::ChooseLocation),
        A::SendMessageChooseContactAction => Some(SendAction::ChooseContact),
        A::SendMessageChooseStickerAction => Some(SendAction::ChooseSticker),
        A::SendMessageGamePlayAction => Some(SendAction::PlayGame),
        _ => return None,
    };
    let itself = PeerKey::user(self_id);
    if user.kind != PeerKind::User || user == itself || peer == itself {
        return None;
    }
    Some(UserAction {
        peer,
        root: root.unwrap_or(0),
        user,
        action,
    })
}

/// What the user is doing in a chat (`messages.setTyping`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutAction {
    RecordVoice,
    RecordRound,
    Cancel,
}

impl Sync {
    pub async fn send_text(
        &mut self,
        peer: PeerKey,
        text: &str,
        entities: &[OutEntity],
        reply_to: Option<OutReply>,
    ) -> Result<Applied> {
        // Sent with `clear_draft`: the server drops the cloud draft, we drop ours. The
        // stored one waits for the server's answer: quitting meanwhile keeps the text.
        self.drafts.message_sent(peer);
        self.send_text_with(peer, text, entities, reply_to, true)
            .await
    }

    /// A text sent from elsewhere (`SendAction::FromOutsideChat`): what is written in
    /// the chat's field stays.
    pub async fn share_text(
        &mut self,
        peer: PeerKey,
        text: &str,
        entities: &[OutEntity],
        reply_to: Option<OutReply>,
    ) -> Result<Applied> {
        self.send_text_with(peer, text, entities, reply_to, false)
            .await
    }

    pub(super) async fn send_text_with(
        &mut self,
        peer: PeerKey,
        text: &str,
        entities: &[OutEntity],
        reply_to: Option<OutReply>,
        clear_draft: bool,
    ) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Applied::default());
        };
        let random_id = i64::from_le_bytes(tdr_crypto_random());
        let replies = reply_to.is_some();
        let updates = self
            .client
            .invoke(&functions::messages::SendMessage {
                no_webpage: false,
                silent: false,
                background: false,
                clear_draft,
                noforwards: false,
                update_stickersets_order: false,
                invert_media: false,
                allow_paid_floodskip: false,
                peer: input,
                reply_to: reply_to.map(input_reply),
                message: text.to_string(),
                random_id,
                reply_markup: None,
                entities: (!entities.is_empty()).then(|| entities.iter().map(out_entity).collect()),
                schedule_date: None,
                schedule_repeat_period: None,
                send_as: self.send_as_input(peer)?,
                quick_reply_shortcut: None,
                effect: None,
                allow_paid_stars: None,
                suggested_post: None,
                rich_message: None,
            })
            .await?;
        if clear_draft {
            self.store.write(|w| w.set_draft(peer, None))?;
        }
        // In private chats the server answers with a compact form that has no text:
        // build the message row ourselves.
        if let enums::Updates::UpdateShortSentMessage(sent) = &updates {
            let row = MessageRow {
                peer,
                id: sent.id,
                date: sent.date,
                from: Some(
                    self.send_as
                        .get(&peer)
                        .copied()
                        .unwrap_or(PeerKey::user(self.self_id)),
                ),
                out: true,
                text: text.to_string(),
                raw: None,
            };
            let mut applied = self.feed(updates.clone()).await?;
            self.store.write(|w| {
                w.put_message(&row)?;
                w.message_arrived(&row)
            })?;
            // The short answer has no message object: a formatted one is fetched, so
            // it shows its formatting and its reply (the row keeps the TL object).
            let mut row = row;
            if (replies
                || sent.media.is_some()
                || sent.entities.as_ref().is_some_and(|e| !e.is_empty()))
                && let Ok(Some(full)) = self.fetch_message(peer, sent.id).await
            {
                row = full;
            }
            applied.new_messages.push(row);
            return Ok(applied);
        }
        self.feed(updates).await
    }

    /// Sends a recorded voice message or round video (`SendMediaType::Audio`
    /// / `Round`): uploaded, then `messages.sendMedia`.
    pub async fn send_recorded(
        &mut self,
        peer: PeerKey,
        media: OutRecorded,
        reply_to: Option<OutReply>,
    ) -> Result<Applied> {
        let (bytes, name) = media.file();
        let file = upload_file(&self.client, bytes, name, &|_| {}).await?;
        self.send_uploaded(peer, &media, file, reply_to).await
    }

    /// An uploaded picture as a photo with a caption (`FastShareImage`).
    pub async fn send_photo(
        &mut self,
        peer: PeerKey,
        file: Uploaded,
        caption: &str,
        reply_to: Option<OutReply>,
    ) -> Result<Applied> {
        let media = types::InputMediaUploadedPhoto {
            spoiler: false,
            live_photo: false,
            file: file.0,
            stickers: None,
            ttl_seconds: None,
            video: None,
        };
        self.send_media_with(peer, media.into(), caption, reply_to)
            .await
    }

    /// `messages.sendMedia` with an uploaded recording; `view_once` is
    /// `ttl_seconds = kTimeOnce`.
    pub async fn send_uploaded(
        &mut self,
        peer: PeerKey,
        media: &OutRecorded,
        file: Uploaded,
        reply_to: Option<OutReply>,
    ) -> Result<Applied> {
        let (mime, attribute, view_once) = match *media {
            OutRecorded::Voice {
                duration_ms,
                ref waveform,
                view_once,
                ..
            } => (
                "audio/ogg",
                enums::DocumentAttribute::from(types::DocumentAttributeAudio {
                    voice: true,
                    duration: (duration_ms / 1000) as i32,
                    title: None,
                    performer: None,
                    waveform: (!waveform.is_empty()).then(|| waveform.clone().into()),
                }),
                view_once,
            ),
            OutRecorded::Round {
                duration_ms,
                side,
                view_once,
                ..
            } => (
                "video/mp4",
                types::DocumentAttributeVideo {
                    round_message: true,
                    supports_streaming: true,
                    nosound: false,
                    duration: duration_ms as f64 / 1000.,
                    w: side as i32,
                    h: side as i32,
                    preload_prefix_size: None,
                    video_start_ts: None,
                    video_codec: None,
                    display_metadata: None,
                }
                .into(),
                view_once,
            ),
        };
        let media = types::InputMediaUploadedDocument {
            nosound_video: false,
            force_file: false,
            spoiler: false,
            file: file.0,
            thumb: None,
            mime_type: mime.to_string(),
            attributes: vec![attribute],
            stickers: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: view_once.then_some(VIEW_ONCE),
        };
        self.send_media_with(peer, media.into(), "", reply_to).await
    }

    pub(super) async fn send_media_with(
        &mut self,
        peer: PeerKey,
        media: enums::InputMedia,
        caption: &str,
        reply_to: Option<OutReply>,
    ) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Applied::default());
        };
        let random_id = i64::from_le_bytes(tdr_crypto_random());
        let updates = self
            .client
            .invoke(&functions::messages::SendMedia {
                transcribed: false,
                transcription_timestamps: None,
                silent: false,
                background: false,
                clear_draft: false,
                noforwards: false,
                update_stickersets_order: false,
                invert_media: false,
                allow_paid_floodskip: false,
                peer: input,
                reply_to: reply_to.map(input_reply),
                media,
                message: caption.to_string(),
                random_id,
                reply_markup: None,
                entities: None,
                schedule_date: None,
                schedule_repeat_period: None,
                send_as: self.send_as_input(peer)?,
                quick_reply_shortcut: None,
                effect: None,
                allow_paid_stars: None,
                suggested_post: None,
            })
            .await?;
        self.feed(updates).await
    }

    /// `messages.setTyping` with a recording action (`SendProgressType`), or
    /// its cancel.
    pub async fn send_action(&self, peer: PeerKey, action: OutAction) -> Result<()> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(());
        };
        let action: enums::SendMessageAction = match action {
            OutAction::RecordVoice => types::SendMessageRecordAudioAction {}.into(),
            OutAction::RecordRound => types::SendMessageRecordRoundAction {}.into(),
            OutAction::Cancel => types::SendMessageCancelAction {}.into(),
        };
        self.client
            .invoke(&functions::messages::SetTyping {
                peer: input,
                top_msg_id: None,
                action,
            })
            .await?;
        Ok(())
    }

    /// A bot's inline button pressed (`messages.getBotCallbackAnswer`): its
    /// answer's text (shown as an alert when `true`) and URL.
    pub async fn bot_callback(
        &mut self,
        peer: PeerKey,
        msg_id: i32,
        data: Vec<u8>,
    ) -> Result<(Option<String>, bool, Option<String>)> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok((None, false, None));
        };
        let enums::messages::BotCallbackAnswer::BotCallbackAnswer(a) = self
            .client
            .invoke(&functions::messages::GetBotCallbackAnswer {
                game: false,
                peer: input,
                msg_id,
                data: Some(data.into()),
                password: None,
            })
            .await?;
        Ok((a.message.clone(), a.alert, a.url.clone()))
    }

    /// Whom we may post as in a group or channel (`channels.getSendAs`), with
    /// whether each needs Premium; the peers are stored.
    pub async fn send_as_peers(&mut self, peer: PeerKey) -> Result<Vec<(PeerKey, bool)>> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Vec::new());
        };
        let enums::channels::SendAsPeers::SendAsPeers(list) = self
            .client
            .invoke(&functions::channels::GetSendAs {
                for_paid_reactions: false,
                for_live_stories: false,
                peer: input,
            })
            .await?;
        self.store_loaded(&[], &list.users, &list.chats)?;
        Ok(list
            .peers
            .iter()
            .map(|p| {
                let enums::SendAsPeer::SendAsPeer(p) = p;
                (convert::peer_key(&p.peer), p.premium_required)
            })
            .collect())
    }

    /// Posts in `peer` go as `chosen` (`None`: ourselves).
    pub fn set_send_as(&mut self, peer: PeerKey, chosen: Option<PeerKey>) {
        match chosen.filter(|c| *c != PeerKey::user(self.self_id)) {
            Some(c) => {
                self.send_as.insert(peer, c);
            }
            None => {
                self.send_as.remove(&peer);
            }
        }
    }

    /// `messages.saveDefaultSendAs` (`SendAsPeers::saveChosen`).
    pub async fn save_send_as(&mut self, peer: PeerKey, chosen: PeerKey) -> Result<()> {
        let input = convert::input_peer(peer, self.store.access_hash(peer)?);
        let send_as = convert::input_peer(chosen, self.store.access_hash(chosen)?);
        if let (Some(input), Some(send_as)) = (input, send_as) {
            self.client
                .invoke(&functions::messages::SaveDefaultSendAs {
                    peer: input,
                    send_as,
                })
                .await?;
        }
        self.set_send_as(peer, Some(chosen));
        Ok(())
    }

    pub(super) fn send_as_input(&self, peer: PeerKey) -> Result<Option<enums::InputPeer>> {
        Ok(match self.send_as.get(&peer) {
            Some(&chosen) => convert::input_peer(chosen, self.store.access_hash(chosen)?),
            None => None,
        })
    }
}
