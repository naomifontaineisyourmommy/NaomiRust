//! Texts of messages: entities, highlighted code, names inside of service texts.

use super::*;

pub(super) fn peer_name(store: &Storage, key: PeerKey) -> String {
    store
        .peer(key)
        .ok()
        .flatten()
        .map_or_else(|| "…".into(), |p| p.name)
}

/// First name for "Name: text" in the chat list (`PeerData::shortName`).
pub(super) fn short_name(store: &Storage, key: PeerKey, self_id: i64) -> String {
    if key == PeerKey::user(self_id) {
        return "You".into();
    }
    match store.peer(key).ok().flatten() {
        Some(row) => describe::peer_info(&row)
            .first_name
            .filter(|n| !n.is_empty())
            .unwrap_or(row.name),
        None => "…".into(),
    }
}

/// Whose name stands in a service text: marks around it while the text is made.
pub(super) const NAME_OPEN: char = '\u{F0001}';

pub(super) const NAME_MID: char = '\u{F0002}';

pub(super) const NAME_CLOSE: char = '\u{F0003}';

pub(super) fn marked_name(store: &Storage, key: PeerKey) -> String {
    marked(key, &peer_name(store, key))
}

pub(super) fn marked(key: PeerKey, name: &str) -> String {
    let kind = match key.kind {
        PeerKind::User => 'u',
        PeerKind::Chat => 'g',
        PeerKind::Channel => 'c',
    };
    format!("{NAME_OPEN}{kind}{}{NAME_MID}{name}{NAME_CLOSE}", key.id)
}

/// A service text without the marks, and where the names are in it.
pub fn split_names(text: &str) -> (String, Vec<(std::ops::Range<usize>, PeerKey)>) {
    let mut out = String::with_capacity(text.len());
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(NAME_OPEN) {
        out.push_str(&rest[..at]);
        let after = &rest[at + NAME_OPEN.len_utf8()..];
        let parts = after.split_once(NAME_MID).and_then(|(who, tail)| {
            let (name, tail) = tail.split_once(NAME_CLOSE)?;
            let id: i64 = who.get(1..)?.parse().ok()?;
            let key = match who.as_bytes().first()? {
                b'u' => PeerKey::user(id),
                b'g' => PeerKey::chat(id),
                _ => PeerKey::channel(id),
            };
            Some((key, name, tail))
        });
        let Some((key, name, tail)) = parts else {
            rest = after;
            continue;
        };
        names.push((out.len()..out.len() + name.len(), key));
        out.push_str(name);
        rest = tail;
    }
    out.push_str(rest);
    (out, names)
}

/// Media caption and service text of a message.
pub(super) fn message_content(
    store: &Storage,
    m: &MessageRow,
    is_channel: bool,
) -> (Option<String>, Option<String>, describe::MessageInfo) {
    let (media, service, info) = marked_content(store, m, is_channel);
    (media, service.map(|s| split_names(&s).0), info)
}

/// [`message_content`] with the names in a service text marked ([`split_names`]).
pub(super) fn marked_content(
    store: &Storage,
    m: &MessageRow,
    is_channel: bool,
) -> (Option<String>, Option<String>, describe::MessageInfo) {
    let info = describe::message_info(m);
    let service = info.service.as_ref().map(|s| {
        let from_id = m.from.map(|f| f.id);
        let from = marked_name(store, m.from.unwrap_or(m.peer));
        if *s == describe::Service::PinMessage {
            // `preparePinnedText`: the message's media or "text" once it is
            // here, "Loading..." while asked for, a deleted one otherwise.
            let what = match info.reply.as_ref().and_then(|r| r.msg_id) {
                Some(id) => pinned_what(store, m.peer, id),
                None => Pinned::Deleted,
            };
            return match what {
                Pinned::Media(media) => format!("{from} pinned {media}"),
                Pinned::Text(text) => format!("{from} pinned \"{text}\""),
                Pinned::Loading => format!("{from} pinned Loading..."),
                Pinned::Deleted => format!("{from} pinned a deleted message"),
            };
        }
        if let Some((text, _)) = community::service(store, m, s, is_channel) {
            return text;
        }
        if let Some((text, _)) = gift_message::service(store, m, s) {
            return text;
        }
        if *s == describe::Service::StoryMention {
            return service_message::story_mention(store, m).0;
        }
        if let describe::Service::Action(action) = s {
            return service_message::text(store, m, action, info.reply.as_ref(), is_channel);
        }
        present::service_text(s, &from, from_id, m.out, is_channel, |id| {
            marked_name(store, PeerKey::user(id))
        })
    });
    let media = info.media.as_ref().map(present::media_label);
    (media, service, info)
}

