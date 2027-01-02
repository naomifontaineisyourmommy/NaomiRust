//! Chats, folders, messages and the cache.

use super::*;

/// Pages through the server's main chat list like `Sync` does and reports the
/// paging (no names, no session or cache writes): where a chat whose user name
/// contains `needle` comes, and where the paging stops.
pub(super) async fn probe_dialogs(needle: &str) -> Result<()> {
    let client = logged_in()?;
    let needle = needle.to_lowercase();
    let (mut offset_date, mut offset_id, mut offset_peer) = (0, 0, enums::InputPeer::Empty);
    let mut total = 0;
    for page in 0..50 {
        let r = client
            .invoke(&functions::messages::GetDialogs {
                exclude_pinned: false,
                folder_id: None,
                offset_date,
                offset_id,
                offset_peer: offset_peer.clone(),
                limit: 100,
                hash: 0,
            })
            .await?;
        let (dialogs, messages, users, chats, slice, count) = match r {
            enums::messages::Dialogs::Dialogs(d) => {
                (d.dialogs, d.messages, d.users, d.chats, false, 0)
            }
            enums::messages::Dialogs::Slice(d) => {
                (d.dialogs, d.messages, d.users, d.chats, true, d.count)
            }
            enums::messages::Dialogs::NotModified(_) => {
                println!("page {page}: not modified");
                break;
            }
        };
        let user = |id: i64| {
            users.iter().find_map(|u| match u {
                enums::User::User(u) if u.id == id => Some(u),
                _ => None,
            })
        };
        let mut last = None;
        let mut kinds = [0; 3];
        for (i, d) in dialogs.iter().enumerate() {
            let d = match d {
                enums::Dialog::Dialog(d) => d,
                enums::Dialog::Folder(_) => {
                    kinds[1] += 1;
                    continue;
                }
                enums::Dialog::Community(_) => {
                    kinds[2] += 1;
                    continue;
                }
            };
            kinds[0] += 1;
            let date = messages.iter().find_map(|m| {
                let (id, date, peer) = match m {
                    enums::Message::Message(m) => (m.id, m.date, &m.peer_id),
                    enums::Message::Service(m) => (m.id, m.date, &m.peer_id),
                    enums::Message::Empty(_) => return None,
                };
                (id == d.top_message && peer == &d.peer).then_some(date)
            });
            if let enums::Peer::User(p) = &d.peer
                && let Some(u) = user(p.user_id)
            {
                let name = format!(
                    "{} {}",
                    u.first_name.clone().unwrap_or_default(),
                    u.last_name.clone().unwrap_or_default()
                )
                .to_lowercase();
                if name.contains(&needle) {
                    println!(
                        "  match: page {page}, index {i}, date {date:?}, pinned {}",
                        d.pinned
                    );
                }
            }
            last = Some((d.peer.clone(), d.top_message, date));
        }
        total += kinds[0];
        let Some((peer, top, date)) = last else {
            println!("page {page}: no chats");
            break;
        };
        let input = match &peer {
            enums::Peer::User(p) => user(p.user_id).and_then(|u| u.access_hash).map(|h| {
                enums::InputPeer::User(types::InputPeerUser {
                    user_id: p.user_id,
                    access_hash: h,
                })
            }),
            enums::Peer::Chat(p) => Some(enums::InputPeer::Chat(types::InputPeerChat {
                chat_id: p.chat_id,
            })),
            enums::Peer::Channel(p) => chats.iter().find_map(|c| match c {
                enums::Chat::Channel(c) if c.id == p.channel_id => c.access_hash.map(|h| {
                    enums::InputPeer::Channel(types::InputPeerChannel {
                        channel_id: p.channel_id,
                        access_hash: h,
                    })
                }),
                _ => None,
            }),
        };
        println!(
            "page {page}: dialogs {} folders {} communities {} slice {slice} count {count}, last date {date:?}, last has input {}",
            kinds[0],
            kinds[1],
            kinds[2],
            input.is_some()
        );
        let (Some(input), Some(date)) = (input, date) else {
            break;
        };
        if dialogs.len() < 100 || !slice {
            break;
        }
        (offset_date, offset_id, offset_peer) = (date, top, input);
    }
    println!("total chats {total}");
    Ok(())
}

