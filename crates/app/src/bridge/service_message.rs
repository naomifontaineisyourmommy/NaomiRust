//! Service messages about payments, giveaways, themes, checklists and the like:
//! their texts (`HistoryItem::setServiceMessageByAction`) and the cards some of
//! them are (`HistoryView::ServiceBox`, `MediaGeneric`).

use tdr_data::gift_message::Price;
use tdr_data::media::PhotoRef;
use tdr_data::service_action::Action;

use super::card::{Act, Card, Part, Sticker};
use super::gift_message::cost;
use super::*;

/// The picture at a card's top.
enum CardPicture {
    /// A suggested profile photo.
    Photo(PhotoRef),
    /// Who mentioned us in a story, in a ring.
    Story(Author),
    Cake,
}

/// A paragraph and how it stands.
#[derive(Default)]
struct CardText {
    text: String,
    left: bool,
    bullet: bool,
    faded: bool,
}

#[derive(Default)]
struct ServiceCard {
    picture: Option<CardPicture>,
    texts: Vec<CardText>,
    /// Names over their values, side by side (`BirthdayTable`).
    table: Vec<(&'static str, String)>,
    /// What its button says; nothing here opens what it leads to yet.
    button: Option<&'static str>,
}

impl ServiceCard {
    fn parts(self) -> Card {
        let (round, cake) = match &self.picture {
            Some(CardPicture::Cake) => (false, true),
            Some(_) => (true, false),
            None => (false, false),
        };
        let mut parts = Vec::new();
        parts.extend(self.picture.map(|picture| match picture {
            CardPicture::Photo(photo) => Part::Photo(photo, 100.),
            CardPicture::Story(author) => Part::Story(author),
            CardPicture::Cake => Part::Sticker {
                what: Sticker::Local("cake"),
                size: 96.,
                pad: [10., 16., 10., 4.],
                badge: None,
                act: None,
            },
        }));
        let count = self.texts.len();
        for (i, text) in self.texts.into_iter().enumerate() {
            let pad = if round {
                [12., 24., 12., 5.]
            } else if cake {
                [10., 4., 10., 8.]
            } else {
                [
                    if text.bullet { 32. } else { 16. },
                    if i == 0 { 16. } else { 4. },
                    16.,
                    match (i, i + 1 == count) {
                        (_, true) => 16.,
                        (0, _) => 6.,
                        _ => 4.,
                    },
                ]
            };
            let dot = if text.bullet { "• " } else { "" };
            parts.push(Part::Text {
                text: format!("{dot}{}", text.text),
                pad,
                left: text.left,
                opacity: if text.faded { 0.7 } else { 1. },
                act: None,
            });
        }
        if !self.table.is_empty() {
            let rows = self.table.into_iter();
            let rows = rows.map(|(name, value)| (name.to_string(), value));
            parts.push(Part::Table(rows.collect(), true));
        }
        parts.extend(self.button.map(|label| {
            let about = match label {
                "View Story" => "Stories can't be opened yet.",
                "View Photo" => "Photos can't be opened yet.",
                _ => "This can't be changed here yet.",
            };
            Part::Button(label, Act::Later(about))
        }));
        Card {
            parts,
            width: if round {
                224.
            } else if cake {
                236.
            } else {
                272.
            },
            button: None,
        }
    }
}

fn centered(text: &str) -> CardText {
    CardText {
        text: text.to_string(),
        ..CardText::default()
    }
}

fn counted(count: i64, one: &str, many: &str) -> String {
    let n = present::count_decimal(count.clamp(0, i32::MAX.into()) as i32);
    format!("{n} {}", if count == 1 { one } else { many })
}

fn stars(count: i64) -> String {
    counted(count, "Star", "Stars")
}

/// "a, b and c" (`lng_action_add_users_and_one`, `..._and_last`).
fn joined(list: &[String]) -> String {
    match list {
        [] => String::new(),
        [one] => one.clone(),
        [head @ .., last] => format!("{} and {last}", head.join(", ")),
    }
}

/// `ComposeTodoTasksList`.
fn tasks(names: &[String], count: usize) -> String {
    const MOST: usize = 5;
    if names.is_empty() || names.len() > MOST || names.len() < count {
        return match count.max(names.len()) {
            1 => "task".into(),
            n => format!("{n} tasks"),
        };
    }
    joined(&names.iter().map(|n| format!("\"{n}\"")).collect::<Vec<_>>())
}

/// `prepareCallScheduledText`'s date.
fn scheduled(date: i32, now: chrono::NaiveDate) -> String {
    let Some(at) = present::local(date) else {
        return String::new();
    };
    let time = present::message_time(date);
    let day = at.date_naive();
    if day == now {
        format!("today at {time}")
    } else if now.succ_opt() == Some(day) {
        format!("tomorrow at {time}")
    } else {
        format!("{} at {time}", at.format("%B %-d"))
    }
}

/// `TonConnectTopicPhrase`.
fn ton_connect(topic: &str, app: &str) -> String {
    if app.is_empty() {
        return "A connected app sent a request".into();
    }
    match topic {
        "sendTransaction" => format!("{app} asks you to send a transaction"),
        "signData" => format!("{app} asks you to sign data"),
        "signMessage" => format!("{app} asks you to sign a message"),
        "disconnect" => format!("{app} asks to disconnect"),
        _ => format!("{app} sent a request"),
    }
}

/// Who did it, where.
struct Told<'a> {
    store: &'a Storage,
    chat: PeerKey,
    from: PeerKey,
    me: PeerKey,
    out: bool,
}

