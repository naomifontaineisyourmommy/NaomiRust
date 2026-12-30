//! Communities (`Data::CommunityInfo`, `Api::Communities`): several related chats,
//! shown as one item of the chat list when `collapsed_in_dialogs`.

use tdr_storage::PeerKey;
use tdr_tl::{enums, functions, types};

use crate::{Applied, Result, Sync};

impl Sync {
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