/// What `messages.getHistory` of Saved Messages answers below `offset` (no texts,
/// no writes): the answer type, its count and the ids.
pub(super) async fn probe_saved(offset: i32) -> Result<()> {
    let client = logged_in()?;
    for (offset_id, add_offset, limit) in [
        (offset, 0, 100),
        (offset + 1, 0, 5),
        (offset - 1, 0, 20),
        (offset - 100, 0, 20),
        (10000, 0, 20),
        (1000, 0, 20),
        (offset, -10, 20),
    ] {
        let r = client
            .invoke(&functions::messages::GetHistory {
                peer: enums::InputPeer::InputPeerSelf,
                offset_id,
                offset_date: 0,
                add_offset,
                limit,
                max_id: 0,
                min_id: 0,
                hash: 0,
            })
            .await?;
        let (kind, messages, count) = match r {
            enums::messages::Messages::Messages(m) => ("messages", m.messages, None),
            enums::messages::Messages::Slice(m) => ("slice", m.messages, Some(m.count)),
            enums::messages::Messages::ChannelMessages(m) => ("channel", m.messages, Some(m.count)),
            enums::messages::Messages::NotModified(_) => ("not modified", vec![], None),
        };
        let ids: Vec<(i32, &str)> = messages
            .iter()
            .map(|m| match m {
                enums::Message::Message(m) => (m.id, "msg"),
                enums::Message::Service(m) => (m.id, "service"),
                enums::Message::Empty(m) => (m.id, "empty"),
            })
            .collect();
        println!(
            "offset {offset_id} limit {limit}: {kind}, count {count:?}, {} messages, first {:?} last {:?}",
            ids.len(),
            ids.first(),
            ids.last()
        );
    }
    Ok(())
}

/// `payments.getBankCardData` for a card number (use a public test number): the
/// answer or the error.
pub(super) async fn probe_bank_card(number: &str) -> Result<()> {
    let client = logged_in()?;
    for n in [number.to_string(), number.replace(' ', "")] {
        let r = client
            .invoke(&functions::payments::GetBankCardData { number: n.clone() })
            .await;
        match r {
            Ok(enums::payments::BankCardData::BankCardData(d)) => {
                println!("{n:?}: title {:?}, {} links", d.title, d.open_urls.len())
            }
            Err(e) => println!("{n:?}: error {e}"),
        }
    }
    Ok(())
}

