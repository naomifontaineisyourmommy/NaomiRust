//! Reactions under messages.

use super::*;

/// A message's reactions as drawn (`InlineListData`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MessageReactions {
    pub buttons: Vec<ReactionButton>,
    /// Saved Messages tags (`reactions_as_tags`): drawn as tags.
    pub tags: bool,
    /// A reaction to our message not seen yet (`hasUnreadReaction`).
    pub unread: bool,
}

/// One reaction under a message: its count or who chose it.
#[derive(Debug, Clone, PartialEq)]
pub struct ReactionButton {
    pub key: describe::ReactionKey,
    pub count: i32,
    /// Ours (`MessageReaction::my`).
    pub chosen: bool,
    /// Their userpics instead of the count (`InlineListData::recent`).
    pub userpics: Option<Vec<Author>>,
    /// A Saved Messages tag's name (set by the window from our tags).
    pub title: Option<String>,
}

/// The order of the server's emoji reactions (`Reactions::list(Type::All)`),
/// for sorting reactions of equal count.
pub(super) static REACTION_ORDER: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// `InlineListDataFromMessage` and `InlineList::layoutButtons`: the buttons in
/// tdesktop's order, with userpics where all who reacted are known (always in
/// private chats, else at most three).
pub(super) fn reaction_buttons(
    reactions: Option<&describe::Reactions>,
    private: Option<PeerKey>,
    me: PeerKey,
    author: &mut dyn FnMut(PeerKey) -> Author,
) -> Option<MessageReactions> {
    use describe::ReactionKey;
    let r = reactions?;
    let mut list: Vec<&describe::ReactionCount> = r.list.iter().collect();
    if !r.tags {
        let order = REACTION_ORDER.lock().unwrap();
        let rank = |k: &ReactionKey| match k {
            ReactionKey::Emoji(e) => order.iter().position(|o| o == e).unwrap_or(order.len()),
            _ => order.len() + 1,
        };
        list.sort_by(|a, b| {
            let without_mine =
                |c: &describe::ReactionCount| c.count - i32::from(c.chosen_order.is_some());
            (b.key == ReactionKey::Paid)
                .cmp(&(a.key == ReactionKey::Paid))
                .then(without_mine(b).cmp(&without_mine(a)))
                .then(rank(&a.key).cmp(&rank(&b.key)))
        });
    }
    let show_userpics = private.is_some() || {
        let mut sum = 0;
        list.iter().all(|c| {
            sum += c.count;
            let known = r.recent.iter().filter(|(_, k, _)| *k == c.key).count();
            sum <= 3 && known as i32 == c.count
        }) && list
            .iter()
            .all(|c| r.recent.iter().any(|(_, k, _)| *k == c.key))
    };
    let buttons = list
        .into_iter()
        .map(|c| {
            let mine = c.chosen_order.is_some();
            let userpics = (show_userpics && !r.tags).then(|| match private {
                Some(user) => {
                    let mut pics = Vec::new();
                    if !mine || c.count > 1 {
                        pics.push(author(user));
                    }
                    if mine {
                        pics.push(author(me));
                    }
                    pics
                }
                None => r
                    .recent
                    .iter()
                    .filter(|(_, k, _)| *k == c.key)
                    .map(|(p, _, _)| author(*p))
                    .collect(),
            });
            ReactionButton {
                key: c.key.clone(),
                count: c.count,
                chosen: mine,
                userpics,
                title: None,
            }
        })
        .collect();
    Some(MessageReactions {
        buttons,
        tags: r.tags,
        unread: r.unread,
    })
}

/// `UnreadThings::preloadEnoughReactions`: the chat's first messages with
/// unseen reactions, when it has any (not in broadcast channels).
pub(super) async fn load_unread_reactions(
    sync: &mut Sync,
    peer: PeerKey,
    tx: &mpsc::UnboundedSender<Update>,
) {
    let count = sync.store().unread_reactions(peer).unwrap_or(0);
    let broadcast = peer.kind == PeerKind::Channel
        && sync
            .store()
            .peer(peer)
            .ok()
            .flatten()
            .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Channel);
    let ids = if count > 0 && !broadcast {
        match sync.unread_reactions(peer).await {
            Ok(ids) => ids,
            Err(e) => {
                error!("unread reactions: {e}");
                return;
            }
        }
    } else {
        Vec::new()
    };
    let _ = tx.send(Update::UnreadReactions { peer, ids });
}

/// `toggleReaction` on the demo's list (no Premium: one of ours).
/// Our reaction put on a message or taken off it, before the server answers
/// (without Premium there is one at most).
pub fn toggled(
    reactions: Option<MessageReactions>,
    key: &describe::ReactionKey,
    premium: bool,
) -> Option<MessageReactions> {
    let mut r = reactions.unwrap_or_default();
    let was = r.buttons.iter().any(|b| b.chosen && b.key == *key);
    let limit = if premium { 3 } else { 1 };
    let ours = r.buttons.iter().filter(|b| b.chosen).count();
    let mut extra = if was {
        0
    } else {
        (ours + 1).saturating_sub(limit)
    };
    for b in &mut r.buttons {
        if b.chosen && (b.key == *key || extra > 0) {
            if b.key != *key {
                extra -= 1;
            }
            b.chosen = false;
            b.count -= 1;
            // Whose pictures are left is known from the server.
            b.userpics = None;
        }
    }
    if !was {
        match r.buttons.iter_mut().find(|b| b.key == *key) {
            Some(b) => {
                b.chosen = true;
                b.count += 1;
                b.userpics = None;
            }
            None => r.buttons.push(ReactionButton {
                key: key.clone(),
                count: 1,
                chosen: true,
                userpics: None,
                title: None,
            }),
        }
    }
    r.buttons.retain(|b| b.count > 0);
    (!r.buttons.is_empty()).then_some(r)
}
