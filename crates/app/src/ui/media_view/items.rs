//! What the viewer pages through: the photos of a chat (the loaded ones at once, the
//! rest from the server), or those of one message.

use std::sync::Arc;

use tdr_data::media::{FileLoc, MediaView, PhotoRef};
use tdr_data::tdr_storage::PeerKey;

use crate::bridge::MessageItem;

/// One picture; several of one message differ by `part`.
#[derive(Clone)]
pub struct Item {
    pub peer: PeerKey,
    pub id: i32,
    pub part: usize,
    pub photo: PhotoRef,
    pub message: Arc<MessageItem>,
    /// The same for the pictures shown together under it.
    pub group: Option<i64>,
}

impl Item {
    pub fn key(&self) -> (i32, usize) {
        (self.id, self.part)
    }

    pub fn file(&self) -> Option<FileLoc> {
        self.photo.large().map(|s| self.photo.file(s))
    }

    /// The size it is shown at, style pixels (`photo->width()`).
    pub fn size(&self) -> (f32, f32) {
        self.photo
            .large()
            .filter(|s| s.w > 0 && s.h > 0)
            .map_or((1., 1.), |s| (s.w as f32, s.h as f32))
    }
}

/// A chat's message with a photo as what the viewer pages through.
pub fn chat_item(peer: PeerKey, message: &Arc<MessageItem>) -> Option<Item> {
    match message.media_view.as_deref() {
        Some(MediaView::Photo { photo, .. }) if message.id > 0 => Some(Item {
            peer,
            id: message.id,
            part: 0,
            photo: photo.clone(),
            message: message.clone(),
            group: message.grouped_id,
        }),
        _ => None,
    }
}

/// The photos inside one message's media: a preview's, those paid for.
pub fn inner_items(peer: PeerKey, message: &Arc<MessageItem>) -> Vec<Item> {
    let photos: Vec<&PhotoRef> = match message.media_view.as_deref() {
        Some(MediaView::Photo { photo, .. }) => vec![photo],
        Some(MediaView::Paid {
            locked: false,
            items,
            ..
        }) => items
            .iter()
            .filter_map(|i| match i {
                MediaView::Photo { photo, .. } => Some(photo),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    let group = (photos.len() > 1).then_some(0);
    photos
        .into_iter()
        .enumerate()
        .map(|(part, photo)| Item {
            peer,
            id: message.id,
            part,
            photo: photo.clone(),
            message: message.clone(),
            group,
        })
        .collect()
}

/// Joins a page that came with what is shown: both are whole parts of one list, so they
/// make a whole part when they meet. `false`: they do not.
pub fn merge(have: &mut Vec<Item>, came: Vec<Item>) -> bool {
    let (Some(first), Some(last)) = (have.first(), have.last()) else {
        *have = came;
        return true;
    };
    let (Some(c_first), Some(c_last)) = (came.first(), came.last()) else {
        return false;
    };
    if c_first.id > last.id || c_last.id < first.id {
        return false;
    }
    let (from, till) = (first.id, last.id);
    let mut older: Vec<Item> = Vec::new();
    let mut newer: Vec<Item> = Vec::new();
    for item in came {
        if item.id < from {
            older.push(item);
        } else if item.id > till {
            newer.push(item);
        }
    }
    older.append(have);
    older.append(&mut newer);
    *have = older;
    true
}

/// The pictures shown together with the one at `index`: where they begin and end.
pub fn together(items: &[Item], index: usize) -> std::ops::Range<usize> {
    let Some(group) = items.get(index).and_then(|i| i.group) else {
        return index..index;
    };
    let same = |i: &&Item| i.group == Some(group);
    let before = items[..index].iter().rev().take_while(same).count();
    let after = items[index..].iter().take_while(same).count();
    index - before..index + after
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i32, group: Option<i64>) -> Item {
        let history = crate::bridge::media_view::demo_message();
        let photo = match history.media_view.as_deref() {
            Some(MediaView::Photo { photo, .. }) => photo.clone(),
            _ => unreachable!("the demo's first message is a photo"),
        };
        Item {
            peer: PeerKey::user(1),
            id,
            part: 0,
            photo,
            message: Arc::new(history),
            group,
        }
    }

    fn items(ids: &[i32]) -> Vec<Item> {
        ids.iter().map(|&id| item(id, None)).collect()
    }

    fn ids(items: &[Item]) -> Vec<i32> {
        items.iter().map(|i| i.id).collect()
    }

    #[test]
    fn pages_join_where_they_meet() {
        let mut have = items(&[5, 7, 9]);
        assert!(merge(&mut have, items(&[1, 3, 5, 7])));
        assert_eq!(ids(&have), [1, 3, 5, 7, 9]);
        assert!(merge(&mut have, items(&[9, 12])));
        assert_eq!(ids(&have), [1, 3, 5, 7, 9, 12]);
        // Something may be between: not joined.
        assert!(!merge(&mut have, items(&[20, 21])));
        assert!(!merge(&mut have, Vec::new()));
        assert_eq!(have.len(), 6);
    }

    #[test]
    fn an_album_is_its_neighbours_of_one_group() {
        let list = [
            item(1, Some(7)),
            item(2, Some(8)),
            item(3, Some(8)),
            item(4, None),
            item(5, Some(8)),
        ];
        assert_eq!(together(&list, 2), 1..3);
        assert_eq!(together(&list, 0), 0..1);
        assert!(together(&list, 3).is_empty());
    }
}
