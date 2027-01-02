//! People and chats: finding them, their full info, status, background, userpic.

use super::*;

/// A bank card's data (`payments.bankCardData`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankCard {
    pub title: String,
    /// (name, url) of places that open the card.
    pub links: Vec<(String, String)>,
}

/// Downloads a peer's small userpic (`inputPeerPhotoFileLocation`, from the DC that
/// stores it). Independent of `Sync`, so several can run at once.
pub async fn download_userpic(
    client: &Client,
    peer: enums::InputPeer,
    photo_id: i64,
    dc_id: i32,
) -> Result<Vec<u8>> {
    // upload.getFile: the limit must divide 1 MiB and offsets must be multiples of it.
    const PART: i32 = 512 * 1024;
    let location: enums::InputFileLocation = types::InputPeerPhotoFileLocation {
        big: false,
        peer,
        photo_id,
    }
    .into();
    let mut data = Vec::new();
    loop {
        let request = functions::upload::GetFile {
            precise: false,
            cdn_supported: false,
            location: location.clone(),
            offset: data.len() as i64,
            limit: PART,
        };
        let enums::upload::File::File(part) = client.invoke_in(dc_id, &request).await? else {
            return Err(Error::Unsupported("CDN file"));
        };
        let done = part.bytes.len() < PART as usize;
        data.extend_from_slice(&part.bytes);
        if done {
            return Ok(data);
        }
    }
}

pub(super) fn wallpaper_key(peer: PeerKey) -> String {
    format!("wallpaper:{}:{}", peer.kind as i64, peer.id)
}

pub(super) fn wallpaper_file_key(w: &describe::Wallpaper) -> Option<String> {
    match w.document.as_ref()? {
        enums::Document::Document(d) => Some(format!("wallpaper-file:{}", d.id)),
        enums::Document::Empty(_) => None,
    }
}

/// The chat's own background as last loaded, from the cache: `None` when
/// unknown (never loaded, or its file is missing), `Some(None)` without one.
#[allow(clippy::type_complexity)]
pub fn cached_wallpaper(
    store: &Storage,
    peer: PeerKey,
) -> Option<Option<(describe::Wallpaper, Option<Vec<u8>>)>> {
    let raw = store.meta(&wallpaper_key(peer)).ok()??;
    if raw.len() < 4 {
        return Some(None);
    }
    let layer = i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let tl = tdr_tl::from_stored::<enums::WallPaper>(layer, &raw[4..])?;
    let Some(wallpaper) = describe::wallpaper(&tl) else {
        return Some(None);
    };
    let file = match wallpaper_file_key(&wallpaper) {
        Some(key) => Some(store.meta(&key).ok()??),
        None => None,
    };
    Some(Some((wallpaper, file)))
}

impl Sync {
    /// `Histories::requestDialogEntry`: a chat opened that the server's chat list has
    /// not shown in this session gets its dialog (`messages.getPeerDialogs`) and is
    /// listed by its last message. Unlike tdesktop, which forgets it on restart, it
    /// is kept in the cache: the chat exists, the list just leaves it out. Returns
    /// whether one came.
    /// `contacts.resolveUsername` (`SessionNavigation::resolveUsername`): the peer
    /// with this username, stored in the cache; `None` when nobody has it.
    pub async fn resolve_username(&mut self, username: &str) -> Result<Option<PeerKey>> {
        let request = functions::contacts::ResolveUsername {
            username: username.to_string(),
            referer: None,
        };
        let enums::contacts::ResolvedPeer::ResolvedPeer(answer) =
            match self.client.invoke(&request).await {
                Ok(answer) => answer,
                // USERNAME_NOT_OCCUPIED, USERNAME_INVALID.
                Err(ApiError::Rpc(e)) if e.code == 400 => return Ok(None),
                Err(e) => return Err(e.into()),
            };
        let rows: Vec<_> = answer
            .users
            .iter()
            .filter_map(convert::user_row)
            .chain(answer.chats.iter().filter_map(convert::chat_row))
            .collect();
        self.store.write(|w| {
            for p in &rows {
                w.put_peer(p)?;
            }
            Ok(())
        })?;
        Ok(Some(convert::peer_key(&answer.peer)))
    }