impl<'a> Told<'a> {
    fn new(store: &'a Storage, m: &MessageRow) -> Self {
        let me = PeerKey::user(store.meta_i64("self_id").ok().flatten().unwrap_or(0));
        Self {
            store,
            chat: m.peer,
            from: if m.out { me } else { m.from.unwrap_or(m.peer) },
            me,
            out: m.out,
        }
    }

    fn ours(&self) -> bool {
        self.from == self.me
    }

    fn other(&self) -> PeerKey {
        if self.ours() { self.chat } else { self.from }
    }

    fn from(&self) -> String {
        marked_name(self.store, self.from)
    }

    /// The first name, a link to its owner.
    fn short(&self, key: PeerKey) -> String {
        marked(key, &short_name(self.store, key, 0))
    }

    /// The same as plain text.
    fn plain(&self, key: PeerKey) -> String {
        short_name(self.store, key, 0)
    }

    fn name(&self, key: PeerKey) -> String {
        marked_name(self.store, key)
    }

    /// The message this one answers.
    fn replied(&self, id: Option<i32>) -> Option<tdr_data::media::MediaView> {
        let row = self.store.message(self.chat, id?).ok().flatten()?;
        tdr_data::media::of_message(&row.raw)
    }

    fn who(&self, ours: &str, theirs: &str) -> String {
        if self.ours() {
            ours.to_string()
        } else {
            format!("{} {theirs}", self.from())
        }
    }
}

