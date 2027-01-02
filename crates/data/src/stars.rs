//! Telegram Stars (`Data::Credits`, `Api::CreditsHistory`): the balance, what came and
//! went, subscriptions, what Stars cost and the statistics. Nothing here buys.

use tdr_api::Client;
use tdr_storage::{PeerKey, PeerRow};
use tdr_tl::{enums, functions};

use crate::Result;
use crate::convert::{chat_row, peer_key, user_row};
use crate::gifts::Gift;
use crate::media::{MediaView, PhotoRef};

const FIRST: i32 = 25;
const PAGE: i32 = 100;

/// `CreditsAmount`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Amount {
    pub whole: i64,
    /// Billionths, of the same sign.
    pub nanos: i64,
    pub ton: bool,
}

const ONE: i64 = 1_000_000_000;

impl Amount {
    pub fn stars(whole: i64) -> Self {
        Self {
            whole,
            ..Default::default()
        }
    }

    pub fn of(a: &enums::StarsAmount) -> Self {
        match a {
            enums::StarsAmount::StarsAmount(a) => Self {
                whole: a.amount,
                nanos: i64::from(a.nanos),
                ton: false,
            },
            enums::StarsAmount::StarsTonAmount(a) => Self {
                whole: a.amount / ONE,
                nanos: a.amount % ONE,
                ton: true,
            },
        }
    }

    pub fn value(self) -> f64 {
        self.whole as f64 + self.nanos as f64 / ONE as f64
    }

    pub fn is_zero(self) -> bool {
        self.whole == 0 && self.nanos == 0
    }

    pub fn negative(self) -> bool {
        self.whole < 0 || self.nanos < 0
    }

    pub fn abs(self) -> Self {
        match self.negative() {
            true => Self {
                whole: -self.whole,
                nanos: -self.nanos,
                ..self
            },
            false => self,
        }
    }

    pub fn plus(self, other: Self) -> Self {
        let sum = i128::from(self.whole + other.whole) * i128::from(ONE)
            + i128::from(self.nanos + other.nanos);
        Self {
            whole: (sum / i128::from(ONE)) as i64,
            nanos: (sum % i128::from(ONE)) as i64,
            ton: self.ton,
        }
    }

    /// `FormatCreditsAmountDecimal`: "1,234.5".
    pub fn text(self) -> String {
        let a = self.abs();
        let mut out = grouped(a.whole);
        if a.nanos > 0 {
            let fraction = format!("{:09}", a.nanos);
            out.push('.');
            out.push_str(fraction.trim_end_matches('0'));
        }
        match self.negative() {
            true => format!("\u{2212}{out}"),
            false => out,
        }
    }

    /// `FormatCreditsAmountRounded`: up to two digits after the point.
    pub fn rounded(self) -> String {
        let cents = (self.abs().value() * 100.).round() as i64;
        let amount = Self {
            whole: cents / 100,
            nanos: cents % 100 * (ONE / 100),
            ton: self.ton,
        };
        amount.text()
    }
}

/// "12,345".
pub fn grouped(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    match n < 0 {
        true => format!("-{out}"),
        false => out,
    }
}

/// Where Stars came from or went to (`CreditsHistoryEntry::PeerType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Other {
    Peer(PeerKey),
    AppStore,
    PlayMarket,
    Fragment,
    PremiumBot,
    Ads,
    Api,
    Unsupported,
}

