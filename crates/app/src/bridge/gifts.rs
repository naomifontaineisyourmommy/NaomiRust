//! A profile's gifts and posted stories: the demo's (the real ones are asked for in
//! `bridge/profile.rs`).

use tdr_data::gifts::{Backdrop, Details, Gift, GiftsFilter, Post, Rarity, Trait, Traits, Unique};
use tdr_data::gifts::{Resale, Value};
use tdr_data::media::{DocKind, MediaView};
use tdr_data::tdr_storage::PeerKey;

use super::{DEMO_CUSTOM_EMOJI, MessageItem};

/// Who has gifts and posts in the demo: Alice many, the channel one.
pub fn demo_count(peer: PeerKey) -> i32 {
    demo_gifts(peer, GiftsFilter::default()).len() as i32
}

const BACKDROPS: [(&str, u32, u32, u32, u32); 5] = [
    ("Black", 0x363738, 0x0e0f0f, 0x6c6868, 0xa9a7a6),
    ("Azure Blue", 0x5db1cb, 0x448bab, 0x0a7992, 0xc3eaf5),
    ("Mint Green", 0x7ecb82, 0x3f9e6b, 0x0b7a3d, 0xc8f3cf),
    ("Fire Engine", 0xf05f4e, 0xb9342c, 0x8f0f10, 0xffd7cf),
    ("Lavender", 0xb789e4, 0x8a5abc, 0x5f2d96, 0xeedcff),
];

fn backdrop(i: usize) -> Backdrop {
    let (name, center, edge, pattern, text) = BACKDROPS[i % BACKDROPS.len()];
    Backdrop {
        name: name.into(),
        id: i as i32,
        center,
        edge,
        pattern,
        text,
        rarity: Rarity::Permille(10 + 5 * i as i32),
    }
}

fn picture(name: &str, i: usize, permille: i32) -> Trait {
    Trait {
        name: name.into(),
        doc: DEMO_CUSTOM_EMOJI[i % DEMO_CUSTOM_EMOJI.len()].0,
        rarity: Rarity::Permille(permille),
        crafted: false,
    }
}

const MODELS: [&str; 6] = [
    "Hello",
    "Birthday",
    "Crystal",
    "Robot",
    "Night Sky",
    "Classic",
];
const SYMBOLS: [&str; 4] = ["Wave", "Candle", "Gem", "Gear"];

fn unique(owner: PeerKey, i: usize) -> Unique {
    // One of them lives on the blockchain, in a wallet.
    let chain = i == 4;
    Unique {
        id: 700 + i as i64,
        title: "Demo Diamond".into(),
        slug: format!("DemoDiamond-{}", 1200 + i),
        num: 1200 + i as i32,
        owner: (!chain).then_some(owner),
        owner_name: String::new(),
        owner_address: if chain {
            DEMO_ADDRESS.into()
        } else {
            String::new()
        },
        host: chain.then_some(owner),
        model: picture(MODELS[i % 6], i + 2, 20),
        symbol: picture(SYMBOLS[i % 4], i, 7),
        backdrop: backdrop(i),
        details: (i == 0).then(|| Details {
            from: Some(PeerKey::user(7)),
            to: owner,
            date: 1_735_000_000,
            message: "Happy birthday!".into(),
        }),
        issued: 18_568,
        total: 19_856,
        value: Some((4_210 + 100 * i as i64, "USD".into())),
        value_usd: 4_210,
        value_week_ago_usd: 4_100,
        // One for sale for Stars, one for Grams.
        resale: match i {
            2 => Some(Resale {
                stars: 5_555,
                nanos: 118_300_000_000,
                ..Default::default()
            }),
            5 => Some(Resale {
                stars: 5_555,
                nanos: 118_300_000_000,
                grams_only: true,
                ..Default::default()
            }),
            _ => None,
        },
        released_by: (i == 3).then(|| (PeerKey::user(4), "telegramtips".into())),
        address: if chain {
            DEMO_ADDRESS.into()
        } else {
            String::new()
        },
        offers: i.is_multiple_of(2),
    }
}

pub const DEMO_ADDRESS: &str = "UQDemoDemoDemoDemoDemoDemoDemoDemoDemoDemoDemo01";

/// What Alice wears beside her name.
pub fn demo_collectible() -> tdr_data::profile::Collectible {
    let u = unique(PeerKey::user(1), 0);
    tdr_data::profile::Collectible {
        id: u.id,
        doc: u.model.doc,
        pattern: u.symbol.doc,
        title: format!("{} #{}", u.title, u.num),
        slug: u.slug,
        center: u.backdrop.center,
        edge: u.backdrop.edge,
        pattern_color: u.backdrop.pattern,
        text: u.backdrop.text,
    }
}

