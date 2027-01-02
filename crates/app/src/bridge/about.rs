//! What stands over a chat's messages or in place of them (`HistoryView::AboutView`): a
//! bot's description, what is known of somebody new, the greeting of an empty chat.

use tdr_data::about::{self, About};
use tdr_data::rich::{Block, BlockStyle};

use super::card::{Act, Card, MessageCard, Part, Sticker, text};
use super::*;

/// The ids of these lines: no message has them.
pub const ABOUT_ID: i32 = i32::MIN + 102;
const ABOUT_LINE_ID: i32 = i32::MIN + 101;

pub fn is_about(id: i32) -> bool {
    id == ABOUT_ID || id == ABOUT_LINE_ID
}

/// `chatIntroTitleMargin`, `chatIntroMargin`, `chatIntroStickerPadding`.
const TITLE: [f32; 4] = [11., 16., 11., 4.];
const TEXT: [f32; 4] = [11., 0., 11., 0.];
const STICKER: [f32; 4] = [10., 8., 10., 16.];
const STICKER_SIZE: f32 = 96.;
const INTRO_WIDTH: f32 = 224.;
const LOCKED_WIDTH: f32 = 186.;
const PAID_WIDTH: f32 = 226.;
/// `newPeerWidth`, `newPeerTitleMargin`, `newPeerSubtitleMargin`.
const PEER_WIDTH: f32 = 320.;
const PEER_TITLE: [f32; 4] = [11., 16., 11., 6.];
const PEER_TEXT: [f32; 4] = [11., 0., 11., 16.];

const VERIFY_CODES: &str = "Third-party services, like websites and stores, can send \
    verification codes to your phone number via Telegram instead of SMS. Such codes will appear \
    in this chat.\n\nIf you didn't request any codes — don't worry! Most likely, someone made a \
    mistake when entering their number.";

/// Who is blocked, as far as it is known: their chats can't be written to.
static BLOCKED: std::sync::LazyLock<std::sync::Mutex<HashSet<PeerKey>>> =
    std::sync::LazyLock::new(Default::default);

pub fn blocked(peer: PeerKey) -> bool {
    peer.kind == PeerKind::User && BLOCKED.lock().unwrap().contains(&peer)
}

pub fn note_blocked(peer: PeerKey, on: bool) {
    let mut list = BLOCKED.lock().unwrap();
    if on {
        list.insert(peer);
    } else {
        list.remove(&peer);
    }
}

fn line(id: i32, author: &Author) -> MessageItem {
    MessageItem {
        out: false,
        sending: false,
        read: None,
        time: String::new(),
        date: 0,
        perms: MessagePerms::default(),
        ..local_echo(id, "", &[], author.clone(), None)
    }
}

fn card(id: i32, author: &Author, card: Card) -> MessageItem {
    MessageItem {
        service: Some(String::new()),
        card: Some(Arc::new(MessageCard::Parts(card))),
        ..line(id, author)
    }
}

fn faded(text: impl Into<String>, pad: [f32; 4]) -> Part {
    Part::Text {
        text: text.into(),
        pad,
        left: false,
        opacity: 0.85,
        act: None,
    }
}

/// `GenerateChatIntro`.
pub fn intro(own: Option<&about::Intro>) -> Card {
    let or = |own: Option<&String>, usual: &str| {
        own.filter(|t| !t.is_empty())
            .cloned()
            .unwrap_or_else(|| usual.into())
    };
    // One with a title or a text of its own shows only what it has.
    let worded = own.filter(|i| !i.title.is_empty() || !i.text.is_empty());
    let (title, about) = match worded {
        Some(i) => (i.title.clone(), i.text.clone()),
        None => (
            or(None, "No messages here yet..."),
            or(None, "Send a message or click on the greeting below"),
        ),
    };
    let sticker = own.and_then(|i| match i.sticker.as_ref()? {
        tdr_data::tdr_tl::enums::Document::Document(d) => Some(d.id),
        _ => None,
    });
    let mut parts = Vec::new();
    if !title.is_empty() {
        parts.push(text(format!("**{title}**"), TITLE));
    }
    if !about.is_empty() {
        let pad = if title.is_empty() {
            [TEXT[0], TITLE[1], TEXT[2], TEXT[3]]
        } else {
            TEXT
        };
        parts.push(text(about, pad));
    }
    parts.push(Part::Sticker {
        what: Sticker::Hello(sticker),
        size: STICKER_SIZE,
        pad: STICKER,
        badge: None,
        act: Some(Act::Greet),
    });
    Card {
        parts,
        width: INTRO_WIDTH,
        button: None,
    }
}