/// `Data::CreditsHistoryEntry` of a transaction.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    pub date: i32,
    pub amount: Amount,
    pub incoming: bool,
    pub other: Other,
    /// Who paid, when `other` is where it was paid to.
    pub actor: Option<PeerKey>,
    pub title: String,
    pub description: String,
    pub photo: Option<PhotoRef>,
    /// Paid photos and videos.
    pub media: Vec<MediaView>,
    pub message: Option<i32>,
    pub gift: Option<Box<Gift>>,
    /// What the gift turned into Stars gives (`starsConverted`).
    pub converts_to: i64,
    /// `starrefCommission`, `starrefAmount`, `starrefRecipientId`.
    pub commission: i32,
    pub commission_amount: Option<Amount>,
    pub affiliate: Option<PeerKey>,
    /// Messages paid for, the rest of the price and its commission.
    pub paid_messages: i32,
    pub paid_rest: Option<Amount>,
    pub paid_commission: i32,
    /// Calls of the API over the limits.
    pub flood_skip: i32,
    pub premium_months: i32,
    /// A subscription's payment (`subscriptionUntil`): its period.
    pub subscription: i32,
    pub giveaway: Option<i32>,
    pub success_date: Option<i32>,
    pub success_url: Option<String>,
    pub refunded: bool,
    pub pending: bool,
    pub failed: bool,
    pub reaction: bool,
    /// `gift`: somebody's, of Stars or a star gift.
    pub gifted: bool,
    pub upgraded: bool,
    pub resale: bool,
    pub offer: bool,
    pub posts_search: bool,
    /// A reaction in a live story (`phonegroup_message`).
    pub live: bool,
}

impl Entry {
    /// An empty one, for the demo and the tests.
    pub fn new(id: &str, date: i32, amount: Amount, other: Other) -> Self {
        Self {
            id: id.into(),
            date,
            amount,
            incoming: !amount.negative(),
            other,
            actor: None,
            title: String::new(),
            description: String::new(),
            photo: None,
            media: Vec::new(),
            message: None,
            gift: None,
            converts_to: 0,
            commission: 0,
            commission_amount: None,
            affiliate: None,
            paid_messages: 0,
            paid_rest: None,
            paid_commission: 0,
            flood_skip: 0,
            premium_months: 0,
            subscription: 0,
            giveaway: None,
            success_date: None,
            success_url: None,
            refunded: false,
            pending: false,
            failed: false,
            reaction: false,
            gifted: false,
            upgraded: false,
            resale: false,
            offer: false,
            posts_search: false,
            live: false,
        }
    }

    pub fn unique(&self) -> Option<&crate::gifts::Unique> {
        self.gift.as_ref()?.unique.as_ref()
    }

    /// A gift sold back for Stars.
    pub fn converted(&self) -> bool {
        self.gift.is_some() && self.incoming
    }

    /// A chat on the other side; none for shops, and our own side's.
    pub fn peer(&self) -> Option<PeerKey> {
        self.actor.or(match self.other {
            Other::Peer(peer) => Some(peer),
            _ => None,
        })
    }

