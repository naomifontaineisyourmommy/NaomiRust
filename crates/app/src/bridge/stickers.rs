//! Stickers and GIFs of the panel in the bridge: the lists (`tdr_data::stickers`), from
//! the kept files at once and then from the server, searching, and what the demo has.

use std::sync::Arc;

use tdr_data::emoji_sets::{EmojiDocument, EmojiGroup, FeaturedSet, FullSet, SetInfo, SetRef};
use tdr_data::emoji_sets::{archive_set, emoji_document, install_set, uninstall_set};
use tdr_data::media::{DocKind, DocRef, MediaView};
use tdr_data::stickers::{self as data, Cache, Effect, GifBot, Known, Limits, Options, Outgoing};
use tdr_data::tdr_tl::enums::Document;

use super::*;

/// A set with its stickers.
#[derive(Debug, Clone)]
pub struct StickerSet {
    pub info: SetInfo,
    pub stickers: Vec<EmojiDocument>,
    /// An emoji's stickers (`StickersSet::emoji`).
    pub packs: Vec<(u16, Vec<i64>)>,
}

#[derive(Debug, Clone)]
pub enum Request {
    /// Everything of the stickers' tab: the kept lists, then the server's.
    Load,
    LoadGifs,
    LoadGroups,
    LoadFeatured,
    LoadEffects,
    Limits,
    /// Stickers of an emoji (`messages.getStickers`).
    ByEmoji(String),
    Search {
        query: String,
        offset: i32,
    },
    SearchSets(String),
    SearchGifs {
        peer: PeerKey,
        query: String,
        offset: String,
    },
    Fave {
        known: Known,
        unfave: bool,
    },
    ForgetRecent(Known),
    SaveGif {
        known: Known,
        unsave: bool,
    },
    ToggleSet {
        set: SetRef,
        install: bool,
    },
    ArchiveSet(SetRef),
    Send(Box<Sending>),
}

/// A sticker or a GIF to send.
#[derive(Debug, Clone)]
pub struct Sending {
    pub peer: PeerKey,
    pub what: Outgoing,
    pub reply_to: Option<tdr_data::OutReply>,
    pub options: Options,
    /// As the message shows it (the demo's answer).
    pub view: MediaView,
}

#[derive(Debug, Clone)]
pub enum Answer {
    Lists {
        favorites: Vec<EmojiDocument>,
        recent: Vec<EmojiDocument>,
        installed: Vec<SetInfo>,
    },
    /// The stickers of some installed sets.
    Sets(Vec<Arc<StickerSet>>),
    Featured(Vec<Arc<StickerSet>>),
    Groups(Vec<EmojiGroup>),
    Gifs(Vec<Arc<DocRef>>),
    Limits(Limits),
    Effects(Vec<Effect>),
    ByEmoji {
        emoji: String,
        stickers: Vec<EmojiDocument>,
    },
    Found {
        query: String,
        offset: i32,
        stickers: Vec<EmojiDocument>,
        next: Option<i32>,
    },
    FoundSets {
        query: String,
        sets: Vec<Arc<StickerSet>>,
    },
    FoundGifs {
        query: String,
        offset: String,
        query_id: i64,
        gifs: Vec<(String, Arc<DocRef>)>,
        next: Option<String>,
    },
    /// Changed on another device.
    Changed {
        gifs: bool,
    },
}

/// Documents given to the window, known for downloading and sending.
fn stickers_of(documents: &[Document]) -> Vec<EmojiDocument> {
    documents
        .iter()
        .filter_map(|d| {
            let doc = emoji_document(d).filter(|d| d.sticker)?;
            know_document(d);
            Some(doc)
        })
        .collect()
}

pub(super) fn sticker_set_of(full: &FullSet) -> StickerSet {
    StickerSet {
        info: full.info.clone(),
        stickers: stickers_of(&full.documents),
        packs: (full.packs.iter())
            .filter_map(|(emoji, ids)| Some((tdr_emoji::find(emoji)?.0, ids.clone())))
            .collect(),
    }
}

fn covered(set: &FeaturedSet) -> Arc<StickerSet> {
    Arc::new(StickerSet {
        info: set.info.clone(),
        stickers: stickers_of(&set.documents),
        packs: Vec::new(),
    })
}

