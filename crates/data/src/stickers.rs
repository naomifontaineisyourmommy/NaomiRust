//! Stickers and GIFs of the panel (tdesktop's `Data::Stickers`, `Api::Stickers...`):
//! the favorite and recent stickers, the installed sets, the saved GIFs, searching for
//! all of them, the message effects, and sending a document we only know by its id.
//!
//! What the server answered is kept in files ([`Cache`]), so that the panel opens at
//! once and a set is asked for again only when its hash changed.

use std::path::PathBuf;

use tdr_api::Client;
use tdr_storage::PeerKey;
use tdr_tl::{Deserializable, Serializable, enums, functions, types};

use crate::emoji_sets::{
    self, EmojiDocument, EmojiGroup, FeaturedSet, FullSet, SetInfo, SetRef, decode, emoji_document,
    encode, full_set, set_info,
};
use crate::media::{DocRef, doc_ref, is_file_reference_error};
use crate::{ApiError, Applied, Error, OutEntity, OutReply, Result, Sync, convert};

/// The answers kept in a folder, a file each.
#[derive(Clone, Debug)]
pub struct Cache {
    dir: PathBuf,
}

impl Cache {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn read<T: Deserializable>(&self, name: &str) -> Option<T> {
        decode(&std::fs::read(self.dir.join(name)).ok()?)
    }

    fn write<T: Serializable>(&self, name: &str, value: &T) {
        let _ = std::fs::create_dir_all(&self.dir);
        if let Err(e) = tdr_api::write_atomic(&self.dir.join(name), &encode(value)) {
            tracing::debug!("stickers cache: {e}");
        }
    }

    fn set_name(id: i64) -> String {
        format!("set-{id:x}")
    }

    /// The installed sets as they were.
    pub fn installed(&self) -> Option<Vec<SetInfo>> {
        sets_of(&self.read("all")?)
    }

    pub fn recent(&self) -> Option<Vec<enums::Document>> {
        recent_of(self.read("recent")?)
    }

    pub fn favorites(&self) -> Option<Vec<enums::Document>> {
        favorites_of(self.read("faved")?)
    }

    pub fn gifs(&self) -> Option<Vec<enums::Document>> {
        gifs_of(self.read("gifs")?)
    }

    pub fn groups(&self) -> Option<Vec<EmojiGroup>> {
        Some(emoji_sets::groups_of(self.read("groups")?))
    }

    pub fn emoji_groups(&self) -> Option<Vec<EmojiGroup>> {
        Some(emoji_sets::groups_of(self.read("emoji-groups")?))
    }

    /// A set's stickers, if they are still the ones of `hash`.
    pub fn set(&self, info: &SetInfo) -> Option<FullSet> {
        let set: enums::messages::StickerSet = self.read(&Self::set_name(info.id))?;
        full_set(&set).filter(|s| s.info.hash == info.hash)
    }

