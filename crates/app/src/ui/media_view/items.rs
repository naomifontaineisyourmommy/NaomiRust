//! What the viewer pages through: the photos and videos or the GIFs of a chat (the loaded ones at once,
//! the rest from the server), those of one message, or somebody's profile photos.

use std::sync::Arc;

use tdr_data::media::{DocKind, DocRef, FileLoc, MediaView, PhotoRef};
use tdr_data::media_view::{Kind, Portrait};
use tdr_data::tdr_storage::{PeerKey, PeerKind};

use crate::bridge::MessageItem;

/// What is shown.
#[derive(Clone)]
pub enum Media {
    Photo(PhotoRef),
    /// A GIF or a video.
    Film(Box<DocRef>),
}

/// One picture; several of one message differ by `part`.
#[derive(Clone)]
pub struct Item {
    pub peer: PeerKey,
    pub id: i32,
    pub part: usize,
    pub media: Media,
    /// A profile photo has none.
    pub message: Option<Arc<MessageItem>>,
    /// 0: not known yet.
    pub date: i32,
    /// The same for the pictures shown together under it.
    pub group: Option<i64>,
}

impl Item {
    pub fn key(&self) -> (i32, usize) {
        (self.id, self.part)
    }

    pub fn file(&self) -> Option<FileLoc> {
        match &self.media {
            Media::Photo(photo) => photo.large().map(|s| photo.file(s)),
            Media::Film(doc) => Some(doc.file()),
        }
    }

    /// The photo's or the document's id.
    pub fn media_id(&self) -> i64 {
        match &self.media {
            Media::Photo(photo) => photo.id,
            Media::Film(doc) => doc.id,
        }
    }

    pub fn film(&self) -> Option<&DocRef> {
        match &self.media {
            Media::Photo(_) => None,
            Media::Film(doc) => Some(doc),
        }
    }

    /// It has controls under it.
    pub fn is_video(&self) -> bool {
        self.film().is_some_and(|doc| doc.kind == DocKind::Video)
    }

    /// Its inline thumbnail.
    pub fn stripped(&self) -> Option<&[u8]> {
        match &self.media {
            Media::Photo(photo) => photo.stripped.as_deref(),
            Media::Film(doc) => doc.stripped.as_deref(),
        }
    }

    /// The bytes to download.
    pub fn bytes(&self) -> usize {
        match &self.media {
            Media::Photo(photo) => photo.large().map_or(0, |s| s.size.max(0) as usize),
            Media::Film(doc) => doc.size.max(0) as usize,
        }
    }

    /// `hasCopyMediaRestriction`.
    pub fn restricted(&self) -> bool {
        (self.message.as_ref()).is_some_and(|m| m.perms.noforwards)
    }

    /// The name its file is saved under.
    pub fn file_name(&self) -> String {
        match &self.media {
            Media::Photo(_) => crate::downloads::dated_name("photo", ".jpg", self.date),
            Media::Film(doc) => crate::downloads::document_name(doc, self.date),
        }
    }

    /// Which of the chat's media it is paged with (`sharedMediaType`).
    pub fn kind(&self) -> Kind {
        match &self.media {
            Media::Film(doc) if doc.kind == DocKind::Gif => Kind::Gif,
            Media::Photo(_) | Media::Film(_) => Kind::PhotoVideo,
        }
    }

    /// The size it is shown at, style pixels (`photo->width()`).
    pub fn size(&self) -> (f32, f32) {
        let size = match &self.media {
            Media::Photo(photo) => photo.large().map(|s| (s.w, s.h)),
            Media::Film(doc) => Some((doc.w, doc.h)),
        };
        size.filter(|(w, h)| *w > 0 && *h > 0)
            .map_or((1., 1.), |(w, h)| (w as f32, h as f32))
    }
}

fn is_film(doc: &DocRef) -> bool {
    matches!(doc.kind, DocKind::Gif | DocKind::Video)
}

fn shown(view: &MediaView) -> Option<Media> {
    match view {
        MediaView::Photo { photo, .. } => Some(Media::Photo(photo.clone())),
        MediaView::Document { doc, .. } if is_film(doc) => Some(Media::Film(Box::new(doc.clone()))),
        _ => None,
    }
}

/// A chat's message with a photo, a video or a GIF as what the viewer pages through.
pub fn chat_item(peer: PeerKey, message: &Arc<MessageItem>) -> Option<Item> {
    if message.id <= 0 {
        return None;
    }
    Some(Item {
        peer,
        id: message.id,
        part: 0,
        media: shown(message.media_view.as_deref()?)?,
        message: Some(message.clone()),
        date: message.date,
        group: message.grouped_id,
    })
}