fn gifs_of(documents: &[Document]) -> Vec<Arc<DocRef>> {
    documents
        .iter()
        .filter_map(data::gif)
        .map(Arc::new)
        .collect()
}

pub(super) struct State {
    cache: Cache,
    bot: Arc<tokio::sync::OnceCell<Option<GifBot>>>,
}

impl State {
    pub(super) fn new(paths: &Paths) -> Self {
        Self {
            cache: Cache::new(paths.files.with_file_name("stickers")),
            bot: Default::default(),
        }
    }

    /// The groups of the emoji's search: the kept ones, then the server's.
    pub(super) fn emoji_groups(&self, client: &Client, tx: &mpsc::UnboundedSender<Update>) {
        let (client, cache, tx) = (client.clone(), self.cache.clone(), tx.clone());
        tokio::spawn(async move {
            if let Some(kept) = cache.emoji_groups() {
                let _ = tx.send(Update::EmojiGroups(kept));
            }
            match data::emoji_groups(&client, &cache).await {
                Ok(groups) => {
                    let _ = tx.send(Update::EmojiGroups(groups));
                }
                Err(e) => debug!("emoji groups: {e}"),
            }
        });
    }

    /// Runs a request beside the data loop; `input` is the chat GIFs are searched in.
    pub(super) fn ask(
        &self,
        client: &Client,
        input: Option<tdr_data::tdr_tl::enums::InputPeer>,
        request: Request,
        tx: &mpsc::UnboundedSender<Update>,
    ) {
        let (client, cache, bot, tx) = (
            client.clone(),
            self.cache.clone(),
            self.bot.clone(),
            tx.clone(),
        );
        tokio::spawn(async move {
            if let Err(e) = run(&client, &cache, &bot, input, request, &tx).await {
                debug!("stickers: {e}");
            }
        });
    }
}

async fn run(
    client: &Client,
    cache: &Cache,
    bot: &tokio::sync::OnceCell<Option<GifBot>>,
    input: Option<tdr_data::tdr_tl::enums::InputPeer>,
    request: Request,
    tx: &mpsc::UnboundedSender<Update>,
) -> tdr_data::Result<()> {
    let send = |answer: Answer| {
        let _ = tx.send(Update::Stickers(answer));
    };
    match request {
        Request::Load => load(client, cache, tx).await?,
        Request::LoadGifs => {
            if let Some(kept) = cache.gifs() {
                send(Answer::Gifs(gifs_of(&kept)));
            }
            send(Answer::Gifs(gifs_of(
                &data::saved_gifs(client, cache).await?,
            )));
        }
        Request::LoadGroups => {
            if let Some(kept) = cache.groups() {
                send(Answer::Groups(kept));
            }
            send(Answer::Groups(data::groups(client, cache).await?));
        }
        Request::LoadFeatured => {
            let sets = data::featured(client).await?;
            send(Answer::Featured(sets.iter().map(covered).collect()));
        }
        Request::LoadEffects => {
            let (list, documents) = data::effects(client).await?;
            documents.iter().for_each(know_document);
            send(Answer::Effects(list));
        }
        Request::Limits => send(Answer::Limits(data::limits(client).await?)),
        Request::ByEmoji(emoji) => {
            let stickers = stickers_of(&data::by_emoji(client, &emoji).await?);
            send(Answer::ByEmoji { emoji, stickers });
        }
        Request::Search { query, offset } => {
            let languages = crate::emoji_suggest::languages();
            let found = data::search(client, &query, languages, offset).await;
            let (stickers, next) = found.unwrap_or_else(|e| {
                debug!("search stickers: {e}");
                Default::default()
            });
            send(Answer::Found {
                query,
                offset,
                stickers: stickers_of(&stickers),
                next: next.filter(|n| *n > offset),
            });
        }
        Request::SearchSets(query) => {
            let sets = data::search_sets(client, &query).await.unwrap_or_else(|e| {
                debug!("search sticker sets: {e}");
                Vec::new()
            });
            let sets = sets.iter().map(covered).collect();
            send(Answer::FoundSets { query, sets });
        }
        Request::SearchGifs { query, offset, .. } => {
            let found = async {
                let bot = bot.get_or_try_init(|| data::gif_bot(client)).await?;
                match (bot, input) {
                    (Some(bot), Some(input)) => {
                        data::search_gifs(client, bot, input, &query, &offset).await
                    }
                    _ => Ok(Default::default()),
                }
            };
            let found = found.await.unwrap_or_else(|e| {
                debug!("search gifs: {e}");
                Default::default()
            });
            send(Answer::FoundGifs {
                gifs: (found.gifs.iter())
                    .filter_map(|(id, d)| Some((id.clone(), Arc::new(data::gif(d)?))))
                    .collect(),
                next: found.next_offset.filter(|n| *n != offset),
                query_id: found.query_id,
                query,
                offset,
            });
        }
        Request::Fave { known, unfave } => {
            if let Err(e) = data::fave(client, &known, unfave).await {
                debug!("favorite sticker: {e}");
                load_lists(client, cache, tx).await?;
            }
        }
        Request::ForgetRecent(known) => {
            if let Err(e) = data::forget_recent(client, &known).await {
                debug!("recent sticker: {e}");
                load_lists(client, cache, tx).await?;
            }
        }
        Request::SaveGif { known, unsave } => {
            if let Err(e) = data::save_gif(client, &known, unsave).await {
                debug!("save gif: {e}");
                let gifs = data::saved_gifs(client, cache).await?;
                send(Answer::Gifs(gifs_of(&gifs)));
            }
        }
        Request::ToggleSet { set, install } => {
            let done = if install {
                install_set(client, &set).await
            } else {
                uninstall_set(client, &set).await
            };
            if let Err(e) = done {
                debug!("sticker set: {e}");
            }
            load(client, cache, tx).await?;
        }
        Request::ArchiveSet(set) => {
            if let Err(e) = archive_set(client, &set).await {
                debug!("archive a sticker set: {e}");
            }
            load(client, cache, tx).await?;
        }
        // The data loop's.
        Request::Send(_) => {}
    }
    Ok(())
}

