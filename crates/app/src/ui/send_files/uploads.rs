//! Files on their way: their local copies while another account is shown, failed ones,
//! and the question before the uploads are stopped (`Session::uploadsStopWithConfirmation`).

use std::time::Instant;

use super::*;
use crate::bridge::{MessageItem, Update};
use crate::ui::media::UploadState;

/// A local copy of a file of ours.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Echo {
    pub random_id: i64,
    /// Its message, once it is sent.
    pub sent: Option<i32>,
    /// Not sent: it stays in the chat (`HistoryItem::sendFailed`).
    pub failed: bool,
}

struct Kept {
    peer: PeerKey,
    item: MessageItem,
    at: Instant,
    echo: Echo,
    upload: UploadState,
}

/// The local copies of an account whose view is gone.
#[derive(Default)]
pub(crate) struct KeptUploads(Vec<Kept>, Vec<(MediaEdit, UploadState)>);

impl KeptUploads {
    /// What came while nobody showed it.
    pub(crate) fn apply(&mut self, update: &Update) {
        match update {
            Update::MediaProgress { key, loaded } => {
                if let Some(upload) = self.of_key(key) {
                    upload.loaded = *loaded;
                }
            }
            Update::SendFiles(Answer::Size { key, size }) => {
                if let Some(upload) = self.of_key(key) {
                    upload.size = *size;
                }
            }
            Update::SendFiles(Answer::Sent(ids)) => {
                for (random, message) in ids {
                    self.0
                        .retain(|k| k.echo.random_id != *random || message.is_some());
                    for kept in &mut self.0 {
                        if kept.echo.random_id == *random {
                            kept.echo.sent = *message;
                        }
                    }
                }
            }
            Update::SendFiles(Answer::Failed { random_ids, .. }) => {
                for kept in &mut self.0 {
                    if random_ids.contains(&kept.echo.random_id) {
                        kept.echo.failed = true;
                        kept.upload.uploading = false;
                    }
                }
            }
            Update::SendFiles(Answer::Edited { peer, id, .. }) => {
                self.1.retain(|(e, _)| !e.is_of(*peer, *id));
            }
            _ => {}
        }
    }

    fn of_key(&mut self, key: &str) -> Option<&mut UploadState> {
        let ours =
            |view: &MediaView| crate::bridge::send_files::upload_key(view).as_deref() == Some(key);
        let copy = (self.0.iter_mut()).find(|k| k.item.media_view.as_deref().is_some_and(ours));
        let edit = (self.1.iter_mut()).find(|(e, _)| ours(&e.view));
        copy.map(|k| &mut k.upload).or(edit.map(|(_, u)| u))
    }

    /// The chat and the copy of what is uploaded now (`currentUploadId`).
    pub(crate) fn current(&self) -> Option<(PeerKey, i32)> {
        (self.0.iter())
            .find(|k| k.echo.sent.is_none() && !k.echo.failed)
            .map(|k| (k.peer, k.item.id))
    }
}

/// Why uploads are stopped.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct StopUploads {
    account: u32,
    /// Else the account is logged out.
    quit: bool,
}

impl MainView {
    /// The view goes, its account stays: so do its files on their way.
    pub(crate) fn keep_uploads(&mut self, cx: &mut Context<Self>) {
        let mut kept = Vec::new();
        for (peer, item, at) in &self.pending_sends {
            let (Some(echo), Some(view)) = (self.send_files.echoes.get(&item.id), &item.media_view)
            else {
                continue;
            };
            kept.push(Kept {
                peer: *peer,
                item: item.clone(),
                at: *at,
                echo: *echo,
                upload: self.media_ui.upload_state(view),
            });
        }
        let edits: Vec<_> = (self.send_files.edits.iter())
            .filter(|e| !e.done)
            .map(|e| (e.clone(), self.media_ui.upload_state(&e.view)))
            .collect();
        if !kept.is_empty() || !edits.is_empty() {
            let commands = self.commands.clone();
            self.accounts.update(cx, |a, _| {
                a.keep_uploads(&commands, KeptUploads(kept, edits));
            });
        }
    }