/// Times the stages of custom emoji loading on the first installed sets (counts
/// and timings only): documents, downloads at a few concurrencies, decoding and
/// rendering every frame at the panel's size, and whether the frames cover the
/// animation's whole length.
/// Loads what the panel's "Stickers" and "GIFs" tabs show and a set by its name, and
/// searches both: counts and times only. Changes and sends nothing.
/// Which kinds of messages the account's chats have, and which of them the app doesn't
/// draw: the last messages of every chat, then older ones while there is time. Only
/// asks for histories (nothing is marked as read), prints names of types and counts.
pub(super) async fn probe_message_types(seconds: u64) -> Result<()> {
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};
    use tdr_data::tdr_tl::{enums, functions};
    let client = logged_in()?;
    let sync = Sync::new(client.clone(), open_cache()?)?;
    let mut peers: Vec<_> = Vec::new();
    for folder in [0, 1] {
        let list = sync.store().dialogs(folder, 5000)?;
        peers.extend(list.iter().map(|d| (d.dialog.peer, 0)));
    }
    println!("chats: {}", peers.len());
    let till = Instant::now() + Duration::from_secs(seconds);
    let name = |debug: String| -> String {
        debug
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect()
    };
    // Type -> messages, of them not drawn.
    let mut found: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let (mut messages, mut pages, mut errors) = (0, 0, 0);
    while !peers.is_empty() && Instant::now() < till {
        let mut next = Vec::new();
        for chunk in peers.chunks(3) {
            if Instant::now() >= till {
                break;
            }
            let asks = chunk.iter().filter_map(|&(peer, offset_id)| {
                let input = sync.input_peer(peer)?;
                let client = client.clone();
                Some(tokio::spawn(async move {
                    let ask = functions::messages::GetHistory {
                        peer: input,
                        offset_id,
                        offset_date: 0,
                        add_offset: 0,
                        limit: 100,
                        max_id: 0,
                        min_id: 0,
                        hash: 0,
                    };
                    (peer, client.invoke(&ask).await)
                }))
            });
            for asked in asks.collect::<Vec<_>>() {
                let (peer, answer) = asked.await?;
                use enums::messages::Messages as M;
                let list = match answer {
                    Ok(M::Messages(m)) => m.messages,
                    Ok(M::Slice(m)) => m.messages,
                    Ok(M::ChannelMessages(m)) => m.messages,
                    Ok(M::NotModified(_)) => Vec::new(),
                    Err(_) => {
                        errors += 1;
                        continue;
                    }
                };
                pages += 1;
                messages += list.len();
                let mut last = None;
                for message in &list {
                    let mut count = |kind: String, drawn: bool| {
                        let entry = found.entry(kind).or_default();
                        entry.0 += 1;
                        entry.1 += usize::from(!drawn);
                    };
                    match message {
                        enums::Message::Message(m) => {
                            last = Some(m.id);
                            if let Some(media) = &m.media {
                                use tdr_data::media::MediaView as V;
                                let view = tdr_data::media::media_view(media);
                                let drawn = !matches!(view, None | Some(V::Unsupported));
                                count(format!("media {}", name(format!("{media:?}"))), drawn);
                            }
                            for e in m.entities.iter().flatten() {
                                count(format!("entity {}", name(format!("{e:?}"))), true);
                            }
                            if m.rich_message.is_some() {
                                count("rich message".into(), true);
                            }
                            if m.suggested_post.is_some() {
                                count("suggested post".into(), false);
                            }
                            if m.ttl_period.is_some() {
                                count("self-destruct timer".into(), true);
                            }
                            if let Some(markup) = &m.reply_markup {
                                count(format!("markup {}", name(format!("{markup:?}"))), true);
                            }
                        }
                        enums::Message::Service(m) => {
                            last = Some(m.id);
                            let drawn = tdr_data::describe::draws_action(&m.action);
                            count(format!("action {}", name(format!("{:?}", m.action))), drawn);
                        }
                        enums::Message::Empty(m) => last = Some(m.id),
                    }
                }
                if let Some(last) = last.filter(|id| *id > 1 && list.len() > 90) {
                    next.push((peer, last));
                }
            }
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        peers = next;
    }
    println!("messages: {messages} in {pages} pages, {errors} errors");
    for (kind, (all, missing)) in found {
        let mark = if missing > 0 { "  NOT DRAWN" } else { "" };
        println!("{kind}: {all}{mark}");
    }
    Ok(())
}

/// Cached messages of the first 200 chats by the layer of their blobs, and
/// how many of them this layer reads (`tdr_tl::from_stored`) and finds media
/// in (counts only).
pub(super) fn probe_cache_layers() -> Result<()> {
    let store = open_cache()?;
    let mut layers = std::collections::BTreeMap::<i32, (usize, usize, usize)>::new();
    let mut no_blob = 0;
    for d in store.dialogs(0, 200)? {
        for m in store.history(d.dialog.peer, 1000)?.messages {
            let Some((layer, bytes)) = &m.raw else {
                no_blob += 1;
                continue;
            };
            let e = layers.entry(*layer).or_default();
            e.0 += 1;
            if tdr_tl::from_stored::<tdr_tl::enums::Message>(*layer, bytes).is_some() {
                e.1 += 1;
            }
            if tdr_data::describe::message_info(&m).media.is_some() {
                e.2 += 1;
            }
        }
    }
    println!("this layer: {}", tdr_tl::LAYER);
    for (layer, (all, read, media)) in layers {
        println!("layer {layer}: {all} messages, {read} read, {media} with media");
    }
    println!("{no_blob} without a blob");
    Ok(())
}

