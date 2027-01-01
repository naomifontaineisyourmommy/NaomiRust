//! Cards put together of parts (`HistoryView::MediaGeneric`): giveaways and their
//! winners in a bubble, service messages and the greetings of empty chats.

use tdr_data::media::{GiveawayView, MediaView, PhotoRef, WinnersView};
use tdr_data::tdr_tl::enums;

use super::*;

/// What a message shows besides its media.
#[derive(Debug, Clone, PartialEq)]
pub enum MessageCard {
    Parts(Card),
    /// Who marked tasks of a checklist as done.
    People(Vec<CardPeer>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CardPeer {
    pub key: PeerKey,
    pub name: String,
    pub author: Author,
}

impl CardPeer {
    pub fn of(store: &Storage, key: PeerKey) -> Self {
        Self {
            key,
            name: peer_name(store, key),
            author: author_of(store, key),
        }
    }
}

/// What a click on a part does.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// How the giveaway works, or how it ended.
    Giveaway,
    Message(PeerKey, i32),
    Premium,
    /// Sends the greeting sticker.
    Greet,
    /// What it leads to can't be opened yet.
    Later(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Sticker {
    /// One of ours, by its name.
    Local(&'static str),
    /// A box of Premium for so many months, or of Stars.
    Months(i64),
    Stars(i64),
    /// The greeting: the chat's own, or one of the usual ones.
    Hello(Option<i64>),
}

/// Left, top, right, bottom.
pub type Margins = [f32; 4];

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Sticker {
        what: Sticker,
        size: f32,
        pad: Margins,
        /// Its text, and whether it is an amount of Stars.
        badge: Option<(String, bool)>,
        act: Option<Act>,
    },
    /// A round picture.
    Photo(PhotoRef, f32),
    /// A userpic in the ring of an unread story.
    Story(Author),
    /// An icon in a circle: a lock, or messages that cost Stars.
    Lock {
        messages: bool,
    },
    Text {
        /// `**bold**`; what `act` is for stands in `[[...]]`.
        text: String,
        pad: Margins,
        left: bool,
        opacity: f32,
        act: Option<Act>,
    },
    /// A word with lines at its sides.
    With(&'static str),
    Peers(Vec<CardPeer>),
    /// Names and values; `true`: side by side, each over its value.
    Table(Vec<(String, String)>, bool),
    Button(&'static str, Act),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub parts: Vec<Part>,
    pub width: f32,
    /// A button over the bubble's bottom.
    pub button: Option<(&'static str, Act)>,
}

pub fn text(text: impl Into<String>, pad: Margins) -> Part {
    Part::Text {
        text: text.into(),
        pad,
        left: false,
        opacity: 1.,
        act: None,
    }
}

const TITLE: Margins = [11., 16., 11., 4.];
const PRIZES: Margins = [11., 0., 11., 0.];
const PARTICIPANTS: Margins = [11., 0., 11., 6.];
const NO_COUNTRIES: Margins = [11., 6., 11., 4.];
const END: Margins = [11., 0., 11., 16.];
const WIDTH: f32 = 292.;

fn badge(stars: i64, quantity: i32) -> Option<(String, bool)> {
    Some(match stars {
        0 => (format!("x{quantity}"), false),
        n => (n.to_string(), true),
    })
}

/// `GiftDuration`.
fn duration(months: i32) -> String {
    match (months / 12, months % 12) {
        (1, 0) => "for 1 year".into(),
        (y, 0) if y > 0 => format!("for {y} years"),
        _ if months == 1 => "for 1 month".into(),
        _ => format!("for {months} months"),
    }
}

/// `langDateTime`.
fn date_time(date: i32) -> String {
    let Some(at) = present::local(date) else {
        return String::new();
    };
    let this_year = present::local(chrono::Utc::now().timestamp() as i32)
        .is_none_or(|now| chrono::Datelike::year(&now) == chrono::Datelike::year(&at));
    let day = at.format(if this_year { "%b %-d" } else { "%b %-d, %Y" });
    format!("{day} at {}", present::message_time(date))
}

fn many(n: i64, one: &str, others: &str) -> String {
    if n == 1 { one } else { others }.to_string()
}

/// `GenerateGiveawayStart`. `groups`: which of the channels are groups.
fn start(g: &GiveawayView, peers: Vec<CardPeer>, groups: &[bool], countries: &[String]) -> Card {
    let one = g.quantity == 1;
    let what = match g.stars {
        0 => Sticker::Months(g.months.into()),
        n => Sticker::Stars(n),
    };
    let mut parts = vec![
        Part::Sticker {
            what,
            size: 140.,
            pad: [14., -2., 14., 14.],
            badge: badge(g.stars, g.quantity),
            act: None,
        },
        text(
            many(
                g.quantity.into(),
                "**Giveaway Prize**",
                "**Giveaway Prizes**",
            ),
            TITLE,
        ),
    ];
    if !g.prize.is_empty() {
        parts.push(text(format!("**{}** {}", g.quantity, g.prize), PRIZES));
        parts.push(Part::With("with"));
    }
    parts.push(text(
        if g.stars != 0 {
            let amount = format!("**{} {}**", g.stars, many(g.stars, "Star", "Stars"));
            if one {
                format!("{amount} will be distributed to the **1** winner.")
            } else {
                format!("{amount} will be distributed among {} winners.", g.quantity)
            }
        } else {
            format!(
                "**{}** Telegram Premium {} {}.",
                g.quantity,
                many(g.quantity.into(), "Subscription", "Subscriptions"),
                duration(g.months)
            )
        },
        PRIZES,
    ));
    parts.push(text("**Participants**", TITLE));
    let (any_group, any_channel) = (groups.contains(&true), groups.contains(&false));
    let several = peers.len() != 1;
    let places = match (any_group, any_channel, several) {
        (true, true, _) => "groups and channels",
        (true, false, true) => "groups",
        (true, false, false) => "group",
        (false, _, true) => "channels",
        (false, _, false) => "channel",
    };
    parts.push(text(
        if g.only_new {
            let after = if any_group { "date" } else { "announcement" };
            format!("All users who joined the {places} below after this {after}:")
        } else {
            let who = if any_group { "members" } else { "subscribers" };
            format!("All {who} of the {places}:")
        },
        PARTICIPANTS,
    ));
    parts.push(Part::Peers(peers));
    if let Some((last, head)) = countries.split_last() {
        let list = if head.is_empty() {
            last.clone()
        } else {
            format!("{} and {last}", head.join(", "))
        };
        parts.push(text(format!("from {list}"), PRIZES));
    }
    parts.push(text(
        "**Winners Selection Date**",
        if countries.is_empty() {
            NO_COUNTRIES
        } else {
            PRIZES
        },
    ));
    parts.push(text(date_time(g.until), END));
    Card {
        parts,
        width: WIDTH,
        button: Some(("LEARN MORE", Act::Giveaway)),
    }
}

/// `GenerateGiveawayResults`.
fn results(r: &WinnersView, peers: Vec<CardPeer>) -> Card {
    let one = r.count == 1;
    let more = r.count - peers.len() as i32;
    let mut parts = vec![
        Part::Sticker {
            what: Sticker::Local("winners"),
            size: 112.,
            pad: [14., 23., 14., 14.],
            badge: badge(r.stars, r.count),
            act: None,
        },
        text(
            many(
                r.count.into(),
                "**Winner Selected!**",
                "**Winners Selected!**",
            ),
            TITLE,
        ),
        Part::Text {
            text: format!(
                "**{}** {} of the [[Giveaway]] {} randomly selected by Telegram.",
                r.count,
                many(r.count.into(), "winner", "winners"),
                many(r.count.into(), "was", "were"),
            ),
            pad: PRIZES,
            left: false,
            opacity: 1.,
            act: Some(Act::Message(PeerKey::channel(r.channel), r.launch)),
        },
        text(many(r.count.into(), "**Winner**", "**Winners**"), TITLE),
        Part::Peers(peers),
    ];
    if more > 0 {
        parts.push(text(format!("**and {more} more!**"), NO_COUNTRIES));
    }
    let stars = format!("{} {}", r.stars, many(r.stars, "Star", "Stars"));
    parts.push(text(
        match (r.stars != 0, one) {
            (true, true) => format!("The winner received {stars}."),
            (true, false) => format!("All winners received {stars} in total."),
            _ if r.unclaimed > 0 => "Some winners couldn't be selected.".into(),
            (false, true) => "The winner received their gift link in a private message.".into(),
            (false, false) => "All winners received gift links in private messages.".into(),
        },
        END,
    ));
    Card {
        parts,
        width: WIDTH,
        button: Some(("LEARN MORE", Act::Giveaway)),
    }
}

pub(super) fn demo_start(g: &GiveawayView, peers: Vec<CardPeer>) -> Card {
    let groups = [false, true, true];
    start(g, peers, &groups, &[])
}

pub(super) fn demo_results(r: &WinnersView, peers: Vec<CardPeer>) -> Card {
    results(r, peers)
}

fn is_group(store: &Storage, channel: i64) -> bool {
    (store.peer(PeerKey::channel(channel)).ok().flatten())
        .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Group)
}

/// The card of a message's media.
pub(super) fn of_media(store: &Storage, view: &MediaView) -> Option<MessageCard> {
    Some(match view {
        MediaView::Giveaway(g) => {
            let peers = (g.channels.iter())
                .map(|id| CardPeer::of(store, PeerKey::channel(*id)))
                .collect();
            let groups: Vec<bool> = g.channels.iter().map(|id| is_group(store, *id)).collect();
            let list = tdr_data::countries::fallback();
            let countries: Vec<String> = (g.countries.iter())
                .filter_map(|iso| tdr_data::countries::by_iso2(&list, iso))
                .map(|c| format!("{}\u{a0}{}", flag(&c.iso2), c.name))
                .collect();
            MessageCard::Parts(start(g, peers, &groups, &countries))
        }
        MediaView::Winners(r) => {
            let peers = (r.winners.iter())
                .map(|id| CardPeer::of(store, PeerKey::user(*id)))
                .collect();
            MessageCard::Parts(results(r, peers))
        }
        MediaView::Todo(todo) => {
            let mut keys: Vec<PeerKey> = todo.items.iter().filter_map(|t| t.done_by).collect();
            keys.sort_unstable();
            keys.dedup();
            MessageCard::People(keys.iter().map(|k| CardPeer::of(store, *k)).collect())
        }
        _ => return None,
    })
}

/// A country's flag emoji by its ISO code.
pub(super) fn flag(iso2: &str) -> String {
    (iso2.bytes())
        .filter(u8::is_ascii_uppercase)
        .filter_map(|b| char::from_u32(0x1F1E6 + u32::from(b - b'A')))
        .collect()
}

/// "About this giveaway" / "Giveaway ended" (`GiveawayInfoBox`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GiveawayInfo {
    pub title: &'static str,
    /// The plate at the top: whether something was won there.
    pub plate: Option<(String, bool)>,
    /// Paragraphs, `**bold**`.
    pub text: Vec<String>,
    /// The prizes were taken back.
    pub cancelled: Option<&'static str>,
}

/// What is known about a giveaway from its message.
struct About {
    stars: i64,
    months: i32,
    /// Of winners.
    quantity: i32,
    prize: String,
    until: i32,
    only_new: bool,
    /// More channels than one.
    many: bool,
    channel: String,
    group: bool,
}

/// `langDayOfMonthFull`.
fn day(date: i32) -> String {
    present::local(date).map_or_else(String::new, |at| at.format("%B %-d").to_string())
}

fn info_of(
    about: &About,
    info: &enums::payments::GiveawayInfo,
    name: impl Fn(i64) -> (String, bool),
) -> GiveawayInfo {
    use enums::payments::GiveawayInfo as I;
    let channel = format!("**{}**", about.channel);
    let group = about.group;
    let (finished, refunded, start, won, activated, count) = match info {
        I::GiveawayInfo(i) => (false, false, i.start_date, None, 0, about.quantity),
        I::Results(r) => (
            true,
            r.refunded,
            r.start_date,
            (r.winner || r.gift_code_slug.is_some()).then(|| r.stars_prize.unwrap_or(0)),
            r.activated_count.unwrap_or(0),
            r.winners_count,
        ),
    };
    let mut out = GiveawayInfo {
        title: if finished {
            "Giveaway ended"
        } else {
            "About this giveaway"
        },
        ..GiveawayInfo::default()
    };
    if finished && !refunded {
        out.plate = Some(match won {
            None => ("You didn't win a prize in this giveaway.".into(), false),
            Some(0) => ("You won a prize in this giveaway 🏆".into(), true),
            Some(n) => {
                let coin = many(n, "Star", "Stars");
                (format!("You won {n} {coin} in this giveaway 🏆"), true)
            }
        });
    }
    let whom = if group { "members" } else { "followers" };
    let what = if about.stars != 0 {
        format!(
            "**{} {}**",
            present::count_decimal(about.stars.clamp(0, i32::MAX.into()) as i32),
            many(about.stars, "Star", "Stars")
        )
    } else {
        format!(
            "**{} Telegram Premium** {} {}",
            about.quantity,
            many(about.quantity.into(), "subscription", "subscriptions"),
            duration(about.months)
        )
    };
    let was = if finished { "was" } else { "is" };
    out.text.push(format!(
        "This giveaway {was} sponsored by the admins of {channel}, who acquired {what} for its {whom}."
    ));
    if !about.prize.is_empty() {
        let (prize, these) = if about.quantity == 1 {
            ("prize", "this prize")
        } else {
            ("prizes", "these prizes")
        };
        out.text.push(format!(
            "{channel} also included **{} {}** in the {prize}. Admins of the {} are responsible \
             for delivering {these}.",
            about.quantity,
            about.prize,
            if group { "group" } else { "channel" }
        ));
    }
    let others = " and other listed groups and channels";
    let winners = {
        let n = present::count_decimal(count);
        let others = if about.many { others } else { "" };
        if about.only_new {
            let users = many(count.into(), "user", "users");
            format!(
                "{n} random {users} that joined {channel}{others} after **{}**",
                day(start)
            )
        } else {
            let who = match (group, count == 1) {
                (true, true) => "member",
                (true, false) => "members",
                (false, true) => "subscriber",
                (false, false) => "subscribers",
            };
            format!("{n} random {who} of {channel}{others}")
        }
    };
    let selects = if finished {
        "Telegram automatically selected"
    } else {
        "Telegram will automatically select"
    };
    let mut when = format!("On **{}**, {selects} {winners}.", day(about.until));
    if activated > 0 {
        when.push_str("\n\n");
        when.push_str(&if activated == 1 {
            "**1** winner already used their gift link.".to_string()
        } else {
            format!("**{activated}** of the winners already used their gift links.")
        });
    }
    out.text.push(when);
    if refunded {
        out.cancelled = Some(if group {
            "The group canceled the prizes by refunding the payment for them."
        } else {
            "The channel canceled the prizes by refunding the payment for them."
        });
    } else if let I::GiveawayInfo(i) = info
        && !i.preparing_results
    {
        out.text.push(if let Some(id) = i.admin_disallowed_chat_id {
            let (name, group) = name(id);
            let what = if group {
                "participating group"
            } else {
                "a participating channel"
            };
            format!(
                "You are not eligible to participate in this giveaway because you are an admin \
                 of {what} (**{name}**)."
            )
        } else if let Some(date) = i.joined_too_early_date {
            let what = if group { "group" } else { "channel" };
            format!(
                "You are not eligible to participate in this giveaway because you joined this \
                 {what} on **{}**, which is before the giveaway started.",
                day(date)
            )
        } else if i.disallowed_country.is_some() {
            "You are not eligible to participate in this giveaway because your country is not \
             included in the terms of the giveaway."
                .into()
        } else if i.participating {
            let more = if about.many {
                " (and other listed groups and channels)"
            } else {
                ""
            };
            format!(
                "You are participating in this giveaway because you joined the channel \
                 {channel}{more}."
            )
        } else {
            let (the, more) = if about.many {
                ("channel", others)
            } else {
                ("the channel", "")
            };
            format!(
                "To take part in this giveaway please join {the} {channel}{more} before **{}**.",
                day(about.until)
            )
        });
    }
    out
}

/// `GiveawayInfoBox` for the message that shows the giveaway or its winners.
pub(super) fn giveaway_info(
    store: &Storage,
    (peer, id): (PeerKey, i32),
    info: &enums::payments::GiveawayInfo,
) -> Option<GiveawayInfo> {
    let row = store.message(peer, id).ok().flatten()?;
    let of = |channel: i64| (peer_name(store, PeerKey::channel(channel)), channel);
    let (stars, months, quantity, prize, until, only_new, many, (name, channel)) =
        match tdr_data::media::of_message(&row.raw)? {
            MediaView::Giveaway(g) => (
                g.stars,
                g.months,
                g.quantity,
                g.prize,
                g.until,
                g.only_new,
                g.channels.len() > 1,
                of(*g.channels.first()?),
            ),
            MediaView::Winners(r) => (
                r.stars,
                r.months,
                r.count,
                r.prize,
                r.until,
                r.only_new,
                r.more_channels > 0,
                of(r.channel),
            ),
            _ => return None,
        };
    let about = About {
        stars,
        months,
        quantity,
        prize,
        until,
        only_new,
        many,
        channel: name,
        group: is_group(store, channel),
    };
    Some(info_of(&about, info, |id| {
        (peer_name(store, PeerKey::channel(id)), is_group(store, id))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(card: &Card) -> Vec<&str> {
        (card.parts.iter())
            .filter_map(|p| match p {
                Part::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn giveaway() -> GiveawayView {
        GiveawayView {
            channels: vec![1],
            countries: Vec::new(),
            prize: String::new(),
            quantity: 10,
            months: 3,
            stars: 0,
            until: 0,
            only_new: false,
        }
    }

    #[test]
    fn a_giveaway_says_who_takes_part() {
        let card = start(&giveaway(), Vec::new(), &[false], &[]);
        assert!(texts(&card).contains(&"**10** Telegram Premium Subscriptions for 3 months."));
        let g = GiveawayView {
            stars: 500,
            quantity: 1,
            only_new: true,
            prize: "apple".into(),
            ..giveaway()
        };
        let countries = ["A", "B", "C"].map(String::from);
        let card = start(&g, Vec::new(), &[false, true], &countries);
        let texts = texts(&card);
        assert!(texts.contains(&"**500 Stars** will be distributed to the **1** winner."));
        assert!(
            texts.contains(&"All users who joined the groups and channels below after this date:")
        );
        assert!(texts.contains(&"from A, B and C"));
        assert!(card.parts.contains(&Part::With("with")));
    }

    #[test]
    fn flags_and_durations() {
        assert_eq!(flag("FR"), "🇫🇷");
        assert_eq!(duration(1), "for 1 month");
        assert_eq!(duration(6), "for 6 months");
        assert_eq!(duration(12), "for 1 year");
    }

    #[test]
    fn a_lost_giveaway_says_so() {
        let about = About {
            stars: 100,
            months: 0,
            quantity: 3,
            prize: String::new(),
            until: 0,
            only_new: false,
            many: true,
            channel: "News".into(),
            group: false,
        };
        let info = enums::payments::GiveawayInfo::Results(Box::new(
            tdr_data::tdr_tl::types::payments::GiveawayInfoResults {
                winner: false,
                refunded: false,
                start_date: 0,
                gift_code_slug: None,
                stars_prize: None,
                finish_date: 0,
                winners_count: 3,
                activated_count: None,
            },
        ));
        let out = info_of(&about, &info, |_| (String::new(), false));
        assert_eq!(out.title, "Giveaway ended");
        assert!(!out.plate.unwrap().1);
        assert!(out.text[1].contains("3 random subscribers of **News** and other listed"));
    }
}
