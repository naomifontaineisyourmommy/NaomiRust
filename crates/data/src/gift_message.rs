//! Gifts as messages (`messageActionStarGift` and the like): what a service message
//! tells of a gift (`Data::GiftCode`, filled by `HistoryItem::applyAction`).

use tdr_api::Client;
use tdr_storage::{MessageRow, PeerKey, PeerKind};
use tdr_tl::{enums, functions, types};

use crate::Result;
use crate::convert::peer_key;
use crate::gifts::{self, Gift, Gifts};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GiftMessage {
    /// A subscription; with `slug` it is a link to be opened.
    Premium {
        days: i32,
        cost: Price,
        message: String,
        slug: String,
        /// The channel that gave it away or gave it to its member.
        channel: Option<PeerKey>,
        giveaway: bool,
        unclaimed: bool,
    },
    Stars {
        count: i64,
        cost: Price,
    },
    /// Stars won in a giveaway.
    Prize {
        count: i64,
        channel: PeerKey,
        unclaimed: bool,
    },
    Grams {
        nanos: i64,
        cost: Price,
    },
    Star(Box<StarGift>),
    /// "An offer to buy this gift for ..."; `name` is the gift's.
    Offer {
        price: Price,
        name: String,
    },
    OfferDeclined {
        price: Price,
        name: String,
        expired: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Price {
    /// In the smallest units of a currency.
    Money(i64, String),
    Stars(i64),
    /// Billionths.
    Grams(i64),
}

impl Price {
    pub(crate) fn money(amount: i64, currency: &str) -> Self {
        match currency {
            "XTR" => Price::Stars(amount),
            _ => Price::Money(amount, currency.to_string()),
        }
    }

    pub(crate) fn of(amount: &enums::StarsAmount) -> Self {
        match amount {
            enums::StarsAmount::StarsAmount(a) => Price::Stars(a.amount),
            enums::StarsAmount::StarsTonAmount(a) => Price::Grams(a.amount),
        }
    }
}

/// `messageActionStarGift`, `messageActionStarGiftUnique`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarGift {
    /// Its sender, message, sticker and traits.
    pub gift: Gift,
    /// Who released it, the username isn't known here.
    pub released_by: Option<PeerKey>,
    /// Told by an action about a collectible.
    pub collectible: bool,
    /// What it cost: in the text, or what it was resold for.
    pub cost: Option<Price>,
    /// Who sent it, when that isn't the message's author.
    pub from: Option<PeerKey>,
    /// The channel it was sent to.
    pub channel: Option<PeerKey>,
    /// Whom it was bought for in an auction.
    pub auction_to: Option<PeerKey>,
    pub auction: bool,
    /// `prepaid_upgrade`: an upgrade was paid for a gift given before.
    pub upgrade_gifted: bool,
    /// The sender paid for its upgrade (`starsUpgradedBySender`).
    pub upgrade_paid: bool,
    pub upgradable: bool,
    /// Stars it can be turned into.
    pub convert: i64,
    pub converted: bool,
    pub upgraded: bool,
    pub refunded: bool,
    pub saved: bool,
    pub anonymous: bool,
    /// Of collectibles: how it came to be.
    pub upgrade: bool,
    pub transferred: bool,
    pub assigned: bool,
    pub from_offer: bool,
    pub crafted: bool,
    pub burned: bool,
    /// The gift to ask the server for.
    pub saved_as: Option<SavedAs>,
}

/// `Data::SavedStarGiftId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedAs {
    /// Ours, by the message that brought it.
    Message(i32),
    /// A channel's.
    Channel(PeerKey, i64),
}

fn text(message: &Option<enums::TextWithEntities>) -> String {
    message.as_ref().map(gifts::text_of).unwrap_or_default()
}

fn name(gift: &enums::StarGift) -> Option<String> {
    match gift {
        enums::StarGift::Unique(g) => Some(format!("{} #{}", g.title, g.num)),
        enums::StarGift::StarGift(_) => None,
    }
}