/// A channel's cached posts by id: album, comments and forward fields only
/// (never their text).
pub(super) fn probe_post(channel: i64, from: i32, to: i32) -> Result<()> {
    let store = Storage::open_reader(cache_path())?;
    let peer = PeerKey::channel(channel);
    for id in from..=to {
        let Some(row) = store.message(peer, id)? else {
            continue;
        };
        let Some((layer, bytes)) = &row.raw else {
            println!("{id}: no blob");
            continue;
        };
        let Some(enums::Message::Message(m)) = tdr_tl::from_stored::<enums::Message>(*layer, bytes)
        else {
            println!("{id}: not a message (layer {layer})");
            continue;
        };
        let kind = |d: String| d.split(['(', ' ', '{']).next().unwrap_or("").to_string();
        let replies = m.replies.map(|enums::MessageReplies::MessageReplies(r)| {
            format!(
                "comments={} n={} channel={:?}",
                r.comments, r.replies, r.channel_id
            )
        });
        println!(
            "{id}: layer={layer} grouped={:?} media={:?} fwd={} post={} replies={:?}",
            m.grouped_id,
            m.media.map(|x| kind(format!("{x:?}"))),
            m.fwd_from.is_some(),
            m.post,
            replies
        );
    }
    Ok(())
}

/// `tdr probe posts-left <query>`: the state of the global posts search. It
/// asks only for the counters, no search is used.
pub(super) async fn probe_posts_left(query: &str) -> Result<()> {
    let client = logged_in()?;
    let state = tdr_data::search::posts_flood(&client, query).await?;
    println!("{state:?}");
    Ok(())
}

/// `tdr probe members`: how many members "Show messages from" gets in the
/// largest cached supergroups, and whether each hides them. Counts only.
pub(super) async fn probe_members() -> Result<()> {
    use tdr_data::tdr_tl::{enums, functions, types};
    let client = logged_in()?;
    let sync = Sync::new(client.clone(), open_cache()?)?;
    let dialogs = sync.store().dialogs(0, 100_000)?;
    let mut groups: Vec<_> = (dialogs.iter())
        .filter_map(|d| d.peer.as_ref().filter(|p| p.is_megagroup))
        .collect();
    groups.sort_by_key(|p| std::cmp::Reverse(p.members));
    // The largest ones.
    for input in groups
        .iter()
        .take(12)
        .filter_map(|p| sync.input_peer(p.key))
    {
        let enums::InputPeer::Channel(c) = &input else {
            continue;
        };
        let channel = types::InputChannel {
            channel_id: c.channel_id,
            access_hash: c.access_hash,
        };
        let full = client
            .invoke(&functions::channels::GetFullChannel {
                channel: channel.into(),
            })
            .await?;
        let enums::messages::ChatFull::ChatFull(full) = full;
        let (count, hidden, visible) = match &full.full_chat {
            enums::ChatFull::ChannelFull(c) => (
                c.participants_count,
                c.participants_hidden,
                c.can_view_participants,
            ),
            _ => continue,
        };
        let got = tdr_data::search::members(&client, &input, "").await;
        println!(
            "members={count:?} hidden={hidden} can_view={visible} got={:?}",
            got.map(|l| l.len())
        );
    }
    Ok(())
}

