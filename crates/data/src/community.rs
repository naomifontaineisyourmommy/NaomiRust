//! Communities (`Data::CommunityInfo`, `Api::Communities`): several related chats,
//! shown as one item of the chat list when `collapsed_in_dialogs`.

use tdr_storage::{PeerKey, PeerKind};
use tdr_tl::{enums, functions, types};

use crate::{Applied, Result, Sync};

impl Sync {
    pub fn is_community(&self, peer: PeerKey) -> bool {
        peer.kind == PeerKind::Channel
            && matches!(self.store().peer(peer), Ok(Some(row))
                if crate::describe::peer_info(&row).community.is_some())
    }

    /// The community's chats in the chat list or the archive with something unread.
    pub(crate) fn unread_community_chats(&self, community: PeerKey) -> Result<Vec<PeerKey>> {
        let mut out = Vec::new();
        for row in self.store().unread_counts()? {
            if row.unread > 0 || row.mark {
                let linked = (self.store().peer(row.peer)?)
                    .and_then(|p| crate::describe::peer_info(&p).linked_community);
                if linked == Some(community.id) {
                    out.push(row.peer);
                }
            }
        }
        Ok(out)
    }

    /// The community for a request.
    pub fn input_community(&self, community: PeerKey) -> Option<enums::InputChannel> {
        match self.input_peer(community)? {
            enums::InputPeer::Channel(c) => {
                Some(enums::InputChannel::InputChannel(types::InputChannel {
                    channel_id: c.channel_id,
                    access_hash: c.access_hash,
                }))
            }
            _ => None,
        }
    }

    /// "Show as One Chat" (`Communities::toggleCollapsedInDialogs`).
    pub async fn toggle_community_collapsed(
        &mut self,
        community: PeerKey,
        collapsed: bool,
    ) -> Result<Applied> {
        let Some(community) = self.input_community(community) else {
            return Ok(Applied::default());
        };
        let updates = self
            .client()
            .invoke(&functions::communities::ToggleCommunityCollapsedInDialogs {
                collapsed,
                community,
            })
            .await?;
        self.feed(updates).await
    }
}
