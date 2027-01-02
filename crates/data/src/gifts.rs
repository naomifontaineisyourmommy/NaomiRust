//! A profile's gifts (`Api::PeerGifts`, `Data::StarGift`): the list, a collectible's
//! traits and what it costs. Also the stories posted to a profile.

use tdr_api::Client;
use tdr_storage::{PeerKey, PeerRow};
use tdr_tl::{enums, functions};

use crate::Result;
use crate::convert::{chat_row, peer_key, user_row};
use crate::media::MediaView;

/// How many gifts, and stories, are asked for at once.
const GIFTS_PAGE: i32 = 50;
const POSTS_PAGE: i32 = 60;

/// How often a trait is met.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rarity {
    Permille(i32),
    Uncommon,
    Rare,
    Epic,
    Legendary,
}

impl Rarity {
    /// `UniqueGiftAttributeText`: "2%", "0.7%".
    pub fn text(self) -> String {
        match self {
            Rarity::Permille(p) if p <= 0 => "<0.1%".into(),
            Rarity::Permille(p) if p % 10 == 0 => format!("{}%", p / 10),
            Rarity::Permille(p) => format!("{}.{}%", p / 10, p % 10),
            Rarity::Uncommon => "uncommon".into(),
            Rarity::Rare => "rare".into(),
            Rarity::Epic => "epic".into(),
            Rarity::Legendary => "legendary".into(),
        }
    }

    fn of(r: &enums::StarGiftAttributeRarity) -> Self {
        use enums::StarGiftAttributeRarity as R;
        match r {
            R::StarGiftAttributeRarity(r) => Rarity::Permille(r.permille),
            R::Uncommon => Rarity::Uncommon,
            R::Rare => Rarity::Rare,
            R::Epic => Rarity::Epic,
            R::Legendary => Rarity::Legendary,
        }
    }
}

/// A model or a symbol: its picture is a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trait {
    pub name: String,
    pub doc: i64,
    pub rarity: Rarity,
    /// Only made of other gifts.
    pub crafted: bool,
}

/// Colors as `0xRRGGBB`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backdrop {
    pub name: String,
    pub id: i32,
    pub center: u32,
    pub edge: u32,
    pub pattern: u32,
    pub text: u32,
    pub rarity: Rarity,
}

/// Who gave a gift before it became a collectible
/// (`starGiftAttributeOriginalDetails`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Details {
    pub from: Option<PeerKey>,
    pub to: PeerKey,
    pub date: i32,
    pub message: String,
}

/// The price of a collectible for sale (`resell_amount`); 0: not in this currency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Resale {
    pub stars: i64,
    /// Billionths of a Gram.
    pub nanos: i64,
    pub grams_only: bool,
    /// Sold on the blockchain, at a fixed price.
    pub on_chain: bool,
    pub fixed: bool,
}

impl Resale {
    fn of(g: &tdr_tl::types::StarGiftUnique) -> Option<Self> {
        let mut out = Self {
            grams_only: g.resale_ton_only,
            on_chain: g.onchain_sale,
            fixed: g.fixed_sale,
            ..Default::default()
        };
        for amount in g.resell_amount.iter().flatten() {
            match amount {
                enums::StarsAmount::StarsAmount(a) => out.stars = a.amount,
                enums::StarsAmount::StarsTonAmount(a) => out.nanos = a.amount,
            }
        }
        (out.stars > 0 || out.nanos > 0).then_some(out)
    }

    /// `UniqueGiftResaleBuyTon`: it is paid for in Grams.
    fn paid_in_grams(self, prefer: bool) -> bool {
        self.nanos > 0 && (self.grams_only || prefer || self.stars <= 0)
    }

    /// `UniqueGiftResaleAsked`: the price told of is in Grams.
    pub fn asked_in_grams(self) -> bool {
        self.paid_in_grams(self.on_chain || self.fixed)
    }

