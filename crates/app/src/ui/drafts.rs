//! Unsent texts of the chats and what typing does.

use super::*;

impl MainView {
    /// The draft of a chat as this view knows it.
    pub(super) fn draft_of(&self, peer: PeerKey) -> Option<String> {
        match self.drafts.get(&peer) {
            Some(text) => text.clone(),
            None => self
                .dialogs
                .iter()
                .find(|d| d.peer == peer)
                .and_then(|d| d.draft.clone()),
        }
        .filter(|t| !t.trim().is_empty())
    }

    /// Keeps the unsent text of the open chat as its draft, locally and (shortly) in
    /// the cloud: tdesktop saves both when a chat is left.
    pub(super) fn save_draft(&mut self, cx: &mut Context<Self>) {
        // A message's text being edited is not a draft.
        self.end_editing(cx);
        let text = self.input.read(cx).text();
        if let Some(prev) = self.selected {
            let tags = self.input.read(cx).tags();
            if tags.is_empty() {
                self.draft_tags.remove(&prev);
            } else {
                self.draft_tags.insert(prev, (text.clone(), tags));
            }
            self.drafts
                .insert(prev, (!text.trim().is_empty()).then(|| text.clone()));
            self.draft_dirty_since = None;
            self.draft_generation += 1;
            let _ = self.commands.send(Command::SaveDraft {
                peer: prev,
                text,
                cloud: true,
            });
        }
    }

    /// Replaces the field's text without treating it as typing.
    pub(super) fn set_input_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.set_input_text_with_tags(text, Vec::new(), cx);
    }

    pub(super) fn set_input_text_with_tags(
        &mut self,
        text: String,
        tags: Vec<TagSpan>,
        cx: &mut Context<Self>,
    ) {
        self.input_text = text.clone();
        self.input
            .update(cx, |input, cx| input.set_text_with_tags(text, tags, cx));
    }

    /// Quotes in the field have the user's own color (`coloredQuoteCache` of the
    /// session user's color index): the color of our messages' author.
    pub(super) fn update_quote_color(&mut self, cx: &mut Context<Self>) {
        if let Some(m) = self.messages.iter().find(|m| m.out && m.service.is_none()) {
            let color = name_color(self.palette(), m.author.color);
            self.input.update(cx, |i, cx| i.set_quote_color(color, cx));
        }
    }

    /// The field gets the draft of `peer` (with its formatting).
    pub(super) fn restore_draft(&mut self, peer: PeerKey, cx: &mut Context<Self>) {
        let text = self.draft_of(peer).unwrap_or_default();
        let tags = self.tags_of(peer, &text);
        self.set_input_text_with_tags(text, tags, cx);
    }

    pub(super) fn tags_of(&self, peer: PeerKey, text: &str) -> Vec<TagSpan> {
        match self.draft_tags.get(&peer) {
            Some((saved, tags)) if saved == text => tags.clone(),
            _ => Vec::new(),
        }
    }

    /// The field may have changed: tdesktop's draft timers. The local draft is saved a
    /// second after typing stops (at the latest every 5 s while typing on), the cloud
    /// one after 14 s without typing.
    pub(super) fn input_changed(&mut self, cx: &mut Context<Self>) {
        const SAVE_DRAFT: Duration = Duration::from_millis(1000); // kSaveDraftTimeout
        const SAVE_DRAFT_ANYWAY: Duration = Duration::from_secs(5); // kSaveDraftAnywayTimeout
        const SAVE_CLOUD_DRAFT_IDLE: Duration = Duration::from_secs(14); // kSaveCloudDraftIdleTimeout
        let text = self.input.read(cx).text();
        self.update_send_state(!text.is_empty() || self.sends_empty());
        if !text.is_empty() {
            self.refresh_emoji_keywords();
        }
        if text == self.input_text {
            return;
        }
        self.input_text = text.clone();
        if self.editing.is_some() {
            return;
        }
        let Some(peer) = self.selected else { return };
        self.drafts
            .insert(peer, (!text.trim().is_empty()).then(|| text.clone()));
        self.draft_generation += 1;
        let generation = self.draft_generation;
        let since = *self.draft_dirty_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= SAVE_DRAFT_ANYWAY {
            self.draft_dirty_since = Some(Instant::now());
            let _ = self.commands.send(Command::SaveDraft {
                peer,
                text: text.clone(),
                cloud: false,
            });
        }
        for (delay, cloud) in [(SAVE_DRAFT, false), (SAVE_CLOUD_DRAFT_IDLE, true)] {
            let text = text.clone();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |this, _| {
                    if this.draft_generation == generation && this.selected == Some(peer) {
                        if !cloud {
                            this.draft_dirty_since = None;
                        }
                        let _ = this.commands.send(Command::SaveDraft { peer, text, cloud });
                    }
                });
            })
            .detach();
        }
    }
}
