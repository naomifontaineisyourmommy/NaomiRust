//! Service messages about gifts: their texts (`HistoryItem::setServiceMessageByAction`)
//! and the cards under them (`HistoryView::PremiumGift`, `GenerateUniqueGiftMedia`).

use tdr_data::gift_message::{GiftMessage, Price, SavedAs, StarGift};
use tdr_data::gifts::Gift;

use super::*;

/// The picture on a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picture {
    Doc(i64),
    /// A gift box, of Telegram's sticker set.
    Months(i64),
    Stars(i64),
    Grams(i64),
}

/// What "View" shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    /// `OpenStarGiftLink`: asked for by its saved id or its link, else as it is here.
    Gift {
        gift: Box<Gift>,
        owner: PeerKey,
        saved: Option<SavedAs>,
        burned: bool,
    },
    /// `GiftedCreditsBox`; `peer` isn't known of an anonymous gift.
    Stars {
        count: i64,
        peer: Option<PeerKey>,
        received: bool,
    },
    Premium,
    /// A gift code.
    Link,
    Grams,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GiftCard {
    /// The text stands in a bubble over the card (`hideServiceText`).
    pub with_text: bool,
    pub title: String,
    /// Who follows the title, with the userpic.
    pub person: Option<(Author, String)>,
    /// Bold parts are marked.
    pub subtitle: Vec<(String, bool)>,
    pub button: &'static str,
    pub picture: Picture,
    /// The ribbon at the corner.
    pub tag: Option<String>,
    pub released_by: Option<(PeerKey, String)>,
    /// What was written with a collectible, by whom.
    pub comment: Option<(Option<Author>, String)>,
    pub open: Open,
}

impl GiftCard {
    pub fn unique(&self) -> Option<&tdr_data::gifts::Unique> {
        match &self.open {
            Open::Gift { gift, .. } => gift.unique.as_ref(),
            _ => None,
        }
    }
}

fn counted(count: i64, one: &str, many: &str) -> String {
    let what = if count == 1 { one } else { many };
    format!("{count} {what}")
}

fn grouped(count: i64) -> String {
    present::count_decimal(count.clamp(0, i32::MAX.into()) as i32)
}

pub(super) fn cost(price: &Price) -> String {
    match price {
        Price::Money(amount, currency) => crate::currency::format(*amount, currency),
        Price::Stars(n) => counted(*n, "Star", "Stars"),
        Price::Grams(nanos) => grams(*nanos),
    }
}

fn grams(nanos: i64) -> String {
    let whole = nanos / 1_000_000_000;
    let tail = format!("{:09}", nanos % 1_000_000_000);
    let tail = tail.trim_end_matches('0');
    let what = if whole == 1 && tail.is_empty() {
        "Gram"
    } else {
        "Grams"
    };
    match tail {
        "" => format!("{} {what}", grouped(whole)),
        _ => format!("{}.{tail} {what}", grouped(whole)),
    }
}

/// `**bold**` parts of a text.
fn rich(text: &str) -> Vec<(String, bool)> {
    (text.split("**").enumerate())
        .filter(|(_, part)| !part.is_empty())
        .map(|(i, part)| (part.to_string(), i % 2 == 1))
        .collect()
}

/// "for 1 year" (`GiftDuration`).
fn duration(days: i32) -> String {
    let (n, one) = match days {
        d if d < 30 => (d, "day"),
        d if d < 365 || d % 360 != 0 && d % 365 != 0 => (d / 30, "month"),
        d => (d / 360, "year"),
    };
    format!("for {n} {one}{}", if n == 1 { "" } else { "s" })
}

/// A message about a gift as seen by us.
struct Told<'a> {
    store: &'a Storage,
    chat: PeerKey,
    from: PeerKey,
    me: PeerKey,
}