    /// `canBuyResold`; `Some(true)`: for Grams. What is sold on the blockchain is
    /// bought from a wallet.
    pub fn button_in_grams(self) -> Option<bool> {
        let chain = self.on_chain && self.nanos > 0;
        (!chain && (!self.fixed || self.on_chain)).then(|| self.paid_in_grams(false))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unique {
    pub id: i64,
    pub title: String,
    pub slug: String,
    pub num: i32,
    pub owner: Option<PeerKey>,
    pub owner_name: String,
    pub owner_address: String,
    /// In whose profile a gift of a wallet is shown.
    pub host: Option<PeerKey>,
    pub model: Trait,
    pub symbol: Trait,
    pub backdrop: Backdrop,
    pub details: Option<Details>,
    pub issued: i32,
    pub total: i32,
    /// In the smallest units of a currency.
    pub value: Option<(i64, String)>,
    pub value_usd: i64,
    pub value_week_ago_usd: i64,
    /// What the owner asks for it.
    pub resale: Option<Resale>,
    /// Who made this kind of gifts, with the username.
    pub released_by: Option<(PeerKey, String)>,
    /// Its own address on the blockchain.
    pub address: String,
    /// The owner takes offers (`starsMinOffer`, not at a fixed price).
    pub offers: bool,
}

/// `Data::GiftCollection`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub id: i32,
    pub title: String,
    pub icon: Option<i64>,
    pub count: i32,
}

/// `Data::SavedStarGift`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gift {
    /// It in the list: the message or the saved id; 0 for other people's gifts that
    /// are not unique (the server doesn't tell their ids).
    pub key: i64,
    /// `None`: hidden from us.
    pub from: Option<PeerKey>,
    pub date: i32,
    pub message: String,
    pub pinned: bool,
    /// Not shown to others.
    pub hidden: bool,
    /// The kind of gift and its sticker.
    pub kind: i64,
    pub doc: i64,
    pub stars: i64,
    pub left: i32,
    /// 0: not limited.
    pub total: i32,
    pub upgradable: bool,
    /// What this kind is called and which of them this one is (0: not known).
    pub title: String,
    pub num: i32,
    /// Sold by auctions.
    pub auction: bool,
    pub unique: Option<Unique>,
}

impl Gift {
    /// How many of its kind are left and how many there were.
    pub fn availability(&self) -> Option<(i64, i64)> {
        if let Some(u) = &self.unique {
            return (u.total > 0).then(|| (i64::from(u.total - u.issued), i64::from(u.total)));
        }
        (self.total > 0).then(|| (i64::from(self.left), i64::from(self.total)))
    }
}

/// `Api::GiftsFilter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct GiftsFilter {
    /// One of the profile's collections; 0 for all the gifts.
    pub collection: i32,
    pub by_value: bool,
    pub skip_unlimited: bool,
    pub skip_limited: bool,
    pub skip_upgradable: bool,
    pub skip_unique: bool,
}

/// The four kinds of the filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GiftKind {
    Unlimited,
    Limited,
    Upgradable,
    Unique,
}

impl GiftsFilter {
    pub fn shows(&self, kind: GiftKind) -> bool {
        match kind {
            GiftKind::Unlimited => !self.skip_unlimited,
            GiftKind::Limited => !self.skip_limited,
            GiftKind::Upgradable => !self.skip_upgradable,
            GiftKind::Unique => !self.skip_unique,
        }
    }

    pub fn everything(&self) -> bool {
        !(self.skip_unlimited || self.skip_limited || self.skip_upgradable || self.skip_unique)
    }

    /// One of the kinds is turned on or off; something always stays.
    pub fn toggled(mut self, kind: GiftKind) -> Self {
        let flag = match kind {
            GiftKind::Unlimited => &mut self.skip_unlimited,
            GiftKind::Limited => &mut self.skip_limited,
            GiftKind::Upgradable => &mut self.skip_upgradable,
            GiftKind::Unique => &mut self.skip_unique,
        };
        *flag = !*flag;
        if self.skip_unlimited && self.skip_limited && self.skip_upgradable && self.skip_unique {
            match kind {
                GiftKind::Unlimited => self.skip_limited = false,
                _ => self.skip_unlimited = false,
            }
        }
        self
    }

    /// Whether a gift is shown (the demo's lists; the server filters the real).
    pub fn takes(&self, gift: &Gift) -> bool {
        if gift.unique.is_some() {
            !self.skip_unique
        } else if gift.total == 0 {
            !self.skip_unlimited
        } else if gift.upgradable {
            !self.skip_upgradable
        } else {
            !self.skip_limited
        }
    }
}

#[derive(Debug, Default)]
pub struct Gifts {
    pub gifts: Vec<Gift>,
    pub total: i32,
    pub next: Option<String>,
    pub peers: Vec<PeerRow>,
    /// Stickers, models and symbols.
    pub docs: Vec<enums::Document>,
}