    /// A new view of an account gets them back.
    pub(crate) fn restore_uploads(&mut self, cx: &mut Context<Self>) {
        let taken = self.accounts.update(cx, |a, _| a.take_uploads());
        let Some((kept, show)) = taken else {
            return;
        };
        self.send_files.show = kept.current().filter(|_| show);
        for Kept {
            peer,
            item,
            at,
            echo,
            upload,
        } in kept.0
        {
            self.next_local_id = self.next_local_id.min(item.id - 1);
            if let Some(view) = &item.media_view {
                self.media_ui.restore_upload(view, upload);
            }
            self.send_files.echoes.insert(item.id, echo);
            self.pending_sends.push((peer, item, at));
        }
        for (edit, upload) in kept.1 {
            self.next_local_id = self.next_local_id.min(edit.local - 1);
            self.media_ui.restore_upload(&edit.view, upload);
            self.send_files.edits.push(edit);
        }
    }

    /// The list of chats came: the chat with the uploads opens, if it was asked for.
    pub(in crate::ui) fn open_uploads_chat(&mut self) {
        let known = |(peer, _): &(PeerKey, i32)| self.dialogs.iter().any(|d| d.peer == *peer);
        if let Some((peer, id)) = self.send_files.show.filter(known) {
            self.send_files.show = None;
            self.open_at_copy(peer, id);
        }
    }

    /// Opens a chat at a local copy, which is among its newest messages.
    fn open_at_copy(&mut self, peer: PeerKey, id: i32) {
        self.start_opening(peer);
        self.unread_target = None;
        self.stick_to_bottom = false;
        self.pending_focus = Some(id);
    }

    /// Local copies were not sent: they stay, without progress.
    pub(super) fn uploads_failed(&mut self, ids: &[i32]) {
        for id in ids {
            if let Some(echo) = self.send_files.echoes.get_mut(id) {
                echo.failed = true;
            }
            let item = self
                .pending_sends
                .iter()
                .find(|(_, item, _)| item.id == *id);
            if let Some(view) = item.and_then(|(_, item, _)| item.media_view.clone()) {
                self.media_ui.upload_stopped(&view);
            }
        }
    }

    /// The items of a local copy's menu.
    pub(in crate::ui) fn local_copy_entries(&self, peer: PeerKey, id: i32, e: &mut Vec<Entry>) {
        let cancel = MenuAction::SendFiles(SendFilesAct::CancelUpload(peer, id));
        let cancel = Entry::action("Cancel Upload", Icon::MenuCancel, cancel);
        let Some(echo) = self.send_files.echoes.get(&id) else {
            if self.send_files.edits_media(peer, id) {
                e.push(cancel);
            }
            return;
        };
        if echo.failed {
            let delete = MenuAction::Message(crate::ui::MessageAct::Delete(id));
            e.push(Entry::action("Delete", Icon::MenuDelete, delete));
        } else if echo.sent.is_none() {
            e.push(cancel);
        }
    }

    /// What is uploaded now in the shown account.
    fn current_upload(&self) -> Option<(PeerKey, i32)> {
        (self.pending_sends.iter())
            .find(|(_, item, _)| {
                let echo = self.send_files.echoes.get(&item.id);
                echo.is_some_and(|e| e.sent.is_none() && !e.failed)
            })
            .map(|(peer, item, _)| (*peer, item.id))
    }

    pub(crate) fn ask_stop_uploads(&mut self, account: u32, quit: bool, cx: &mut Context<Self>) {
        let stop = SendFilesLayer::Stop(StopUploads { account, quit });
        self.layers.show_layer(LayerBox::SendFiles(stop));
        cx.notify();
    }

    /// `logoutWithChecks`.
    pub(in crate::ui) fn log_out_checked(&mut self, account: u32, cx: &mut Context<Self>) {
        if self.accounts.read(cx).is_uploading(account) {
            self.ask_stop_uploads(account, false, cx);
            return;
        }
        self.layers.hide_all();
        self.accounts.update(cx, |a, cx| a.log_out(account, cx));
    }