impl Told<'_> {
    fn ours(&self) -> bool {
        self.from == self.me
    }

    /// `isServiceUser` of the author.
    fn service(&self) -> bool {
        self.from == PeerKey::user(tdr_data::SERVICE_NOTIFICATIONS_ID)
    }

    fn chat_service(&self) -> bool {
        self.chat == PeerKey::user(tdr_data::SERVICE_NOTIFICATIONS_ID)
    }

    /// The other side: whom it was sent to, or who sent it.
    fn other(&self) -> PeerKey {
        if self.ours() { self.chat } else { self.from }
    }

    fn short(&self, key: PeerKey) -> String {
        short_name(self.store, key, 0)
    }

    fn link(&self, key: PeerKey) -> String {
        marked(key, &self.short(key))
    }

    fn sent(&self, cost: &str) -> String {
        if self.ours() {
            format!("You sent a gift for {cost}")
        } else {
            format!("{} sent you a gift for {cost}", self.link(self.other()))
        }
    }

    /// `PrepareGiftCostText`.
    fn cost_text(&self, price: &Price) -> String {
        let cost = cost(price);
        if self.service() {
            format!("Unknown user sent you a gift for {cost}")
        } else {
            self.sent(&cost)
        }
    }

    fn text(&self, gift: &GiftMessage) -> String {
        match gift {
            GiftMessage::Premium {
                channel: Some(channel),
                giveaway,
                unclaimed,
                ..
            } => prize_about(&peer_name(self.store, *channel), *giveaway, *unclaimed),
            GiftMessage::Premium { slug, cost, .. } if slug.is_empty() => self.cost_text(cost),
            GiftMessage::Premium { cost: price, .. } => self.sent(&cost(price)),
            GiftMessage::Stars { cost, .. } | GiftMessage::Grams { cost, .. } => {
                self.cost_text(cost)
            }
            GiftMessage::Prize {
                channel, unclaimed, ..
            } => prize_about(&peer_name(self.store, *channel), true, *unclaimed),
            GiftMessage::Star(star) if star.collectible => self.collectible_text(star),
            GiftMessage::Star(star) => self.star_text(star),
            GiftMessage::Offer { price, name } => {
                let cost = cost(price);
                if self.ours() {
                    format!("You offered {cost} for {name}.")
                } else {
                    format!("An offer to buy this gift for {cost}.")
                }
            }
            GiftMessage::OfferDeclined {
                price,
                name,
                expired,
            } => {
                let cost = cost(price);
                let who = marked_name(self.store, self.other());
                match (self.ours(), expired) {
                    (true, true) => {
                        format!("The offer from {who} to buy your {name} for {cost} has expired.")
                    }
                    (true, false) => {
                        format!("You rejected {who}'s offer to buy your {name} for {cost}.")
                    }
                    (false, true) => format!("Your offer to buy {name} for {cost} has expired."),
                    (false, false) => {
                        format!("{who} rejected your offer to buy {name} for {cost}.")
                    }
                }
            }
        }
    }

    /// `prepareStarGift`.
    fn star_text(&self, g: &StarGift) -> String {
        let peer = self.other();
        let Some(price) = &g.cost else {
            return if self.ours() {
                "You sent a unique collectible item".into()
            } else {
                format!("{} sent you a unique collectible item", self.link(peer))
            };
        };
        let cost = cost(price);
        let from = g.from.filter(|f| *f != self.me);
        if let Some(channel) = g.channel.filter(|_| self.service()) {
            let name = self.link(channel);
            return match (from, g.upgrade_gifted) {
                (None, true) => {
                    format!("You sent an upgrade worth {cost} for your gift to {name}.")
                }
                (None, false) => format!("You sent a gift to {name} for {cost}"),
                (Some(from), true) => format!(
                    "You sent an upgrade worth {cost} for the gift {name} received from {}.",
                    self.link(from)
                ),
                (Some(from), false) => {
                    format!("{} sent a gift to {name} for {cost}", self.link(from))
                }
            };
        }
        if self.service() || self.chat == self.me {
            return if g.auction {
                format!("You won the auction with a bid of {cost}.")
            } else if self.service() {
                format!("Unknown user sent you a gift for {cost}")
            } else {
                format!("You bought a gift for {cost}")
            };
        }
        if !g.upgrade_gifted {
            return self.sent(&cost);
        }
        let name = self.link(peer);
        match (self.ours(), from) {
            (true, None) => format!("You sent an upgrade worth {cost} for this gift."),
            (true, Some(from)) => format!(
                "You sent an upgrade worth {cost} for the gift {name} received from {}.",
                self.link(from)
            ),
            (false, Some(from)) if from != peer => format!(
                "{name} sent an upgrade worth {cost} for the gift you received from {}.",
                self.link(from)
            ),
            (false, _) => format!("{name} sent an upgrade worth {cost} for your gift."),
        }
    }

    /// `prepareStarGiftUnique`.
    fn collectible_text(&self, g: &StarGift) -> String {
        let peer = self.other();
        let from = g.from.unwrap_or(peer);
        let unknown = from == PeerKey::user(tdr_data::SERVICE_NOTIFICATIONS_ID);
        let cost = g.cost.as_ref().map(cost);
        if let Some(channel) = g.channel.filter(|_| self.service()) {
            let name = self.link(channel);
            if !unknown && from != self.me {
                let from = self.link(from);
                return match cost {
                    Some(cost) => format!("{from} sent a gift to {name} for {cost}"),
                    None if g.upgrade => {
                        format!("{from} turned this gift to {name} into a unique collectible")
                    }
                    None => format!("{from} transferred a gift to {name}"),
                };
            }
            return match cost {
                Some(cost) => format!("You sent a gift to {name} for {cost}"),
                None if unknown => format!("Someone transferred a gift to {name}"),
                None if g.upgrade => {
                    format!("You turned this gift to {name} into a unique collectible")
                }
                None => format!("You transferred a gift to {name}"),
            };
        }
        if g.upgrade_gifted {
            let name = self.link(peer);
            return if self.ours() {
                format!("You unpacked the gift that {name} helped to upgrade.")
            } else {
                format!("{name} unpacked the gift that you helped to upgrade.")
            };
        }
        if !unknown && self.chat != self.me {
            let name = self.link(from);
            return match cost {
                Some(cost) if g.from_offer && self.ours() => {
                    format!("You sold a gift for {cost}")
                }
                Some(cost) if g.from_offer => {
                    format!("{} sold you a gift for {cost}", self.link(peer))
                }
                Some(cost) => self.sent(&cost),
                None => match (g.upgrade, self.ours()) {
                    (true, true) => {
                        format!("You turned the gift from {name} into a unique collectible")
                    }
                    (true, false) => {
                        format!("{name} turned the gift from you into a unique collectible")
                    }
                    (false, true) => format!("You transferred a gift to {name}"),
                    (false, false) => format!("{name} transferred you a gift"),
                },
            };
        }
        match cost {
            Some(cost) => format!("You bought a gift for {cost}"),
            None if g.assigned => {
                let name = (g.gift.unique.as_ref())
                    .map(unique_name)
                    .unwrap_or_default();
                format!("You've started displaying {name} on your Telegram profile page.")
            }
            None if g.crafted && !g.upgrade => "You crafted a new gift".into(),
            None if unknown => "Someone transferred you a gift".into(),
            None if g.upgrade => "You turned this gift into a unique collectible".into(),
            None => "You transferred a unique collectible".into(),
        }
    }

    fn card(&self, gift: &GiftMessage) -> Option<GiftCard> {
        let ours = self.ours();
        let bold = |key: PeerKey| format!("**{}**", self.short(key));
        let mut card = GiftCard {
            with_text: true,
            title: String::new(),
            person: None,
            subtitle: Vec::new(),
            button: "View",
            picture: Picture::Months(3),
            tag: None,
            released_by: None,
            comment: None,
            open: Open::Premium,
        };
        match gift {
            GiftMessage::Premium {
                days,
                message,
                slug,
                channel,
                giveaway,
                unclaimed,
                ..
            } => {
                card.picture = Picture::Months(i64::from(days / 30));
                if !slug.is_empty() {
                    card.open = Open::Link;
                }
                if let Some(channel) = channel.filter(|_| !slug.is_empty()) {
                    let what = match (unclaimed, giveaway) {
                        (true, _) => "This prize",
                        (false, true) => "Your prize",
                        (false, false) => "Your gift",
                    };
                    let channel = peer_name(self.store, channel);
                    card.with_text = false;
                    card.title = if *unclaimed {
                        "Unclaimed Prize"
                    } else {
                        "Congratulations!"
                    }
                    .into();
                    card.subtitle = rich(&format!(
                        "{}\n\n{what} is a **Telegram Premium** subscription **{}**.",
                        prize_about(&format!("**{channel}**"), *giveaway, *unclaimed),
                        duration(*days),
                    ));
                    card.button = "Open Gift Link";
                } else {
                    card.title = counted(i64::from(days / 30), "Month Premium", "Months Premium");
                    card.subtitle = if message.is_empty() {
                        rich("Subscription for exclusive Telegram features.")
                    } else {
                        vec![(message.clone(), false)]
                    };
                    if *unclaimed && !ours {
                        card.button = "Open Gift Link";
                    }
                }
            }
            GiftMessage::Stars { count, .. } => {
                card.title = stars_title(*count);
                card.picture = Picture::Stars(*count);
                card.subtitle = if ours {
                    rich(&format!(
                        "With Stars, {} will be able to unlock content and services on Telegram.",
                        bold(self.chat)
                    ))
                } else {
                    rich("Use Stars to unlock content and services on Telegram.")
                };
                card.open = Open::Stars {
                    count: *count,
                    peer: (!self.service()).then(|| self.other()),
                    received: !ours,
                };
            }
            GiftMessage::Prize {
                count,
                channel,
                unclaimed,
            } => {
                let name = peer_name(self.store, *channel);
                card.with_text = false;
                card.title = "Congratulations!".into();
                card.picture = Picture::Stars(*count);
                card.subtitle = rich(&format!(
                    "{}\n\nYour prize is {}.",
                    prize_about(&format!("**{name}**"), true, *unclaimed),
                    stars_title(*count)
                ));
                card.button = "View";
                card.open = Open::Stars {
                    count: *count,
                    peer: Some(*channel),
                    received: true,
                };
            }
            GiftMessage::Grams { nanos, .. } => {
                card.title = grams(*nanos);
                card.picture = Picture::Grams(nanos / 1_000_000_000);
                card.subtitle = rich("Use Grams to suggest posts to channels.");
                card.open = Open::Grams;
            }
            GiftMessage::Star(star) => self.star_card(star, &mut card),
            GiftMessage::Offer { .. } | GiftMessage::OfferDeclined { .. } => return None,
        }
        Some(card)
    }

    fn star_card(&self, g: &StarGift, card: &mut GiftCard) {
        let ours = self.ours();
        let out = g.auction_to.is_some() || ours != g.upgrade;
        let itself = self.chat == self.me;
        let with = |key: PeerKey| Some((author_of(self.store, key), self.short(key)));
        let from = g.from.filter(|_| self.service());
        let unique = g.gift.unique.as_ref();
        if itself {
            card.title = match unique {
                Some(_) if g.crafted => "Crafted Gift",
                _ => "Saved Gift",
            }
            .into();
        } else if let Some(from) = from.filter(|_| self.chat_service() && unique.is_none()) {
            card.title = "Gift from".into();
            card.person = with(from);
        } else if self.chat_service() && (unique.is_some() || g.auction_to.is_none()) {
            card.title = "Gift".into();
        } else {
            card.title = if out { "Gift for" } else { "Gift from" }.into();
            card.person = with(g.auction_to.unwrap_or(self.chat));
        }
        card.picture = Picture::Doc(g.gift.doc);
        card.released_by = g.released_by.and_then(|key| {
            let row = self.store.peer(key).ok().flatten()?;
            Some((key, describe::username(&row)?))
        });
        card.tag = match unique {
            Some(_) if g.burned => Some("burned".into()),
            Some(_) => Some("gift".into()),
            None if g.gift.total > 0 => Some(limited(g.gift.total)),
            None => None,
        };
        if unique.is_some() && g.collectible && !g.gift.message.is_empty() {
            let who = g.from.unwrap_or(self.from);
            let service = who == PeerKey::user(tdr_data::SERVICE_NOTIFICATIONS_ID);
            let known = !g.anonymous && !service;
            card.comment = Some((
                known.then(|| author_of(self.store, who)),
                g.gift.message.clone(),
            ));
        }
        card.subtitle = self.star_subtitle(g, out);
        if g.upgrade_paid && !g.upgraded && !out {
            card.button = "Unpack";
        }
        let mut gift = g.gift.clone();
        gift.from = if g.anonymous || (self.service() && g.from.is_none()) {
            None
        } else {
            Some(g.from.filter(|_| self.service()).unwrap_or(self.from))
        };
        let owner = match g.channel {
            Some(channel) => channel,
            None if out && !itself => g.auction_to.unwrap_or(self.chat),
            None => self.me,
        };
        card.open = Open::Gift {
            owner: (unique.and_then(|u| u.owner.or(u.host))).unwrap_or(owner),
            gift: Box::new(gift),
            saved: g.saved_as,
            burned: g.burned,
        };
    }

    /// `PremiumGift::subtitle` of a star gift.
    fn star_subtitle(&self, g: &StarGift, out: bool) -> Vec<(String, bool)> {
        let channel = g.channel.is_some() && self.chat_service();
        let itself = self.chat == self.me;
        let turns = g.upgradable && !g.converted;
        let stars = |n: i64| counted(n, "Star", "Stars");
        let page = if channel {
            "in channel's Gifts"
        } else {
            "on your page"
        };
        if !g.gift.message.is_empty() {
            return vec![(g.gift.message.clone(), false)];
        }
        let text = if g.refunded {
            "This gift was downgraded because a request to refund the payment related to this gift was made, and the money was returned.".into()
        } else if out && g.auction_to.is_some() {
            let cost = g.cost.as_ref().map(cost).unwrap_or_default();
            format!("You've successfully bought a gift in the auction for {cost}.")
        } else if out {
            let name = self.short(self.chat);
            if g.upgrade_paid {
                format!("**{name}** can upgrade this gift to a unique collectible.")
            } else {
                format!(
                    "**{name}** can display this gift on their page or convert it to {}.",
                    stars(g.convert)
                )
            }
        } else if g.upgrade_paid {
            "Upgrade this gift to a unique collectible.".into()
        } else if turns && itself {
            "You can display this gift on your page or turn it into unique collectible and send to others.".into()
        } else if turns && channel {
            "You can display this gift in channel's Gifts or turn it into unique collectible."
                .into()
        } else if g.converted {
            let who = if channel { "Channel" } else { "You" };
            format!("{who} got **{}** for this gift.", stars(g.convert))
        } else if g.convert == 0 {
            match (g.saved, channel) {
                (true, true) => "You can remove this gift from channel's Gifts.",
                (true, false) => "You can remove this gift from your page.",
                (false, true) => "You can keep this gift in channel's Gifts.",
                (false, false) => "You can keep this gift on your page.",
            }
            .into()
        } else {
            format!(
                "Display this gift {page} or convert it to **{}** {}.",
                g.convert,
                star_word(g.convert)
            )
        };
        rich(&text)
    }
}