/// Polls of the chats that have them: the counter, the search's count and how many
/// there are.
/// The English phrases the server has instead of the ones in tdesktop's
/// `lang.strings`: the original shows the server's.
pub(super) async fn probe_strings(path: &str) -> Result<()> {
    use tdr_tl::{enums, functions};
    let mut own = std::collections::HashMap::new();
    for line in std::fs::read_to_string(path)?.lines() {
        if let Some((key, value)) = line.split_once("\" = \"") {
            own.insert(
                key.trim_start_matches('"').to_string(),
                value.trim_end_matches("\";").replace("\\n", "\n"),
            );
        }
    }
    let client = logged_in()?;
    let enums::LangPackDifference::LangPackDifference(pack) = client
        .invoke(&functions::langpack::GetLangPack {
            lang_pack: "tdesktop".into(),
            lang_code: "en".into(),
        })
        .await?;
    let mut differ = 0;
    let mut check = |key: String, value: String| {
        if let Some(own) = own.get(&key).filter(|own| **own != value) {
            differ += 1;
            println!("{key}\n  - {own:?}\n  + {value:?}");
        }
    };
    for string in pack.strings {
        match string {
            enums::LangPackString::LangPackString(s) => check(s.key, s.value),
            enums::LangPackString::Pluralized(s) => {
                if let Some(one) = s.one_value {
                    check(format!("{}#one", s.key), one);
                }
                check(format!("{}#other", s.key), s.other_value);
            }
            enums::LangPackString::Deleted(_) => {}
        }
    }
    println!("version {}, {differ} differ", pack.version);
    Ok(())
}

pub(super) async fn probe_polls() -> Result<()> {
    use tdr_data::media::{self, MediaView};
    use tdr_data::search::{MediaFilter, PageAt};
    use tdr_data::{polls, profile};
    let client = logged_in()?;
    let sync = Sync::new(client.clone(), open_cache()?)?;
    let (mut with, mut results, mut voters) = (0, 0, 0);
    for dialog in sync.store().dialogs(0, 40)? {
        let Some(input) = sync.input_peer(dialog.dialog.peer) else {
            continue;
        };
        let counts = profile::counts(&client, input.clone(), None).await?;
        if counts.polls == 0 {
            continue;
        }
        let mut found = 0;
        let mut told = None;
        let mut at = 0;
        for _ in 0..4 {
            let page = profile::media(
                &client,
                input.clone(),
                None,
                MediaFilter::Poll,
                "",
                PageAt::Older(at),
            )
            .await?;
            found += page.rows.len();
            told.get_or_insert(page.total);
            for row in &page.rows {
                let Some(MediaView::Poll(poll)) = media::of_message(&row.raw) else {
                    continue;
                };
                // Only read: how it goes, who voted where that is public.
                if results < 3 && !poll.closed {
                    let got = polls::results(&client, input.clone(), row.id, poll.hash).await;
                    println!(
                        "  results: {}",
                        got.map_or_else(|e| e.to_string(), |_| "read".into())
                    );
                    results += 1;
                }
                let voted = poll.public && (poll.voted || poll.closed);
                if let Some(a) = (poll.answers.iter()).find(|a| voted && a.voters > 0)
                    && voters < 3
                {
                    let got =
                        polls::voters(&client, input.clone(), row.id, &a.option, None).await?;
                    println!(
                        "  voters: {} of {}, told {}",
                        got.list.len(),
                        got.total,
                        a.voters
                    );
                    voters += 1;
                }
            }
            match page.next {
                Some(next) => at = next.id,
                None => break,
            }
        }
        println!(
            "counter {}, search says {}, loaded {found}",
            counts.polls,
            told.unwrap_or(0)
        );
        with += 1;
        if with >= 6 {
            break;
        }
    }
    Ok(())
}

/// The chats of Saved Messages, their first pages: counts and times only.
pub(super) async fn probe_saved_chats() -> Result<()> {
    use tdr_data::saved;
    let client = logged_in()?;
    let mut sync = Sync::new(client.clone(), open_cache()?)?;
    let started = std::time::Instant::now();
    let found = saved::sublists(&client).await?;
    println!(
        "{} chats, {} peers, {} ms",
        found.list.len(),
        found.peers.len(),
        started.elapsed().as_millis()
    );
    let missing = |p| !found.peers.iter().any(|r| r.key == p);
    let lost = found.list.iter().filter(|(p, _)| missing(*p)).count();
    println!("without their peer: {lost}");
    sync.store_peers(&found.peers)?;
    for (peer, _) in found.list.iter().take(5) {
        let started = std::time::Instant::now();
        let (rows, count) = sync.saved_page(*peer, 0, 0, 50).await?;
        let forwards: Vec<_> = (rows.iter())
            .filter_map(|m| tdr_data::describe::message_info(m).forward)
            .collect();
        println!(
            "{}{} of {count}: {} forwards, {} with an original, {} ms",
            if peer.id == saved::HIDDEN_AUTHOR_ID {
                "hidden: "
            } else {
                ""
            },
            rows.len(),
            forwards.len(),
            forwards.iter().filter(|f| f.original.is_some()).count(),
            started.elapsed().as_millis()
        );
    }
    Ok(())
}