    /// `contacts.resolvePhone` (a phone number's menu): the user with this number,
    /// stored in the cache; `None` when it is not on Telegram (or hidden).
    pub async fn resolve_phone(&mut self, phone: &str) -> Result<Option<PeerKey>> {
        let request = functions::contacts::ResolvePhone {
            phone: phone.to_string(),
        };
        let enums::contacts::ResolvedPeer::ResolvedPeer(answer) =
            match self.client.invoke(&request).await {
                Ok(answer) => answer,
                Err(ApiError::Rpc(e)) if e.code == 400 => return Ok(None),
                Err(e) => return Err(e.into()),
            };
        let rows: Vec<_> = answer
            .users
            .iter()
            .filter_map(convert::user_row)
            .chain(answer.chats.iter().filter_map(convert::chat_row))
            .collect();
        self.store.write(|w| {
            for p in &rows {
                w.put_peer(p)?;
            }
            Ok(())
        })?;
        Ok(Some(convert::peer_key(&answer.peer)))
    }

    /// `payments.getBankCardData` (a card number's menu): the bank's name and
    /// links to open the card in, `None` when the server does not know it.
    pub async fn bank_card(&mut self, number: &str) -> Result<Option<BankCard>> {
        let request = functions::payments::GetBankCardData {
            number: number.to_string(),
        };
        let enums::payments::BankCardData::BankCardData(data) =
            match self.client.invoke(&request).await {
                Ok(answer) => answer,
                Err(ApiError::Rpc(e)) if e.code == 400 => return Ok(None),
                Err(e) => return Err(e.into()),
            };
        Ok(Some(BankCard {
            title: data.title,
            links: data
                .open_urls
                .into_iter()
                .map(|u| {
                    let enums::BankCardOpenUrl::BankCardOpenUrl(u) = u;
                    (u.name, u.url)
                })
                .collect(),
        }))
    }

    /// "Hide with Spoiler" of the own phone number (`setPhoneNumberHidden`).
    pub fn set_phone_hidden(&mut self, hidden: bool) -> Result<()> {
        self.store
            .write(|w| w.set_meta_i64(PHONE_HIDDEN_KEY, hidden.into()))?;
        Ok(())
    }

    /// The same for a forum's topic; its list is to be loaded again.
    /// Our own emoji status, `seconds` long or until it is changed.
    pub async fn set_emoji_status(
        &mut self,
        choice: Option<&emoji_sets::StatusChoice>,
        until: Option<i32>,
    ) -> Result<()> {
        let status = emoji_sets::set_emoji_status(&self.client, choice, until).await?;
        let own = self.self_id;
        self.store
            .write(|w| set_status_emoji(w, own, &status).map(|_| ()))?;
        Ok(())
    }

    /// Members of a group or subscribers of a channel (`*.getFullChannel`; basic groups
    /// carry the number in their object).
    /// Fresh user info (status, photo) for an opened private chat, as tdesktop asks for
    /// it when a profile is shown.
    pub async fn refresh_user(&mut self, peer: PeerKey) -> Result<bool> {
        if peer.kind != PeerKind::User {
            return Ok(false);
        }
        let Some(enums::InputPeer::User(u)) = self.input_peer(peer) else {
            return Ok(false);
        };
        let users = self
            .client
            .invoke(&functions::users::GetUsers {
                id: vec![enums::InputUser::InputUser(types::InputUser {
                    user_id: u.user_id,
                    access_hash: u.access_hash,
                })],
            })
            .await?;
        let rows: Vec<_> = users.iter().filter_map(convert::user_row).collect();
        self.store.write(|w| {
            for r in &rows {
                w.put_peer(r)?;
            }
            Ok(())
        })?;
        Ok(!rows.is_empty())
    }