    /// Files of sets that are not installed any more.
    pub fn forget_others(&self, installed: &[SetInfo]) {
        let keep: std::collections::HashSet<String> =
            installed.iter().map(|s| Self::set_name(s.id)).collect();
        for entry in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("set-") && !keep.contains(&name) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

fn sets_of(answer: &enums::messages::AllStickers) -> Option<Vec<SetInfo>> {
    match answer {
        enums::messages::AllStickers::AllStickers(all) => {
            Some(all.sets.iter().map(set_info).collect())
        }
        enums::messages::AllStickers::NotModified => None,
    }
}

fn recent_of(answer: enums::messages::RecentStickers) -> Option<Vec<enums::Document>> {
    match answer {
        enums::messages::RecentStickers::RecentStickers(r) => Some(r.stickers),
        enums::messages::RecentStickers::NotModified => None,
    }
}

fn favorites_of(answer: enums::messages::FavedStickers) -> Option<Vec<enums::Document>> {
    match answer {
        enums::messages::FavedStickers::FavedStickers(f) => Some(f.stickers),
        enums::messages::FavedStickers::NotModified => None,
    }
}

fn gifs_of(answer: enums::messages::SavedGifs) -> Option<Vec<enums::Document>> {
    match answer {
        enums::messages::SavedGifs::SavedGifs(g) => Some(g.gifs),
        enums::messages::SavedGifs::NotModified => None,
    }
}

/// `messages.getAllStickers`: the installed sets in the user's order. Always the whole
/// answer: the documents' file references in the kept ones get old.
pub async fn installed(client: &Client, cache: &Cache) -> Result<Vec<SetInfo>> {
    let answer = client
        .invoke(&functions::messages::GetAllStickers { hash: 0 })
        .await?;
    cache.write("all", &answer);
    Ok(sets_of(&answer).unwrap_or_default())
}

/// `messages.getRecentStickers`.
pub async fn recent(client: &Client, cache: &Cache) -> Result<Vec<enums::Document>> {
    let answer = client
        .invoke(&functions::messages::GetRecentStickers {
            attached: false,
            hash: 0,
        })
        .await?;
    cache.write("recent", &answer);
    Ok(recent_of(answer).unwrap_or_default())
}

/// `messages.getFavedStickers`.
pub async fn favorites(client: &Client, cache: &Cache) -> Result<Vec<enums::Document>> {
    let answer = client
        .invoke(&functions::messages::GetFavedStickers { hash: 0 })
        .await?;
    cache.write("faved", &answer);
    Ok(favorites_of(answer).unwrap_or_default())
}

/// `messages.getSavedGifs`.
pub async fn saved_gifs(client: &Client, cache: &Cache) -> Result<Vec<enums::Document>> {
    let answer = client
        .invoke(&functions::messages::GetSavedGifs { hash: 0 })
        .await?;
    cache.write("gifs", &answer);
    Ok(gifs_of(answer).unwrap_or_default())
}

/// A set's stickers from the server, kept.
pub async fn load_set(client: &Client, cache: &Cache, info: &SetInfo) -> Result<Option<FullSet>> {
    let set = emoji_sets::sticker_set(client, &SetRef::Id(info.id, info.access_hash)).await?;
    let full = full_set(&set);
    if full.is_some() {
        cache.write(&Cache::set_name(info.id), &set);
    }
    Ok(full)
}

/// `messages.getFeaturedStickers`: the trending sets.
pub async fn featured(client: &Client) -> Result<Vec<FeaturedSet>> {
    let answer = client
        .invoke(&functions::messages::GetFeaturedStickers { hash: 0 })
        .await?;
    let enums::messages::FeaturedStickers::FeaturedStickers(f) = answer else {
        return Ok(Vec::new());
    };
    Ok(f.sets.iter().map(emoji_sets::covered).collect())
}

/// `messages.getEmojiStickerGroups`: the groups of the stickers' search.
pub async fn groups(client: &Client, cache: &Cache) -> Result<Vec<EmojiGroup>> {
    let answer = client
        .invoke(&functions::messages::GetEmojiStickerGroups { hash: 0 })
        .await?;
    cache.write("groups", &answer);
    Ok(emoji_sets::groups_of(answer))
}

/// `messages.getEmojiGroups`: the groups of the emoji's (and the GIFs') search.
pub async fn emoji_groups(client: &Client, cache: &Cache) -> Result<Vec<EmojiGroup>> {
    let answer = emoji_sets::emoji_groups(client).await?;
    cache.write("emoji-groups", &answer);
    Ok(emoji_sets::groups_of(answer))
}

/// `messages.getStickers`: stickers the server offers for an emoji.
pub async fn by_emoji(client: &Client, emoticon: &str) -> Result<Vec<enums::Document>> {
    let answer = client
        .invoke(&functions::messages::GetStickers {
            emoticon: emoticon.to_string(),
            hash: 0,
        })
        .await?;
    Ok(match answer {
        enums::messages::Stickers::Stickers(s) => s.stickers,
        enums::messages::Stickers::NotModified => Vec::new(),
    })
}

/// `kSearchLimit` of `messages.searchStickers`.
const SEARCH_LIMIT: i32 = 50;

/// `messages.searchStickers`: a page of the server's stickers for a text, and where the
/// next one starts.
pub async fn search(
    client: &Client,
    query: &str,
    languages: Vec<String>,
    offset: i32,
) -> Result<(Vec<enums::Document>, Option<i32>)> {
    let answer = client
        .invoke(&functions::messages::SearchStickers {
            emojis: false,
            q: query.to_string(),
            emoticon: String::new(),
            lang_code: languages,
            offset,
            limit: SEARCH_LIMIT,
            hash: 0,
        })
        .await?;
    Ok(match answer {
        enums::messages::FoundStickers::FoundStickers(f) => (f.stickers, f.next_offset),
        enums::messages::FoundStickers::NotModified(f) => (Vec::new(), f.next_offset),
    })
}

/// `messages.searchStickerSets`.
pub async fn search_sets(client: &Client, query: &str) -> Result<Vec<FeaturedSet>> {
    let answer = client
        .invoke(&functions::messages::SearchStickerSets {
            exclude_featured: false,
            q: query.to_string(),
            hash: 0,
        })
        .await?;
    Ok(match answer {
        enums::messages::FoundStickerSets::FoundStickerSets(f) => {
            f.sets.iter().map(emoji_sets::covered).collect()
        }
        enums::messages::FoundStickerSets::NotModified => Vec::new(),
    })
}

/// A document to send or to put into a list: what the server needs to find it.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    pub id: i64,
    pub access_hash: i64,
    pub file_reference: Vec<u8>,
    /// A sticker and its set (a new file reference comes from there).
    pub sticker: bool,
    pub set: Option<(i64, i64)>,
}

impl Known {
    pub fn sticker(doc: &EmojiDocument) -> Self {
        Self {
            id: doc.id,
            access_hash: doc.access_hash,
            file_reference: doc.file_reference.clone(),
            sticker: true,
            set: doc.set,
        }
    }

