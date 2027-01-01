//! Messages of the demo with cards (`--cards`): giveaways, checklists, dice, paid
//! media, stories.

use tdr_data::media::{GiveawayView, MediaView, PhotoRef, TodoTask, TodoView, WinnersView};

use super::card::{self, CardPeer, MessageCard};
use super::*;

fn peer(id: i64, name: &str) -> CardPeer {
    CardPeer {
        key: PeerKey::user(id),
        name: name.into(),
        author: Author {
            key: Some(PeerKey::user(id)),
            initials: initials(name),
            color: color_index(id),
            photo: None,
            verification: None,
            badge: PeerBadge::None,
        },
    }
}

fn photos(media: &[MessageItem]) -> Vec<PhotoRef> {
    (media.iter())
        .filter_map(|m| match m.media_view.as_deref()? {
            MediaView::Photo { photo, .. } => Some(photo.clone()),
            _ => None,
        })
        .collect()
}

/// `media`: messages with pictures to take them from.
pub(super) fn messages(first: i32, like: &MessageItem, media: &[MessageItem]) -> Vec<MessageItem> {
    let chats = vec![
        peer(4, "Telegram Tips"),
        peer(2, "Rust Developers"),
        peer(6, "Weekend Hiking"),
    ];
    let people = vec![
        peer(1, "Alice Johnson"),
        peer(5, "Mom"),
        peer(7, "Daniel Kim"),
        peer(9, "Bob Smith"),
    ];
    let giveaway = GiveawayView {
        channels: vec![1, 2, 3],
        countries: Vec::new(),
        prize: String::new(),
        quantity: 100,
        months: 0,
        stars: 5000,
        until: like.date + 86400,
        only_new: false,
    };
    let winners = WinnersView {
        channel: 4,
        more_channels: 2,
        launch: 1,
        winners: vec![1, 5, 7, 9],
        count: 100,
        unclaimed: 0,
        prize: String::new(),
        months: 0,
        stars: 5000,
        until: like.date,
        only_new: false,
    };
    let task = |id, text: &str, by: Option<i64>| TodoTask {
        id,
        text: text.into(),
        done_by: by.map(PeerKey::user),
    };
    let todo = TodoView {
        title: "What to take to the mountains".into(),
        items: vec![
            task(1, "A tent for three and its pegs", Some(1)),
            task(2, "Water", None),
            task(
                3,
                "A long task that takes more than one line of the bubble, as it has to say a lot",
                Some(7),
            ),
            task(4, "Matches", None),
        ],
        others_complete: true,
    };
    let pictures = photos(media);
    let paid = |n: usize, locked| MediaView::Paid {
        stars: 50,
        locked,
        items: (pictures.iter().take(n))
            .map(|p| MediaView::Photo {
                photo: p.clone(),
                spoiler: false,
            })
            .collect(),
    };
    let dice = |emoji: &str, value| MediaView::Dice {
        emoji: emoji.into(),
        value,
    };
    let list: Vec<(MediaView, Option<MessageCard>, &str)> = vec![
        (
            MediaView::Giveaway(giveaway.clone()),
            Some(MessageCard::Parts(card::demo_start(&giveaway, chats))),
            "",
        ),
        (
            MediaView::Winners(winners.clone()),
            Some(MessageCard::Parts(card::demo_results(
                &winners,
                people.clone(),
            ))),
            "",
        ),
        (MediaView::Todo(todo), Some(MessageCard::People(people)), ""),
        (paid(1, true), None, "A picture to unlock"),
        (paid(3, false), None, ""),
        (dice("🎲", 0), None, ""),
        (dice("🎰", 0), None, ""),
    ];
    let mut out: Vec<MessageItem> = list
        .into_iter()
        .enumerate()
        .map(|(i, (view, card, text))| MessageItem {
            id: first + i as i32,
            out: i == 2,
            text: text.into(),
            entities: Vec::new(),
            media: Some(String::new()),
            media_view: Some(Arc::new(view)),
            card: card.map(Arc::new),
            reply: None,
            forwarded: None,
            reactions: None,
            grouped_id: None,
            service: None,
            ..like.clone()
        })
        .collect();
    if let Some(story) = pictures.first() {
        out.push(MessageItem {
            id: first + 50,
            media_view: Some(Arc::new(MediaView::Photo {
                photo: story.clone(),
                spoiler: false,
            })),
            forwarded: Some(ForwardLine {
                link: None,
                name: "Alice Johnson".into(),
                author: Some(peer(1, "Alice Johnson").author),
                story: true,
            }),
            card: None,
            text: String::new(),
            ..out[0].clone()
        });
    }
    out.push(MessageItem {
        id: first + 51,
        service: Some(String::new()),
        card: Some(Arc::new(MessageCard::Parts(service_message::demo_mention(
            peer(1, "Alice Johnson").author,
        )))),
        media: None,
        media_view: None,
        forwarded: None,
        ..out[0].clone()
    });
    out
}