/// All the traits a kind of collectibles can have.
#[derive(Debug, Clone, Default)]
pub struct Traits {
    pub models: Vec<Trait>,
    pub symbols: Vec<Trait>,
    pub backdrops: Vec<Backdrop>,
}

/// `payments.uniqueStarGiftValueInfo`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Value {
    pub currency: String,
    pub value: i64,
    pub average: bool,
    pub initial_date: i32,
    pub initial_stars: i64,
    pub initial_price: i64,
    pub last_date: i32,
    pub last_price: i64,
    pub last_on_fragment: bool,
    pub minimum: i64,
    pub average_price: i64,
    pub on_telegram: i32,
    pub on_fragment: i32,
}

fn doc_id(doc: &enums::Document) -> i64 {
    match doc {
        enums::Document::Document(d) => d.id,
        enums::Document::Empty(d) => d.id,
    }
}

fn add_traits(
    list: &[enums::StarGiftAttribute],
    docs: &mut Vec<enums::Document>,
) -> (Traits, Option<Details>) {
    use enums::StarGiftAttribute as A;
    let mut out = Traits::default();
    let mut details = None;
    for a in list {
        match a {
            A::Model(m) => {
                out.models.push(Trait {
                    name: m.name.clone(),
                    doc: doc_id(&m.document),
                    rarity: Rarity::of(&m.rarity),
                    crafted: m.crafted,
                });
                docs.push(m.document.clone());
            }
            A::Pattern(m) => {
                out.symbols.push(Trait {
                    name: m.name.clone(),
                    doc: doc_id(&m.document),
                    rarity: Rarity::of(&m.rarity),
                    crafted: false,
                });
                docs.push(m.document.clone());
            }
            A::Backdrop(b) => out.backdrops.push(Backdrop {
                name: b.name.clone(),
                id: b.backdrop_id,
                center: b.center_color as u32 & 0xff_ffff,
                edge: b.edge_color as u32 & 0xff_ffff,
                pattern: b.pattern_color as u32 & 0xff_ffff,
                text: b.text_color as u32 & 0xff_ffff,
                rarity: Rarity::of(&b.rarity),
            }),
            A::OriginalDetails(d) => {
                details = Some(Details {
                    from: d.sender_id.as_ref().map(peer_key),
                    to: peer_key(&d.recipient_id),
                    date: d.date,
                    message: d.message.as_ref().map(text_of).unwrap_or_default(),
                });
            }
        }
    }
    (out, details)
}

pub(crate) fn text_of(text: &enums::TextWithEntities) -> String {
    let enums::TextWithEntities::TextWithEntities(t) = text;
    t.text.clone()
}

pub(crate) fn unique(
    g: &tdr_tl::types::StarGiftUnique,
    docs: &mut Vec<enums::Document>,
) -> Option<Unique> {
    let (mut traits, details) = add_traits(&g.attributes, docs);
    Some(Unique {
        id: g.id,
        title: g.title.clone(),
        slug: g.slug.clone(),
        num: g.num,
        owner: g.owner_id.as_ref().map(peer_key),
        owner_name: g.owner_name.clone().unwrap_or_default(),
        owner_address: g.owner_address.clone().unwrap_or_default(),
        host: g.host_id.as_ref().map(peer_key),
        model: traits.models.pop()?,
        symbol: traits.symbols.pop()?,
        backdrop: traits.backdrops.pop()?,
        details,
        issued: g.availability_issued,
        total: g.availability_total,
        value: g.value_amount.zip(g.value_currency.clone()),
        value_usd: g.value_usd_amount.unwrap_or(0),
        value_week_ago_usd: g.value_week_ago_usd_amount.unwrap_or(0),
        address: g.gift_address.clone().unwrap_or_default(),
        offers: g.offer_min_stars.is_some_and(|m| m >= 0) && !g.fixed_sale,
        resale: Resale::of(g),
        released_by: g.released_by.as_ref().map(|p| (peer_key(p), String::new())),
    })
}

fn gift(g: &enums::SavedStarGift, docs: &mut Vec<enums::Document>) -> Option<Gift> {
    let enums::SavedStarGift::SavedStarGift(s) = g;
    if s.refunded {
        return None;
    }
    let mut out = of_kind(&s.gift, docs)?;
    if let Some(key) = s.saved_id.or(s.msg_id.map(i64::from)) {
        out.key = key;
    }
    out.from = s.from_id.as_ref().map(peer_key);
    out.date = s.date;
    out.message = s.message.as_ref().map(text_of).unwrap_or_default();
    out.pinned = s.pinned_to_top;
    out.hidden = s.unsaved;
    out.num = s.gift_num.unwrap_or(0);
    Some(out)
}