    pub fn gif(doc: &DocRef) -> Self {
        Self {
            id: doc.id,
            access_hash: doc.access_hash,
            file_reference: doc.file_reference.clone(),
            sticker: false,
            set: None,
        }
    }

    fn input(&self) -> enums::InputDocument {
        types::InputDocument {
            id: self.id,
            access_hash: self.access_hash,
            file_reference: tdr_tl::Bytes::copy_from_slice(&self.file_reference),
        }
        .into()
    }
}

/// The document anew, with a file reference that works (`refreshFileReference`): from
/// its set, else from the list it can be in.
pub async fn refreshed(client: &Client, known: &Known) -> Result<Option<enums::Document>> {
    let found = |list: Vec<enums::Document>| {
        list.into_iter()
            .find(|d| matches!(d, enums::Document::Document(d) if d.id == known.id))
    };
    if let Some((id, access_hash)) = known.set {
        let set = emoji_sets::sticker_set(client, &SetRef::Id(id, access_hash)).await?;
        if let Some(doc) = full_set(&set).and_then(|s| found(s.documents)) {
            return Ok(Some(doc));
        }
    }
    if known.sticker {
        let recent = functions::messages::GetRecentStickers {
            attached: false,
            hash: 0,
        };
        let recent = recent_of(client.invoke(&recent).await?);
        if let Some(doc) = recent.and_then(found) {
            return Ok(Some(doc));
        }
        let favorites = functions::messages::GetFavedStickers { hash: 0 };
        return Ok(favorites_of(client.invoke(&favorites).await?).and_then(found));
    }
    let gifs = functions::messages::GetSavedGifs { hash: 0 };
    Ok(gifs_of(client.invoke(&gifs).await?).and_then(found))
}

/// Runs `call` with the document; once more with a new file reference when its own
/// is too old.
async fn with_reference<T, F>(
    client: &Client,
    known: &Known,
    call: impl Fn(Known) -> F,
) -> Result<T>
where
    F: std::future::Future<Output = Result<T>>,
{
    match call(known.clone()).await {
        Err(e) if is_file_reference_error(&e) => match refreshed(client, known).await? {
            Some(enums::Document::Document(d)) => {
                call(Known {
                    access_hash: d.access_hash,
                    file_reference: d.file_reference.to_vec(),
                    ..known.clone()
                })
                .await
            }
            _ => Err(e),
        },
        done => done,
    }
}

/// `messages.faveSticker`.
pub async fn fave(client: &Client, known: &Known, unfave: bool) -> Result<()> {
    with_reference(client, known, |k| async move {
        let request = functions::messages::FaveSticker {
            id: k.input(),
            unfave,
        };
        client.invoke(&request).await?;
        Ok(())
    })
    .await
}

/// `messages.saveRecentSticker` (removes it from the recent ones).
pub async fn forget_recent(client: &Client, known: &Known) -> Result<()> {
    with_reference(client, known, |k| async move {
        let request = functions::messages::SaveRecentSticker {
            attached: false,
            id: k.input(),
            unsave: true,
        };
        client.invoke(&request).await?;
        Ok(())
    })
    .await
}

/// `messages.saveGif`.
pub async fn save_gif(client: &Client, known: &Known, unsave: bool) -> Result<()> {
    with_reference(client, known, |k| async move {
        let request = functions::messages::SaveGif {
            id: k.input(),
            unsave,
        };
        client.invoke(&request).await?;
        Ok(())
    })
    .await
}

/// The bot GIFs are searched with.
#[derive(Clone, Debug)]
pub struct GifBot(enums::InputUser);

/// The server config's `gif_search_username`, resolved.
pub async fn gif_bot(client: &Client) -> Result<Option<GifBot>> {
    let enums::Config::Config(config) = client.invoke(&functions::help::GetConfig {}).await?;
    let Some(username) = config.gif_search_username.filter(|n| !n.is_empty()) else {
        return Ok(None);
    };
    let request = functions::contacts::ResolveUsername {
        username,
        referer: None,
    };
    let enums::contacts::ResolvedPeer::ResolvedPeer(answer) = match client.invoke(&request).await {
        Ok(answer) => answer,
        Err(ApiError::Rpc(e)) if e.code == 400 => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    Ok(answer.users.iter().find_map(|u| match u {
        enums::User::User(u) => Some(GifBot(
            types::InputUser {
                user_id: u.id,
                access_hash: u.access_hash?,
            }
            .into(),
        )),
        enums::User::Empty(_) => None,
    }))
}

/// A page of found GIFs: each with the id of its result.
#[derive(Clone, Debug, Default)]
pub struct FoundGifs {
    pub query_id: i64,
    pub next_offset: Option<String>,
    pub gifs: Vec<(String, enums::Document)>,
}

/// `messages.getInlineBotResults` of the GIFs' bot.
pub async fn search_gifs(
    client: &Client,
    bot: &GifBot,
    peer: enums::InputPeer,
    query: &str,
    offset: &str,
) -> Result<FoundGifs> {
    let enums::messages::BotResults::BotResults(answer) = client
        .invoke(&functions::messages::GetInlineBotResults {
            bot: bot.0.clone(),
            peer,
            geo_point: None,
            query: query.to_string(),
            offset: offset.to_string(),
        })
        .await?;
    Ok(FoundGifs {
        query_id: answer.query_id,
        next_offset: answer.next_offset.filter(|o| !o.is_empty()),
        gifs: answer
            .results
            .into_iter()
            .filter_map(|r| match r {
                enums::BotInlineResult::BotInlineMediaResult(r) => Some((r.id, r.document?)),
                enums::BotInlineResult::BotInlineResult(_) => None,
            })
            .collect(),
    })
}

/// What the app config says about the panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    /// `gif_search_emojies`: the GIFs' sections.
    pub gif_emoji: Vec<String>,
    /// `stickers_premium_by_emoji_num`: premium stickers shown for an emoji without
    /// Premium.
    pub premium_by_emoji: usize,
    /// `stickers_normal_by_emoji_per_premium_num`: usual ones before each of them.
    pub normal_per_premium: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            gif_emoji: ["👍", "😘", "😍", "😡", "🥳", "😂", "😮", "🙄", "😎", "👎"]
                .map(String::from)
                .to_vec(),
            premium_by_emoji: 0,
            normal_per_premium: 2,
        }
    }
}

