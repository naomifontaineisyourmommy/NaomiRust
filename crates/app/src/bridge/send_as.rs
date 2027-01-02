//! Whom we may post as in a chat.

use super::*;

/// A peer we may post as (`Ui::ChooseSendAsBox`'s rows).
#[derive(Debug, Clone, PartialEq)]
pub struct SendAsItem {
    pub key: PeerKey,
    pub name: String,
    pub initials: String,
    pub color: u8,
    pub photo: Option<(i64, i32)>,
    /// "personal account", "Anonymous admin", "N subscribers".
    pub status: String,
    /// Locked without Telegram Premium.
    pub premium_required: bool,
}

/// Asks whom we may post as in a group or channel (`SendAsPeers::refresh`)
/// and whom we do (`ResolveChosen`), when there is a choice.
pub(super) async fn load_send_as(
    sync: &mut Sync,
    peer: PeerKey,
    full: Option<&describe::FullInfo>,
    tx: &mpsc::UnboundedSender<Update>,
) {
    let list = match sync.send_as_peers(peer).await {
        Ok(list) => list,
        Err(e) => {
            error!("send as: {e}");
            return;
        }
    };
    let store = sync.store();
    let info = store
        .peer(peer)
        .ok()
        .flatten()
        .map(|p| describe::peer_info(&p))
        .unwrap_or_default();
    // `shouldChoose`: two at least; channels only with signatures (not here).
    if list.len() < 2 || info.kind != ChatKind::Group {
        return;
    }
    let ctx = Context::load(store);
    let me = PeerKey::user(ctx.self_id);
    let items: Vec<SendAsItem> = list
        .iter()
        .map(|&(key, premium_required)| {
            let row = store.peer(key).ok().flatten();
            let pinfo = row.as_ref().map(describe::peer_info).unwrap_or_default();
            let name = peer_name(store, key);
            let author = author_of(store, key);
            SendAsItem {
                key,
                status: if key == me {
                    "personal account".into()
                } else if pinfo.kind == ChatKind::Group {
                    "Anonymous admin".into()
                } else {
                    present::count_text(
                        pinfo.members.unwrap_or(0).max(1),
                        "subscriber",
                        "subscribers",
                    )
                },
                initials: author.initials,
                color: author.color,
                photo: pinfo.photo,
                name,
                premium_required,
            }
        })
        .collect();
    let fallback = if info.anonymous { peer } else { me };
    let wanted = full.and_then(|f| f.default_send_as).unwrap_or(fallback);
    let chosen = if items.iter().any(|i| i.key == wanted) {
        wanted
    } else {
        items[0].key
    };
    sync.set_send_as(peer, Some(chosen));
    let _ = tx.send(Update::SendAs {
        peer,
        list: items,
        chosen,
    });
}