/// A gift as it is, without who gave it.
pub(crate) fn of_kind(g: &enums::StarGift, docs: &mut Vec<enums::Document>) -> Option<Gift> {
    let mut out = Gift {
        key: 0,
        from: None,
        date: 0,
        message: String::new(),
        pinned: false,
        hidden: false,
        kind: 0,
        doc: 0,
        stars: 0,
        left: 0,
        total: 0,
        upgradable: false,
        title: String::new(),
        num: 0,
        auction: false,
        unique: None,
    };
    match g {
        enums::StarGift::StarGift(g) => {
            out.kind = g.id;
            out.doc = doc_id(&g.sticker);
            out.stars = g.stars;
            out.left = g.availability_remains.unwrap_or(0);
            out.total = g.availability_total.unwrap_or(0);
            out.upgradable = g.upgrade_stars.is_some();
            out.title = g.title.clone().unwrap_or_default();
            out.auction = g.auction;
            docs.push(g.sticker.clone());
        }
        enums::StarGift::Unique(g) => {
            let u = unique(g, docs)?;
            out.kind = g.gift_id;
            out.doc = u.model.doc;
            out.key = g.id;
            out.unique = Some(u);
        }
    }
    Some(out)
}

fn peers_of(chats: &[enums::Chat], users: &[enums::User]) -> Vec<PeerRow> {
    let chats = chats.iter().filter_map(chat_row);
    chats.chain(users.iter().filter_map(user_row)).collect()
}

/// A page of a chat's gifts (`payments.getSavedStarGifts`).
pub async fn saved(
    client: &Client,
    peer: enums::InputPeer,
    filter: GiftsFilter,
    offset: &str,
) -> Result<Gifts> {
    let answer = client
        .invoke(&functions::payments::GetSavedStarGifts {
            exclude_unsaved: false,
            exclude_saved: false,
            exclude_unlimited: filter.skip_unlimited,
            exclude_unique: filter.skip_unique,
            sort_by_value: filter.by_value,
            exclude_upgradable: filter.skip_upgradable,
            exclude_unupgradable: filter.skip_limited,
            peer_color_available: false,
            exclude_hosted: false,
            peer,
            collection_id: Some(filter.collection).filter(|id| *id != 0),
            offset: offset.to_string(),
            limit: GIFTS_PAGE,
        })
        .await?;
    Ok(list_of(answer))
}

pub(crate) fn list_of(answer: enums::payments::SavedStarGifts) -> Gifts {
    let enums::payments::SavedStarGifts::SavedStarGifts(a) = answer;
    let mut out = Gifts {
        total: a.count,
        next: a.next_offset.clone().filter(|n| !n.is_empty()),
        peers: peers_of(&a.chats, &a.users),
        ..Default::default()
    };
    out.gifts = (a.gifts.iter())
        .filter_map(|g| gift(g, &mut out.docs))
        .collect();
    for gift in &mut out.gifts {
        name_maker(gift, &out.peers);
    }
    out
}

/// Who released it comes with the answer; one without a username isn't told of.
fn name_maker(gift: &mut Gift, peers: &[PeerRow]) {
    let Some(unique) = &mut gift.unique else {
        return;
    };
    unique.released_by = unique.released_by.take().and_then(|(peer, _)| {
        let row = peers.iter().find(|r| r.key == peer)?;
        Some((peer, crate::describe::username(row)?))
    });
}

/// A collectible by the name in its link (`payments.getUniqueStarGift`).
pub async fn by_slug(client: &Client, slug: &str) -> Result<Gifts> {
    let request = functions::payments::GetUniqueStarGift {
        slug: slug.to_string(),
    };
    let enums::payments::UniqueStarGift::UniqueStarGift(a) = client.invoke(&request).await?;
    let mut out = Gifts {
        peers: peers_of(&a.chats, &a.users),
        ..Default::default()
    };
    if let Some(mut gift) = of_kind(&a.gift, &mut out.docs) {
        name_maker(&mut gift, &out.peers);
        out.gifts.push(gift);
    }
    Ok(out)
}

