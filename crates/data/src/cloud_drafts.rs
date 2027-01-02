//! Drafts on their way to the cloud and back.

use super::*;

impl Sync {
    /// The field of `peer` holds `text` (typed, or the chat was left): keep it as the
    /// local draft. Returns whether it changed; [`Sync::save_drafts_to_cloud`] uploads.
    pub fn set_draft(&mut self, peer: PeerKey, text: &str) -> Result<bool> {
        let now = self.client.server_time();
        if !self.drafts.set_local(peer, text, now) {
            return Ok(false);
        }
        let draft = self.drafts.local(peer).map(|d| (d.text.clone(), d.date));
        self.store
            .write(|w| w.set_draft(peer, draft.as_ref().map(|(t, d)| (t.as_str(), *d))))?;
        Ok(true)
    }

    /// Local drafts not yet saved to the cloud.
    pub fn has_unsaved_drafts(&self) -> bool {
        !self.drafts.pending_cloud_saves().is_empty()
    }

    /// `ApiWrap::saveDraftsToCloud`: `messages.saveDraft` for every changed draft.
    pub async fn save_drafts_to_cloud(&mut self) -> Result<()> {
        for peer in self.drafts.pending_cloud_saves() {
            let access_hash = self.store.access_hash(peer)?;
            let Some(input) = convert::input_peer(peer, access_hash) else {
                self.drafts.start_save(peer, 0);
                self.drafts.finish_save(peer, 0);
                continue;
            };
            let message = self.drafts.start_save(peer, self.client.server_time());
            let result = self
                .client
                .invoke(&functions::messages::SaveDraft {
                    no_webpage: false,
                    invert_media: false,
                    reply_to: None,
                    peer: input,
                    message,
                    entities: None,
                    media: None,
                    effect: None,
                    suggested_post: None,
                    rich_message: None,
                })
                .await;
            self.drafts.finish_save(peer, self.client.server_time());
            if let Err(e) = result {
                debug!(?peer, "saveDraft failed: {e}");
            }
        }
        Ok(())
    }

    /// Turns the cloud drafts collected while applying into local draft changes, and
    /// clears drafts that were sent from another device.
    pub(super) fn apply_drafts(&mut self, applied: &mut Applied) -> Result<()> {
        self.stories_stale |= applied.reloaded;
        if !applied.stories.is_empty() {
            let updates = std::mem::take(&mut applied.stories);
            self.apply_stories(updates, self.client.server_time());
        }
        self.drafts.keep_local_on_empty_cloud =
            KEEP_LOCAL_DRAFTS.load(std::sync::atomic::Ordering::Relaxed);
        let mut changes = Vec::new();
        let mut cloud = std::mem::take(&mut self.dialog_drafts);
        cloud.append(&mut applied.cloud_drafts);
        for (peer, draft, from_dialog) in cloud {
            changes.extend(self.drafts.cloud_update(peer, draft, from_dialog));
        }
        for m in applied.new_messages.iter().filter(|m| m.out) {
            changes.extend(self.drafts.outgoing_message(m.peer, &m.text));
        }
        if changes.is_empty() {
            return Ok(());
        }
        let drafts = &self.drafts;
        self.store.write(|w| {
            for (peer, _) in &changes {
                let local = drafts.local(*peer);
                w.set_draft(*peer, local.map(|d| (d.text.as_str(), d.date)))?;
            }
            Ok(())
        })?;
        applied.draft_changes.extend(changes);
        Ok(())
    }
}