/// The pictures inside one message's media: a preview's, an invoice's, those paid for.
pub fn inner_items(peer: PeerKey, message: &Arc<MessageItem>) -> Vec<Item> {
    let media: Vec<Media> = match message.media_view.as_deref() {
        Some(MediaView::Paid {
            locked: false,
            items,
            ..
        }) => items.iter().filter_map(shown).collect(),
        // `WebPage::replaceAttachLink`: a photo with texts opens the link instead.
        Some(MediaView::WebPage(page)) => match (&page.document, &page.photo) {
            (Some(doc), _) if is_film(doc) => vec![Media::Film(Box::new(doc.clone()))],
            (None, Some(photo)) if page_is_photo(page) => vec![Media::Photo(photo.clone())],
            _ => Vec::new(),
        },
        Some(MediaView::Invoice {
            photo: Some(photo), ..
        }) => vec![Media::Photo(photo.clone())],
        Some(view) => shown(view).into_iter().collect(),
        None => Vec::new(),
    };
    let group = (media.len() > 1).then_some(0);
    media
        .into_iter()
        .enumerate()
        .map(|(part, media)| Item {
            peer,
            id: message.id,
            part,
            media,
            message: Some(message.clone()),
            date: message.date,
            group,
        })
        .collect()
}

/// A link's preview without texts: only its photo.
pub fn page_is_photo(page: &tdr_data::media::WebPageView) -> bool {
    page.site_name.is_empty() && page.title.is_empty() && page.description.is_empty()
}

/// Somebody's profile photo: the one at `place` from the newest. They differ by `part`.
pub fn portrait_item(peer: PeerKey, portrait: Portrait, place: usize) -> Item {
    Item {
        peer,
        id: portrait.id,
        part: place,
        media: Media::Photo(portrait.photo),
        message: None,
        date: portrait.date,
        // All of a user's stand in the row under the shown one.
        group: (peer.kind == PeerKind::User).then_some(0),
    }
}

/// Puts the profile photos that came where they belong: a user's newest first, a chat's
/// oldest first. Returns where the shown one is now.
pub fn merge_portraits(
    have: &mut Vec<Item>,
    shown: usize,
    peer: PeerKey,
    (known, list): (usize, Vec<Portrait>),
) -> usize {
    let user = peer.kind == PeerKind::User;
    let own = have.get(shown).map(Item::media_id);
    let came = (list.into_iter().enumerate()).map(|(k, p)| portrait_item(peer, p, known + k));
    let mut all: Vec<Item> = if known == 0 {
        Vec::new()
    } else {
        std::mem::take(have)
    };
    if !user {
        all.reverse();
    }
    for item in came {
        if !all.iter().any(|i| i.media_id() == item.media_id()) {
            all.push(item);
        }
    }
    // The shown one is not among them (set for us, or for those who may not see others).
    if let Some(id) = own
        && !all.iter().any(|i| i.media_id() == id)
        && let Some(mut item) = have.get(shown).cloned()
    {
        item.part = usize::MAX;
        all.insert(0, item);
    }
    if !user {
        all.reverse();
    }
    *have = all;
    own.and_then(|id| have.iter().position(|i| i.media_id() == id))
        .unwrap_or(0)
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
            media: Media::Photo(photo),
            date: history.date,
            message: Some(Arc::new(history)),
            group,
        }
    }

    fn portraits(ids: &[i64]) -> Vec<Portrait> {
        let Media::Photo(photo) = item(1, None).media else {
            unreachable!("a photo");
        };
        let one = |&id: &i64| Portrait {
            photo: PhotoRef {
                id,
                ..photo.clone()
            },
            date: 1,
            id: 0,
        };
        ids.iter().map(one).collect()
    }

    fn media_ids(items: &[Item]) -> Vec<i64> {
        items.iter().map(Item::media_id).collect()
    }

    #[test]
    fn profile_photos_keep_the_shown_one() {
        let user = PeerKey::user(1);
        let mut have = vec![portrait_item(user, portraits(&[5]).remove(0), 0)];
        let at = merge_portraits(&mut have, 0, user, (0, portraits(&[5, 4, 3])));
        assert_eq!((at, media_ids(&have)), (0, vec![5, 4, 3]));
        let at = merge_portraits(&mut have, 2, user, (3, portraits(&[2, 1])));
        assert_eq!((at, media_ids(&have)), (2, vec![5, 4, 3, 2, 1]));
        // One that the list does not know stays in front.
        let mut have = vec![portrait_item(user, portraits(&[9]).remove(0), 0)];
        let at = merge_portraits(&mut have, 0, user, (0, portraits(&[5, 4])));
        assert_eq!((at, media_ids(&have)), (0, vec![9, 5, 4]));
    }

    #[test]
    fn photos_of_a_group_go_from_the_oldest() {
        let group = PeerKey {
            kind: PeerKind::Chat,
            id: 1,
        };
        let mut have = vec![portrait_item(group, portraits(&[5]).remove(0), 0)];
        let at = merge_portraits(&mut have, 0, group, (0, portraits(&[5, 4])));
        assert_eq!((at, media_ids(&have)), (1, vec![4, 5]));
        let at = merge_portraits(&mut have, at, group, (2, portraits(&[3])));
        assert_eq!((at, media_ids(&have)), (2, vec![3, 4, 5]));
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