/// The collections a profile's gifts are put into (`payments.getStarGiftCollections`).
pub async fn collections(
    client: &Client,
    peer: enums::InputPeer,
) -> Result<(Vec<Collection>, Vec<enums::Document>)> {
    let answer = client
        .invoke(&functions::payments::GetStarGiftCollections { peer, hash: 0 })
        .await?;
    let enums::payments::StarGiftCollections::StarGiftCollections(a) = answer else {
        return Ok(Default::default());
    };
    let mut docs = Vec::new();
    let list = (a.collections.iter())
        .map(|enums::StarGiftCollection::StarGiftCollection(c)| {
            docs.extend(c.icon.clone());
            Collection {
                id: c.collection_id,
                title: c.title.clone(),
                icon: c.icon.as_ref().map(doc_id),
                count: c.gifts_count,
            }
        })
        .collect();
    Ok((list, docs))
}

/// Adds the next page of gifts, without the ones that moved to it meanwhile.
pub fn add_page(list: &mut Vec<Gift>, page: Vec<Gift>) {
    let known: std::collections::HashSet<i64> = list.iter().map(|g| g.key).collect();
    list.extend(
        page.into_iter()
            .filter(|g| g.key == 0 || !known.contains(&g.key)),
    );
}

/// What a kind of collectibles can look like.
pub async fn traits(client: &Client, kind: i64) -> Result<(Traits, Vec<enums::Document>)> {
    let enums::payments::StarGiftUpgradeAttributes::StarGiftUpgradeAttributes(a) = client
        .invoke(&functions::payments::GetStarGiftUpgradeAttributes { gift_id: kind })
        .await?;
    let mut docs = Vec::new();
    let traits = add_traits(&a.attributes, &mut docs).0;
    Ok((traits, docs))
}

pub async fn value(client: &Client, slug: &str) -> Result<Value> {
    let enums::payments::UniqueStarGiftValueInfo::UniqueStarGiftValueInfo(v) = client
        .invoke(&functions::payments::GetUniqueStarGiftValueInfo {
            slug: slug.to_string(),
        })
        .await?;
    Ok(Value {
        currency: v.currency.clone(),
        value: v.value,
        average: v.value_is_average,
        initial_date: v.initial_sale_date,
        initial_stars: v.initial_sale_stars,
        initial_price: v.initial_sale_price,
        last_date: v.last_sale_date.unwrap_or(0),
        last_price: v.last_sale_price.unwrap_or(0),
        last_on_fragment: v.last_sale_on_fragment,
        minimum: v.floor_price.unwrap_or(0),
        average_price: v.average_price.unwrap_or(0),
        on_telegram: v.listed_count.unwrap_or(0),
        on_fragment: v.fragment_listed_count.unwrap_or(0),
    })
}

/// A story posted to a profile.
#[derive(Debug, Clone)]
pub struct Post {
    pub id: i32,
    pub date: i32,
    pub media: MediaView,
    /// Pinned to the profile's top.
    pub pinned: bool,
}

/// Which stories of a profile (`Data::StoryAlbumIdsKey`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PostsOf {
    /// Those on it.
    #[default]
    Saved,
    /// Our own that ran out.
    Archive,
    Album(i32),
    /// Not stories: pictures and videos a mini app shows itself with
    /// (`Info::Media::BotPreviews`).
    Previews,
}

/// `Data::StoryAlbum`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album {
    pub id: i32,
    pub title: String,
}

/// The albums of a profile's stories (`stories.getAlbums`).
pub async fn albums(client: &Client, peer: enums::InputPeer) -> Result<Vec<Album>> {
    let answer = client
        .invoke(&functions::stories::GetAlbums { peer, hash: 0 })
        .await?;
    let enums::stories::Albums::Albums(a) = answer else {
        return Ok(Vec::new());
    };
    Ok((a.albums.into_iter())
        .map(|enums::StoryAlbum::StoryAlbum(a)| Album {
            id: a.album_id,
            title: a.title,
        })
        .collect())
}

#[derive(Debug, Default)]
pub struct Posts {
    pub list: Vec<Post>,
    pub total: i32,
    /// The next page begins after this story (an album's: after so many).
    pub next: Option<i32>,
}