/// `help.getAppConfig`'s part about stickers and GIFs.
pub async fn limits(client: &Client) -> Result<Limits> {
    let mut out = Limits::default();
    let config = client
        .invoke(&functions::help::GetAppConfig { hash: 0 })
        .await?;
    let enums::help::AppConfig::AppConfig(config) = config else {
        return Ok(out);
    };
    let enums::JSONValue::JsonObject(object) = &config.config else {
        return Ok(out);
    };
    for entry in &object.value {
        let enums::JSONObjectValue::JsonObjectValue(entry) = entry;
        match (entry.key.as_str(), &entry.value) {
            ("gif_search_emojies", enums::JSONValue::JsonArray(list)) => {
                let list: Vec<String> = (list.value.iter())
                    .filter_map(|v| match v {
                        enums::JSONValue::JsonString(s) => Some(s.value.clone()),
                        _ => None,
                    })
                    .collect();
                if !list.is_empty() {
                    out.gif_emoji = list;
                }
            }
            ("stickers_premium_by_emoji_num", enums::JSONValue::JsonNumber(n)) => {
                out.premium_by_emoji = n.value.max(0.) as usize;
            }
            ("stickers_normal_by_emoji_per_premium_num", enums::JSONValue::JsonNumber(n)) => {
                out.normal_per_premium = n.value.max(0.) as usize;
            }
            _ => {}
        }
    }
    Ok(out)
}