fn locked(messages: bool, words: String, button: Option<(&'static str, Act)>) -> Card {
    let mut parts = vec![Part::Lock { messages }, text(words, [11., 12., 11., 12.])];
    parts.extend(button.map(|(label, act)| Part::Button(label, act)));
    Card {
        parts,
        width: if messages { PAID_WIDTH } else { LOCKED_WIDTH },
        button: None,
    }
}

/// `GenerateNewPeerInfo`.
fn new_peer(name: &str, about: &About) -> Card {
    let mut rows = Vec::new();
    let list = tdr_data::countries::fallback();
    let country = tdr_data::countries::by_iso2(&list, &about.country)
        .map_or_else(|| about.country.clone(), |c| c.name.clone());
    rows.push((
        "Phone number".to_string(),
        format!("{}\u{a0}{country}", card::flag(&about.country)),
    ));
    if let Some((month, year)) = about.registered {
        let day = chrono::NaiveDate::from_ymd_opt(year, month, 1);
        if let Some(day) = day {
            rows.push(("Registration".into(), day.format("%B %Y").to_string()));
        }
    }
    match about.common_groups {
        0 => {}
        1 => rows.push(("Common groups".into(), "1 group".into())),
        n => rows.push(("Common groups".into(), format!("{n} groups"))),
    }
    let official = match &about.verified {
        Some(words) => words.clone(),
        None => "Not an official account".into(),
    };
    Card {
        parts: vec![
            text(format!("**{name}**"), PEER_TITLE),
            faded("Not a contact", PEER_TEXT),
            Part::Table(rows, false),
            faded(official, PEER_TEXT),
        ],
        width: PEER_WIDTH,
        button: None,
    }
}

/// A bot's description in a bubble (`FakeBotAboutTop`).
fn description(
    words: &str,
    media: Option<tdr_data::media::MediaView>,
    titled: bool,
    author: &Author,
) -> MessageItem {
    use describe::EntityKind as E;
    use tdr_data::profile::Found;
    const WHAT: &str = "What can this bot do?";
    let units = |t: &str| t.encode_utf16().count() as i32;
    let mut whole = String::new();
    let mut entities = Vec::new();
    let block = |skip| {
        E::Block(Block {
            style: BlockStyle::Body,
            skip,
            depth: 0,
            marker: None,
            rtl: false,
        })
    };
    let mut push = |from: &str, to: &str, kind| {
        entities.push(describe::Entity {
            offset: units(from),
            length: units(to),
            kind,
        });
    };
    if titled {
        whole.push_str(WHAT);
        push("", WHAT, E::Bold);
        push("", WHAT, block(0));
        if !words.is_empty() {
            whole.push('\n');
        }
    }
    let start = whole.len();
    whole.push_str(words);
    for (range, found) in tdr_data::profile::find_links(words, true, true) {
        let kind = match found {
            Found::Url => E::Url,
            Found::Email => E::Email,
            Found::Mention => E::Mention,
            Found::Hashtag => E::Hashtag,
            Found::BotCommand => E::BotCommand,
        };
        push(
            &whole[..start + range.start],
            &words[range.start..range.end],
            kind,
        );
    }
    if titled {
        // `botDescSkip` under the title.
        let mut at = start;
        for (i, row) in words.split('\n').enumerate() {
            if !row.is_empty() {
                push(&whole[..at], row, block(if i == 0 { 8 } else { 0 }));
            }
            at += row.len() + 1;
        }
    }
    let (text, entities) = message_text(&whole, &entities);
    MessageItem {
        text,
        entities,
        media: media.as_ref().map(|_| String::new()),
        media_view: media.map(Arc::new),
        ..line(ABOUT_ID, author)
    }
}

/// What stands at the top of a chat whose beginning is shown (`AboutView::refresh`).
pub fn of_chat(store: &Storage, peer: PeerKey, empty: bool) -> Vec<MessageItem> {
    if peer.kind != PeerKind::User {
        return Vec::new();
    }
    let author = author_of(store, peer);
    if peer.id == about::VERIFY_CODES_ID {
        return vec![description(VERIFY_CODES, None, false, &author)];
    }
    let Some(row) = store.peer(peer).ok().flatten() else {
        return Vec::new();
    };
    let me = store.meta_i64("self_id").ok().flatten();
    if me == Some(peer.id) || peer.id == tdr_data::SERVICE_NOTIFICATIONS_ID || peer.id == REPLIES_ID
    {
        return Vec::new();
    }
    let info = describe::peer_info(&row);
    let Some(about) = about::of_full(&store.peer_full(peer).ok().flatten()) else {
        return Vec::new();
    };
    note_blocked(peer, about.blocked);
    if info.kind == ChatKind::Bot {
        return if about.description.is_empty() && about.media.is_none() {
            Vec::new()
        } else {
            vec![description(&about.description, about.media, true, &author)]
        };
    }
    if info.deleted {
        return Vec::new();
    }
    if !info.contact && !about.country.is_empty() {
        return vec![card(ABOUT_ID, &author, new_peer(&row.name, &about))];
    }
    if !empty {
        return Vec::new();
    }
    let name = info.first_name.clone().unwrap_or_else(|| row.name.clone());
    let premium = me
        .and_then(|id| store.peer(PeerKey::user(id)).ok().flatten())
        .is_some_and(|p| describe::peer_info(&p).premium);
    if about.premium_required && !premium {
        let words = format!("Subscribe to **Premium** to message **{name}**.");
        let button = Some(("Go Premium", Act::Premium));
        return vec![card(ABOUT_ID, &author, locked(false, words, button))];
    }
    if about.blocked {
        return vec![MessageItem {
            service: Some("No messages here yet...".into()),
            ..line(ABOUT_ID, &author)
        }];
    }
    if about.intro.is_none() && about.stars > 0 {
        let words = format!(
            "**{name}** charges **{} Stars** for each message.",
            present::count_decimal(about.stars as i32)
        );
        let button = Some(("Buy Stars", Act::Later("Stars can't be bought here yet.")));
        return vec![card(ABOUT_ID, &author, locked(true, words, button))];
    }
    let mut list = Vec::new();
    if let Some(own) = &about.intro {
        if let Some(raw) = &own.sticker {
            know_document(raw);
        }
        list.push(MessageItem {
            service: Some(format!(
                "{} added the message below for all empty chats. How?",
                row.name
            )),
            ..line(ABOUT_LINE_ID, &author)
        });
    }
    list.push(card(ABOUT_ID, &author, intro(about.intro.as_ref())));
    list
}

/// A demo bot's.
pub fn demo_bot(author: &Author, media: Option<tdr_data::media::MediaView>) -> MessageItem {
    description(
        "Send a picture, and I'll turn it into a sticker.\n\nThis text is long enough to take \
         more than one line of the bubble. Ask @demo_bot for help.",
        media,
        true,
        author,
    )
}

/// An empty chat with somebody, in the demo.
pub fn demo_person(author: &Author, name: &str, stage: i64) -> Vec<MessageItem> {
    match stage {
        0 => vec![
            MessageItem {
                service: Some(format!(
                    "{name} added the message below for all empty chats. How?"
                )),
                ..line(ABOUT_LINE_ID, author)
            },
            card(ABOUT_ID, author, intro(None)),
        ],
        1 => vec![card(
            ABOUT_ID,
            author,
            new_peer(
                name,
                &About {
                    country: "FR".into(),
                    registered: Some((7, 2024)),
                    common_groups: 3,
                    ..Default::default()
                },
            ),
        )],
        _ => vec![card(
            ABOUT_ID,
            author,
            locked(
                false,
                format!("Subscribe to **Premium** to message **{name}**."),
                Some(("Go Premium", Act::Premium)),
            ),
        )],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greetings_have_what_they_say() {
        let usual = intro(None);
        assert_eq!(usual.parts.len(), 3);
        // Only a text: no usual title over it.
        let own = intro(Some(&about::Intro {
            text: "Hi".into(),
            ..Default::default()
        }));
        assert_eq!(own.parts.len(), 2);
    }
}
