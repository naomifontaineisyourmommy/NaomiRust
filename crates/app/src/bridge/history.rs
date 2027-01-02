//! The open chat or thread: which part of it is shown, its pinned messages and background,
//! the thread that reads them from the cache first.

use super::*;

/// A pinned message in the bar over the history (`Ui::MessageBar`'s content).
#[derive(Debug, Clone, PartialEq)]
pub struct PinnedItem {
    pub id: i32,
    /// Its line, or its media's or action's caption, and how many of its
    /// first bytes are in the service color.
    pub text: String,
    pub service: usize,
    pub image: Option<PreviewImage>,
}

/// Asks for the chat's own background (and its file) and sends it.
pub(super) async fn load_wallpaper(
    sync: &mut Sync,
    peer: PeerKey,
    tx: &mpsc::UnboundedSender<Update>,
) {
    let menu = |sync: &Sync| describe::bot_menu(&sync.store().peer_full(peer).ok().flatten());
    let was = (peer.kind == PeerKind::User).then(|| menu(sync));
    let wallpaper = match sync.chat_wallpaper(peer).await {
        Ok(w) => w.map(chat_wallpaper),
        Err(e) => {
            error!("wallpaper: {e}");
            return;
        }
    };
    let _ = tx.send(Update::Wallpaper { peer, wallpaper });
    // The bot's menu button came or changed.
    if was.is_some_and(|was| was != menu(sync)) {
        let menu = menu(sync);
        let _ = tx.send(Update::BotMenu { peer, menu });
    }
}

pub(super) fn chat_wallpaper(
    (w, file): (describe::Wallpaper, Option<Vec<u8>>),
) -> Arc<crate::wallpaper::ChatWallpaper> {
    let (pattern, picture) = if w.pattern {
        (file, None)
    } else {
        (None, file)
    };
    Arc::new(crate::wallpaper::ChatWallpaper {
        colors: w.colors,
        rotation: w.rotation,
        intensity: w.intensity,
        pattern,
        picture,
        blur: w.blur,
    })
}

/// Shows an opened chat from the cache at once (its messages, pinned bar and
/// background, as last seen), on its own connection: the data thread may be
/// busy with the network for a while (the start's sync, the previous chat's
/// requests). The data thread sends the fresh state after.
/// What the cache reader shows at once: an opened chat, an opened forum's
/// topics.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum CacheJob {
    Chat(PeerKey),
    Forum(PeerKey),
}

pub(super) fn spawn_cache_reader(
    path: PathBuf,
    tx: mpsc::UnboundedSender<Update>,
) -> std::sync::mpsc::Sender<CacheJob> {
    let (job_tx, job_rx) = std::sync::mpsc::channel::<CacheJob>();
    std::thread::Builder::new()
        .name("cache reader".into())
        .spawn(move || {
            let mut store: Option<Storage> = None;
            while let Ok(mut job) = job_rx.recv() {
                // Only the last of quick clicks.
                while let Ok(next) = job_rx.try_recv() {
                    job = next;
                }
                if store.is_none() {
                    store = Storage::open_reader(&path).ok();
                }
                let Some(store) = &store else { continue };
                let peer = match job {
                    CacheJob::Chat(peer) => peer,
                    CacheJob::Forum(peer) => {
                        if let Some(topics) = tdr_data::cached_topics(store, peer) {
                            let ctx = Context::load(store);
                            let topics = topic_items(store, peer, &topics, &ctx);
                            let _ = tx.send(Update::Topics { peer, topics });
                        }
                        continue;
                    }
                };
                let shown = Shown::Latest(open_count(store, peer));
                if let Err(e) = send_history(store, peer, &shown, None, &tx) {
                    debug!("cached history: {e}");
                }
                if let Some(rows) = tdr_data::cached_pinned(store, peer) {
                    let list = pinned_items(store, peer, &rows);
                    let _ = tx.send(Update::Pinned { peer, list });
                }
                if let Some(w) = tdr_data::cached_wallpaper(store, peer) {
                    let _ = tx.send(Update::Wallpaper {
                        peer,
                        wallpaper: w.map(chat_wallpaper),
                    });
                }
            }
        })
        .expect("spawn cache reader");
    job_tx
}