/// A message effect (`Data::Reaction` of `Type::Effects`).
#[derive(Clone, Debug)]
pub struct Effect {
    pub id: i64,
    pub emoticon: String,
    pub premium: bool,
    /// The small picture (`static_icon_id`), else the emoji.
    pub icon: Option<EmojiDocument>,
    /// The sticker it is chosen by.
    pub sticker: Option<EmojiDocument>,
    /// The animation around the message; without it the sticker has its own.
    pub animation: Option<EmojiDocument>,
}

/// `messages.getAvailableEffects`, with their documents as sent.
pub async fn effects(client: &Client) -> Result<(Vec<Effect>, Vec<enums::Document>)> {
    let answer = client
        .invoke(&functions::messages::GetAvailableEffects { hash: 0 })
        .await?;
    let enums::messages::AvailableEffects::AvailableEffects(answer) = answer else {
        return Ok((Vec::new(), Vec::new()));
    };
    let document = |id: i64| {
        answer
            .documents
            .iter()
            .filter(|d| matches!(d, enums::Document::Document(d) if d.id == id))
            .find_map(emoji_document)
    };
    let list = answer
        .effects
        .iter()
        .map(|e| {
            let enums::AvailableEffect::AvailableEffect(e) = e;
            Effect {
                id: e.id,
                emoticon: e.emoticon.clone(),
                premium: e.premium_required,
                icon: e.static_icon_id.and_then(document),
                sticker: document(e.effect_sticker_id),
                animation: e.effect_animation_id.and_then(document),
            }
        })
        .collect();
    Ok((list, answer.documents.clone()))
}

/// How a document is sent (`Api::SendOptions`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    pub silent: bool,
    pub effect: Option<i64>,
    pub spoiler: bool,
}

/// What is sent from the panel.
#[derive(Clone, Debug)]
pub enum Outgoing {
    /// A sticker or a saved GIF (`Api::SendExistingDocument`).
    Document {
        known: Known,
        caption: String,
        entities: Vec<OutEntity>,
    },
    /// A GIF the bot found (`ApiWrap::sendInlineResult`, without "via").
    Found { query_id: i64, id: String },
    /// A dice whose result the server throws (`Api::SendDice`); `typed`: it was the
    /// text of the field.
    Dice { emoji: String, typed: bool },
}

/// `emojies_send_dice`.
const DICE: [&str; 6] = ["🎲", "🎯", "🎰", "⚽", "🏀", "🎳"];

/// The dice a text is, when it is nothing else.
pub fn dice(text: &str) -> Option<&str> {
    let text = text.trim();
    DICE.contains(&text.trim_end_matches('\u{fe0f}'))
        .then_some(text)
}

