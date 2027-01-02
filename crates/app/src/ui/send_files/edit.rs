//! Replacing and adding the media of a message being edited (`EditCaptionBox`,
//! `HistoryItem::savePreviousMedia`): the "Send files" box with one file, and the message
//! shown with its new media while it is uploaded.

use super::*;
use crate::bridge::MessageItem;
use crate::bridge::send_files::{EditOf, upload_key};
use crate::rich_text::TextEntity;
use crate::ui::message_actions::EditAttach;

/// The message the box changes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Replacing {
    pub id: i32,
    /// What its album takes; `None` outside of albums.
    pub album: AlbumType,
}

/// A message with new media on its way.
#[derive(Clone)]
pub(super) struct MediaEdit {
    pub peer: PeerKey,
    pub id: i32,
    /// The number the new media is known by until the server has it.
    pub local: i32,
    pub view: Arc<MediaView>,
    text: String,
    entities: Vec<TextEntity>,
    above: bool,
    /// As the server has it, when it is shown.
    before: Option<MessageItem>,
    /// The server has the new media: the next history shows it.
    pub done: bool,
}

impl MediaEdit {
    pub(super) fn is_of(&self, peer: PeerKey, id: i32) -> bool {
        self.peer == peer && self.id == id
    }

    fn shown_by(&self, item: &MessageItem) -> bool {
        (item.media_view.as_ref()).is_some_and(|v| Arc::ptr_eq(v, &self.view))
    }

    fn show_on(&mut self, item: &mut MessageItem) {
        if !self.shown_by(item) {
            self.before = Some(item.clone());
        }
        item.media_view = Some(self.view.clone());
        item.media = None;
        item.text = self.text.clone();
        item.entities = self.entities.clone();
        item.invert_media = self.above;
    }
}

/// `ValidateFile` of `EditCaptionBox`: why a file can't be put into the message.
fn refused_for(file: &PreparedFile, album: AlbumType) -> Option<&'static str> {
    if file.is_sticker() {
        Some("Sorry, no way to use this file.")
    } else if album != AlbumType::None && !file.fits(album) {
        Some("This file cannot be saved as a part of an album.")
    } else {
        None
    }
}

/// `ComputeAlbumType`.
fn album_type(item: &MessageItem) -> AlbumType {
    match item
        .media_view
        .as_deref()
        .filter(|_| item.grouped_id.is_some())
    {
        None => AlbumType::None,
        Some(view) if view.is_visual() => AlbumType::PhotoVideo,
        Some(MediaView::Document { doc, .. }) if doc.kind == DocKind::Audio => AlbumType::Music,
        Some(_) => AlbumType::File,
    }
}

impl SendBox {
    pub(super) fn takes_caption(&self) -> bool {
        self.edit.is_some() || list::can_add_caption(&self.files, self.way.images_as_photos)
    }

    pub(super) fn visual(&self, i: usize) -> bool {
        (self.files.get(i)).is_some_and(|f| matches!(f.kind, FileType::Photo | FileType::Video))
    }
}

impl SendFilesUi {
    /// The box is open for a message being edited.
    pub(super) fn replacing(&self) -> bool {
        self.open.as_ref().is_some_and(|b| b.edit.is_some())
    }

    /// `HistoryItem::isEditingMedia`.
    pub(in crate::ui) fn edits_media(&self, peer: PeerKey, id: i32) -> bool {
        self.edits.iter().any(|e| e.is_of(peer, id))
    }
}

impl MainView {
    /// Whether the message being edited takes another file; tells why not.
    pub(super) fn may_edit_media(&mut self) -> bool {
        let takes = (self.editing.as_ref()).is_some_and(|e| e.attach != EditAttach::No);
        if !takes {
            self.show_toast(
                "Sorry, you can't attach new media while editing a message.",
                None,
            );
        }
        takes
    }

    /// The attach button while a message is edited (`EditCaptionBox::StartMediaReplace`).
    pub(in crate::ui) fn choose_edit_media(&mut self, cx: &mut Context<Self>) {
        if self.may_edit_media() {
            self.pick_files(Pick::Edit, cx);
        }
    }

    /// `FillMediaEditActions`: what changes without another file.
    pub(in crate::ui) fn open_edit_media_menu(
        &mut self,
        at: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(editing) = self.editing.as_ref().filter(|e| e.visual) else {
            return;
        };
        let mut entries = vec![Entry::checked(
            "Hide with Spoiler",
            Icon::MenuSpoiler,
            MenuAction::SendFiles(SendFilesAct::EditSpoiler),
            editing.spoiler.1,
        )];
        if !self.input.read(cx).text().is_empty() {
            let (label, glyph) = if editing.above.1 {
                ("Move Caption Down", Icon::MenuBelow)
            } else {
                ("Move Caption Up", Icon::MenuAbove)
            };
            let act = MenuAction::SendFiles(SendFilesAct::EditCaption);
            entries.push(Entry::action(label, glyph, act));
        }
        self.open_popup(PopupMenu::new(entries, false, at));
        cx.stop_propagation();
        cx.notify();
    }