fn star_word(n: i64) -> &'static str {
    if n == 1 { "Star" } else { "Stars" }
}

fn stars_title(count: i64) -> String {
    format!("{} {}", grouped(count), star_word(count))
}

pub fn unique_name(u: &tdr_data::gifts::Unique) -> String {
    format!("{} #{}", u.title, present::count_decimal(u.num))
}

/// `lng_gift_limited_of_count`.
pub fn limited(count: i32) -> String {
    match count {
        1 => "unique".into(),
        n if n % 1000 != 0 && n < 10_000 => format!("1 of {}", present::count_decimal(n)),
        n => format!("1 of {}", present::count_short(n)),
    }
}

fn prize_about(channel: &str, giveaway: bool, unclaimed: bool) -> String {
    match (unclaimed, giveaway) {
        (true, _) => format!("You have an unclaimed prize from a giveaway by {channel}."),
        (false, true) => format!("You won a prize in a giveaway organized by {channel}."),
        (false, false) => format!("You've received a gift from {channel}."),
    }
}

/// The text (with its names marked) and the card of a message about a gift.
pub(super) fn service(
    store: &Storage,
    m: &MessageRow,
    action: &describe::Service,
) -> Option<(String, Option<Arc<GiftCard>>)> {
    let describe::Service::Gift(gift) = action else {
        return None;
    };
    let me = PeerKey::user(store.meta_i64("self_id").ok().flatten().unwrap_or(0));
    let told = Told {
        store,
        chat: m.peer,
        from: if m.out { me } else { m.from.unwrap_or(m.peer) },
        me,
    };
    Some((told.text(gift), told.card(gift).map(Arc::new)))
}