/// What the action of a service message tells of a gift; its pictures go to `docs`.
pub(crate) fn of_action(
    action: &enums::MessageAction,
    id: i32,
    date: i32,
    docs: &mut Vec<enums::Document>,
) -> Option<GiftMessage> {
    use enums::MessageAction as A;
    Some(match action {
        A::GiftPremium(a) => GiftMessage::Premium {
            days: a.days,
            cost: Price::money(a.amount, &a.currency),
            message: text(&a.message),
            slug: String::new(),
            channel: None,
            giveaway: false,
            unclaimed: false,
        },
        A::GiftCode(a) => GiftMessage::Premium {
            days: a.days,
            cost: Price::money(
                a.amount.unwrap_or(0),
                a.currency.as_deref().unwrap_or_default(),
            ),
            message: text(&a.message),
            slug: a.slug.clone(),
            channel: a.boost_peer.as_ref().map(peer_key),
            giveaway: a.via_giveaway,
            unclaimed: a.unclaimed,
        },
        A::GiftStars(a) => GiftMessage::Stars {
            count: a.stars,
            cost: Price::money(a.amount, &a.currency),
        },
        A::PrizeStars(a) => GiftMessage::Prize {
            count: a.stars,
            channel: peer_key(&a.boost_peer),
            unclaimed: a.unclaimed,
        },
        A::GiftTon(a) => GiftMessage::Grams {
            nanos: a.crypto_amount,
            cost: Price::money(a.amount, &a.currency),
        },
        A::StarGift(a) => GiftMessage::Star(Box::new(star(a, id, date, docs)?)),
        A::StarGiftUnique(a) => GiftMessage::Star(Box::new(collectible(a, id, date, docs)?)),
        A::StarGiftPurchaseOffer(a) => GiftMessage::Offer {
            price: Price::of(&a.price),
            name: name(&a.gift)?,
        },
        A::StarGiftPurchaseOfferDeclined(a) => GiftMessage::OfferDeclined {
            price: Price::of(&a.price),
            name: name(&a.gift)?,
            expired: a.expired,
        },
        _ => return None,
    })
}

fn of_kind(peer: &Option<enums::Peer>, user: bool) -> Option<PeerKey> {
    let key = peer.as_ref().map(peer_key)?;
    ((key.kind == PeerKind::User) == user).then_some(key)
}

fn star(
    a: &types::MessageActionStarGift,
    id: i32,
    date: i32,
    docs: &mut Vec<enums::Document>,
) -> Option<StarGift> {
    let mut gift = gifts::of_kind(&a.gift, docs)?;
    gift.key = i64::from(id);
    gift.date = date;
    gift.message = text(&a.message);
    gift.num = a.gift_num.unwrap_or(0);
    gift.upgradable &= a.can_upgrade;
    let paid = a.upgrade_stars.unwrap_or(0);
    let stars = match &a.gift {
        _ if gift.unique.is_some() => 0,
        _ if a.prepaid_upgrade => paid,
        _ if a.upgrade_separate => gift.stars,
        _ => gift.stars + paid,
    };
    let channel = of_kind(&a.peer, false);
    let user = of_kind(&a.peer, true);
    let saved_id = a.saved_id.unwrap_or(0);
    // `realGiftMsgId`.
    let message = (user.and(a.saved_id).map(|v| v as i32))
        .or(a.upgrade_msg_id)
        .or(a.gift_msg_id);
    let (released_by, upgradable) = match &a.gift {
        enums::StarGift::StarGift(g) => (g.released_by.as_ref(), g.upgrade_stars.is_some()),
        enums::StarGift::Unique(g) => (g.released_by.as_ref(), false),
    };
    Some(StarGift {
        released_by: released_by.map(peer_key),
        collectible: false,
        cost: (stars > 0).then_some(Price::Stars(stars)),
        from: a.from_id.as_ref().map(peer_key),
        channel,
        auction_to: (a.to_id.as_ref())
            .filter(|_| a.auction_acquired)
            .map(peer_key),
        auction: a.auction_acquired,
        upgrade_gifted: a.prepaid_upgrade,
        upgrade_paid: paid > 0,
        upgradable,
        convert: a.convert_stars.unwrap_or(0),
        converted: a.converted,
        upgraded: a.upgraded,
        refunded: a.refunded,
        saved: a.saved,
        anonymous: a.name_hidden,
        upgrade: false,
        transferred: false,
        assigned: false,
        from_offer: false,
        crafted: false,
        burned: false,
        saved_as: match channel {
            Some(peer) if saved_id != 0 => Some(SavedAs::Channel(peer, saved_id)),
            _ => message.map(SavedAs::Message),
        },
        gift,
    })
}