    /// Members of a group and how many of them are online now
    /// (`TopBarWidget::updateOnlineDisplay`): a basic group's participants
    /// (`messages.getFullChat`), a supergroup's last participants
    /// (`channels.getParticipants`, recent) while it has no more than
    /// `chatSizeMax` members. `(members, online, only we are online)`.
    pub async fn online_members(
        &mut self,
        peer: PeerKey,
        members: i32,
    ) -> Result<Option<(i32, i32, bool)>> {
        const CHAT_SIZE_MAX: i32 = 200;
        let users: Vec<enums::User> = match peer.kind {
            PeerKind::Chat => {
                let enums::messages::ChatFull::ChatFull(full) = self
                    .client
                    .invoke(&functions::messages::GetFullChat { chat_id: peer.id })
                    .await?;
                let count = match &full.full_chat {
                    enums::ChatFull::ChatFull(c) => match &c.participants {
                        enums::ChatParticipants::ChatParticipants(p) => p.participants.len() as i32,
                        _ => 0,
                    },
                    _ => 0,
                };
                if count == 0 {
                    return Ok(None);
                }
                return Ok(Some(self.count_online(count, full.users)?));
            }
            PeerKind::Channel if members > 0 && members <= CHAT_SIZE_MAX => {
                let Some(access_hash) = self.store.access_hash(peer)? else {
                    return Ok(None);
                };
                let answer = self
                    .client
                    .invoke(&functions::channels::GetParticipants {
                        channel: types::InputChannel {
                            channel_id: peer.id,
                            access_hash,
                        }
                        .into(),
                        filter: enums::ChannelParticipantsFilter::ChannelParticipantsRecent,
                        offset: 0,
                        limit: CHAT_SIZE_MAX,
                        hash: 0,
                    })
                    .await?;
                match answer {
                    enums::channels::ChannelParticipants::ChannelParticipants(p) => p.users,
                    _ => return Ok(None),
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(self.count_online(members, users)?))
    }

    /// Our own profile photo's video, if it has one (`users.getFullUser`).
    pub async fn self_video_userpic(&mut self) -> Result<Option<(media::FileLoc, usize)>> {
        let enums::users::UserFull::UserFull(full) = self
            .client
            .invoke(&functions::users::GetFullUser {
                id: enums::InputUser::InputUserSelf,
            })
            .await?;
        let enums::UserFull::UserFull(user) = &full.full_user;
        Ok(user.profile_photo.as_ref().and_then(media::photo_video))
    }

    /// A supergroup's admins (`channelParticipantsAdmins`): user id, whether
    /// they own it and their custom title (`rank`), for the badges by their
    /// names (`Message::refreshRightBadge`).
    pub async fn load_admins(&mut self, peer: PeerKey) -> Result<Vec<(i64, bool, Option<String>)>> {
        let Some(access_hash) = self.store.access_hash(peer)? else {
            return Ok(Vec::new());
        };
        let answer = self
            .client
            .invoke(&functions::channels::GetParticipants {
                channel: types::InputChannel {
                    channel_id: peer.id,
                    access_hash,
                }
                .into(),
                filter: enums::ChannelParticipantsFilter::ChannelParticipantsAdmins,
                offset: 0,
                limit: 200,
                hash: 0,
            })
            .await?;
        let enums::channels::ChannelParticipants::ChannelParticipants(p) = answer else {
            return Ok(Vec::new());
        };
        Ok(p.participants
            .iter()
            .filter_map(|p| match p {
                enums::ChannelParticipant::Creator(c) => Some((c.user_id, true, c.rank.clone())),
                enums::ChannelParticipant::Admin(a) => Some((a.user_id, false, a.rank.clone())),
                _ => None,
            })
            .collect())
    }

    pub(super) fn count_online(
        &mut self,
        members: i32,
        users: Vec<enums::User>,
    ) -> Result<(i32, i32, bool)> {
        let now = self.client.server_time();
        let rows: Vec<_> = users.iter().filter_map(convert::user_row).collect();
        self.store.write(|w| {
            for r in &rows {
                w.put_peer(r)?;
            }
            Ok(())
        })?;
        let mut online = 0;
        let mut only_me = true;
        for u in &users {
            if let enums::User::User(u) = u
                && let Some(enums::UserStatus::Online(s)) = &u.status
                && s.expires > now
            {
                online += 1;
                if u.id != self.self_id {
                    only_me = false;
                }
            }
        }
        Ok((members, online, only_me))
    }

    /// The full info of a supergroup or channel (`ApiWrap::requestFullPeer` when it
    /// is opened: `channels.getFullChannel`): stored with the peers that came with
    /// it (the channel itself, its discussion group). Returns it.
    pub async fn load_full(&mut self, peer: PeerKey) -> Result<Option<describe::FullInfo>> {
        let full = match peer.kind {
            PeerKind::Channel => {
                let Some(request) = self.full_channel_request(peer) else {
                    return Ok(None);
                };
                self.client.invoke(&request).await?
            }
            // A basic group (`messages.getFullChat`): its reactions.
            PeerKind::Chat => {
                self.client
                    .invoke(&functions::messages::GetFullChat { chat_id: peer.id })
                    .await?
            }
            _ => return Ok(None),
        };
        self.keep_full(peer, &full)
    }

    /// The request for a channel's full info, to be sent in a task.
    pub fn full_channel_request(
        &self,
        peer: PeerKey,
    ) -> Option<functions::channels::GetFullChannel> {
        let access_hash = self.store.access_hash(peer).ok().flatten()?;
        Some(functions::channels::GetFullChannel {
            channel: types::InputChannel {
                channel_id: peer.id,
                access_hash,
            }
            .into(),
        })
    }

    /// Stores a chat's full info and returns it.
    pub fn keep_full(
        &mut self,
        peer: PeerKey,
        full: &ChatFull,
    ) -> Result<Option<describe::FullInfo>> {
        let ChatFull::ChatFull(full) = full;
        let raw = convert::raw(&full.full_chat);
        let info = describe::full_info(&raw);
        let mut peer_rows: Vec<_> = full
            .users
            .iter()
            .filter_map(convert::user_row)
            .chain(full.chats.iter().filter_map(convert::chat_row))
            .collect();
        for p in peer_rows.iter_mut().filter(|p| p.key == peer) {
            p.members = p.members.or(info.as_ref().and_then(|i| i.members));
        }
        self.store.write(|w| {
            for p in &peer_rows {
                w.put_peer(p)?;
            }
            if let Some(raw) = &raw {
                w.put_peer_full(peer, raw)?;
            }
            Ok(())
        })?;
        Ok(info)
    }

    /// A chat's own background (`userFull.wallpaper`, `channelFull.wallpaper`)
    /// and its file's bytes (a pattern unpacked to SVG), kept in the cache
    /// (`cached_wallpaper` shows it at once next time).
    pub async fn chat_wallpaper(
        &mut self,
        peer: PeerKey,
    ) -> Result<Option<(describe::Wallpaper, Option<Vec<u8>>)>> {
        let tl: Option<enums::WallPaper> = match peer.kind {
            PeerKind::User => {
                let Some(enums::InputPeer::User(u)) = self.input_peer(peer) else {
                    return Ok(None);
                };
                let enums::users::UserFull::UserFull(full) = self
                    .client
                    .invoke(&functions::users::GetFullUser {
                        id: enums::InputUser::InputUser(types::InputUser {
                            user_id: u.user_id,
                            access_hash: u.access_hash,
                        }),
                    })
                    .await?;
                // Kept: a bot's menu button (`describe::bot_menu`).
                let raw = tdr_tl::Serializable::to_bytes(&full.full_user);
                self.store
                    .write(|w| w.put_peer_full(peer, &(tdr_tl::LAYER, raw)))?;
                let enums::UserFull::UserFull(user) = &full.full_user;
                user.wallpaper.clone()
            }
            PeerKind::Channel => {
                match describe::parse::<enums::ChatFull>(&self.store.peer_full(peer)?) {
                    Some(enums::ChatFull::ChannelFull(c)) => c.wallpaper.clone(),
                    _ => None,
                }
            }
            PeerKind::Chat => None,
        };
        let mut raw = Vec::new();
        if let Some(tl) = &tl {
            raw.extend_from_slice(&tdr_tl::LAYER.to_le_bytes());
            raw.extend_from_slice(&tdr_tl::Serializable::to_bytes(tl));
        }
        let key = wallpaper_key(peer);
        self.store.write(|w| w.set_meta(&key, &raw))?;
        let Some(wallpaper) = tl.as_ref().and_then(describe::wallpaper) else {
            return Ok(None);
        };
        let file = match wallpaper
            .document
            .as_ref()
            .and_then(|d| media::doc_ref(d, false, false, false))
        {
            Some(doc) => {
                let file_key = wallpaper_file_key(&wallpaper);
                match file_key
                    .as_ref()
                    .and_then(|k| self.store.meta(k).ok().flatten())
                {
                    Some(bytes) => Some(bytes),
                    None => {
                        let bytes = media::download(&self.client, &doc.file()).await?;
                        let bytes = if wallpaper.pattern {
                            let mut svg = Vec::new();
                            match std::io::Read::read_to_end(
                                &mut flate2::read::GzDecoder::new(bytes.as_slice()),
                                &mut svg,
                            ) {
                                Ok(_) => svg,
                                Err(_) => bytes,
                            }
                        } else {
                            bytes
                        };
                        if let Some(k) = &file_key {
                            self.store.write(|w| w.set_meta(k, &bytes))?;
                        }
                        Some(bytes)
                    }
                }
            }
            None => None,
        };
        Ok(Some((wallpaper, file)))
    }

    /// `account.updateStatus`: online while a window is active and the user
    /// not idle (`Updates::updateOnline`), so the server sends us what an
    /// online client gets (statuses among them).
    pub async fn update_status(&mut self, offline: bool) -> Result<()> {
        self.client
            .invoke(&functions::account::UpdateStatus { offline })
            .await?;
        Ok(())
    }
}