    /// "Refund", "Pending", "Failed".
    pub fn state(&self) -> Option<&'static str> {
        (self.refunded.then_some("Refund"))
            .or(self.pending.then_some("Pending"))
            .or(self.failed.then_some("Failed"))
    }

    fn fee(&self) -> Option<String> {
        if self.live {
            return Some("Fee for Live Story Reaction".into());
        }
        match self.paid_messages {
            0 => None,
            1 => Some("Fee for 1 Message".into()),
            n => Some(format!("Fee for {} Messages", grouped(i64::from(n)))),
        }
    }

    /// `GenerateEntryName`.
    pub fn name(&self) -> String {
        if self.commission > 0 && self.commission_amount.is_none() {
            return format!("{} commission", crate::star_ref::percent(self.commission));
        }
        if let Some(fee) = self.fee() {
            return fee;
        }
        let name = if self.premium_months > 0 {
            "Telegram Premium"
        } else if self.flood_skip > 0 {
            "Paid Broadcast"
        } else if self.reaction {
            "Star Reaction"
        } else if self.offer {
            "Gift Offer"
        } else if self.resale {
            match self.incoming {
                true => "Gift Sale",
                false => "Gift Purchase",
            }
        } else if self.giveaway.is_some() {
            "Received Prize"
        } else if self.converted() {
            "Converted Gift"
        } else if self.gifted && !self.incoming && self.unique().is_some() {
            "Gift Transfer"
        } else if self.converts_to > 0 || (self.gifted && !self.incoming) {
            "Sent Gift"
        } else if self.gifted {
            "Received Gift"
        } else {
            match self.other {
                Other::Fragment => "Fragment",
                Other::PremiumBot => "Stars Top-Up",
                Other::Ads => "Ads Platform",
                _ => "In-App Purchase",
            }
        };
        name.into()
    }

    /// The row's name and what is under it (`CreditsRow::init`); `peer`: the name of
    /// the chat the row is of.
    pub fn row(&self, peer: Option<&str>) -> (String, String) {
        let special = peer.is_none();
        let name = peer.map_or_else(|| self.name(), str::to_string);
        let unique = self.unique().filter(|_| self.upgraded && !special);
        let title = if self.live || self.paid_messages > 0 {
            name.clone()
        } else if self.posts_search {
            "Posts Search".into()
        } else if let Some(u) = unique {
            format!("{} #{}", u.title, grouped(i64::from(u.num)))
        } else if !special && (self.subscription > 0 || self.resale || self.offer)
            || self.title.is_empty()
        {
            name.clone()
        } else {
            self.title.clone()
        };
        let about = if self.flood_skip > 0 {
            counted(self.flood_skip, "Message")
        } else if let Some(fee) = self.fee() {
            fee
        } else if self.subscription > 0 && !self.title.is_empty() {
            self.title.clone()
        } else if let Some(state) = self.state() {
            state.into()
        } else if self.subscription > 0 {
            "Monthly subscription fee".into()
        } else if self.other == Other::PremiumBot {
            "Premium Bot".into()
        } else if self.other == Other::Fragment {
            "Fragment".into()
        } else if self.gifted && special {
            "Unknown User".into()
        } else if self.upgraded {
            "Collectible Upgrade".into()
        } else if title == name {
            self.name()
        } else {
            name
        };
        (title, about)
    }

    /// The title of its box (`GenericCreditsEntryBody`).
    pub fn box_title(&self, peer: Option<&str>) -> String {
        if let Some(u) = self.unique() {
            return format!("{} #{}", u.title, grouped(i64::from(u.num)));
        }
        if self.giveaway.is_some() {
            return "Received Prize".into();
        }
        if self.subscription > 0 && self.title.is_empty() {
            return "Monthly subscription fee".into();
        }
        if let Some(fee) = self.fee() {
            return fee;
        }
        if self.posts_search {
            return "Posts Search".into();
        }
        if self.premium_months > 0 || self.offer {
            return self.name();
        }
        if !self.title.is_empty() {
            return self.title.clone();
        }
        if self.commission > 0 {
            return format!("{} commission", crate::star_ref::percent(self.commission));
        }
        if self.gift.is_some() || self.gifted {
            return match (self.incoming, self.gift.is_some()) {
                (false, true) => "Sent Gift".into(),
                (true, true) => "Converted Gift".into(),
                _ => "Received Gift".into(),
            };
        }
        match peer.filter(|_| !self.reaction) {
            Some(name) => name.into(),
            None => self.name(),
        }
    }
}

fn counted(n: i32, what: &str) -> String {
    let n64 = i64::from(n);
    format!("{} {what}{}", grouped(n64), if n == 1 { "" } else { "s" })
}