pub(super) fn text(
    store: &Storage,
    m: &MessageRow,
    action: &Action,
    reply: Option<&describe::ReplyTo>,
    is_channel: bool,
) -> String {
    let told = Told::new(store, m);
    let replied = || told.replied(reply.and_then(|r| r.msg_id));
    match action {
        Action::Paid {
            cost: price,
            recurring_init,
            recurring_used,
        } => {
            let amount = cost(price);
            let title = match replied() {
                Some(tdr_data::media::MediaView::Invoice { title, .. }) => title,
                _ => String::new(),
            };
            if title.is_empty() && *recurring_used {
                return format!("You were charged {amount} via recurring payment");
            }
            let user = peer_name(store, told.chat);
            let what = match title.as_str() {
                "" => String::new(),
                title => format!(" for {title}"),
            };
            let more = if *recurring_init {
                " and allowed future recurring payments"
            } else {
                ""
            };
            format!("You successfully transferred {amount} to {user}{what}{more}")
        }
        Action::BotPaid {
            cost: price,
            recurring,
        } => format!(
            "Bot connected to this account received {}{}",
            cost(price),
            if *recurring {
                " via recurring payment"
            } else {
                ""
            }
        ),
        Action::Refunded { peer, cost: price } => {
            format!("{} refunded {}", told.name(*peer), cost(price))
        }
        Action::Documents(list) => format!(
            "{} received the following documents: {}",
            told.name(told.chat),
            list.join(", ")
        ),
        Action::Proximity { from, to, meters } => {
            let distance = if *meters >= 1000 {
                format!("{} km", f64::from(10 * (meters / 10)) / 1000.)
            } else {
                counted(i64::from(*meters), "meter", "meters")
            };
            if *from == told.me {
                format!("You are now within {distance} from {}", told.name(*to))
            } else if *to == told.me {
                format!("{} is now within {distance} from you", told.name(*from))
            } else {
                let (from, to) = (told.name(*from), told.name(*to));
                format!("{from} is now within {distance} from {to}")
            }
        }
        Action::CallScheduled { date } => {
            let when = scheduled(*date, chrono::Local::now().date_naive());
            if is_channel {
                format!("Live stream scheduled for {when}")
            } else {
                format!("{} scheduled a video chat for {when}", told.from())
            }
        }
        Action::Theme(emoji) if emoji.is_empty() => {
            told.who("You disabled the chat theme", "disabled the chat theme")
        }
        Action::Theme(emoji) => told.who(
            &format!("You changed the chat theme to {emoji}"),
            &format!("changed the chat theme to {emoji}"),
        ),
        Action::GiftTheme(name) => told.who(
            &format!("You set {name} as a new theme for this chat."),
            &format!("set {name} as a new theme for this chat."),
        ),
        Action::WebViewData(text) => {
            format!("Data from the \"{text}\" button was transferred to the bot.")
        }
        Action::SuggestedPhoto { .. } => suggested_photo(&told, &told.short(told.other())),
        Action::SharedPeers(peers) => {
            let names: Vec<String> = peers.iter().map(|p| told.name(*p)).collect();
            format!(
                "You shared {} with {}",
                joined(&names),
                told.name(told.chat)
            )
        }
        Action::Wallpaper { same, both, .. } => match (told.ours(), same) {
            (true, false) if *both => {
                format!(
                    "You set a new wallpaper for {} and you.",
                    told.short(told.chat)
                )
            }
            (true, false) => "You set a new wallpaper for this chat".into(),
            (true, true) => "You set the same wallpaper as your chat partner".into(),
            (false, _) => format!(
                "{} set {} wallpaper for this chat",
                told.short(told.from),
                if *same { "the same" } else { "a new" }
            ),
        },
        Action::GiveawayLaunch { stars: count } => {
            let group = !is_channel;
            let (from, whom) = (told.from(), if group { "members" } else { "followers" });
            if *count > 0 {
                return format!(
                    "{from} just started a giveaway of {} to its {whom}.",
                    stars(*count)
                );
            }
            let to = if group { "to" } else { "for" };
            format!(
                "{from} just started a giveaway of Telegram Premium subscriptions {to} its {whom}."
            )
        }
        Action::GiveawayResults {
            stars,
            winners,
            unclaimed,
        } => giveaway_results(*stars, *winners, *unclaimed),
        Action::MessagesRefunded { stars: count } => {
            if told.ours() {
                let to = told.short(told.chat);
                format!("You refunded {} to {to}", stars(*count))
            } else {
                format!(
                    "{} refunded {} to you",
                    told.short(told.from),
                    stars(*count)
                )
            }
        }
        Action::MessagesPrice {
            stars: count,
            broadcast,
        } => match (is_channel, *count) {
            (true, n) if n > 0 => {
                format!("Channel allows Direct Messages for {} each.", stars(n))
            }
            (true, _) if *broadcast => "Channel enabled Direct Messages.".into(),
            (true, _) => "Channel disabled Direct Messages.".into(),
            (false, 0) => "Messages are now free in this group.".into(),
            (false, n) => format!("Messages now cost {} each in this group.", stars(n)),
        },
        Action::TodoDone {
            completed,
            incompleted,
        } => {
            let (ids, done) = if completed.is_empty() {
                (incompleted, "not done")
            } else {
                (completed, "done")
            };
            let names = match replied() {
                Some(tdr_data::media::MediaView::Todo(todo)) => (ids.iter())
                    .filter_map(|id| todo.items.iter().find(|t| t.id == *id))
                    .map(|t| t.text.clone())
                    .collect(),
                _ => Vec::new(),
            };
            let what = tasks(&names, ids.len());
            told.who(
                &format!("You marked {what} as {done}."),
                &format!("marked {what} as {done}."),
            )
        }
        Action::TodoAppended(names) => {
            let what = tasks(names, names.len());
            told.who(
                &format!("You added {what} to the list."),
                &format!("added {what} to the list."),
            )
        }
        Action::PostDecision {
            rejected, too_low, ..
        } => match (rejected, too_low) {
            (true, _) => "The post was rejected.".into(),
            (_, true) => "Transaction failed.".into(),
            _ => "Agreement reached!".into(),
        },
        Action::PostPaid(price) => format!(
            "{} has received {} for publishing post.",
            told.short(told.from),
            cost(price)
        ),
        Action::PostRefunded { by_payer: true } => {
            "User refunded the Stars so that post was deleted.".into()
        }
        Action::PostRefunded { by_payer: false } => {
            "Admin deleted the post early so that the price was refunded to the user.".into()
        }
        Action::SuggestedBirthday { .. } => birthday(&told, &told.short(told.other())),
        Action::NewCreator {
            user,
            pending: true,
        } => format!(
            "{} will become the new main admin in 7 days if {} does not return.",
            told.name(PeerKey::user(*user)),
            told.from()
        ),
        Action::NewCreator { user, .. } => format!(
            "{} made {} the new main admin of the group.",
            told.from(),
            told.name(PeerKey::user(*user))
        ),
        Action::NoForwards { was, now } if was == now => {
            "Sharing in this chat is still disabled".into()
        }
        Action::NoForwards { now, .. } => {
            let what = if *now { "disabled" } else { "enabled" };
            let what = format!("{what} sharing in this chat");
            told.who(&format!("You {what}"), &what)
        }
        Action::NoForwardsRequest { expired: true } => "Sharing enable request has expired".into(),
        Action::NoForwardsRequest { .. } => told.who(
            "You requested to enable sharing in this chat, which includes:",
            "would like to enable sharing in this chat, which includes:",
        ),
        Action::PollAnswer { text, added } => {
            let what = if *added {
                format!("added \"{text}\" to the poll.")
            } else {
                format!("removed \"{text}\" from the poll.")
            };
            told.who(&format!("You {what}"), &what)
        }
        Action::ManagedBot(bot) => format!(
            "{} created a bot {}.",
            told.from(),
            told.name(PeerKey::user(*bot))
        ),
        Action::Grams {
            nanos,
            address,
            comment,
            ..
        } => {
            let amount = cost(&Price::Grams(*nanos));
            let known = told.other().kind == PeerKind::User
                && told.chat != PeerKey::user(tdr_data::SERVICE_NOTIFICATIONS_ID);
            let who = match known {
                true => told.short(told.other()),
                false => address.clone(),
            };
            let text = match (told.out, who.is_empty() || !known) {
                (true, true) => format!("You sent {amount}"),
                (false, true) => format!("You received {amount}"),
                (true, false) => format!("You sent {amount} to {who}"),
                (false, false) => format!("{who} sent you {amount}"),
            };
            match comment.as_str() {
                "" => text,
                comment => format!("{text}: {comment}"),
            }
        }
        Action::TonConnect {
            accepted,
            declined,
            expires,
            topic,
            app,
        } => {
            let from = match app.as_str() {
                "" => String::new(),
                app => format!(" from {app}"),
            };
            if *accepted {
                format!("The request{from} was accepted")
            } else if *declined {
                format!("The request{from} was declined")
            } else if *expires != 0 && i64::from(*expires) <= chrono::Utc::now().timestamp() {
                format!("The request{from} has expired")
            } else {
                ton_connect(topic, app)
            }
        }
        Action::FreeMessagesLink => told.who(
            "You started a chat via a free messages link",
            "started a chat via your free messages link",
        ),
        Action::OnchainOffer {
            name,
            nanos,
            buyer,
            accepted,
            declined,
            cancelled,
            expired,
            ..
        } => {
            let amount = cost(&Price::Grams(*nanos));
            if *accepted {
                let did = if *buyer { "bought" } else { "sold" };
                return format!("You {did} {name} for {amount}.");
            }
            let offer = if *buyer {
                format!("You offered {amount} for {name}.")
            } else {
                format!("You were offered {amount} for {name}.")
            };
            let end = match (declined, cancelled, expired) {
                (true, _, _) if *buyer => " The offer was declined.",
                (true, _, _) => " You declined the offer.",
                (_, true, _) => " The offer was withdrawn.",
                (_, _, true) => " The offer has expired.",
                _ => "",
            };
            format!("{offer}{end}")
        }
        Action::BotInvite(inviter) => {
            let inviter = told.name(PeerKey::user(*inviter));
            if told.ours() || told.from != told.chat {
                format!("{} was invited by {inviter}.", told.from())
            } else {
                format!("{inviter} invited you to this bot.")
            }
        }
    }
}