/// A few kinds of them.
pub fn demo(first: i32, date: i32) -> Vec<(String, GiftCard)> {
    let unique = |i: usize| {
        let list = super::gifts::demo_gifts(PeerKey::user(1), Default::default());
        list[i].clone()
    };
    let alice = || Some((demo_author(false), "Alice".to_string()));
    let card = |title: &str, about: &str, picture, open| GiftCard {
        with_text: true,
        title: title.into(),
        person: None,
        subtitle: rich(about),
        button: "View",
        picture,
        tag: None,
        released_by: None,
        comment: None,
        open,
    };
    let of = |gift: Gift, saved| Open::Gift {
        gift: Box::new(Gift {
            key: i64::from(first),
            date,
            ..gift
        }),
        owner: PeerKey::user(1),
        saved,
        burned: false,
    };
    let doc = |i: usize| Picture::Doc(DEMO_CUSTOM_EMOJI[i].0);
    let incoming = "Use Stars to unlock content and services on Telegram.";
    vec![
        (
            "Alice sent you a gift for $1.50".into(),
            card(
                "100 Stars",
                incoming,
                Picture::Stars(100),
                Open::Stars {
                    count: 100,
                    peer: Some(PeerKey::user(1)),
                    received: true,
                },
            ),
        ),
        (
            "Alice sent you a gift for 50 Stars".into(),
            GiftCard {
                person: alice(),
                tag: Some(limited(25_000)),
                released_by: Some((PeerKey::user(4), "telegramtips".into())),
                button: "Unpack",
                ..card(
                    "Gift from",
                    "Display this gift on your page or convert it to **42** Stars.",
                    doc(2),
                    of(unique(7), None),
                )
            },
        ),
        (
            "You transferred a gift to Alice".into(),
            GiftCard {
                person: alice(),
                tag: Some("gift".into()),
                ..card("Gift for", "", doc(0), of(unique(0), None))
            },
        ),
        (
            "Alice transferred you a gift".into(),
            GiftCard {
                person: alice(),
                tag: Some("gift".into()),
                released_by: Some((PeerKey::user(4), "telegramtips".into())),
                comment: Some((
                    Some(demo_author(false)),
                    "Happy birthday! Let this one bring you luck.".into(),
                )),
                ..card("Gift from", "", doc(1), of(unique(3), None))
            },
        ),
        (
            "Alice sent you a gift for $11.99".into(),
            card(
                "3 Months Premium",
                "Subscription for exclusive Telegram features.",
                Picture::Months(3),
                Open::Premium,
            ),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn costs_and_durations() {
        assert_eq!(cost(&Price::Stars(1)), "1 Star");
        assert_eq!(cost(&Price::Grams(2_500_000_000)), "2.5 Grams");
        assert_eq!(cost(&Price::Grams(1_000_000_000)), "1 Gram");
        assert_eq!(cost(&Price::Money(150, "USD".into())), "$1.50");
        assert_eq!(duration(90), "for 3 months");
        assert_eq!(duration(365), "for 1 year");
        assert_eq!(duration(7), "for 7 days");
        assert_eq!(
            rich("**a** b"),
            vec![("a".into(), true), (" b".into(), false)]
        );
    }
}