/// `CreditsHistoryEntryFromTL`.
fn entry(t: &enums::StarsTransaction, docs: &mut Vec<enums::Document>) -> Entry {
    use enums::StarsTransactionPeer as P;
    let enums::StarsTransaction::StarsTransaction(t) = t;
    let amount = Amount::of(&t.amount);
    let other = match &t.peer {
        P::StarsTransactionPeer(p) => Other::Peer(peer_key(&p.peer)),
        P::AppStore => Other::AppStore,
        P::PlayMarket => Other::PlayMarket,
        P::PremiumBot => Other::PremiumBot,
        P::Fragment => Other::Fragment,
        P::Ads => Other::Ads,
        P::API => Other::Api,
        P::Unsupported => Other::Unsupported,
    };
    let date = t.ads_proceeds_from_date.unwrap_or(t.date);
    let mut out = Entry::new(&t.id, date, amount, other);
    let messages = t.paid_messages.unwrap_or(0);
    let media = t.extended_media.as_deref().unwrap_or_default();
    // What was paid to us stands for who paid it.
    if out.incoming && (t.reaction || !media.is_empty() || messages > 0) {
        out.actor = match other {
            Other::Peer(peer) => Some(peer),
            _ => None,
        };
    }
    out.title = t.title.clone().unwrap_or_default();
    out.description = t.description.clone().unwrap_or_default();
    out.photo = t.photo.as_ref().and_then(crate::media::web_photo);
    out.media = media.iter().filter_map(crate::media::media_view).collect();
    out.message = t.msg_id;
    if let Some(g) = &t.stargift {
        if let enums::StarGift::StarGift(g) = g {
            out.converts_to = g.convert_stars;
        }
        out.gift = crate::gifts::of_kind(g, docs).map(Box::new);
    }
    let fee = t.starref_amount.as_ref().map(Amount::of);
    let fee = fee.filter(|a| !a.is_zero());
    let commission = t.starref_commission_permille.unwrap_or(0);
    if messages > 0 {
        (out.paid_messages, out.paid_rest, out.paid_commission) = (messages, fee, commission);
    } else {
        (out.commission, out.commission_amount) = (commission, fee);
        out.affiliate = t.starref_peer.as_ref().map(peer_key);
    }
    out.flood_skip = t.floodskip_number.unwrap_or(0);
    out.premium_months = t.premium_gift_months.unwrap_or(0);
    out.subscription = t.subscription_period.unwrap_or(0);
    out.giveaway = t.giveaway_post_id;
    out.success_date = t.transaction_date;
    out.success_url = t.transaction_url.clone();
    out.refunded = t.refund;
    out.pending = t.pending;
    out.failed = t.failed;
    out.reaction = t.reaction;
    out.gifted = t.gift || t.stargift.is_some();
    out.upgraded = t.stargift_upgrade;
    out.resale = t.stargift_resale;
    out.offer = t.offer;
    out.posts_search = t.posts_search;
    out.live = t.phonegroup_message;
    out
}

/// `Data::SubscriptionEntry`.
#[derive(Debug, Clone, PartialEq)]
pub struct Subscription {
    pub id: String,
    pub peer: PeerKey,
    pub until: i32,
    /// Seconds.
    pub period: i32,
    pub stars: i64,
    pub title: String,
    pub photo: Option<PhotoRef>,
    pub canceled: bool,
    pub canceled_by_bot: bool,
    pub can_join_again: bool,
    /// Where it is bought again.
    pub invite: Option<String>,
    pub invoice: Option<String>,
}

fn subscription(s: &enums::StarsSubscription) -> Subscription {
    let enums::StarsSubscription::StarsSubscription(s) = s;
    let enums::StarsSubscriptionPricing::StarsSubscriptionPricing(price) = &s.pricing;
    Subscription {
        id: s.id.clone(),
        peer: peer_key(&s.peer),
        until: s.until_date,
        period: price.period,
        stars: price.amount,
        title: s.title.clone().unwrap_or_default(),
        photo: s.photo.as_ref().and_then(crate::media::web_photo),
        canceled: s.canceled || s.bot_canceled,
        canceled_by_bot: s.bot_canceled,
        can_join_again: s.can_refulfill,
        invite: s.chat_invite_hash.clone(),
        invoice: s.invoice_slug.clone(),
    }
}

/// `Data::CreditsStatusSlice`.
#[derive(Debug, Default)]
pub struct Status {
    pub balance: Amount,
    pub history: Vec<Entry>,
    pub next: Option<String>,
    pub subscriptions: Vec<Subscription>,
    pub subscriptions_next: Option<String>,
    pub peers: Vec<PeerRow>,
    pub docs: Vec<enums::Document>,
}

fn status(answer: enums::payments::StarsStatus) -> Status {
    let enums::payments::StarsStatus::StarsStatus(a) = answer;
    let mut docs = Vec::new();
    let history = (a.history.iter().flatten())
        .map(|t| entry(t, &mut docs))
        .collect();
    let chats = a.chats.iter().filter_map(chat_row);
    Status {
        balance: Amount::of(&a.balance),
        history,
        next: a.next_offset.filter(|n| !n.is_empty()),
        subscriptions: (a.subscriptions.iter().flatten())
            .map(subscription)
            .collect(),
        subscriptions_next: a.subscriptions_next_offset.filter(|n| !n.is_empty()),
        peers: chats.chain(a.users.iter().filter_map(user_row)).collect(),
        docs,
    }
}