fn collectible(
    a: &types::MessageActionStarGiftUnique,
    id: i32,
    date: i32,
    docs: &mut Vec<enums::Document>,
) -> Option<StarGift> {
    let mut gift = gifts::of_kind(&a.gift, docs)?;
    gift.key = i64::from(id);
    gift.date = date;
    gift.message = text(&a.message);
    let channel = of_kind(&a.peer, false);
    let user = of_kind(&a.peer, true);
    let saved_id = a.saved_id.unwrap_or(0);
    let (released_by, burned, crafted) = match &a.gift {
        enums::StarGift::StarGift(g) => (g.released_by.as_ref(), false, false),
        enums::StarGift::Unique(g) => (g.released_by.as_ref(), g.burned, g.crafted),
    };
    Some(StarGift {
        released_by: released_by.map(peer_key),
        collectible: true,
        cost: a.resale_amount.as_ref().map(Price::of),
        from: a.from_id.as_ref().map(peer_key),
        channel,
        auction_to: None,
        auction: false,
        upgrade_gifted: a.prepaid_upgrade,
        upgrade_paid: false,
        upgradable: false,
        convert: 0,
        converted: false,
        upgraded: false,
        refunded: a.refunded,
        saved: a.saved,
        anonymous: a.name_hidden,
        upgrade: a.upgrade,
        transferred: a.transferred,
        assigned: a.assigned,
        from_offer: a.from_offer,
        crafted: a.craft || crafted,
        burned,
        saved_as: Some(match channel {
            Some(peer) if saved_id != 0 => SavedAs::Channel(peer, saved_id),
            _ => {
                let own = user.and(a.saved_id).map(|v| v as i32);
                SavedAs::Message(own.unwrap_or(id))
            }
        }),
        gift,
    })
}

/// The pictures of a gift message.
pub fn documents(row: &MessageRow) -> Vec<enums::Document> {
    let mut docs = Vec::new();
    if let Some(enums::Message::Service(m)) = crate::describe::parse(&row.raw) {
        of_action(&m.action, m.id, m.date, &mut docs);
    }
    docs
}

/// `payments.getSavedStarGift`: one gift of ours or of our channel.
pub async fn saved(client: &Client, which: enums::InputSavedStarGift) -> Result<Gifts> {
    let request = functions::payments::GetSavedStarGift {
        stargift: vec![which],
    };
    Ok(gifts::list_of(client.invoke(&request).await?))
}

impl SavedAs {
    pub fn input(
        self,
        peer: impl Fn(PeerKey) -> Option<enums::InputPeer>,
    ) -> Option<enums::InputSavedStarGift> {
        Some(match self {
            SavedAs::Message(msg_id) => types::InputSavedStarGiftUser { msg_id }.into(),
            SavedAs::Channel(key, saved_id) => types::InputSavedStarGiftChat {
                peer: peer(key)?,
                saved_id,
            }
            .into(),
        })
    }
}

/// The stickers of the box a gift of Stars, Grams or a subscription comes in
/// (`Stickers::GiftBoxPack`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GiftBoxes {
    premium: Vec<i64>,
    grams: Vec<i64>,
}

const PREMIUM: [i64; 5] = [1, 3, 6, 12, 24];
const GRAMS: [i64; 3] = [0, 10, 50];