pub(super) async fn probe_folders() -> Result<()> {
    use tdr_data::describe::PeerKind as K;
    use tdr_data::filters::{ChatTraits, FilterEntry};
    let client = logged_in()?;
    let mut sync = Sync::new(client.clone(), open_cache()?)?;
    let list = sync.dialog_filters().await?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64;
    let store = sync.store();
    let mut chats: Vec<ChatTraits> = Vec::new();
    for folder in [0, 1] {
        for d in store.dialogs(folder, 100_000)? {
            let info = d
                .peer
                .as_ref()
                .map(tdr_data::describe::peer_info)
                .unwrap_or_default();
            let kind = match d.dialog.peer.kind {
                tdr_data::tdr_storage::PeerKind::Chat => K::Group,
                _ => info.kind,
            };
            chats.push(ChatTraits {
                peer: d.dialog.peer,
                kind,
                contact: info.contact,
                muted: d.dialog.mute_until.is_some_and(|m| i64::from(m) > now),
                unread: d.dialog.unread_count > 0,
                archived: d.dialog.folder_id == 1,
                ..Default::default()
            });
        }
    }
    println!(
        "{} cached chats; unread (all chats): {:?}",
        chats.len(),
        tdr_data::filters::unread_badge(chats.iter(), None)
    );
    let archive = store.dialogs(1, 100_000)?;
    println!(
        "archive: {} chats, {} unread chats, {} unread messages",
        archive.len(),
        archive.iter().filter(|d| d.dialog.unread_count > 0).count(),
        archive.iter().map(|d| d.dialog.unread_count).sum::<i32>()
    );
    // Forums count their topics' messages, the first 20 (`Forum::preloadTopics`).
    let mut forums = Vec::new();
    for folder in [0, 1] {
        for d in store.dialogs(folder, 100_000)? {
            if (d.peer.as_ref()).is_some_and(|p| tdr_data::describe::peer_info(p).forum) {
                forums.push((folder, d.dialog.peer, d.dialog.unread_count));
            }
        }
    }
    for (folder, peer, unread) in forums {
        match sync.forum_topics(peer, 100).await {
            Ok(topics) => println!(
                "forum in {folder}: {unread} unread in the list, {} in 20 topics, {} in {}",
                topics.iter().take(20).map(|t| t.unread).sum::<i32>(),
                topics.iter().map(|t| t.unread).sum::<i32>(),
                topics.len()
            ),
            Err(e) => println!("forum in {folder}: {e}"),
        }
    }
    let store = sync.store();
    let main = store.dialogs(0, 100_000)?;
    println!(
        "main list: {} unread chats, {} unread messages",
        main.iter().filter(|d| d.dialog.unread_count > 0).count(),
        main.iter().map(|d| d.dialog.unread_count).sum::<i32>()
    );
    for (i, entry) in list.iter().enumerate() {
        match entry {
            FilterEntry::All => println!("{i}: All chats"),
            FilterEntry::Folder(f) => println!(
                "{i}: folder id {}, icon {:?}, pinned {}, included {}, excluded {}, holds {} chats, badge {:?}",
                f.id,
                f.icon(),
                f.pinned.len(),
                f.include.len(),
                f.exclude.len(),
                chats.iter().filter(|c| f.contains(c)).count(),
                tdr_data::filters::unread_badge(chats.iter(), Some(f)),
            ),
        }
    }
    Ok(())
}