impl Sync {
    /// Sends a sticker or a GIF of the panel.
    pub async fn send_from_panel(
        &mut self,
        peer: PeerKey,
        what: &Outgoing,
        reply_to: Option<OutReply>,
        options: &Options,
    ) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Err(Error::Unsupported("this chat"));
        };
        let send_as = self.send_as_input(peer)?;
        let random_id = i64::from_le_bytes(crate::tdr_crypto_random());
        let reply_to = reply_to.map(crate::input_reply);
        let client = self.client.clone();
        let updates = match what {
            Outgoing::Dice { emoji, typed } => {
                if *typed {
                    self.drafts.message_sent(peer);
                }
                let updates = client
                    .invoke(&functions::messages::SendMedia {
                        transcribed: false,
                        transcription_timestamps: None,
                        silent: options.silent,
                        background: false,
                        clear_draft: *typed,
                        noforwards: false,
                        update_stickersets_order: false,
                        invert_media: false,
                        allow_paid_floodskip: false,
                        peer: input,
                        reply_to,
                        media: types::InputMediaDice {
                            emoticon: emoji.clone(),
                        }
                        .into(),
                        message: String::new(),
                        random_id,
                        reply_markup: None,
                        entities: None,
                        schedule_date: None,
                        schedule_repeat_period: None,
                        send_as,
                        quick_reply_shortcut: None,
                        effect: None,
                        allow_paid_stars: None,
                        suggested_post: None,
                    })
                    .await?;
                if *typed {
                    self.store.write(|w| w.set_draft(peer, None))?;
                }
                updates
            }
            Outgoing::Found { query_id, id } => {
                client
                    .invoke(&functions::messages::SendInlineBotResult {
                        silent: options.silent,
                        background: false,
                        clear_draft: false,
                        hide_via: true,
                        peer: input,
                        reply_to,
                        random_id,
                        query_id: *query_id,
                        id: id.clone(),
                        schedule_date: None,
                        send_as,
                        quick_reply_shortcut: None,
                        allow_paid_stars: None,
                    })
                    .await?
            }
            Outgoing::Document {
                known,
                caption,
                entities,
            } => {
                let client = &client;
                with_reference(client, known, |k| {
                    let request = functions::messages::SendMedia {
                        transcribed: false,
                        transcription_timestamps: None,
                        silent: options.silent,
                        background: false,
                        clear_draft: false,
                        noforwards: false,
                        update_stickersets_order: k.set.is_some(),
                        invert_media: false,
                        allow_paid_floodskip: false,
                        peer: input.clone(),
                        reply_to: reply_to.clone(),
                        media: types::InputMediaDocument {
                            spoiler: options.spoiler,
                            id: k.input(),
                            video_cover: None,
                            video_timestamp: None,
                            ttl_seconds: None,
                            query: None,
                        }
                        .into(),
                        message: caption.clone(),
                        random_id,
                        reply_markup: None,
                        entities: (!entities.is_empty())
                            .then(|| entities.iter().map(crate::out_entity).collect()),
                        schedule_date: None,
                        schedule_repeat_period: None,
                        send_as: send_as.clone(),
                        quick_reply_shortcut: None,
                        effect: options.effect,
                        allow_paid_stars: None,
                        suggested_post: None,
                    };
                    async move { Ok(client.invoke(&request).await?) }
                })
                .await?
            }
        };
        self.feed(updates).await
    }
}

/// A sticker's document as a message shows it.
pub fn sticker(doc: &enums::Document) -> Option<DocRef> {
    doc_ref(doc, false, false, false).filter(|d| d.kind == crate::media::DocKind::Sticker)
}

/// A GIF's document for the panel: an animation or a GIF picture.
pub fn gif(doc: &enums::Document) -> Option<DocRef> {
    doc_ref(doc, false, false, false).filter(|d| d.kind == crate::media::DocKind::Gif)
}

#[cfg(test)]
mod dice_tests {
    #[test]
    fn only_a_lone_dice_is_thrown() {
        assert_eq!(super::dice(" 🎰\n"), Some("🎰"));
        assert_eq!(super::dice("⚽\u{fe0f}"), Some("⚽\u{fe0f}"));
        assert_eq!(super::dice("🎳"), Some("🎳"));
        assert_eq!(super::dice("🎲🎲"), None);
        assert_eq!(super::dice("🎉"), None);
        assert_eq!(super::dice(""), None);
    }
}