impl GiftBoxes {
    /// The demo's.
    pub fn demo(docs: Vec<i64>) -> Self {
        Self {
            premium: docs.clone(),
            grams: docs,
        }
    }

    /// `GiftBoxPack::lookup`.
    fn find(docs: &[i64], dividers: &[i64], value: i64, exact: bool) -> Option<i64> {
        let first = docs.first().copied();
        let i = dividers.partition_point(|d| *d < value);
        if i == 0 {
            return first;
        } else if i == dividers.len() {
            return docs.last().copied();
        }
        let (under, over) = (dividers[i - 1], dividers[i]);
        let index = match exact {
            true if over > value => i - 1,
            true => i,
            // tdesktop goes one further, not one back, when the lower is nearer.
            false if value - under < over - value => i + 1,
            false => i,
        };
        docs.get(index).copied().filter(|d| *d != 0).or(first)
    }

    pub fn premium(&self, months: i64) -> Option<i64> {
        Self::find(&self.premium, &PREMIUM, months, false)
    }

    /// `monthsForStars`.
    pub fn stars(&self, count: i64) -> Option<i64> {
        self.premium(match count {
            ..=1000 => 3,
            1001..2500 => 6,
            _ => 12,
        })
    }

    pub fn grams(&self, whole: i64) -> Option<i64> {
        Self::find(&self.grams, &GRAMS, whole, true)
    }
}

/// `GiftBoxPack::applySet`: the documents in the order of their digit emoji.
fn boxes_of(set: &enums::messages::StickerSet, count: usize) -> (Vec<i64>, Vec<enums::Document>) {
    let enums::messages::StickerSet::StickerSet(set) = set else {
        return Default::default();
    };
    let mut out: Vec<i64> = Vec::new();
    for raw in &set.documents {
        let Some(doc) = crate::emoji_sets::emoji_document(raw) else {
            continue;
        };
        if out.is_empty() {
            out.push(doc.id);
        }
        let digit = doc.alt.chars().next().and_then(|c| c.to_digit(10));
        let Some(index) = digit.and_then(|d| (d as usize).checked_sub(1)) else {
            continue;
        };
        if index < count {
            if out.len() <= index {
                out.resize(index + 1, 0);
            }
            out[index] = doc.id;
        }
    }
    (out, set.documents.clone())
}

pub async fn boxes(client: &Client) -> Result<(GiftBoxes, Vec<enums::Document>)> {
    let ask = |stickerset| functions::messages::GetStickerSet {
        stickerset,
        hash: 0,
    };
    let premium = client
        .invoke(&ask(enums::InputStickerSet::PremiumGifts))
        .await?;
    let (premium, mut docs) = boxes_of(&premium, PREMIUM.len());
    let grams = client
        .invoke(&ask(enums::InputStickerSet::TonGifts))
        .await?;
    let (grams, more) = boxes_of(&grams, GRAMS.len());
    docs.extend(more);
    Ok((GiftBoxes { premium, grams }, docs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_are_found_by_amount() {
        let boxes = GiftBoxes {
            premium: vec![1, 2, 3, 4, 5],
            grams: vec![11, 12, 13],
        };
        assert_eq!(boxes.premium(1), Some(1));
        assert_eq!(boxes.premium(3), Some(2));
        assert_eq!(boxes.premium(6), Some(3));
        assert_eq!(boxes.premium(12), Some(4));
        assert_eq!(boxes.premium(36), Some(5));
        assert_eq!(boxes.stars(100), Some(2));
        assert_eq!(boxes.stars(1500), Some(3));
        assert_eq!(boxes.stars(5000), Some(4));
        assert_eq!(boxes.grams(0), Some(11));
        assert_eq!(boxes.grams(5), Some(11));
        assert_eq!(boxes.grams(10), Some(12));
        assert_eq!(boxes.grams(700), Some(13));
        assert_eq!(GiftBoxes::default().stars(5), None);
    }
}