async fn load_lists(
    client: &Client,
    cache: &Cache,
    tx: &mpsc::UnboundedSender<Update>,
) -> tdr_data::Result<Vec<SetInfo>> {
    let (favorites, recent, installed) = tokio::join!(
        data::favorites(client, cache),
        data::recent(client, cache),
        data::installed(client, cache),
    );
    let installed: Vec<SetInfo> = installed?.into_iter().filter(|s| !s.archived).collect();
    let _ = tx.send(Update::Stickers(Answer::Lists {
        favorites: stickers_of(&favorites?),
        recent: stickers_of(&recent?),
        installed: installed.clone(),
    }));
    Ok(installed)
}

/// Sets asked for at a time.
const SETS_AT_ONCE: usize = 6;

/// The kept lists with their sets, then the server's; only the sets that changed are
/// asked for.
async fn load(
    client: &Client,
    cache: &Cache,
    tx: &mpsc::UnboundedSender<Update>,
) -> tdr_data::Result<()> {
    let kept_sets = |installed: &[SetInfo]| -> Vec<Arc<StickerSet>> {
        (installed.iter())
            .filter_map(|info| cache.set(info))
            .map(|full| Arc::new(sticker_set_of(&full)))
            .collect()
    };
    let mut have = HashMap::new();
    if let Some(installed) = cache.installed() {
        let installed: Vec<SetInfo> = installed.into_iter().filter(|s| !s.archived).collect();
        let _ = tx.send(Update::Stickers(Answer::Lists {
            favorites: stickers_of(&cache.favorites().unwrap_or_default()),
            recent: stickers_of(&cache.recent().unwrap_or_default()),
            installed: installed.clone(),
        }));
        let sets = kept_sets(&installed);
        have = sets.iter().map(|s| (s.info.id, s.info.hash)).collect();
        let _ = tx.send(Update::Stickers(Answer::Sets(sets)));
    }
    let installed = load_lists(client, cache, tx).await?;
    cache.forget_others(&installed);
    let limit = Arc::new(tokio::sync::Semaphore::new(SETS_AT_ONCE));
    let mut tasks = Vec::new();
    for info in installed {
        if have.get(&info.id) == Some(&info.hash) {
            continue;
        }
        let (client, cache, tx, limit) = (client.clone(), cache.clone(), tx.clone(), limit.clone());
        tasks.push(tokio::spawn(async move {
            let _permit = limit.acquire().await;
            match data::load_set(&client, &cache, &info).await {
                Ok(Some(full)) => {
                    let set = Arc::new(sticker_set_of(&full));
                    let _ = tx.send(Update::Stickers(Answer::Sets(vec![set])));
                }
                Ok(None) => {}
                Err(e) => debug!("sticker set: {e}"),
            }
        }));
    }
    for task in tasks {
        let _ = task.await;
    }
    Ok(())
}

