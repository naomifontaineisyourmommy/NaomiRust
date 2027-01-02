//! What messages reply to: a replied message or story that is not cached is asked for.

use super::*;

/// Replied messages not in the cache yet, asked for once
/// (`ApiWrap::requestMessageData`); those the server does not have are deleted.
pub(super) static PENDING_REPLIES: std::sync::Mutex<Vec<(PeerKey, i32)>> =
    std::sync::Mutex::new(Vec::new());

pub(super) static ASKED_REPLIES: std::sync::LazyLock<std::sync::Mutex<HashSet<(PeerKey, i32)>>> =
    std::sync::LazyLock::new(Default::default);

pub(super) static DELETED_REPLIES: std::sync::LazyLock<std::sync::Mutex<HashSet<(PeerKey, i32)>>> =
    std::sync::LazyLock::new(Default::default);

/// The replied message's line (`Reply::update`): its sender and first line from
/// the cache; "Loading..." while it is asked for, "Deleted message" if it is gone.
pub(super) fn reply_line(
    store: &Storage,
    chat: PeerKey,
    reply: &describe::ReplyTo,
    ctx: &Context,
) -> Option<ReplyLine> {
    let msg_id = reply.msg_id?;
    let peer = reply.peer.unwrap_or(chat);
    let quote = reply.quote.clone();
    let Some(row) = store.message(peer, msg_id).ok().flatten() else {
        // A reply to a chat we can't see: the sender only (`reply_from`).
        if let Some(name) = reply
            .from_name
            .clone()
            .or_else(|| reply.from.map(|k| peer_name(store, k)))
        {
            return Some(ReplyLine {
                peer,
                msg_id,
                color: reply.from.map(|k| author_of(store, k).color),
                name,
                text: quote.clone().unwrap_or_default(),
                quote: quote.is_some(),
                image: None,
                type_icon: None,
                accent: 0,
                custom: Vec::new(),
                missing: false,
                multiline: true,
                peer_icon: reply.from.map(|k| reply_peer_icon(store, k)),
                group: None,
            });
        }
        let key = (peer, msg_id);
        let deleted = DELETED_REPLIES.lock().unwrap().contains(&key);
        if !deleted && ASKED_REPLIES.lock().unwrap().insert(key) {
            PENDING_REPLIES.lock().unwrap().push(key);
        }
        return Some(ReplyLine {
            peer,
            msg_id,
            name: if deleted {
                "Deleted message".into()
            } else {
                "Loading...".into()
            },
            color: None,
            text: String::new(),
            quote: false,
            image: None,
            type_icon: None,
            accent: 0,
            custom: Vec::new(),
            missing: true,
            multiline: false,
            peer_icon: None,
            group: None,
        });
    };
    let me = PeerKey::user(ctx.self_id);
    let sender = if row.out && peer.kind != PeerKind::Channel {
        me
    } else {
        row.from.unwrap_or(peer)
    };
    let is_channel = store
        .peer(peer)
        .ok()
        .flatten()
        .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Channel);
    let (media, service, info) = message_content(store, &row, is_channel);
    // `Reply::paint`: the media's picture (`replyPreview`), or the icon of a
    // song or a file before its name.
    let view = tdr_data::media::of_message(&row.raw);
    let image = view.as_ref().and_then(|v| reply_image(v, (peer, msg_id)));
    let type_icon = match &view {
        Some(tdr_data::media::MediaView::Document { doc, .. }) if image.is_none() => match doc.kind
        {
            tdr_data::media::DocKind::Audio => Some(TypeIcon::Audio),
            tdr_data::media::DocKind::File => Some(TypeIcon::File),
            _ => None,
        },
        _ if matches!(info.media, Some(describe::Media::Poll(_))) => Some(TypeIcon::Poll),
        _ => None,
    }
    .filter(|_| quote.is_none());
    // `HistoryItem::inReplyText`: the chat list's line without its sender and
    // its pictures.
    let (text, accent, custom) = match (quote.clone(), service) {
        (Some(q), _) => (q, 0, Vec::new()),
        (None, Some(service)) => {
            let accent = service.len();
            (service, accent, Vec::new())
        }
        (None, None) => {
            let (text, _, custom, _) = match info.media {
                Some(describe::Media::Poll(_) | describe::Media::Game(_)) => Default::default(),
                _ => preview_lines(&row, &info),
            };
            let label = match &view {
                Some(tdr_data::media::MediaView::WebPage(page)) => {
                    text.is_empty().then(|| page.url.clone())
                }
                _ => media,
            };
            match label {
                Some(label) if text.is_empty() => {
                    let accent = label.len();
                    (label, accent, Vec::new())
                }
                // `WithCaptionNotificationText`: with a picture the caption alone.
                Some(_) if image.is_some() => (text, 0, custom),
                Some(label) => {
                    let lead = label.len() + 2;
                    let custom = (custom.into_iter())
                        .map(|(r, id)| (r.start + lead..r.end + lead, id))
                        .collect();
                    (format!("{label}, {text}"), label.len(), custom)
                }
                None => (text, 0, custom),
            }
        }
    };
    let external = peer != chat;
    let group_added = external
        && sender != peer
        && (peer.kind == PeerKind::Chat
            || store
                .peer(peer)
                .ok()
                .flatten()
                .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Group));
    Some(ReplyLine {
        peer,
        msg_id,
        name: if group_added {
            // Ours is not "You" here.
            short_name(store, sender, 0)
        } else {
            peer_name(store, sender)
        },
        group: group_added.then(|| peer_name(store, peer)),
        color: Some(author_of(store, sender).color),
        text,
        accent,
        custom,
        missing: false,
        quote: quote.is_some(),
        image,
        type_icon,
        multiline: quote.is_some() || peer != chat,
        peer_icon: (peer != chat).then(|| reply_peer_icon(store, peer)),
    })
}