    pub(super) fn render_stop_uploads(
        &self,
        stop: StopUploads,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let StopUploads { account, quit } = stop;
        let font = scale::font(14.);
        let [pl, pt, pr, pb] = ABOUT_PADDING;
        let body = div()
            .pl(px(pl))
            .pr(px(pr))
            .pt(px(10. + pt))
            .pb(px(2. * pb))
            .text_size(font.size)
            .line_height(px(22.))
            .text_color(c(p.box_text_fg))
            .child("Are you sure you want to stop uploading your files?")
            .child(div().h(px(22.)))
            .child("If you do, you'll need to start over.");
        let confirm = self.box_button(
            "stop-uploads",
            "Stop",
            true,
            window,
            cx,
            move |this, _, cx| {
                this.layers.hide_all();
                this.accounts.update(cx, |a, cx| {
                    if quit {
                        a.stop_and_quit();
                    } else {
                        a.log_out(account, cx);
                    }
                });
            },
        );
        let cancel = self.box_button(
            "stop-uploads-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| this.layers.hide_layer(),
        );
        let mut buttons = vec![confirm, cancel];
        let ours = self.accounts.read(cx).registry.active == account;
        let exists = if ours {
            self.current_upload().is_some()
        } else {
            self.accounts.read(cx).has_uploads(account)
        };
        if exists {
            let show = self.box_button(
                "stop-uploads-show",
                "Show file",
                false,
                window,
                cx,
                move |this, window, cx| {
                    this.layers.hide_all();
                    if !ours {
                        this.accounts
                            .update(cx, |a, cx| a.show_uploads(account, cx));
                        return;
                    }
                    let Some((peer, id)) = this.current_upload() else {
                        return;
                    };
                    if this.selected == Some(peer) && this.messages.iter().any(|m| m.id == id) {
                        this.show_message(peer, id, window, cx);
                    } else {
                        this.open_at_copy(peer, id);
                    }
                },
            );
            buttons.push(div().id("stop-uploads-space").flex_1());
            buttons.push(show.ml(px(10.)));
        }
        self.box_frame(ABOUT_WIDTH, body, buttons)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(id: i32, random_id: i64) -> Kept {
        let file = tdr_attach::prepare_content(Arc::from(&b"text"[..]), 10, false);
        let author = crate::bridge::Author {
            key: None,
            initials: String::new(),
            color: 0,
            photo: None,
            verification: None,
            badge: Default::default(),
        };
        let mut item = crate::bridge::local_echo(id, "", &[], author, None);
        item.media_view = Some(Arc::new(local_view(
            i64::from(id),
            &file,
            (true, false),
            false,
        )));
        Kept {
            peer: PeerKey::user(1),
            item,
            at: Instant::now(),
            echo: Echo {
                random_id,
                ..Default::default()
            },
            upload: UploadState {
                uploading: true,
                ..Default::default()
            },
        }
    }

    #[test]
    fn uploads_go_on_while_another_account_is_shown() {
        let mut all = KeptUploads(vec![kept(-1, 10), kept(-2, 20), kept(-3, 30)], Vec::new());
        let view = all.0[1].item.media_view.clone().unwrap();
        let key = crate::bridge::send_files::upload_key(&view).unwrap();
        all.apply(&Update::MediaProgress { key, loaded: 3 });
        assert_eq!(all.0[1].upload.loaded, 3);

        let sent = vec![(10, Some(501)), (20, None)];
        all.apply(&Update::SendFiles(Answer::Sent(sent)));
        assert_eq!(all.0.len(), 2);
        assert_eq!(all.0[0].echo.sent, Some(501));
        assert_eq!(all.current(), Some((PeerKey::user(1), -3)));

        all.apply(&Update::SendFiles(Answer::Failed {
            peer: PeerKey::user(1),
            random_ids: vec![30],
            caption: None,
        }));
        assert!(all.0[1].echo.failed && !all.0[1].upload.uploading);
        assert_eq!(all.current(), None);
    }
}