/// The balance and the subscriptions (`payments.getStarsStatus`).
pub async fn load(client: &Client) -> Result<Status> {
    let request = functions::payments::GetStarsStatus {
        ton: false,
        peer: enums::InputPeer::InputPeerSelf,
    };
    Ok(status(client.invoke(&request).await?))
}

/// The tabs of the history.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Flow {
    #[default]
    All,
    Incoming,
    Outgoing,
}

/// A page of what came and went (`payments.getStarsTransactions`).
pub async fn history(client: &Client, flow: Flow, offset: &str) -> Result<Status> {
    let request = functions::payments::GetStarsTransactions {
        inbound: flow == Flow::Incoming,
        outbound: flow == Flow::Outgoing,
        ascending: false,
        ton: false,
        subscription_id: None,
        peer: enums::InputPeer::InputPeerSelf,
        offset: offset.to_string(),
        limit: if offset.is_empty() { FIRST } else { PAGE },
    };
    Ok(status(client.invoke(&request).await?))
}

pub async fn subscriptions(client: &Client, offset: &str) -> Result<Status> {
    let request = functions::payments::GetStarsSubscriptions {
        missing_balance: false,
        peer: enums::InputPeer::InputPeerSelf,
        offset: offset.to_string(),
    };
    Ok(status(client.invoke(&request).await?))
}

/// A package of Stars (`Data::CreditTopupOption`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub stars: i64,
    pub currency: String,
    /// In the currency's smallest units.
    pub amount: i64,
    /// Only under "More Options".
    pub extended: bool,
}

/// What Stars cost: for us, or as a gift to somebody.
pub async fn packages(client: &Client, gift: Option<enums::InputUser>) -> Result<Vec<Package>> {
    if let Some(user) = gift {
        let request = functions::payments::GetStarsGiftOptions {
            user_id: Some(user),
        };
        let list = client.invoke(&request).await?;
        let one = |enums::StarsGiftOption::StarsGiftOption(o): enums::StarsGiftOption| Package {
            stars: o.stars,
            currency: o.currency,
            amount: o.amount,
            extended: o.extended,
        };
        return Ok(list.into_iter().map(one).collect());
    }
    let request = functions::payments::GetStarsTopupOptions {};
    let list = client.invoke(&request).await?;
    let one = |enums::StarsTopupOption::StarsTopupOption(o): enums::StarsTopupOption| Package {
        stars: o.stars,
        currency: o.currency,
        amount: o.amount,
        extended: o.extended,
    };
    Ok(list.into_iter().map(one).collect())
}

/// People written to most ("Frequent contacts").
pub async fn frequent(client: &Client) -> Result<Vec<PeerRow>> {
    let request = functions::contacts::GetTopPeers {
        correspondents: true,
        bots_pm: false,
        bots_inline: false,
        phone_calls: false,
        forward_users: false,
        forward_chats: false,
        groups: false,
        channels: false,
        bots_app: false,
        bots_guestchat: false,
        offset: 0,
        limit: 64,
        hash: 0,
    };
    let enums::contacts::TopPeers::TopPeers(a) = client.invoke(&request).await? else {
        return Ok(Vec::new());
    };
    let rows: Vec<PeerRow> = a.users.iter().filter_map(user_row).collect();
    let order = a.categories.iter().flat_map(|c| {
        let enums::TopPeerCategoryPeers::TopPeerCategoryPeers(c) = c;
        c.peers.iter()
    });
    Ok(order
        .filter_map(|enums::TopPeer::TopPeer(p)| {
            let key = peer_key(&p.peer);
            rows.iter().find(|r| r.key == key).cloned()
        })
        .collect())
}

/// A graph's text (`statsGraph`): the client's JSON.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stats {
    pub graph: Option<String>,
    pub current: Amount,
    pub available: Amount,
    pub overall: Amount,
    /// Dollars for a Star.
    pub rate: f64,
    pub withdrawal: bool,
}