/// Asks for the chat's pinned messages and sends them.
pub(super) async fn load_pinned(
    sync: &mut Sync,
    peer: PeerKey,
    tx: &mpsc::UnboundedSender<Update>,
) {
    let rows = match sync.pinned_messages(peer).await {
        Ok(rows) => rows,
        Err(e) => {
            error!("pinned: {e}");
            return;
        }
    };
    let list = pinned_items(sync.store(), peer, &rows);
    let _ = tx.send(Update::Pinned { peer, list });
}

/// The bar's lines for pinned messages (oldest first).
pub(super) fn pinned_items(store: &Storage, peer: PeerKey, rows: &[MessageRow]) -> Vec<PinnedItem> {
    let is_channel = store
        .peer(peer)
        .ok()
        .flatten()
        .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Channel);
    rows.iter()
        .map(|m| {
            let (media, service, info) = message_content(store, m, is_channel);
            let full = row_text(m, &info);
            // `TextUtilities::SingleLine`: the whole text, its line breaks
            // as spaces (cut by the bar's width).
            let image = tdr_data::media::of_message(&m.raw)
                .as_ref()
                .and_then(|v| preview_images(v, (peer, m.id)).into_iter().next());
            let (text, service) = in_reply_text(media.or(service).as_deref(), &full);
            PinnedItem {
                id: m.id,
                text,
                service,
                image,
            }
        })
        .collect()
}

pub(super) const HISTORY: usize = 60;

/// How many messages to load when a chat opens: enough to reach the first unread one
/// (tdesktop opens there), within reason.
pub(super) fn open_count(store: &Storage, peer: PeerKey) -> usize {
    let unread = store
        .read_marks(peer)
        .ok()
        .flatten()
        .map_or(0, |(unread, _, _)| unread.max(0) as usize);
    HISTORY.max((unread + 20).min(400))
}

/// What part of the open chat's history is shown.
pub(super) enum Shown {
    /// The newest messages of the cached segment.
    Latest(usize),
    /// A thread (`messages.getReplies`): its loaded messages, newest first; a
    /// post's comments begin with the root (the post's copy in the group).
    Thread {
        root: i32,
        /// It is what was saved from this chat (`messages.getSavedHistory`).
        saved: Option<PeerKey>,
        rows: Vec<MessageRow>,
        older_done: bool,
        /// The rows reach its newest message (not opened at an older one).
        newer_done: bool,
        /// The roots of a post's comments (shown first, "Discussion started").
        roots: Vec<MessageRow>,
    },
    /// A window around a message the segment does not reach (newest first), grown by
    /// scrolling until it meets the newest messages.
    Window {
        rows: Vec<MessageRow>,
        older_done: bool,
        /// Nothing newer: the window reached the chat's last message (a chat with
        /// no cached dialog to join, e.g. one the chat list does not have).
        newer_done: bool,
    },
}

/// The "root" of what was saved from a chat: there is no message for it.
pub fn saved_root(from: PeerKey) -> i32 {
    -1000 - (from.id.unsigned_abs() % 1_000_000_000) as i32
}

/// A thread's root that is no message: it stands for a chat ([`saved_root`]).
pub fn is_saved_root(root: i32) -> bool {
    root <= -1000
}

/// A page of a thread.
pub(super) async fn thread_page(
    sync: &mut Sync,
    peer: PeerKey,
    (root, saved): (i32, Option<PeerKey>),
    offset: i32,
    add: i32,
) -> tdr_data::Result<(Vec<MessageRow>, i32)> {
    match saved {
        Some(from) => sync.saved_page(from, offset, add, WINDOW_PAGE).await,
        None => {
            sync.replies_page(peer, root, offset, add, WINDOW_PAGE)
                .await
        }
    }
}

/// Messages per page of a window.
pub(super) const WINDOW_PAGE: i32 = 50;

/// The "Discussion started" line of a post's comments (not a real message).
pub const DISCUSSION_STARTED_ID: i32 = i32::MIN + 100;

/// What a chat left shows when it is opened again: a thread is not kept.
pub(super) fn keep_shown(shown: Shown) -> Shown {
    match shown {
        Shown::Thread { .. } => Shown::Latest(HISTORY),
        other => other,
    }
}