/// Asks the server for the replied messages that were missing, then shows the
/// open chat again with them.
/// What a forwarded story shows.
pub(super) enum StoryMedia {
    Known(Box<tdr_data::media::MediaView>),
    Gone,
    Asked,
}

pub(super) type StoryKey = (PeerKey, i32);

/// Stories asked for because of their forwards: `None` is one that is gone.
pub(super) static STORIES: std::sync::LazyLock<
    std::sync::Mutex<HashMap<StoryKey, Option<tdr_data::media::MediaView>>>,
> = std::sync::LazyLock::new(Default::default);

pub(super) static PENDING_STORIES: std::sync::Mutex<Vec<StoryKey>> =
    std::sync::Mutex::new(Vec::new());

pub(super) static ASKED_STORIES: std::sync::LazyLock<std::sync::Mutex<HashSet<StoryKey>>> =
    std::sync::LazyLock::new(Default::default);

pub(super) fn story_media(
    key: StoryKey,
    own: Option<&tdr_data::media::MediaView>,
    gone: bool,
) -> StoryMedia {
    if let Some(media) = own {
        return StoryMedia::Known(Box::new(media.clone()));
    } else if gone {
        return StoryMedia::Gone;
    }
    match STORIES.lock().unwrap().get(&key) {
        Some(Some(media)) => StoryMedia::Known(Box::new(media.clone())),
        Some(None) => StoryMedia::Gone,
        None => {
            if ASKED_STORIES.lock().unwrap().insert(key) {
                PENDING_STORIES.lock().unwrap().push(key);
            }
            StoryMedia::Asked
        }
    }
}

/// Loads the stories the shown messages forward; whether there were any.
pub(super) async fn resolve_stories(sync: &Sync, client: &tdr_api::Client) -> bool {
    let pending = std::mem::take(&mut *PENDING_STORIES.lock().unwrap());
    let mut by_peer: HashMap<PeerKey, Vec<i32>> = HashMap::new();
    for (peer, id) in pending {
        by_peer.entry(peer).or_default().push(id);
    }
    let any = !by_peer.is_empty();
    for (peer, ids) in by_peer {
        let Some(input) = sync.input_peer(peer) else {
            (STORIES.lock().unwrap()).extend(ids.iter().map(|id| ((peer, *id), None)));
            continue;
        };
        match tdr_data::extras::stories(client, input, &ids).await {
            Ok(list) => STORIES
                .lock()
                .unwrap()
                .extend(list.into_iter().map(|(id, media)| ((peer, id), media))),
            Err(e) => tracing::debug!("stories of forwards: {e}"),
        }
    }
    any
}

pub(super) async fn resolve_replies(
    sync: &mut Sync,
    open: Option<PeerKey>,
    shown: &Shown,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<bool> {
    let pending: Vec<(PeerKey, i32)> = std::mem::take(&mut *PENDING_REPLIES.lock().unwrap());
    if pending.is_empty() {
        return Ok(false);
    }
    let mut by_peer: HashMap<PeerKey, Vec<i32>> = HashMap::new();
    for (peer, id) in pending {
        by_peer.entry(peer).or_default().push(id);
    }
    for (peer, ids) in by_peer {
        match sync.fetch_messages(peer, &ids).await {
            Ok(found) => {
                let mut deleted = DELETED_REPLIES.lock().unwrap();
                for id in ids.iter().filter(|id| !found.contains(id)) {
                    deleted.insert((peer, *id));
                }
            }
            Err(e) => {
                error!("replied messages: {e}");
                let mut deleted = DELETED_REPLIES.lock().unwrap();
                for id in &ids {
                    deleted.insert((peer, *id));
                }
            }
        }
    }
    if let Some(peer) = open {
        send_history(sync.store(), peer, shown, None, tx)?;
    }
    Ok(true)
}