/// `payments.getStarsRevenueStats` of our own account.
pub async fn stats(client: &Client, dark: bool) -> Result<Stats> {
    let request = functions::payments::GetStarsRevenueStats {
        dark,
        ton: false,
        peer: enums::InputPeer::InputPeerSelf,
    };
    let enums::payments::StarsRevenueStats::StarsRevenueStats(a) = client.invoke(&request).await?;
    let enums::StarsRevenueStatus::StarsRevenueStatus(s) = &a.status;
    let mut graph = a.revenue_graph;
    if let enums::StatsGraph::Async(wait) = &graph {
        let request = functions::stats::LoadAsyncGraph {
            token: wait.token.clone(),
            x: None,
        };
        graph = client.invoke(&request).await?;
    }
    Ok(Stats {
        graph: match graph {
            enums::StatsGraph::StatsGraph(g) => {
                let enums::DataJSON::DataJSON(json) = g.json;
                Some(json.data)
            }
            _ => None,
        },
        current: Amount::of(&s.current_balance),
        available: Amount::of(&s.available_balance),
        overall: Amount::of(&s.overall_revenue),
        rate: a.usd_rate,
        withdrawal: s.withdrawal_enabled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHO: Other = Other::Peer(PeerKey {
        kind: tdr_storage::PeerKind::User,
        id: 7,
    });

    fn of(stars: i64, other: Other, set: impl FnOnce(&mut Entry)) -> Entry {
        let mut out = Entry::new("t", 1, Amount::stars(stars), other);
        set(&mut out);
        out
    }

    #[test]
    fn amounts() {
        let a = |whole, nanos| Amount {
            whole,
            nanos,
            ton: false,
        };
        assert_eq!(a(1_234_567, 0).text(), "1,234,567");
        assert_eq!(a(0, 30_000_000).text(), "0.03");
        assert_eq!(a(-2, -500_000_000).text(), "\u{2212}2.5");
        assert_eq!(a(0, 34_900_000).rounded(), "0.03");
        assert_eq!(a(1, 999_000_000).rounded(), "2");
        assert_eq!(a(1, 600_000_000).plus(a(0, 600_000_000)), a(2, 200_000_000));
        assert_eq!(a(-1, 0).plus(a(0, 250_000_000)).value(), -0.75);
    }

    #[test]
    fn rows() {
        let row = |e: &Entry, peer| {
            let (a, b) = e.row(peer);
            format!("{a} / {b}")
        };
        let e = of(-5, WHO, |e| e.title = "Sword".into());
        assert_eq!(row(&e, Some("Game")), "Sword / Game");
        let e = of(-5, WHO, |e| e.reaction = true);
        assert_eq!(row(&e, Some("News")), "News / Star Reaction");
        let e = of(50, Other::Fragment, |e| e.gifted = true);
        assert_eq!(row(&e, None), "Received Gift / Fragment");
        let e = of(50, Other::Fragment, |_| {});
        assert_eq!(row(&e, None), "Fragment / Fragment");
        let e = of(-9, WHO, |e| e.subscription = 30);
        assert_eq!(row(&e, Some("Club")), "Club / Monthly subscription fee");
        let e = of(-9, WHO, |e| {
            e.subscription = 30;
            e.title = "Gold".into();
        });
        assert_eq!(row(&e, Some("Club")), "Club / Gold");
        let e = of(-9, Other::Api, |e| e.flood_skip = 1);
        assert_eq!(row(&e, None), "Paid Broadcast / 1 Message");
        let e = of(9, WHO, |e| e.commission = 805);
        assert_eq!(row(&e, Some("Bot")), "Bot / 80.5% commission");
        let e = of(-9, WHO, |e| e.paid_messages = 3);
        assert_eq!(row(&e, Some("Bob")), "Bob / Fee for 3 Messages");
        let e = of(9, WHO, |e| e.refunded = true);
        assert_eq!(row(&e, Some("Bob")), "Bob / Refund");
    }

    #[test]
    fn box_titles() {
        let e = of(-5, WHO, |e| e.reaction = true);
        assert_eq!(e.box_title(Some("News")), "Star Reaction");
        let e = of(-5, WHO, |_| {});
        assert_eq!(e.box_title(Some("Game")), "Game");
        let e = of(50, Other::PremiumBot, |_| {});
        assert_eq!(e.box_title(None), "Stars Top-Up");
        let e = of(50, WHO, |e| e.giveaway = Some(3));
        assert_eq!(e.box_title(Some("News")), "Received Prize");
    }
}