/// What a pin service message names (`HistoryService::preparePinnedText`).
pub(super) enum Pinned {
    /// `Media::pinnedTextSubstring`: "a photo", "«question»".
    Media(String),
    /// The text cut at `kPinnedMessageTextLimit`.
    Text(String),
    /// Not here yet: asked for like a reply's message.
    Loading,
    Deleted,
}

pub(super) fn pinned_what(store: &Storage, peer: PeerKey, id: i32) -> Pinned {
    let Some(row) = store.message(peer, id).ok().flatten() else {
        let key = (peer, id);
        if DELETED_REPLIES.lock().unwrap().contains(&key) {
            return Pinned::Deleted;
        }
        if ASKED_REPLIES.lock().unwrap().insert(key) {
            PENDING_REPLIES.lock().unwrap().push(key);
        }
        return Pinned::Loading;
    };
    let info = describe::message_info(&row);
    use describe::Media as M;
    let media = match info.media.as_ref() {
        Some(M::Photo) => Some("a photo".to_string()),
        Some(M::Video) => Some("a video".into()),
        Some(M::Gif) => Some("a GIF".into()),
        Some(M::VoiceMessage) => Some("a voice message".into()),
        Some(M::VideoMessage) => Some("a video message".into()),
        Some(M::Audio(_)) => Some("an audio file".into()),
        Some(M::Sticker(e)) if !e.is_empty() => Some(format!("a {e} sticker")),
        Some(M::Sticker(_)) => Some("a sticker".into()),
        Some(M::File(_)) => Some("a file".into()),
        Some(M::Contact) => Some("a contact information".into()),
        Some(M::Location | M::LiveLocation | M::Venue(_)) => Some("a location mark".into()),
        Some(M::Game(g)) => Some(format!("the game «{g}»")),
        Some(M::Story) => Some("a story".into()),
        Some(M::Poll(q) | M::Invoice(q) | M::Dice(q)) => Some(format!("«{q}»")),
        _ => None,
    };
    if let Some(media) = media {
        return Pinned::Media(media);
    }
    // Up to 16 characters, cut only when more than 5 would go.
    const LIMIT: usize = 16;
    let text = row_text(&row, &info);
    let count = text.chars().count();
    if count > LIMIT + 5 {
        Pinned::Text(format!("{}…", text.chars().take(LIMIT).collect::<String>()))
    } else {
        Pinned::Text(text)
    }
}