fn suggested_photo(told: &Told, name: &str) -> String {
    if told.ours() {
        format!("You suggested this photo for {name}'s Telegram profile.")
    } else {
        format!("{name} suggests this photo for your Telegram profile.")
    }
}

fn birthday(told: &Told, name: &str) -> String {
    if told.ours() {
        format!("You suggest {name} add a date of birth:")
    } else {
        format!("{name} suggests you add your date of birth:")
    }
}

fn giveaway_results(stars: bool, winners: i32, unclaimed: i32) -> String {
    let got = if stars {
        "received their prize."
    } else {
        "received private messages with giftcodes."
    };
    let (who, were) = match (winners, unclaimed) {
        (0, _) => return "No winners of the giveaway could be selected.".into(),
        (_, n) if n > 0 => ("Some winners".to_string(), "were"),
        (1, _) => ("1 winner".into(), "was"),
        (n, _) => (format!("{} winners", present::count_decimal(n)), "were"),
    };
    format!("{who} of the giveaway {were} randomly selected by Telegram and {got}")
}

/// The card in place of the text, for those shown as one.
pub(super) fn card(store: &Storage, m: &MessageRow, action: &describe::Service) -> Option<Card> {
    let describe::Service::Action(action) = action else {
        return None;
    };
    let told = Told::new(store, m);
    let card = match action.as_ref() {
        Action::SuggestedPhoto {
            photo: Some(photo), ..
        } => ServiceCard {
            picture: Some(CardPicture::Photo(photo.clone())),
            texts: vec![centered(&suggested_photo(&told, &told.plain(told.other())))],
            button: Some("View Photo"),
            ..ServiceCard::default()
        },
        Action::SuggestedBirthday { day, month, year } => {
            let month = chrono::NaiveDate::from_ymd_opt(2000, *month as u32, 1)
                .map(|d| d.format("%B").to_string())
                .unwrap_or_default();
            let mut table = vec![("Day", day.to_string()), ("Month", month)];
            table.extend(year.map(|y| ("Year", y.to_string())));
            ServiceCard {
                picture: Some(CardPicture::Cake),
                texts: vec![centered(&birthday(&told, &told.plain(told.other())))],
                table,
                button: (!told.ours()).then_some("View"),
            }
        }
        Action::NoForwardsRequest { expired: false } => {
            let title = if told.ours() {
                "You requested to enable sharing in this chat, which includes:".to_string()
            } else {
                format!(
                    "**{}** would like to enable sharing in this chat, which includes:",
                    told.plain(told.from)
                )
            };
            let mut texts = vec![centered(&title)];
            texts.extend(
                [
                    "Forwarding messages",
                    "Saving photos and videos",
                    "Copying messages",
                ]
                .map(|text| CardText {
                    left: true,
                    bullet: true,
                    ..centered(text)
                }),
            );
            ServiceCard {
                texts,
                ..ServiceCard::default()
            }
        }
        Action::PostDecision {
            rejected,
            too_low,
            comment,
            date,
            price,
        } => {
            let left = |text: String| CardText {
                left: true,
                ..centered(&text)
            };
            let channel = peer_name(store, told.chat);
            let in_stars = !matches!(price, Some(Price::Grams(_)));
            let coin = if in_stars { "Stars" } else { "Grams" };
            let texts = if *too_low {
                vec![centered(&format!(
                    "⚠️ **Transaction failed** because the user didn't have enough {coin}."
                ))]
            } else if *rejected {
                let what = if comment.is_empty() {
                    format!("❌ **{channel}** rejected the message.")
                } else {
                    format!("❌ **{channel}** rejected the message with the comment.")
                };
                let mut texts = vec![left(what)];
                if !comment.is_empty() {
                    texts.push(CardText {
                        left: true,
                        faded: true,
                        text: format!("\"{comment}\""),
                        ..CardText::default()
                    });
                }
                texts
            } else {
                let mut texts = vec![centered("🤝 **Agreement reached!**")];
                if let Some(date) = date {
                    texts.push(left(format!(
                        "📆 The post will be automatically published on **{channel}** **{}**.",
                        present::full_date_time(*date)
                    )));
                }
                if let Some(price) = price {
                    texts.push(left(format!("💰 The price is **{}**.", cost(price))));
                    let the = if in_stars { "the Stars" } else { "Grams" };
                    texts.push(left(format!(
                        "⌛️ **{channel}** will receive {the} once the post has been live for 24 hours."
                    )));
                    texts.push(left(format!(
                        "🔄 If **{channel}** removes the post before it has been live for 24 hours, \
                         {the} will be refunded."
                    )));
                }
                texts
            };
            ServiceCard {
                texts,
                ..ServiceCard::default()
            }
        }
        _ => return None,
    };
    Some(card.parts())
}