/// New messages of an open thread join it (they belong to it by their reply
/// header: `reply_to_top_id`, or a reply to the root itself).
pub(super) fn absorb_into_thread(shown: &mut Shown, peer: PeerKey, new: &[MessageRow]) {
    // Not at its end: they come when it is scrolled there.
    let Shown::Thread {
        root,
        rows,
        newer_done: true,
        ..
    } = shown
    else {
        return;
    };
    for m in new.iter().filter(|m| m.peer == peer) {
        let in_thread = describe::message_info(m)
            .reply
            .is_some_and(|r| r.in_thread(*root));
        if in_thread && !rows.iter().any(|r| r.id == m.id) {
            rows.insert(0, m.clone());
        }
    }
    rows.sort_by_key(|m| std::cmp::Reverse(m.id));
}

/// Messages the server deleted leave an open thread (its rows are kept even
/// when the cache loses them, see `send_history`).
pub(super) fn forget_in_thread(shown: &mut Shown, deleted: &[(PeerKey, i32)]) -> bool {
    let Shown::Thread { rows, roots, .. } = shown else {
        return false;
    };
    let before = rows.len() + roots.len();
    let gone = |m: &MessageRow| deleted.contains(&(m.peer, m.id));
    rows.retain(|m| !gone(m));
    roots.retain(|m| !gone(m));
    rows.len() + roots.len() != before
}

pub(super) fn send_history(
    store: &Storage,
    peer: PeerKey,
    shown: &Shown,
    focus: Option<i32>,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<()> {
    let update = match shown {
        Shown::Latest(count) => {
            let h = store.history(peer, *count)?;
            // Complete only once every cached message is shown, not just cached.
            let complete = h.complete && h.messages.len() < *count;
            let mut messages = message_items(store, peer, &h.messages);
            if complete {
                messages.splice(0..0, about::of_chat(store, peer, h.messages.is_empty()));
            }
            Update::History {
                peer,
                messages,
                complete,
                newer: false,
                focus,
                thread: None,
            }
        }
        Shown::Window {
            rows,
            older_done,
            newer_done,
        } => Update::History {
            peer,
            messages: {
                let mut messages = message_items(store, peer, rows);
                if *older_done {
                    messages.splice(0..0, about::of_chat(store, peer, rows.is_empty()));
                }
                messages
            },
            complete: *older_done,
            newer: !*newer_done,
            focus,
            thread: None,
        },
        Shown::Thread {
            root,
            rows,
            older_done,
            newer_done,
            roots,
            ..
        } => {
            // Edited ones as the cache has them now. A row the cache lost stays:
            // a busy discussion group's cache is reset by a too long difference
            // (`channelDifferenceTooLong`), which wiped the whole thread while
            // scrolling; deleted messages leave through `forget_in_thread`.
            let fresh = |r: &MessageRow| match store.message(r.peer, r.id) {
                Ok(Some(row)) => Some(row),
                _ => Some(r.clone()),
            };
            let rows: Vec<MessageRow> = rows.iter().filter_map(fresh).collect();
            let mut messages = Vec::new();
            if *older_done {
                let roots: Vec<MessageRow> = roots.iter().filter_map(fresh).collect();
                messages = message_items(store, peer, &roots);
                // `lng_replies_discussion_started` under the post.
                if let Some(last) = messages.last().cloned() {
                    messages.push(MessageItem {
                        id: DISCUSSION_STARTED_ID,
                        out: false,
                        text: String::new(),
                        media: None,
                        service_names: Vec::new(),
                        service: Some("Discussion started".into()),
                        edited: false,
                        sending: false,
                        read: None,
                        time: last.time.clone(),
                        date: last.date,
                        sender: None,
                        author: last.author.clone(),
                        forwarded: None,
                        original: None,
                        invert_media: false,
                        views_text: None,
                        via: None,
                        badge: None,
                        media_unread: false,
                        community: None,
                        gift: None,
                        card: None,
                        call: None,
                        pinned: false,
                        markup: None,
                        entities: Vec::new(),
                        forward_date: None,
                        edit_date: None,
                        perms: MessagePerms::default(),
                        post: None,
                        reply: None,
                        thread_root: None,
                        media_view: None,
                        grouped_id: None,
                        reactions: None,
                    });
                }
            }
            messages.extend(message_items(store, peer, &rows));
            Update::History {
                peer,
                messages,
                complete: *older_done,
                newer: !*newer_done,
                focus,
                thread: Some(*root),
            }
        }
    };
    let _ = tx.send(update);
    Ok(())
}