/// Text of a message row: older cache rows stored placeholders for media and service
/// messages.
/// The text a message shows and its entities as byte ranges. A formatted date with
/// a format replaces its text (`BlockParser`'s replaced entities).
pub(super) fn message_text(text: &str, entities: &[describe::Entity]) -> (String, Vec<TextEntity>) {
    use describe::EntityKind as E;
    let now = Local::now().timestamp() as i32;
    let mut ranged: Vec<(std::ops::Range<usize>, &E)> = entities
        .iter()
        .filter_map(|e| Some((e.byte_range(text)?, &e.kind)))
        .collect();
    ranged.sort_by_key(|(r, _)| r.start);
    // Replacements: (original range, new text), not overlapping.
    let mut replaced: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for (r, kind) in &ranged {
        if let E::FormattedDate { date, flags } = kind
            && flags.any()
            && replaced.last().is_none_or(|(last, _)| last.end <= r.start)
        {
            replaced.push((r.clone(), present::formatted_date(*date, *flags, now)));
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (r, shown) in &replaced {
        out.push_str(&text[at..r.start]);
        out.push_str(shown);
        at = r.end;
    }
    out.push_str(&text[at..]);
    // An offset in `text` as an offset in `out`: inside a replaced range it moves to
    // that range's start (or end).
    let map = |i: usize| -> usize {
        let mut shift: isize = 0;
        for (r, shown) in &replaced {
            if i >= r.end {
                shift += shown.len() as isize - r.len() as isize;
            } else if i > r.start {
                return (r.start as isize + shift) as usize;
            }
        }
        (i as isize + shift) as usize
    };
    let mut converted: Vec<TextEntity> = ranged
        .iter()
        .map(|(r, kind)| {
            let kind = match kind {
                E::Bold => TextKind::Bold,
                E::Italic => TextKind::Italic,
                E::Underline => TextKind::Underline,
                E::Strike => TextKind::Strike,
                E::Spoiler => TextKind::Spoiler,
                E::Code => TextKind::Code,
                E::Pre { language } => TextKind::Pre(language.clone()),
                E::Blockquote { collapsed } => TextKind::Blockquote {
                    collapsed: *collapsed,
                },
                E::Url => TextKind::Url(text[r.clone()].to_string()),
                E::TextUrl(url) => TextKind::Url(url.clone()),
                E::Email => TextKind::Email,
                E::Mention => TextKind::Mention,
                E::MentionName(id) => TextKind::MentionName(*id),
                E::Hashtag => TextKind::Hashtag,
                E::Cashtag => TextKind::Cashtag,
                E::BotCommand => TextKind::BotCommand,
                E::Phone => TextKind::Phone,
                E::BankCard => TextKind::BankCard,
                E::CustomEmoji(id) => TextKind::CustomEmoji(*id),
                E::Block(block) => TextKind::Block(block.clone()),
                E::Frame(frame) => TextKind::Frame(frame.clone()),
                E::Marked => TextKind::Marked,
                E::Math(tex) => TextKind::Math(tex.clone()),
                E::Button { button, link } => TextKind::Button {
                    button: button.clone(),
                    link: *link,
                },
                E::FormattedDate { date, .. } => TextKind::Date(*date),
            };
            TextEntity {
                range: map(r.start)..map(r.end).max(map(r.start)),
                kind,
            }
        })
        .collect();
    add_syntax(&out, &mut converted);
    (out, converted)
}

/// Code blocks with a language get their syntax colors.
pub(super) fn add_syntax(out: &str, converted: &mut Vec<TextEntity>) {
    let blocks: Vec<(std::ops::Range<usize>, String)> = converted
        .iter()
        .filter_map(|e| match &e.kind {
            TextKind::Pre(language) if !language.is_empty() => {
                Some((e.range.clone(), language.clone()))
            }
            _ => None,
        })
        .collect();
    for (range, language) in blocks {
        if let Some(code) = out.get(range.clone()) {
            for (r, color) in syntax_colors(code, &language) {
                converted.push(TextEntity {
                    range: range.start + r.start..range.start + r.end,
                    kind: TextKind::Syntax(color),
                });
            }
        }
    }
}

/// tdesktop's syntax highlighting (libprisma), remembered: histories are sent
/// again on every change, the code stays the same. The highlighter (its
/// grammars and the patterns compiled so far: ~20 MB for 25 languages) is let
/// go after a minute unused and loaded again for new code (milliseconds).
pub(super) fn syntax_colors(code: &str, language: &str) -> Vec<(std::ops::Range<usize>, u8)> {
    use std::sync::{LazyLock, Mutex};
    type Cache = HashMap<(String, String), Vec<(std::ops::Range<usize>, u8)>>;
    static HIGHLIGHTER: Mutex<Option<(tdr_prism::Highlighter, Instant)>> = Mutex::new(None);
    static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);
    static RELEASER: std::sync::Once = std::sync::Once::new();
    const KEEP: Duration = Duration::from_secs(60);
    let key = (language.to_string(), code.to_string());
    if let Some(runs) = CACHE.lock().unwrap().get(&key) {
        return runs.clone();
    }
    RELEASER.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("syntax-release".into())
            .spawn(|| {
                loop {
                    std::thread::sleep(KEEP / 2);
                    let mut h = HIGHLIGHTER.lock().unwrap();
                    if h.as_ref().is_some_and(|(_, used)| used.elapsed() > KEEP) {
                        *h = None;
                    }
                }
            });
    });
    let runs = {
        let mut h = HIGHLIGHTER.lock().unwrap();
        let (highlighter, used) = h.get_or_insert_with(|| {
            (
                tdr_prism::Highlighter::load(include_bytes!(
                    "../../../../assets/libprisma/grammars.dat"
                )),
                Instant::now(),
            )
        });
        *used = Instant::now();
        highlighter.highlight(code, language)
    };
    let mut cache = CACHE.lock().unwrap();
    if cache.len() > 500 {
        cache.clear();
    }
    cache.insert(key, runs.clone());
    runs
}