/// The stories on a profile (`stories.getPinnedStories`), in an album, in our
/// archive.
pub async fn posts(
    client: &Client,
    peer: enums::InputPeer,
    of: PostsOf,
    after: i32,
) -> Result<Posts> {
    use functions::stories as f;
    let limit = POSTS_PAGE;
    let offset_id = after;
    let answer = match of {
        PostsOf::Previews => {
            let enums::InputPeer::User(user) = peer else {
                return Ok(Posts::default());
            };
            let bot = crate::profile::input_user(&user);
            return previews(client, bot).await;
        }
        PostsOf::Saved => {
            let request = f::GetPinnedStories {
                peer,
                offset_id,
                limit,
            };
            client.invoke(&request).await?
        }
        PostsOf::Archive => {
            let request = f::GetStoriesArchive {
                peer,
                offset_id,
                limit,
            };
            client.invoke(&request).await?
        }
        PostsOf::Album(album_id) => {
            let request = f::GetAlbumStories {
                peer,
                album_id,
                offset: after,
                limit,
            };
            client.invoke(&request).await?
        }
    };
    let enums::stories::Stories::Stories(a) = answer;
    let top = a.pinned_to_top.clone().unwrap_or_default();
    let mut last = 0;
    let mut list: Vec<Post> = Vec::new();
    for story in &a.stories {
        let enums::StoryItem::StoryItem(s) = story else {
            continue;
        };
        last = s.id;
        if let Some(media) = crate::media::media_view(&s.media) {
            list.push(Post {
                id: s.id,
                date: s.date,
                media,
                pinned: top.contains(&s.id),
            });
        }
    }
    // The pinned ones first, in their own order.
    list.sort_by_key(|p| top.iter().position(|id| *id == p.id).unwrap_or(usize::MAX));
    if let PostsOf::Album(_) = of {
        let got = after + a.stories.len() as i32;
        return Ok(Posts {
            list,
            total: a.count,
            next: (got > after && got < a.count).then_some(got),
        });
    }
    let more = last > 0 && after != last && a.stories.len() as i32 >= POSTS_PAGE;
    Ok(Posts {
        list,
        total: a.count,
        next: more.then_some(last),
    })
}

/// A bot's previews (`bots.getPreviewMedias`), all at once.
async fn previews(client: &Client, bot: enums::InputUser) -> Result<Posts> {
    let request = functions::bots::GetPreviewMedias { bot };
    let answer = client.invoke(&request).await?;
    let list: Vec<Post> = (1..)
        .zip(&answer)
        .filter_map(|(id, enums::BotPreviewMedia::BotPreviewMedia(p))| {
            Some(Post {
                id,
                date: p.date,
                media: crate::media::media_view(&p.media)?,
                pinned: false,
            })
        })
        .collect();
    Ok(Posts {
        total: list.len() as i32,
        list,
        next: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn something_is_always_shown() {
        use GiftKind::*;
        let only_unlimited = GiftsFilter::default()
            .toggled(Limited)
            .toggled(Upgradable)
            .toggled(Unique);
        assert!(only_unlimited.shows(Unlimited) && !only_unlimited.shows(Unique));
        let after = only_unlimited.toggled(Unlimited);
        assert!(after.shows(Limited) && !after.shows(Unlimited));
        let only_unique = GiftsFilter::default()
            .toggled(Limited)
            .toggled(Upgradable)
            .toggled(Unlimited);
        assert!(only_unique.toggled(Unique).shows(Unlimited));
        assert!(GiftsFilter::default().everything());
    }

    #[test]
    fn pages_keep_gifts_without_ids() {
        let gift = |key: i64| Gift {
            key,
            from: None,
            date: 0,
            message: String::new(),
            pinned: false,
            hidden: false,
            kind: 0,
            doc: 0,
            stars: 0,
            left: 0,
            total: 0,
            upgradable: false,
            title: String::new(),
            num: 0,
            auction: false,
            unique: None,
        };
        let mut list = vec![gift(0), gift(7), gift(0)];
        add_page(&mut list, vec![gift(0), gift(7), gift(8), gift(0)]);
        let keys: Vec<i64> = list.iter().map(|g| g.key).collect();
        assert_eq!(keys, [0, 7, 0, 0, 8, 0]);
    }

    #[test]
    fn rarities() {
        assert_eq!(Rarity::Permille(20).text(), "2%");
        assert_eq!(Rarity::Permille(7).text(), "0.7%");
        assert_eq!(Rarity::Permille(0).text(), "<0.1%");
        assert_eq!(Rarity::Epic.text(), "epic");
    }
}