/// A mention in a story (`prepareStoryMentionText`, `HistoryView::StoryMention`).
pub(super) fn story_mention(store: &Storage, m: &MessageRow) -> (String, Card) {
    let told = |name: &str| {
        if m.out {
            format!("You mentioned {name} in a story")
        } else {
            format!("{name} mentioned you in a story")
        }
    };
    let name = short_name(store, m.peer, 0);
    let card = ServiceCard {
        picture: Some(CardPicture::Story(author_of(store, m.peer))),
        texts: vec![centered(&told(&format!("**{name}**")))],
        button: Some("View Story"),
        ..ServiceCard::default()
    };
    (told(&marked(m.peer, &name)), card.parts())
}

/// Of the demo.
pub(super) fn demo_mention(author: Author) -> Card {
    ServiceCard {
        picture: Some(CardPicture::Story(author)),
        texts: vec![centered("**Alice** mentioned you in a story")],
        button: Some("View Story"),
        ..ServiceCard::default()
    }
    .parts()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_of_a_giveaway() {
        assert_eq!(
            giveaway_results(true, 100, 0),
            "100 winners of the giveaway were randomly selected by Telegram and received their prize."
        );
        assert_eq!(
            giveaway_results(false, 1, 0),
            "1 winner of the giveaway was randomly selected by Telegram and received private \
             messages with giftcodes."
        );
        assert!(giveaway_results(true, 7, 3).starts_with("Some winners"));
        assert!(giveaway_results(true, 0, 3).starts_with("No winners"));
    }

    #[test]
    fn lists_of_tasks() {
        let names = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
        assert_eq!(tasks(&names(1), 1), "\"0\"");
        assert_eq!(tasks(&names(3), 3), "\"0\", \"1\" and \"2\"");
        assert_eq!(tasks(&[], 1), "task");
        assert_eq!(tasks(&names(1), 4), "4 tasks");
    }
}
