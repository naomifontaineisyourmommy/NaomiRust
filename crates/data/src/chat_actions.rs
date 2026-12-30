//! What a chat's context menu does on the server (`Window::Filler`): archiving,
//! pinning, marking read or unread.

use tdr_storage::PeerKey;
use tdr_tl::{enums, functions, types};

use crate::{ARCHIVE_FOLDER, Applied, Result, Sync};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatAction {
    /// `ToggleHistoryArchived`.
    Archive(bool),
    /// `TogglePinnedThread` in the main list.
    Pin(bool),
    /// `changeDialogUnreadMark`.
    MarkUnread,
    /// `MarkAsReadThread`: the whole history and the mark.
    MarkRead,
}

impl Sync {
    pub async fn chat_action(&mut self, peer: PeerKey, action: ChatAction) -> Result<Applied> {
        let Some(input) = self.input_peer(peer) else {
            return Ok(Applied::default());
        };
        let dialog = |peer| {
            enums::InputDialogPeer::InputDialogPeer(Box::new(types::InputDialogPeer { peer }))
        };
        match action {
            ChatAction::Archive(on) => {
                let folder_id = if on { ARCHIVE_FOLDER } else { 0 };
                let updates = self
                    .client()
                    .invoke(&functions::folders::EditPeerFolders {
                        folder_peers: vec![enums::InputFolderPeer::InputFolderPeer(Box::new(
                            types::InputFolderPeer {
                                peer: input,
                                folder_id,
                            },
                        ))],
                    })
                    .await?;
                self.store.write(|w| w.set_dialog_folder(peer, folder_id))?;
                self.feed(updates).await
            }
            ChatAction::Pin(pinned) => {
                self.client()
                    .invoke(&functions::messages::ToggleDialogPin {
                        pinned,
                        peer: self.input_dialog_peer(peer).unwrap_or(dialog(input)),
                    })
                    .await?;
                self.store.write(|w| w.set_pinned(peer, pinned))?;
                Ok(Applied::default())
            }
            ChatAction::MarkUnread => {
                self.mark_unread(peer, dialog(input), true).await?;
                Ok(Applied::default())
            }
            ChatAction::MarkRead => {
                let row = self.store().has_dialog(peer)?;
                if row {
                    self.mark_unread(peer, dialog(input), false).await?;
                }
                let top = self.store().history(peer, 1)?.messages;
                match top.first() {
                    Some(m) => self.read_history(peer, m.id).await,
                    None => Ok(Applied::default()),
                }
            }
        }
    }

    async fn mark_unread(
        &mut self,
        peer: PeerKey,
        input: enums::InputDialogPeer,
        unread: bool,
    ) -> Result<()> {
        self.client()
            .invoke(&functions::messages::MarkDialogUnread {
                unread,
                parent_peer: None,
                peer: input,
            })
            .await?;
        self.store.write(|w| w.set_unread_mark(peer, unread))?;
        Ok(())
    }
}