/// A known sticker, as the panel has it.
pub fn known_sticker(id: i64) -> Option<EmojiDocument> {
    if DEMO_STICKERS.contains(&id) {
        return match demo_custom_emoji(id)? {
            Update::CustomEmoji { doc, .. } => Some(doc),
            _ => None,
        };
    }
    emoji_document(KNOWN_DOCS.lock().unwrap().get(&id)?).filter(|d| d.sticker)
}

/// A known sticker as its message shows it, in its own size.
pub fn known_view(id: i64) -> Option<MediaView> {
    let doc = data::sticker(KNOWN_DOCS.lock().unwrap().get(&id)?)?;
    Some(MediaView::Document {
        doc,
        spoiler: false,
    })
}

/// A sticker as a message shows it.
pub fn sticker_view(doc: &EmojiDocument) -> MediaView {
    use tdr_data::emoji_sets::EmojiFormat as F;
    use tdr_data::media::StickerFormat as S;
    MediaView::Document {
        doc: DocRef {
            id: doc.id,
            access_hash: doc.access_hash,
            file_reference: doc.file_reference.clone(),
            dc_id: doc.dc_id,
            size: doc.size,
            kind: DocKind::Sticker,
            w: 512,
            h: 512,
            sticker: Some(match doc.format {
                F::Tgs => S::Tgs,
                F::Webm => S::Webm,
                F::Webp => S::Webp,
            }),
            alt: doc.alt.clone(),
            ..demo_document()
        },
        spoiler: false,
    }
}

/// The demo's stickers: the demo animations under other ids.
pub(super) const DEMO_STICKERS: std::ops::Range<i64> = 30_000..30_060;

fn demo_sets() -> Vec<Arc<StickerSet>> {
    let sets = [
        ("Animals @tdesktop", 30_000..30_012, false, 41),
        ("My drawings", 30_012..30_019, true, 42),
        ("Holidays", 30_019..30_043, false, 43),
        ("Trending set", 30_043..30_050, false, 44),
    ];
    sets.into_iter()
        .map(|(title, ids, creator, id)| {
            let stickers: Vec<EmojiDocument> = ids
                .filter_map(|k| match demo_custom_emoji(k) {
                    Some(Update::CustomEmoji { doc, .. }) => Some(EmojiDocument {
                        set: Some((id, 0)),
                        ..doc
                    }),
                    _ => None,
                })
                .collect();
            let packs = (stickers.iter())
                .filter_map(|d| Some((tdr_emoji::find(&d.alt)?.0, vec![d.id])))
                .collect();
            Arc::new(StickerSet {
                info: SetInfo {
                    id,
                    access_hash: 0,
                    title: title.into(),
                    short_name: title.replace([' ', '@'], ""),
                    count: stickers.len() as i32,
                    hash: 0,
                    emojis: false,
                    archived: false,
                    official: false,
                    installed: id != 44,
                    text_color: false,
                    creator,
                    thumb_document_id: None,
                },
                stickers,
                packs,
            })
        })
        .collect()
}