    /// The box for the message being edited.
    pub(super) fn open_media_edit(
        &mut self,
        of: (u64, PeerKey),
        chosen: Vec<Chosen>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editing) = self.editing.as_ref().filter(|e| e.peer == of.1) else {
            return false;
        };
        let Some(Chosen { file, picture, gif }) = chosen.into_iter().next() else {
            return false;
        };
        let (id, spoiler, above) = (editing.id, editing.spoiler.1, editing.above.1);
        let item = self.messages.iter().find(|m| m.id == id);
        let album = item.map_or(AlbumType::None, album_type);
        if let Some(refused) = refused_for(&file, album) {
            self.show_toast(refused, None);
            return false;
        }
        let way = SendFilesWay {
            group_files: false,
            // `_asFile`.
            images_as_photos: !matches!(album, AlbumType::File | AlbumType::Music),
            ..self.send_way()
        };
        let gifs = (picture.as_ref().map(|p| p.0.id)).zip(gif);
        let files = (vec![file], vec![picture], gifs.into_iter().collect());
        self.send_files.insert.clear();
        self.show_send_box(of, Some(Replacing { id, album }), files, (way, 0), cx);
        if let Some(b) = &mut self.send_files.open {
            b.set_spoiler(0, spoiler);
            b.caption_above = above;
        }
        true
    }

    /// Another file comes into the box of an edited message.
    pub(super) fn replace_chosen(&mut self, chosen: Vec<Chosen>) {
        let Some(Chosen { file, picture, gif }) = chosen.into_iter().next() else {
            return;
        };
        let album = (self.send_files.open.as_ref()).and_then(|b| b.edit.map(|e| e.album));
        if let Some(refused) = refused_for(&file, album.unwrap_or(AlbumType::None)) {
            self.show_toast(refused, None);
            return;
        }
        if let Some(b) = &mut self.send_files.open {
            let spoiler = b.files[0].spoiler;
            b.gifs.extend(picture.as_ref().map(|p| p.0.id).zip(gif));
            (b.files, b.pictures) = (vec![file], vec![picture]);
            b.set_spoiler(0, spoiler);
            b.focus_pending = true;
        }
    }

    /// `EditCaptionBox::save`: the message has the new media at once, with its upload.
    pub(super) fn save_media_edit(
        &mut self,
        edit: Replacing,
        (caption, entities): (String, Vec<tdr_data::OutEntity>),
        cx: &mut Context<Self>,
    ) {
        let Some(b) = self.send_files.open.as_mut() else {
            return;
        };
        b.sent = true;
        self.text_ui.menu = None;
        let (peer, way, above) = (b.peer, b.way, b.caption_above);
        let (mut file, picture) = (b.files[0].clone(), b.pictures[0].clone());
        let gif = (picture.as_ref()).and_then(|p| b.gifs.get(&p.0.id).cloned());
        file.spoiler &= way.images_as_photos;
        let invert = above && !caption.is_empty() && way.images_as_photos && b.visual(0);
        let saved = SendFilesWay {
            large_photos: way.large_photos,
            ..self.send_way()
        };
        crate::app_settings::set_send_files_way(saved.serialize());
        self.layers.hide_layer();
        if (self.editing.as_ref()).is_some_and(|e| e.peer == peer && e.id == edit.id) {
            self.end_editing(cx);
        }
        let grouped = edit.album != AlbumType::None;
        let local = self.next_local_id;
        self.next_local_id -= 1;
        // (The ids of local copies.)
        let view_id = i64::from(local) - (1 << 40);
        let sent_as = (way.images_as_photos, way.large_photos);
        let view = local_view(view_id, &file, sent_as, grouped);
        self.upload_started(&view, picture);
        if let (MediaView::Document { doc, .. }, Some(gif)) = (&view, &gif)
            && doc.kind == DocKind::Gif
        {
            self.give_stream(doc, gif);
        }
        let (text, shown) = crate::bridge::out_text(&caption, &entities);
        let sending = Sending {
            peer,
            parts: vec![Part {
                file,
                caption,
                entities,
                random_id: random_id(),
                key: upload_key(&view),
            }],
            compress: way.images_as_photos,
            large: way.large_photos,
            options: OutOptions {
                invert_media: invert,
                ..Default::default()
            },
            edit: Some(EditOf {
                id: edit.id,
                grouped,
            }),
        };
        let request = Request::Send(Box::new(sending));
        let _ = self.commands.send(Command::SendFiles(request));
        self.send_files.edits.push(MediaEdit {
            peer,
            id: edit.id,
            local,
            view: Arc::new(view),
            text,
            entities: shown,
            above: invert,
            before: None,
            done: false,
        });
        if self.selected == Some(peer) {
            let mut list = self.messages.clone();
            self.show_media_edits(peer, &mut list);
            self.set_messages(list);
        }
    }

    /// Messages of a chat as they come, with the new media of those being changed.
    pub(in crate::ui) fn show_media_edits(&mut self, peer: PeerKey, messages: &mut [MessageItem]) {
        if self.send_files.edits.is_empty() {
            return;
        }
        let mut edits = std::mem::take(&mut self.send_files.edits);
        edits.retain_mut(|edit| {
            if edit.peer != peer {
                return true;
            }
            let item = messages.iter_mut().find(|m| m.id == edit.id);
            if !edit.done {
                if let Some(item) = item {
                    edit.show_on(item);
                }
                return true;
            }
            if let Some(real) = item.and_then(|m| m.media_view.clone()) {
                self.take_picture(&edit.view, &real);
            }
            self.forget_upload_of(&edit.view);
            false
        });
        self.send_files.edits = edits;
    }

    /// The message has what it had before (`HistoryItem::returnSavedMedia`).
    fn return_media(&mut self, at: usize) {
        let edit = self.send_files.edits.remove(at);
        self.forget_upload_of(&edit.view);
        if self.selected != Some(edit.peer) {
            return;
        }
        let mut list = self.messages.clone();
        let shown = list.iter_mut().find(|m| edit.shown_by(m));
        if let (Some(shown), Some(before)) = (shown, &edit.before) {
            *shown = before.clone();
            self.set_messages(list);
        }
    }

    fn edit_at(&self, peer: PeerKey, id: i32) -> Option<usize> {
        self.send_files.edits.iter().position(|e| e.is_of(peer, id))
    }

    /// The cross on a message's new media; `false`: it has none on its way.
    pub(in crate::ui) fn cancel_media_edit(&mut self, peer: PeerKey, id: i32) -> bool {
        let Some(at) = self.edit_at(peer, id) else {
            return false;
        };
        if let Some(key) = upload_key(&self.send_files.edits[at].view) {
            let _ = self.commands.send(Command::CancelUpload { key });
        }
        self.return_media(at);
        true
    }

    /// Nothing is uploaded for a message that is gone.
    pub(in crate::ui) fn media_edits_deleted(&mut self, peer: PeerKey, ids: &[i32]) {
        for id in ids {
            self.cancel_media_edit(peer, *id);
        }
    }

    /// `EditMessageWithUploadedMedia`: the server's answer.
    pub(super) fn media_edited(&mut self, peer: PeerKey, id: i32, error: Option<String>) {
        let Some(at) = self.edit_at(peer, id) else {
            return;
        };
        let Some(error) = error else {
            if self.selected == Some(peer) {
                self.send_files.edits[at].done = true;
            } else {
                let edit = self.send_files.edits.remove(at);
                self.forget_upload_of(&edit.view);
            }
            return;
        };
        self.return_media(at);
        if error.contains("MESSAGE_NOT_MODIFIED") {
            return;
        }
        let forbidden = [
            "MESSAGE_ID_INVALID",
            "CHAT_ADMIN_REQUIRED",
            "MESSAGE_EDIT_TIME_EXPIRED",
        ];
        if error.contains("MEDIA_NEW_INVALID") {
            self.show_toast("Sorry, no way to use this file.", None);
        } else if forbidden.iter().any(|k| error.contains(k)) {
            self.show_toast("You can't edit this message.", None);
        } else {
            self.show_toast(&error, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: i32) -> MessageItem {
        let author = crate::bridge::Author {
            key: None,
            initials: String::new(),
            color: 0,
            photo: None,
            verification: None,
            badge: Default::default(),
        };
        crate::bridge::local_echo(id, "before", &[], author, None)
    }

    fn file() -> PreparedFile {
        tdr_attach::prepare_content(Arc::from(&b"text"[..]), 10, false)
    }

    #[test]
    fn a_message_keeps_what_the_server_has() {
        let mut edit = MediaEdit {
            peer: PeerKey::user(1),
            id: 5,
            local: -1,
            view: Arc::new(local_view(-1, &file(), (true, false), false)),
            text: "after".into(),
            entities: Vec::new(),
            above: false,
            before: None,
            done: false,
        };
        let mut shown = message(5);
        edit.show_on(&mut shown);
        assert_eq!(shown.text, "after");
        // What is shown already isn't taken for the server's.
        edit.show_on(&mut shown);
        assert_eq!(edit.before.as_ref().unwrap().text, "before");
    }

    #[test]
    fn an_album_takes_files_of_its_kind() {
        assert_eq!(refused_for(&file(), AlbumType::None), None);
        assert_eq!(refused_for(&file(), AlbumType::File), None);
        assert!(refused_for(&file(), AlbumType::PhotoVideo).is_some());
        assert_eq!(album_type(&message(5)), AlbumType::None);
    }
}