/// The formatting entities of the latest cached Saved Messages: ids, kinds, UTF-16
/// offsets and lengths only (no texts, no links).
pub(super) fn probe_entities() -> Result<()> {
    use tdr_data::describe::EntityKind as K;
    let store = open_cache()?;
    let me = store.meta_i64("self_id")?.context("no self id")?;
    let h = store.history(PeerKey::user(me), 30)?;
    for m in &h.messages {
        let info = tdr_data::describe::message_info(m);
        if info.entities.is_empty() {
            continue;
        }
        let units = m.text.encode_utf16().count();
        let kinds: Vec<String> = info
            .entities
            .iter()
            .map(|e| {
                let kind = match &e.kind {
                    K::TextUrl(_) => "TextUrl".to_string(),
                    K::Pre { language } => format!("Pre(lang {} chars)", language.chars().count()),
                    K::MentionName(_) => "MentionName".to_string(),
                    K::FormattedDate { flags, .. } => format!("Date(flags {})", flags.any()),
                    k => format!("{k:?}"),
                };
                format!("{kind}@{}+{}", e.offset, e.length)
            })
            .collect();
        println!("msg {} ({units} units): {}", m.id, kinds.join(" "));
        if let Some((_, raw)) = &m.raw
            && let Ok(tdr_tl::enums::Message::Message(full)) =
                <tdr_tl::enums::Message as tdr_tl::Deserializable>::from_bytes(
                    &tdr_tl::Bytes::copy_from_slice(raw),
                )
        {
            let all: Vec<String> = full
                .entities
                .iter()
                .flatten()
                .map(|e| format!("{e:?}").split('(').next().unwrap_or("").to_string())
                .collect();
            println!(
                "  raw kinds: {} media: {}",
                all.join(" "),
                full.media.is_some()
            );
        }
    }
    Ok(())
}

/// Whether `messages.getPeerDialogs` has a dialog for user `id` (its access hash from
/// the cache; no names printed, nothing written).
pub(super) async fn probe_peer_dialog(id: i64) -> Result<()> {
    let store = open_cache()?;
    let hash = store
        .access_hash(PeerKey::user(id))?
        .context("no access hash cached")?;
    let client = logged_in()?;
    let enums::messages::PeerDialogs::PeerDialogs(r) = client
        .invoke(&functions::messages::GetPeerDialogs {
            peers: vec![enums::InputDialogPeer::InputDialogPeer(Box::new(
                types::InputDialogPeer {
                    peer: enums::InputPeer::User(types::InputPeerUser {
                        user_id: id,
                        access_hash: hash,
                    }),
                },
            ))],
        })
        .await?;
    for d in &r.dialogs {
        if let enums::Dialog::Dialog(d) = d {
            println!(
                "dialog: top_message {}, folder {:?}, pinned {}, unread {}",
                d.top_message, d.folder_id, d.pinned, d.unread_count
            );
        }
    }
    println!("{} dialogs, {} messages", r.dialogs.len(), r.messages.len());
    Ok(())
}

/// The client's own steps for a chat outside the server's chat list, on the real
/// cache: `keep` = start + the dialog entry a "go to original" asks for; `relist` = a
/// later start + the whole chat list paged (its clean-ups). Prints whether the chat
/// is still listed (ids and flags only).
pub(super) async fn probe_keep(id: i64, open: bool) -> Result<()> {
    let peer = PeerKey::user(id);
    let client = logged_in()?;
    let mut sync = Sync::new(client.clone(), open_cache()?)?;
    sync.start().await?;
    if open {
        let came = sync.request_dialog_entry(peer).await?;
        println!("dialog entry requested: {came}");
    } else {
        let mut pages = 0;
        while !sync.dialogs_complete() && pages < 50 {
            sync.load_more_dialogs().await?;
            pages += 1;
        }
        println!("chat list paged to its end ({pages} more pages)");
    }
    save_session(&client)?;
    let listed = sync
        .store()
        .dialogs(0, usize::MAX >> 1)?
        .iter()
        .position(|d| d.dialog.peer == peer);
    println!("listed at: {listed:?}");
    Ok(())
}