pub fn demo_wallet() -> tdr_data::profile::WalletCard {
    use tdr_data::profile::CardSticker;
    let sticker = |x: f64, y: f64, rotation: f64, i: usize| CardSticker {
        x,
        y,
        w: 22.,
        h: 36.,
        rotation,
        doc: DEMO_CUSTOM_EMOJI[i % DEMO_CUSTOM_EMOJI.len()].0,
    };
    tdr_data::profile::WalletCard {
        address: DEMO_ADDRESS.into(),
        balance: 6_695_840_000_000,
        stickers: vec![
            sticker(20., 18., -12., 0),
            sticker(48., 12., 8., 1),
            sticker(76., 24., 18., 2),
            sticker(66., 78., -8., 3),
        ],
        look: Some(Box::new(unique(PeerKey::user(1), 1))),
        ..Default::default()
    }
}

pub fn demo_collections(peer: PeerKey) -> Vec<tdr_data::gifts::Collection> {
    let names = ["Diamonds", "Birthday", "From friends", "Rare", "For sale"];
    let of = |(i, name): (usize, &&str)| tdr_data::gifts::Collection {
        id: i as i32 + 1,
        title: name.to_string(),
        icon: Some(DEMO_CUSTOM_EMOJI[i % DEMO_CUSTOM_EMOJI.len()].0),
        count: 4,
    };
    let count = if peer.id == 1 { names.len() } else { 0 };
    names[..count].iter().enumerate().map(of).collect()
}

pub fn demo_gifts(peer: PeerKey, filter: GiftsFilter) -> Vec<Gift> {
    let count = match peer.id {
        1 => 14,
        4 => 1,
        _ => return Vec::new(),
    };
    let mut list: Vec<Gift> = (0..count)
        .map(|i| {
            let collectible = (i < 6).then(|| unique(peer, i));
            Gift {
                key: i as i64 + 1,
                from: (i % 3 != 2).then(|| PeerKey::user([2, 7][i % 2])),
                date: 1_735_000_000 - 86_400 * i as i32,
                message: if i == 7 {
                    "Congratulations!".into()
                } else {
                    String::new()
                },
                pinned: i < 4 && collectible.is_some(),
                hidden: false,
                kind: if collectible.is_some() {
                    50
                } else {
                    60 + i as i64
                },
                doc: DEMO_CUSTOM_EMOJI[(i + 2) % DEMO_CUSTOM_EMOJI.len()].0,
                stars: 50 * (i as i64 + 1),
                left: if i % 2 == 0 { 0 } else { 1200 },
                total: if (6..10).contains(&i) { 25_000 } else { 0 },
                upgradable: i == 8,
                title: if i == 7 {
                    "Lucky Box".into()
                } else {
                    String::new()
                },
                num: if i == 7 { 9_658 } else { 0 },
                auction: i == 9,
                unique: collectible,
            }
        })
        .filter(|g| filter.takes(g))
        .collect();
    if filter.by_value {
        list.sort_by_key(|g| {
            let value = g.unique.as_ref().and_then(|u| u.value.as_ref());
            std::cmp::Reverse(value.map_or(g.stars, |v| v.0 * 100))
        });
    }
    list
}

pub fn demo_traits() -> Traits {
    Traits {
        models: (0..12)
            .map(|i| picture(MODELS[i % 6], i, 5 + 3 * i as i32))
            .collect(),
        symbols: (0..8)
            .map(|i| picture(SYMBOLS[i % 4], i, 4 + 2 * i as i32))
            .collect(),
        backdrops: (0..BACKDROPS.len()).map(backdrop).collect(),
    }
}

pub fn demo_value() -> Value {
    Value {
        currency: "USD".into(),
        value: 4_210,
        average: false,
        initial_date: 1_719_000_000,
        initial_stars: 25,
        initial_price: 47,
        last_date: 1_734_000_000,
        last_price: 4_210,
        last_on_fragment: false,
        minimum: 3_990,
        average_price: 4_120,
        on_telegram: 1_934,
        on_fragment: 12,
    }
}

/// Every photo and video of the demo's chats as a story.
pub fn demo_posts<'a>(peer: PeerKey, sent: impl Iterator<Item = &'a MessageItem>) -> Vec<Post> {
    if !matches!(peer.id, 1 | 4) {
        return Vec::new();
    }
    let mut list: Vec<Post> = sent
        .filter_map(|m| {
            let media = m.media_view.as_deref()?.clone();
            let shown = match &media {
                MediaView::Photo { .. } => true,
                MediaView::Document { doc, .. } => doc.kind == DocKind::Video,
                _ => false,
            };
            shown.then_some(Post {
                id: 0,
                date: m.date,
                media,
                pinned: false,
            })
        })
        .take(11)
        .collect();
    // Enough of them to scroll.
    list = list.iter().cycle().take(4 * list.len()).cloned().collect();
    let count = list.len() as i32;
    for (i, post) in list.iter_mut().enumerate() {
        post.id = count - i as i32;
        post.date -= 5 * 86_400 * i as i32;
        post.pinned = i == 0;
    }
    list
}
