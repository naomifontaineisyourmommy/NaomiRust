//! Link previews that come after their message (`updateWebPage`,
//! `Data::Session::processWebpage`).

use std::collections::HashMap;
use std::sync::Mutex;

use tdr_storage::{MessageRow, PeerKey};
use tdr_tl::enums;

/// Messages whose preview the server is still making, by the page's id.
/// The messages waiting for a page, by its id.
type Waiting = HashMap<i64, Vec<(PeerKey, i32)>>;

static PENDING: Mutex<Option<Waiting>> = Mutex::new(None);

fn page_of(message: &mut enums::Message) -> Option<&mut enums::WebPage> {
    let enums::Message::Message(m) = message else {
        return None;
    };
    match m.media.as_mut()? {
        enums::MessageMedia::WebPage(w) => Some(&mut w.webpage),
        _ => None,
    }
}

pub(crate) fn id_of(page: &enums::WebPage) -> Option<i64> {
    match page {
        enums::WebPage::Empty(p) => Some(p.id),
        enums::WebPage::Pending(p) => Some(p.id),
        enums::WebPage::WebPage(p) => Some(p.id),
        enums::WebPage::NotModified(_) => None,
    }
}

/// A message came from the server: its preview may be still to come.
pub(crate) fn note(message: &enums::Message, peer: PeerKey, id: i32) {
    let enums::Message::Message(m) = message else {
        return;
    };
    if let Some(enums::MessageMedia::WebPage(w)) = &m.media
        && let enums::WebPage::Pending(p) = &w.webpage
    {
        let mut pending = PENDING.lock().unwrap();
        let list = pending.get_or_insert_default().entry(p.id).or_default();
        if !list.contains(&(peer, id)) {
            list.push((peer, id));
        }
    }
}

/// The messages that wait for this page.
pub(crate) fn waiting(page: i64) -> Vec<(PeerKey, i32)> {
    let pending = PENDING.lock().unwrap();
    (pending.as_ref())
        .and_then(|p| p.get(&page).cloned())
        .unwrap_or_default()
}

pub(crate) fn done(page: i64) {
    if let Some(pending) = PENDING.lock().unwrap().as_mut() {
        pending.remove(&page);
    }
}

/// Puts the page into the message that has it. `true`: it changed.
pub(crate) fn put(message: &mut enums::Message, page: &enums::WebPage) -> bool {
    match page_of(message) {
        Some(was) if id_of(was) == id_of(page) && was != page => {
            *was = page.clone();
            true
        }
        _ => false,
    }
}

/// A cached message to ask the server for again: its preview never came, or it was
/// kept without its object.
pub(crate) fn unfinished(row: &MessageRow) -> bool {
    if row.id <= 0 {
        return false;
    }
    if row.raw.is_none() {
        return row.out && (row.text.contains("://") || row.text.contains("t.me/"));
    }
    crate::describe::parse::<enums::Message>(&row.raw)
        .as_mut()
        .and_then(page_of)
        .is_some_and(|p| matches!(p, enums::WebPage::Pending(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tdr_tl::types;

    #[test]
    fn a_page_replaces_only_itself() {
        let pending = |id| {
            enums::WebPage::Pending(Box::new(types::WebPagePending {
                id,
                url: None,
                date: 1,
            }))
        };
        let empty = |id| enums::WebPage::Empty(Box::new(types::WebPageEmpty { id, url: None }));
        let user = enums::Peer::User(types::PeerUser { user_id: 77 });
        let mut message = crate::convert::short_to_message(
            (true, false, false, false),
            3,
            user.clone(),
            user,
            1,
            "https://t.me/nft/a-1",
            (None, None, None, None, None),
        );
        let enums::Message::Message(m) = &mut message else {
            unreachable!()
        };
        m.media = Some(
            types::MessageMediaWebPage {
                force_large_media: false,
                force_small_media: false,
                manual: false,
                safe: false,
                webpage: pending(7),
            }
            .into(),
        );
        assert!(!put(&mut message, &empty(8)));
        assert!(put(&mut message, &empty(7)));
        assert!(!put(&mut message, &empty(7)));
        let peer = PeerKey::user(77);
        assert!(waiting(7).is_empty());
        let mut again = message.clone();
        *page_of(&mut again).unwrap() = pending(7);
        note(&again, peer, 3);
        note(&again, peer, 3);
        assert_eq!(waiting(7), vec![(peer, 3)]);
        done(7);
        assert!(waiting(7).is_empty());
    }
}