fn demo_gifs(from: i64) -> Vec<Arc<DocRef>> {
    [
        (480, 270),
        (320, 320),
        (270, 480),
        (480, 360),
        (600, 250),
        (320, 240),
        (400, 300),
        (480, 480),
        (360, 480),
        (480, 200),
    ]
    .into_iter()
    .enumerate()
    .map(|(k, (w, h))| {
        Arc::new(DocRef {
            id: from + k as i64,
            kind: DocKind::Gif,
            mime: "video/mp4".into(),
            size: 300_000,
            duration: 3.,
            w,
            h,
            thumbs: vec![tdr_data::media::SizeRef {
                kind: "m".into(),
                w: 320,
                h: 320 * h / w,
                size: 9000,
            }],
            ..demo_document()
        })
    })
    .collect()
}

pub(super) fn demo_set(set: &SetRef) -> Option<EmojiSet> {
    demo_sets()
        .into_iter()
        .find(|s| match set {
            SetRef::Id(id, _) => s.info.id == *id,
            SetRef::ShortName(name) => s.info.short_name.eq_ignore_ascii_case(name),
        })
        .map(|s| EmojiSet {
            info: s.info.clone(),
            emoji: s.stickers.clone(),
        })
}

/// What the demo answers.
pub(super) fn demo(request: Request) -> Vec<Answer> {
    let sets = demo_sets();
    let all = || sets.iter().flat_map(|s| s.stickers.clone());
    match request {
        Request::Load | Request::ToggleSet { .. } | Request::ArchiveSet(_) => {
            let installed = &sets[..3];
            vec![
                Answer::Lists {
                    favorites: all().step_by(9).take(4).collect(),
                    recent: all().skip(2).step_by(5).take(8).collect(),
                    installed: installed.iter().map(|s| s.info.clone()).collect(),
                },
                Answer::Sets(installed.to_vec()),
            ]
        }
        Request::LoadGifs => vec![Answer::Gifs(demo_gifs(31_000))],
        Request::LoadGroups => {
            let group = |k: usize, emoji: &[&str], premium: bool| EmojiGroup {
                title: String::new(),
                icon: DEMO_CUSTOM_EMOJI[k % DEMO_CUSTOM_EMOJI.len()].0,
                emoticons: emoji.iter().map(|e| (*e).to_string()).collect(),
                premium,
            };
            vec![Answer::Groups(vec![
                group(0, &["👋"], false),
                group(1, &["🎂"], false),
                group(2, &["👍"], false),
                group(3, &["😂"], false),
                group(0, &["❤"], false),
                group(1, &["😡"], false),
                group(2, &[], true),
            ])]
        }
        Request::LoadFeatured => vec![Answer::Featured(sets[3..].to_vec())],
        Request::LoadEffects => vec![Answer::Effects(
            ["👍", "👎", "❤", "🔥", "🎉", "💩", "🥰", "🐳", "🤩"]
                .into_iter()
                .enumerate()
                .map(|(k, emoji)| Effect {
                    id: k as i64 + 1,
                    emoticon: emoji.into(),
                    premium: k == 5,
                    icon: None,
                    sticker: all().nth(k),
                    animation: (k < 7).then(|| all().nth(k + 1)).flatten(),
                })
                .collect(),
        )],
        Request::Limits => vec![Answer::Limits(Limits::default())],
        Request::ByEmoji(emoji) => vec![Answer::ByEmoji {
            emoji,
            stickers: Vec::new(),
        }],
        Request::Search { query, offset } => vec![Answer::Found {
            query,
            offset,
            stickers: Vec::new(),
            next: None,
        }],
        Request::SearchSets(query) => {
            let has = |s: &&Arc<StickerSet>| {
                let title = s.info.title.to_lowercase();
                title.contains(&query.to_lowercase())
            };
            let sets = sets[3..].iter().filter(has).cloned().collect();
            vec![Answer::FoundSets { query, sets }]
        }
        Request::SearchGifs { query, offset, .. } => {
            let from = 31_100 + 100 * offset.len() as i64;
            let gifs = demo_gifs(from)
                .into_iter()
                .filter(|_| query != "nothing")
                .map(|d| (d.id.to_string(), d))
                .collect();
            vec![Answer::FoundGifs {
                query,
                next: (offset.len() < 3).then(|| format!("{offset}x")),
                offset,
                query_id: 1,
                gifs,
            }]
        }
        Request::Fave { .. }
        | Request::ForgetRecent(_)
        | Request::SaveGif { .. }
        | Request::Send(_) => Vec::new(),
    }
}
