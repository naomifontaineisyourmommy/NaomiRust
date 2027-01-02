//! Sending files and media: the attach button, the "Send files" box (`SendFilesBox`) and
//! the local copies of what it sends.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, AppContext, Bounds, Context, Corners, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, MouseButton, ParentElement, PathPromptOptions, Pixels,
    RenderImage, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, canvas,
    div, prelude::FluentBuilder, px as gpx,
};
use tdr_attach::{
    AlbumType, FileType, Media, PrepareError, PreparedFile, Refusal, SendFilesWay, list, restrict,
};
use tdr_data::describe::SendBans;
use tdr_data::media::{DocKind, DocRef, MediaView};
use tdr_data::send_files::{OutOptions, file_size_limit, random_id};
use tdr_data::tdr_storage::PeerKey;

use super::gif_caption_box::CaptionLook;
use super::layers::{LayerBox, TITLE_FONT, TITLE_POSITION};
use super::media::{MAX_MEDIA_SIZE, file_name, format_size, paint_cover, sizes_layout};
use super::{MainView, c};
use crate::bridge::send_files::{Answer, Part, Request, Sending, local_view, picture, refused};
use crate::bridge::{Command, FailedText};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::popup_menu::{Entry, MenuAction, PopupMenu};
use crate::scale::{self, lg, px};
use crate::stream::StreamFile;
use crate::text_input::{FieldMenu, Submit, SubmitEmpty, TagSpan, TextInput};

mod album;
mod drop;
mod edit;
mod uploads;

pub(super) use album::blurred;
use edit::{MediaEdit, Replacing};
pub(crate) use uploads::KeptUploads;
use uploads::{Echo, StopUploads};

/// boxWideWidth, boxPhotoPadding, sendMediaPreviewSize.
const WIDTH: f32 = 364.;
const LEFT: f32 = 28.;
const PREVIEW: f32 = 308.;
/// boxTitleHeight, sendMediaRowSkip, boxPhotoCompressedSkip, boxPhotoCaptionSkip.
const TITLE_HEIGHT: f32 = 48.;
const ROW_SKIP: f32 = 10.;
const CHECK_SKIP: f32 = 20.;
const CAPTION_SKIP: f32 = 8.;
/// boxPhotoPadding.top: the box of an edited message has no title.
const EDIT_TOP: f32 = 28.;
/// sendBoxAlbumSmallGroupSize.width, sendBoxAlbumSmallGroupCircleSize.
const EDIT_CONTROLS: (f32, f32) = (30., 27.);
/// A checkbox of the settings: its height without margins, its left and top margins.
const CHECK_HEIGHT: f32 = 22.;
const CHECK_MARGIN: (f32, f32) = (22., 10.);
/// confirmMaxHeight, minPhotoSize of a preview.
const MEDIA_MAX_HEIGHT: f32 = 245.;
const MEDIA_MIN_WIDTH: f32 = 20.;
const MEDIA_MIN_HEIGHT: f32 = 36.;
/// defaultComposeFilesField.heightMax less its margins, boxAttachEmojiTop.
const FIELD_MAX: f32 = 128.;
const EMOJI_TOP: f32 = 20.;
/// The field with one line.
const FIELD_MIN: f32 = 50.;
/// The buttons' row and the margins of the layer.
const BUTTONS: f32 = 54.;
const BOX_MARGIN: f32 = 10.;
/// roundRadiusLarge, roundRadiusSmall.
const RADIUS_LARGE: f32 = 6.;
const RADIUS_SMALL: f32 = 3.;
/// sendBoxAlbumGroupSize, sendBoxAlbumGroupSizeVertical, sendBoxAlbumGroupSkipTop.
const CONTROLS: (f32, f32) = (48., 26.);
const CONTROLS_VERTICAL: (f32, f32) = (30., 50.);
const CONTROLS_SKIP: f32 = 5.;
/// editMediaButtonSize, sendBoxFileGroup*.
const FILE_BUTTON: f32 = 32.;
const FILE_BUTTON_TOP: f32 = 2.;
const FILE_BUTTON_RIGHT: f32 = 1.;
const FILE_BUTTON_SKIP: f32 = -1.;
/// attachPreviewLayout, attachPreviewThumbLayout: thumbnail, skip, name, status.
const FILE_LAYOUT: [f32; 4] = [44., 11., 6., 27.];
const THUMB_LAYOUT: [f32; 4] = [64., 10., 7., 37.];
/// The GIFs playing in the box, among the local copies.
const GIF_ID: i64 = -(1 << 50);
/// boxWidth, boxPadding of "File Too Large".
const ABOUT_WIDTH: f32 = 320.;
const ABOUT_PADDING: [f32; 4] = [24., 14., 24., 8.];

/// The boxes of sending files.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SendFilesLayer {
    Box,
    /// "File Too Large" (`FileSizeLimitBox`), maybe over the box.
    TooLarge {
        over: bool,
    },
    /// "Are you sure you want to stop uploading your files?"
    Stop(StopUploads),
}

impl SendFilesLayer {
    pub(super) fn under(self) -> Option<LayerBox> {
        (self == Self::TooLarge { over: true }).then_some(LayerBox::SendFiles(Self::Box))
    }
}

/// The items of its menus.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SendFilesAct {
    Replace(usize),
    /// "High Quality" photos.
    Large,
    /// "Send without sound".
    Silent,
    /// "Hide with Spoiler": this one or all.
    Spoiler(Option<usize>),
    /// "Move Caption Up", "Move Caption Down".
    Caption,
    /// Of a local copy, or of a message's new media.
    CancelUpload(PeerKey, i32),
    /// Of the message being edited: its media goes under a spoiler or comes out, its
    /// caption is moved.
    EditSpoiler,
    EditCaption,
}

/// What the files being chosen are for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    Open,
    Add,
    Replace(usize),
    /// Opens the box for the message being edited.
    Edit,
}

impl Pick {
    fn opens(self) -> bool {
        matches!(self, Pick::Open | Pick::Edit)
    }
}

type Shown = (Arc<RenderImage>, (u32, u32));

/// The files of GIFs, by their pictures.
type Gifs = HashMap<gpui::ImageId, Arc<StreamFile>>;

struct Chosen {
    file: PreparedFile,
    picture: Option<Shown>,
    /// A GIF's file: it plays in the box and while it is sent.
    gif: Option<Arc<StreamFile>>,
}

/// The open box.
struct SendBox {
    serial: u64,
    peer: PeerKey,
    /// The message its only file goes into (`EditCaptionBox`).
    edit: Option<Replacing>,
    files: Vec<PreparedFile>,
    /// The pictures of `files`.
    pictures: Vec<Option<Shown>>,
    way: SendFilesWay,
    remember: bool,
    field: Entity<TextInput>,
    focus: FocusHandle,
    focus_pending: bool,
    scroll: ScrollHandle,
    /// Files still being read (`filesToProcess`); "Send" waits for them.
    waiting: usize,
    send_pending: bool,
    sent: bool,
    silent: bool,
    /// The caption goes above (`_invertCaption`).
    caption_above: bool,
    /// Inserted into the field when nothing is sent (`insertTextOnCancel`).
    insert: String,
    /// Pictures hidden under spoilers, by the pictures they are made of.
    blurred: HashMap<gpui::ImageId, Arc<RenderImage>>,
    /// The files of GIFs, by their pictures.
    gifs: Gifs,
    dragging: Option<album::Dragging>,
    settling: Option<album::Settling>,
    emoji_at: Rc<Cell<Bounds<Pixels>>>,
    emoji_over: bool,
}

#[derive(Default)]
pub(super) struct SendFilesUi {
    open: Option<SendBox>,
    serial: u64,
    /// The system's dialog is open.
    choosing: bool,
    /// The local copies.
    echoes: HashMap<i32, Echo>,
    /// Messages with new media on its way.
    edits: Vec<MediaEdit>,
    drop: drop::DropUi,
    /// Of the files being read for a new box: pictures go as photos or not, what is
    /// inserted when nothing is sent.
    photos: Option<bool>,
    insert: String,
    /// This copy is shown once the list of chats comes: "Show file" of another account.
    show: Option<(PeerKey, i32)>,
}

impl SendFilesUi {
    /// A local copy of a file of ours: its message, if it is sent already.
    pub(super) fn echo(&self, id: i32) -> Option<Option<i32>> {
        self.echoes.get(&id).map(|e| e.sent)
    }

    /// A local copy that was not sent and stays.
    pub(super) fn failed(&self, id: i32) -> bool {
        self.echoes.get(&id).is_some_and(|e| e.failed)
    }

    pub(super) fn forget(&mut self, id: i32) {
        self.echoes.remove(&id);
    }

    fn echo_of(&self, random: i64) -> Option<i32> {
        let found = self.echoes.iter().find(|(_, e)| e.random_id == random);
        found.map(|(id, _)| *id)
    }
}

/// `SendFilesBox::refreshTitleText`.
fn title(files: &[PreparedFile]) -> String {
    let count = files.len();
    match files {
        [file] => match file.kind {
            FileType::Photo => "Send an image",
            FileType::Video => "Send a video file",
            _ => "Send as a file",
        }
        .into(),
        _ if files.iter().all(|f| f.kind == FileType::Photo) => format!("{count} images selected"),
        _ => format!("{count} files selected"),
    }
}

/// What stands together in the box (`generatePreviewFrom`): photos and videos in a row,
/// ten at most; any other file alone.
fn blocks(files: &[PreparedFile]) -> Vec<std::ops::Range<usize>> {
    let media = |f: &PreparedFile| matches!(f.kind, FileType::Photo | FileType::Video);
    let mut all: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, file) in files.iter().enumerate() {
        match all.last_mut() {
            Some(last) if media(file) && media(&files[i - 1]) && last.len() < list::MAX_ALBUM => {
                last.end = i + 1;
            }
            _ => all.push(i..i + 1),
        }
    }
    all
}

/// `ShowSendErrorToast`.
fn refusal_text(refusal: Refusal) -> String {
    match refusal {
        Refusal::Slowmode => {
            "Slow mode is enabled. You can't send more than one message at a time.".into()
        }
        Refusal::Kind(kind, ban) => super::forward_options::ban_text(kind, ban),
    }
}

/// Reads a file and makes its preview: not for the window's thread.
fn choose(path: &Path, width: u32, large: bool, premium: bool) -> Result<Chosen, PrepareError> {
    tdr_attach::prepare_file(path, width, large, premium).map(chosen)
}

fn chosen(mut file: PreparedFile) -> Chosen {
    let gif = (file.path.as_ref())
        .filter(|_| file.goes_as_gif(false))
        .and_then(|path| std::fs::read(path).ok())
        .map(StreamFile::complete);
    let cover = (file.preview.take()).map(|p| picture(Arc::unwrap_or_clone(p)));
    Chosen {
        gif,
        file,
        picture: cover,
    }
}

impl MainView {
    fn send_bans(&self, peer: PeerKey) -> SendBans {
        self.chat_item(peer)
            .map(|c| c.rights.send)
            .unwrap_or_default()
    }

    /// Slow mode and a message of ours is not sent yet.
    fn slowmode_waits(&self, peer: PeerKey) -> bool {
        let waits = |id: i32| !self.send_files.failed(id);
        self.send_bans(peer).slowmode
            && (self.pending_sends.iter()).any(|(p, item, _)| *p == peer && waits(item.id))
    }

    /// Whether the "Send files" box is open.
    pub(super) fn send_files_shown(&self) -> bool {
        self.layers.current() == Some(LayerBox::SendFiles(SendFilesLayer::Box))
    }

    /// The attach button (`HistoryWidget::chooseAttach`).
    pub(super) fn choose_attach(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.may_attach() {
            self.send_files.photos = None;
            self.send_files.insert.clear();
            self.pick_files(Pick::Open, cx);
        }
    }

    /// Whether the open chat takes files now; tells why not.
    fn may_attach(&mut self) -> bool {
        let Some(peer) = self.selected else {
            return false;
        };
        let waits = self.slowmode_waits(peer).then_some(Refusal::Slowmode);
        let refusal = restrict::nothing_allowed(&self.send_bans(peer)).or(waits);
        if let Some(refusal) = refusal {
            self.show_toast(&refusal_text(refusal), None);
        }
        refusal.is_none()
    }

    /// `FileDialog::GetOpenPaths`.
    fn pick_files(&mut self, pick: Pick, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.send_files.choosing, true) {
            return;
        }
        let peer = self.selected;
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: matches!(pick, Pick::Open | Pick::Add),
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let paths = chosen.await;
            let _ = this.update(cx, |this, cx| {
                this.send_files.choosing = false;
                // (Another chat may have been opened meanwhile.)
                if let (Ok(Ok(Some(paths))), true) = (paths, this.selected == peer) {
                    this.read_files(pick, paths, cx);
                }
            });
        })
        .detach();
    }

    /// `PrepareMediaList` beside the window's thread: ten files at first, then one by one
    /// (`enqueueNextPrepare`).
    fn read_files(&mut self, pick: Pick, mut paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(((serial, peer), width, large)) = self.start_reading(pick, paths.len()) else {
            return;
        };
        let premium = self.have_premium(cx);
        let mut first = true;
        cx.spawn(async move |this, cx| {
            while !paths.is_empty() {
                let count = if first { list::MAX_ALBUM } else { 1 };
                first = false;
                let batch: Vec<PathBuf> = paths.drain(..count.min(paths.len())).collect();
                let left = paths.len();
                let read = cx
                    .background_executor()
                    .spawn(async move {
                        let read = |path: &PathBuf| choose(path, width, large, premium);
                        batch.iter().map(read).collect::<Vec<_>>()
                    })
                    .await;
                let go_on = this.update(cx, |this, cx| {
                    let go_on = this.files_read(pick, (serial, peer), read, left, cx);
                    cx.notify();
                    go_on
                });
                if !go_on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// `count` files will be read for the box: what it is then known by, and the width
    /// and the quality of the previews.
    fn start_reading(&mut self, pick: Pick, count: usize) -> Option<((u64, PeerKey), u32, bool)> {
        let peer = self.selected?;
        if pick.opens() {
            self.send_files.serial += 1;
        } else {
            let open = self.send_files.open.as_mut().filter(|b| !b.sent);
            open?.waiting += count;
        }
        // Enough for the box and for the chat.
        let width = (lg(MAX_MEDIA_SIZE) * scale::get()).ceil() as u32;
        let large = self.send_way().large_photos;
        Some(((self.send_files.serial, peer), width, large))
    }

    /// Files are read: they open the box or come into it. Whether to read on.
    fn files_read(
        &mut self,
        pick: Pick,
        (serial, peer): (u64, PeerKey),
        read: Vec<Result<Chosen, PrepareError>>,
        left: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        if serial != self.send_files.serial {
            return false;
        }
        let count = read.len();
        let opening = self.send_files.open.as_ref().map(|b| b.serial) != Some(serial);
        if opening && (!pick.opens() || self.selected != Some(peer)) {
            return false;
        }
        let mut chosen = Vec::new();
        let mut error = None;
        for file in read {
            match file {
                Ok(file) => chosen.push(file),
                Err(e) => error = error.or(Some(e)),
            }
        }
        if let Some(b) = self.send_files.open.as_mut().filter(|_| !opening) {
            b.waiting = b.waiting.saturating_sub(count);
        }
        if let Some(error) = error {
            self.show_prepare_error(&error, !opening, cx);
            if opening {
                return false;
            }
        }
        if opening && pick == Pick::Edit {
            return self.open_media_edit((serial, peer), chosen, cx);
        }
        if opening {
            return self.open_send_files((serial, peer), chosen, left, cx);
        }
        if self.send_files.replacing() {
            self.replace_chosen(chosen);
        } else {
            self.add_files(pick, chosen);
        }
        let pending = (self.send_files.open.as_ref())
            .filter(|b| b.waiting == 0 && b.send_pending)
            .map(|b| b.silent);
        if let Some(silent) = pending {
            self.submit_files(silent, cx);
        }
        true
    }

    /// `showSendingFilesError`.
    fn show_prepare_error(&mut self, error: &PrepareError, over: bool, _: &mut Context<Self>) {
        if matches!(error, PrepareError::TooLarge { .. }) {
            let layer = SendFilesLayer::TooLarge { over };
            self.layers.show_layer(LayerBox::SendFiles(layer));
        } else {
            self.show_toast(&refused(error), None);
        }
    }

    fn add_files(&mut self, pick: Pick, chosen: Vec<Chosen>) {
        let Some(mut b) = self.send_files.open.take() else {
            return;
        };
        b.cancel_drag();
        let mut files = b.files.clone();
        let mut pictures = b.pictures.clone();
        for Chosen { file, picture, gif } in chosen {
            b.gifs.extend(picture.as_ref().map(|p| p.0.id).zip(gif));
            match pick {
                Pick::Replace(at) if at < files.len() => {
                    files[at] = file;
                    pictures[at] = picture;
                }
                _ => {
                    files.push(file);
                    pictures.push(picture);
                }
            }
        }
        let bans = self.send_bans(b.peer);
        let waits = self.slowmode_waits(b.peer);
        // Any way will do: the box takes the other one when the chosen one is refused.
        if let Some(refusal) = restrict::refusal(&files, waits, &bans, None) {
            self.show_toast(&refusal_text(refusal), None);
        } else {
            if files.len() > b.files.len() {
                b.scroll.scroll_to_bottom();
            }
            let photos = Some(b.way.images_as_photos);
            if restrict::refusal(&files, waits, &bans, photos).is_some() {
                let other = !b.way.images_as_photos;
                let stickers = files.iter().any(PreparedFile::is_sticker);
                b.way.set_images_as_photos(other, stickers);
            }
            (b.files, b.pictures) = (files, pictures);
        }
        self.send_files.open = Some(b);
    }

    /// The way of sending chosen last (`sendFilesWay`).
    fn send_way(&self) -> SendFilesWay {
        SendFilesWay::from_serialized(crate::app_settings::send_files_way()).unwrap_or_default()
    }

    /// `HistoryWidget::confirmSendingFiles`: the field's text becomes the caption; it
    /// comes back when the box is closed without sending.
    fn open_send_files(
        &mut self,
        (serial, peer): (u64, PeerKey),
        chosen: Vec<Chosen>,
        waiting: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut gifs = HashMap::new();
        let (files, pictures): (Vec<_>, Vec<_>) = (chosen.into_iter())
            .map(|c| {
                gifs.extend(c.picture.as_ref().map(|p| p.0.id).zip(c.gif));
                (c.file, c.picture)
            })
            .unzip();
        if files.is_empty() {
            return false;
        }
        let bans = self.send_bans(peer);
        let waits = self.slowmode_waits(peer);
        if let Some(refusal) = restrict::refusal(&files, waits, &bans, None) {
            self.show_toast(&refusal_text(refusal), None);
            return false;
        }
        // `SendFilesBox::initSendWay`.
        let stickers = files.iter().any(PreparedFile::is_sticker);
        let mut way = self.send_way();
        if let Some(photos) = self.send_files.photos.take() {
            way.set_images_as_photos(photos, stickers);
        }
        if bans.slowmode && files.len() > 1 {
            way.set_group_files(true, stickers);
        }
        if restrict::refusal(&files, waits, &bans, Some(way.images_as_photos)).is_some() {
            way.set_images_as_photos(!way.images_as_photos, stickers);
        }
        let way = (way, waiting);
        self.show_send_box((serial, peer), None, (files, pictures, gifs), way, cx);
        true
    }

    /// The box with the field's text as the caption.
    fn show_send_box(
        &mut self,
        (serial, peer): (u64, PeerKey),
        edit: Option<Replacing>,
        (files, pictures, gifs): (Vec<PreparedFile>, Vec<Option<Shown>>, Gifs),
        (way, waiting): (SendFilesWay, usize),
        cx: &mut Context<Self>,
    ) {
        let palette = self.palette();
        let (text, tags) = {
            let input = self.input.read(cx);
            (input.text(), input.tags())
        };
        let field = cx.new(|cx| {
            let mut field = TextInput::new("", palette, cx);
            field.set_max_height(FIELD_MAX);
            field.set_text_with_tags(text, tags, cx);
            let end = field.text().len();
            field.set_cursor(end, cx);
            field
        });
        Self::take_pasted_files(&field, cx);
        cx.observe(&field, |_: &mut Self, _, cx| cx.notify())
            .detach();
        cx.subscribe(&field, |this: &mut Self, _, e: &Submit, cx| {
            this.files_submitted(e, cx);
        })
        .detach();
        cx.subscribe(&field, |this: &mut Self, _, _: &SubmitEmpty, cx| {
            let empty = Submit {
                text: String::new(),
                tags: Vec::new(),
                languages: Vec::new(),
            };
            this.files_submitted(&empty, cx);
        })
        .detach();
        cx.subscribe(&field, |this: &mut Self, field, e: &FieldMenu, cx| {
            this.open_field_menu_for(Some(field), e.0, cx);
            cx.notify();
        })
        .detach();
        self.emoji_panel.hide_after_sending();
        self.send_files.open = Some(SendBox {
            serial,
            peer,
            edit,
            files,
            pictures,
            way,
            remember: false,
            field,
            focus: cx.focus_handle(),
            focus_pending: true,
            scroll: ScrollHandle::new(),
            waiting,
            send_pending: false,
            sent: false,
            silent: false,
            caption_above: false,
            insert: std::mem::take(&mut self.send_files.insert),
            blurred: HashMap::new(),
            gifs,
            dragging: None,
            settling: None,
            emoji_at: Rc::default(),
            emoji_over: false,
        });
        self.layers
            .show_layer(LayerBox::SendFiles(SendFilesLayer::Box));
    }

    /// The box is gone: what was written without sending is the field's again.
    pub(super) fn send_files_settled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ours = |b: Option<LayerBox>| matches!(b, Some(LayerBox::SendFiles(_)));
        if self.send_files.open.is_none() || ours(self.layers.current()) {
            return;
        }
        self.emoji_panel.leave_box();
        if ours(self.layers.drawn()) {
            return;
        }
        let Some(b) = self.send_files.open.take() else {
            return;
        };
        for image in b.blurred.into_values() {
            let _ = window.drop_image(image);
        }
        if b.sent {
            return;
        }
        // Files still being read are for nobody.
        self.send_files.serial += 1;
        for (image, _) in b.pictures.into_iter().flatten() {
            let _ = window.drop_image(image);
        }
        let field = b.field.read(cx);
        let (text, tags) = (field.text(), field.tags());
        if self.selected == Some(b.peer) && b.edit.is_none() {
            self.set_draft_text(text, tags, cx);
            if !b.insert.is_empty() && self.editing.is_none() {
                self.input.update(cx, |i, cx| i.insert_text(&b.insert, cx));
            }
        }
        window.focus(&self.input.focus_handle(cx));
    }

    /// "Send" or Enter.
    fn submit_files(&mut self, silent: bool, cx: &mut Context<Self>) {
        if let Some(b) = self.send_files.open.as_mut().filter(|b| !b.sent) {
            b.silent = silent;
            let field = b.field.clone();
            field.update(cx, |f, cx| f.submit(cx));
        }
    }

    /// `SendFilesBox::send`.
    fn files_submitted(&mut self, e: &Submit, cx: &mut Context<Self>) {
        let over = self.caption_over(&e.text, cx);
        let Some(b) = self.send_files.open.as_mut().filter(|b| !b.sent) else {
            return;
        };
        let caption = b.takes_caption();
        let wait = b.waiting > 0;
        b.send_pending = wait;
        // The field has emptied itself.
        if wait || (over > 0 && caption) {
            let (text, tags) = (e.text.clone(), e.tags.clone());
            b.field
                .update(cx, |f, cx| f.set_text_with_tags(text, tags, cx));
            if !wait {
                // (The next Enter is an ordinary one.)
                b.silent = false;
                let characters = if over == 1 { "character" } else { "characters" };
                self.show_toast(
                    &format!(
                        "You've reached the media caption limit. \
                         Please make the caption shorter by {over} {characters}."
                    ),
                    None,
                );
            }
            return;
        }
        if caption {
            let edit = b.edit;
            let entities = crate::text_input::out_entities_with(&e.text, &e.tags, &e.languages);
            if let Some(edit) = edit {
                self.save_media_edit(edit, (e.text.clone(), entities), cx);
                cx.notify();
                return;
            }
            self.send_chosen((e.text.clone(), entities), (String::new(), Vec::new()), cx);
        } else {
            // `takeTextWithTagsRequests`: it stays in the field.
            let text = (e.text.clone(), e.tags.clone());
            self.send_chosen((String::new(), Vec::new()), text, cx);
        }
        cx.notify();
    }

    /// `HistoryWidget::sendingFilesConfirmed`: every album or file is a message of its own.
    fn send_chosen(
        &mut self,
        caption: (String, Vec<tdr_data::OutEntity>),
        (text, tags): (String, Vec<TagSpan>),
        cx: &mut Context<Self>,
    ) {
        let Some(b) = self.send_files.open.as_mut() else {
            return;
        };
        b.sent = true;
        // Enter reaches the caption under an open menu of the box.
        self.text_ui.menu = None;
        let (peer, way, remember) = (b.peer, b.way, b.remember);
        let (mut files, pictures) = (b.files.clone(), b.pictures.clone());
        let gifs = b.gifs.clone();
        let (silent, above) = (b.silent, b.caption_above);
        for file in &mut files {
            file.spoiler &= way.images_as_photos;
        }
        // Only the quality is kept without being asked to.
        let saved = SendFilesWay {
            large_photos: way.large_photos,
            ..if remember { way } else { self.send_way() }
        };
        crate::app_settings::set_send_files_way(saved.serialize());
        self.layers.hide_layer();
        self.set_draft_text(text, tags, cx);
        if self.selected != Some(peer) {
            return;
        }
        let groups = list::groups(&files, way, self.send_bans(peer).slowmode);
        let with_caption = list::caption_at(&groups);
        let album_way = way.group_files || self.send_bans(peer).slowmode;
        let reply = self.reply_line_for_echo(peer);
        let options = OutOptions {
            reply_to: self.take_reply_for_send(peer),
            silent,
            invert_media: above && list::can_move_caption(&files, album_way, way.images_as_photos),
            ..Default::default()
        };
        // As for voice messages: no local copies where the new messages aren't shown.
        let shown = self.thread.is_none() && !self.newer_available;
        let mut echoes = Vec::new();
        for (n, group) in groups.into_iter().enumerate() {
            let album = (group.album != AlbumType::None && group.files.len() > 1).then(random_id);
            let parts = group.files.map(|i| {
                let (caption, entities) = if with_caption == Some(i) {
                    caption.clone()
                } else {
                    Default::default()
                };
                let random_id = random_id();
                let key = shown.then(|| {
                    let mut item = self.echo_item(peer, &caption, &entities, reply.clone());
                    let id = i64::from(item.id) - (1 << 40);
                    let sent_as = (way.images_as_photos, way.large_photos);
                    let view = local_view(id, &files[i], sent_as, album.is_some());
                    self.upload_started(&view, pictures[i].clone());
                    if let MediaView::Document { doc, .. } = &view
                        && doc.kind == DocKind::Gif
                        && let Some(file) = pictures[i].as_ref().and_then(|p| gifs.get(&p.0.id))
                    {
                        self.give_stream(doc, file);
                    }
                    let echo = Echo {
                        random_id,
                        ..Default::default()
                    };
                    self.send_files.echoes.insert(item.id, echo);
                    let key = crate::bridge::send_files::upload_key(&view);
                    item.grouped_id = album;
                    item.invert_media = options.invert_media;
                    item.media_view = Some(Arc::new(view));
                    echoes.push(item);
                    key
                });
                Part {
                    file: files[i].clone(),
                    caption,
                    entities,
                    random_id,
                    key: key.flatten(),
                }
            });
            let sending = Sending {
                peer,
                parts: parts.collect(),
                compress: way.images_as_photos,
                large: way.large_photos,
                options: OutOptions {
                    clear_draft: n == 0,
                    ..options.clone()
                },
                edit: None,
            };
            let request = Request::Send(Box::new(sending));
            let _ = self.commands.send(Command::SendFiles(request));
        }
        self.stick_to_bottom = true;
        self.unread_bar = None;
        if !echoes.is_empty() {
            self.push_echoes(peer, echoes);
        }
    }

    /// A file at hand plays without being asked for.
    fn give_stream(&self, doc: &DocRef, file: &Arc<StreamFile>) {
        let mut streams = self.media_ui.streams.borrow_mut();
        let entry = (streams.entry(doc.file().key()))
            .or_insert_with(|| (file.clone(), std::time::Instant::now()));
        entry.1 = std::time::Instant::now();
    }

    pub(super) fn send_files_answer(&mut self, answer: Answer, cx: &mut Context<Self>) {
        match answer {
            Answer::Size { key, size } => self.upload_size_came(&key, size),
            Answer::Sent(ids) => {
                for (random, message) in ids {
                    let Some(id) = self.send_files.echo_of(random) else {
                        continue;
                    };
                    if message.is_some() {
                        if let Some(echo) = self.send_files.echoes.get_mut(&id) {
                            echo.sent = message;
                        }
                    } else {
                        // It comes with the history some time.
                        self.drop_files(&[id]);
                    }
                }
            }
            Answer::Failed {
                peer,
                random_ids,
                caption,
            } => {
                let ids: Vec<i32> = (random_ids.iter())
                    .filter_map(|r| self.send_files.echo_of(*r))
                    .collect();
                self.uploads_failed(&ids);
                // Without local copies only the caption can be kept.
                if let Some(caption) = caption.filter(|_| ids.is_empty()) {
                    self.text_back(peer, caption as FailedText, None, cx);
                }
            }
            Answer::Edited { peer, id, error } => self.media_edited(peer, id, error),
            // (`Accounts` keeps it.)
            Answer::Active(_) => {}
        }
        cx.notify();
    }

    /// Local copies go away.
    pub(super) fn drop_files(&mut self, ids: &[i32]) {
        let peer = (self.pending_sends.iter())
            .find(|(_, item, _)| ids.contains(&item.id))
            .map(|(p, ..)| *p);
        for id in ids {
            self.send_files.forget(*id);
        }
        if let Some(peer) = peer {
            self.drop_echoes(peer, ids);
        }
    }

    pub(super) fn send_files_act(
        &mut self,
        act: SendFilesAct,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            SendFilesAct::Replace(at) => self.pick_files(Pick::Replace(at), cx),
            SendFilesAct::Large => {
                if let Some(b) = &mut self.send_files.open {
                    b.way.large_photos = !b.way.large_photos;
                }
            }
            SendFilesAct::Silent => self.submit_files(true, cx),
            SendFilesAct::Spoiler(at) => {
                if let Some(b) = &mut self.send_files.open {
                    let on = match at {
                        Some(at) => b.files.get(at).is_some_and(|f| !f.spoiler),
                        None => b.files.iter().any(|f| !f.spoiler),
                    };
                    for i in at.map_or(0..b.files.len(), |at| at..at + 1) {
                        b.set_spoiler(i, on);
                    }
                }
            }
            SendFilesAct::Caption => {
                if let Some(b) = &mut self.send_files.open {
                    b.caption_above = !b.caption_above;
                }
            }
            SendFilesAct::CancelUpload(peer, id) => self.cancel_upload(peer, id),
            SendFilesAct::EditSpoiler => {
                if let Some(e) = &mut self.editing {
                    e.spoiler.1 = !e.spoiler.1;
                }
            }
            SendFilesAct::EditCaption => {
                if let Some(e) = &mut self.editing {
                    e.above.1 = !e.above.1;
                }
            }
        }
        cx.notify();
    }

    fn remove_file(&mut self, at: usize) {
        let Some(b) = self.send_files.open.as_mut().filter(|b| !b.sent) else {
            return;
        };
        if at >= b.files.len() {
            return;
        }
        if b.files.len() == 1 {
            self.layers.hide_layer();
            return;
        }
        b.cancel_drag();
        b.files.remove(at);
        b.pictures.remove(at);
    }

    /// A checkbox: refused when the chat doesn't take it that way (`checkWithWay`).
    fn change_way(&mut self, change: impl FnOnce(&mut SendFilesWay, bool)) {
        let Some(b) = self.send_files.open.as_ref() else {
            return;
        };
        let stickers = b.files.iter().any(PreparedFile::is_sticker);
        let mut way = b.way;
        change(&mut way, stickers);
        let photos = Some(way.images_as_photos);
        let bans = self.send_bans(b.peer);
        let refusal = restrict::refusal(&b.files, false, &bans, photos);
        if let Some(refusal) = refusal.filter(|_| b.edit.is_none()) {
            self.show_toast(&refusal_text(refusal), None);
        } else if let Some(b) = &mut self.send_files.open {
            b.cancel_drag();
            b.way = way;
            b.focus_pending = true;
        }
    }

    pub(super) fn render_send_files_layer(
        &mut self,
        layer: SendFilesLayer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layer {
            SendFilesLayer::Box => {}
            SendFilesLayer::TooLarge { .. } => return self.render_too_large(window, cx),
            SendFilesLayer::Stop(stop) => return self.render_stop_uploads(stop, window, cx),
        }
        let areas = self.render_drop_areas(true, window, cx);
        // (Taken out while the box is drawn: nothing below reads it.)
        let Some(mut b) = self.send_files.open.take() else {
            return div().into_any_element();
        };
        let element = self.render_send_files(&mut b, areas, window, cx);
        self.send_files.open = Some(b);
        element
    }

    fn render_send_files(
        &mut self,
        b: &mut SendBox,
        areas: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let edits = b.edit.is_some();
        let slowmode = self.send_bans(b.peer).slowmode && !edits;
        let caption = b.takes_caption();
        let top = if edits { EDIT_TOP } else { TITLE_HEIGHT };
        if std::mem::take(&mut b.focus_pending) {
            window.focus(&if caption {
                b.field.focus_handle(cx)
            } else {
                b.focus.clone()
            });
        }
        let checks = self.render_way(b, slowmode, window, cx);
        let footer = checks.len() as f32 * (CHECK_SKIP + CHECK_HEIGHT)
            + if caption {
                CAPTION_SKIP + FIELD_MIN
            } else {
                0.
            };
        let room = f32::from(window.viewport_size().height)
            - lg(super::TITLE_HEIGHT)
            - 2. * lg(BOX_MARGIN)
            - lg(top + footer + BUTTONS);

        let mut column = div()
            .flex()
            .flex_col()
            .gap(px(ROW_SKIP))
            .px(px(LEFT))
            .w_full();
        for block in blocks(&b.files) {
            column = self.render_block(b, block, slowmode, column, window, cx);
        }
        let scroll = div()
            .id("send-files-scroll")
            .w_full()
            .max_h(gpx(room.max(lg(80.))))
            .overflow_y_scroll()
            .track_scroll(&b.scroll)
            .child(column);

        let font = scale::font(TITLE_FONT);
        let heading = div()
            .flex_none()
            .h(px(top))
            .pl(px(LEFT))
            .pt(px(TITLE_POSITION.1))
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(p.box_title_fg))
            .children((!edits).then(|| title(&b.files)));
        let more = (!edits && !self.send_menu_entries(b, cx).is_empty()).then(|| {
            self.icon_button(
                "send-files-menu",
                Icon::MenuDots,
                (48., 54.),
                Some((18., 17.)),
                ((1., 6.), 42.),
                (p.box_title_close_fg, p.box_title_close_fg_over),
                window,
                cx,
                move |this, window, cx| {
                    this.open_send_menu(window.mouse_position(), true, cx);
                    cx.notify();
                },
            )
            .absolute()
            .top_0()
            .right_0()
        });
        let caption = caption.then(|| {
            let look = CaptionLook {
                id: "send-files-emoji",
                width: lg(PREVIEW),
                font: 13.,
                emoji_top: EMOJI_TOP,
                emoji_at: b.emoji_at.clone(),
                emoji_over: b.emoji_over,
            };
            self.render_caption_field(&b.field, look, window, cx, |this, over, cx| {
                if let Some(b) = &mut this.send_files.open {
                    b.emoji_over = over;
                    let (field, at) = (b.field.clone(), b.emoji_at.get());
                    this.box_emoji_hovered(over, field, at, cx);
                }
            })
            .mt(px(CAPTION_SKIP))
            .ml(px(LEFT))
        });
        let body = div()
            .relative()
            .flex()
            .flex_col()
            .child(heading)
            .child(scroll)
            .children(checks)
            .children(caption)
            .children(more);

        let send = self
            .box_button(
                "send-files-send",
                if edits { "Save" } else { "Send" },
                false,
                window,
                cx,
                |this, _, cx| this.submit_files(false, cx),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                    this.open_send_menu(e.position, false, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        let cancel = self.box_button(
            "send-files-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| this.layers.hide_layer(),
        );
        let add = (!edits).then(|| {
            self.box_button("send-files-add", "Add", false, window, cx, |this, _, cx| {
                this.pick_files(Pick::Add, cx)
            })
            .ml(px(10.))
        });
        let mut buttons = vec![send, cancel];
        if let Some(add) = add {
            buttons.push(div().id("send-files-space").flex_1());
            buttons.push(add);
        }
        let frame = self.box_frame(WIDTH, body, buttons);
        Self::follow_files(frame, true, cx)
            .relative()
            .children(areas)
            .track_focus(&b.focus)
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, _, cx| {
                let keys = &e.keystroke;
                if keys.modifiers.secondary() && keys.key == "o" {
                    this.pick_files(Pick::Add, cx);
                    cx.stop_propagation();
                } else if keys.key == "enter" {
                    // (The field takes Enter itself.)
                    this.submit_files(false, cx);
                    cx.stop_propagation();
                }
                cx.notify();
            }))
            .into_any_element()
    }

    /// `FillSendMenu`.
    fn send_menu_entries(&self, b: &SendBox, cx: &gpui::App) -> Vec<Entry> {
        let act = MenuAction::SendFiles;
        let photos = b.way.images_as_photos;
        let mut edit = Vec::new();
        if list::has_large_option(&b.files, photos) {
            let (large, of) = (b.way.large_photos, act(SendFilesAct::Large));
            edit.push(Entry::checked(
                "High Quality",
                Icon::MenuQualityHd,
                of,
                large,
            ));
        }
        if list::has_spoiler_option(&b.files, photos) {
            let all = b.files.iter().all(|f| f.spoiler);
            let of = act(SendFilesAct::Spoiler(None));
            edit.push(Entry::checked(
                "Hide with Spoiler",
                Icon::MenuSpoiler,
                of,
                all,
            ));
        }
        let album = b.way.group_files || self.send_bans(b.peer).slowmode;
        let moves = if b.edit.is_some() {
            photos && b.visual(0) && !b.field.read(cx).text().is_empty()
        } else {
            list::can_move_caption(&b.files, album, photos)
        };
        if moves {
            let (label, glyph) = if b.caption_above {
                ("Move Caption Down", Icon::MenuBelow)
            } else {
                ("Move Caption Up", Icon::MenuAbove)
            };
            edit.push(Entry::action(label, glyph, act(SendFilesAct::Caption)));
        }
        // To oneself everything goes without sound.
        let saved = self.chat_item(b.peer).is_some_and(|c| c.is_saved);
        let mut all = Vec::new();
        if !saved && b.edit.is_none() {
            let of = act(SendFilesAct::Silent);
            all.push(Entry::action("Send without sound", Icon::MenuMute, of));
            if !edit.is_empty() {
                all.push(Entry::Separator);
            }
        }
        all.extend(edit);
        all
    }

    fn open_send_menu(&mut self, at: gpui::Point<Pixels>, from_button: bool, cx: &gpui::App) {
        let Some(b) = self.send_files.open.as_ref().filter(|b| !b.sent) else {
            return;
        };
        let entries = self.send_menu_entries(b, cx);
        if entries.is_empty() {
            return;
        }
        let menu = PopupMenu::new(entries, true, at);
        self.open_popup(if from_button {
            menu.top_right_origin()
        } else {
            menu
        });
    }

    /// "Group items", "Send as documents", "Remember this choice".
    fn render_way(
        &self,
        b: &SendBox,
        slowmode: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Div> {
        let (way, saved) = (b.way, self.send_way());
        let group = list::has_group_option(&b.files, slowmode);
        let photos = list::has_photos_option(&b.files, slowmode)
            && b.edit.is_none_or(|e| e.album == AlbumType::None);
        let changed = b.edit.is_none()
            && ((group && way.group_files != saved.group_files)
                || (photos && way.images_as_photos != saved.images_as_photos));
        let place = |check: gpui::Stateful<gpui::Div>| {
            // The checkbox of the settings has margins around it.
            div()
                .flex_none()
                .w_full()
                .h(px(CHECK_SKIP + CHECK_HEIGHT))
                .pl(px(LEFT - CHECK_MARGIN.0))
                .pt(px(CHECK_SKIP - CHECK_MARGIN.1))
                .child(check)
        };
        let mut all = Vec::new();
        if group {
            let on = way.group_files;
            let check = self.settings_checkbox("send-files-group", "Group items", on, window, cx);
            all.push(place(check.on_click(cx.listener(move |this, _, _, cx| {
                this.change_way(|way, stickers| way.set_group_files(!on, stickers));
                cx.notify();
            }))));
        }
        if photos {
            let on = way.images_as_photos;
            let label = if b.files.len() > 1 {
                "Send as documents"
            } else {
                "Send as a document"
            };
            let check = self.settings_checkbox("send-files-documents", label, !on, window, cx);
            all.push(place(check.on_click(cx.listener(move |this, _, _, cx| {
                this.change_way(|way, stickers| way.set_images_as_photos(!on, stickers));
                cx.notify();
            }))));
        }
        if changed {
            let on = b.remember;
            let label = "Remember this choice";
            let check = self.settings_checkbox("send-files-remember", label, on, window, cx);
            all.push(place(check.on_click(cx.listener(move |this, _, _, cx| {
                if let Some(b) = &mut this.send_files.open {
                    b.remember = !on;
                }
                cx.notify();
            }))));
        }
        all
    }

    /// `SendFilesBox::Block`.
    fn render_block(
        &self,
        b: &SendBox,
        block: std::ops::Range<usize>,
        slowmode: bool,
        mut column: gpui::Div,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let media = |i: usize| match b.files[i].kind {
            FileType::Photo | FileType::Video => b.way.images_as_photos,
            // An animated picture is shown as one.
            FileType::None => b.pictures[i].is_some(),
            _ => false,
        };
        if block.len() > 1 && block.clone().all(media) && (b.way.group_files || slowmode) {
            return column.child(self.render_files_album(b, block, window, cx));
        }
        for i in block.clone() {
            column = column.child(match b.pictures[i].as_ref().filter(|_| media(i)) {
                Some(picture) => {
                    let whole = block.len() > 1;
                    self.render_single(b, i, picture, whole, window, cx)
                }
                None => {
                    let shown = (b.pictures[i].as_ref(), b.edit.is_some());
                    self.render_attached_file(i, &b.files[i], shown, window, cx)
                }
            });
        }
        column
    }

    /// One picture: `SingleMediaPreview`, or one of a column of them (`whole`,
    /// `AlbumThumbnail::paintPhoto`).
    fn render_single(
        &self,
        b: &SendBox,
        i: usize,
        picture: &Shown,
        whole: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let file = &b.files[i];
        let full = lg(PREVIEW);
        let (mut iw, mut ih) = (file.original.0.max(1) as f32, file.original.1.max(1) as f32);
        let mut natural_w = iw / window.scale_factor();
        // `_animated`: small videos are made larger.
        let video = file.kind == FileType::Video;
        if (video || file.kind == FileType::None) && !whole {
            let grow = (full / iw).min(lg(MEDIA_MAX_HEIGHT) / ih);
            if grow > 1. {
                (iw, ih) = (iw * grow, ih * grow);
            }
            natural_w = iw;
        }
        let w = natural_w.min(full).max(lg(MEDIA_MIN_WIDTH));
        let natural = (w * ih / iw).round();
        let h = if whole {
            natural
        } else {
            natural.min((w * 1.5).round()).min(lg(MEDIA_MAX_HEIGHT))
        };
        let frame = h.max(lg(MEDIA_MIN_HEIGHT));
        let corners = if w >= full && h >= frame {
            Corners::all(px(RADIUS_LARGE))
        } else {
            Corners::default()
        };
        let hidden = b.hides(i);
        // (A silent video of an album is no GIF.)
        let gifs = b.edit.is_none_or(|e| e.album == AlbumType::None);
        let moving = (b.gifs.get(&picture.0.id)).filter(|_| gifs && !whole && !hidden);
        let moving = moving.and_then(|stream| {
            let view = local_view(GIF_ID - picture.0.id.0 as i64, file, (true, false), false);
            let MediaView::Document { doc, .. } = &view else {
                return None;
            };
            self.give_stream(doc, stream);
            let size = doc.size.max(0) as usize;
            self.gif_cell_of(doc, (doc.file(), size), (w, h), corners)
        });
        // A GIF plays, whatever moves otherwise has the button.
        let gif = gifs && b.gifs.contains_key(&picture.0.id) && !whole;
        let play = (video && !gif && !hidden).then(|| self.render_play((w, h), window));
        div()
            .relative()
            .flex_none()
            .w(gpx(full))
            .h(gpx(frame))
            .rounded(px(RADIUS_LARGE))
            .when(!file.is_sticker() && !whole, |d| d.bg(c(p.window_bg_over)))
            .child(
                div()
                    .absolute()
                    .left(gpx(((full - w) / 2.).round()))
                    .top(gpx(((frame - h) / 2.).round()))
                    .w(gpx(w))
                    .h(gpx(h))
                    .child(moving.unwrap_or_else(|| b.thumb(i, picture, corners)))
                    .children(play),
            )
            .children(self.render_controls((i, b.edit.is_some()), (full, frame), window, cx))
            .into_any_element()
    }

    /// `AlbumThumbnail::paintPlayVideo`, in the middle of a picture.
    fn render_play(&self, (w, h): (f32, f32), window: &Window) -> gpui::Div {
        let p = self.palette();
        let side = lg(FILE_LAYOUT[0]);
        div()
            .absolute()
            .left(gpx(((w - side) / 2.).round()))
            .top(gpx(((h - side) / 2.).round()))
            .size(gpx(side))
            .rounded_full()
            .bg(c(p.msg_date_img_bg))
            .flex()
            .items_center()
            .justify_center()
            .child(icon(
                Icon::HistoryFilePlay,
                p.history_file_thumb_icon_fg,
                window,
            ))
    }

    /// `AttachControls` over a picture: its menu and the cross (roundedBg is radialBg).
    fn render_controls(
        &self,
        (i, edits): (usize, bool),
        (w, h): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let p = self.palette();
        // (A message's only file isn't removed: a circle with the menu.)
        let (ew, side) = (lg(EDIT_CONTROLS.0), lg(EDIT_CONTROLS.1));
        let circle = edits.then(|| {
            let skip = lg(CONTROLS_SKIP);
            let middle = (((w - side) / 2.).round(), ((h - side) / 2.).round());
            let x = w - skip - ((ew + side) / 2.).round();
            (
                if ew + 2. * skip <= w { x } else { middle.0 },
                if side + 2. * skip <= h {
                    skip
                } else {
                    middle.1
                },
            )
        });
        let vertical = lg(CONTROLS.0) > w && !edits;
        if vertical && lg(CONTROLS.1) > h {
            return None;
        }
        let (cw, ch) = if vertical {
            CONTROLS_VERTICAL
        } else {
            CONTROLS
        };
        let (cw, ch) = (lg(cw), lg(ch));
        let skip = lg(CONTROLS_SKIP);
        let x = if cw + 2. * skip > w {
            ((w - cw) / 2.).round()
        } else {
            w - skip - cw
        };
        let y = if ch + 2. * skip > h {
            ((h - ch) / 2.).round()
        } else {
            skip
        };
        let half = |id: &'static str, glyph| {
            div()
                .id((id, i))
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(icon(glyph, p.radial_fg, window))
        };
        let (x, y, cw, ch) = match circle {
            Some((x, y)) => (x, y, side, side),
            None => (x, y, cw, ch),
        };
        Some(
            div()
                .absolute()
                .left(gpx(x))
                .top(gpx(y))
                .w(gpx(cw))
                .h(gpx(ch))
                .rounded(gpx(cw.min(ch) / 2.))
                .bg(c(p.radial_bg))
                .flex()
                // The picture under it isn't dragged.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .when(vertical, |d| d.flex_col())
                .child(
                    half("send-media-more", Icon::SendMediaMore).on_click(cx.listener(
                        move |this, e: &gpui::ClickEvent, _, cx| {
                            this.open_file_menu(i, e.position());
                            cx.notify();
                        },
                    )),
                )
                .children((!edits).then(|| {
                    half("send-media-cross", Icon::SendMediaCross).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.remove_file(i);
                            cx.notify();
                        },
                    ))
                })),
        )
    }

    fn open_file_menu(&mut self, i: usize, at: gpui::Point<Pixels>) {
        let act = MenuAction::SendFiles(SendFilesAct::Replace(i));
        let mut entries = vec![Entry::action("Replace attachment", Icon::MenuReplace, act)];
        let open = self.send_files.open.as_ref();
        if let Some(b) = open.filter(|b| b.way.images_as_photos)
            && let Some(file) =
                (b.files.get(i)).filter(|f| matches!(f.kind, FileType::Photo | FileType::Video))
        {
            entries.push(Entry::checked(
                "Hide with Spoiler",
                Icon::MenuSpoiler,
                MenuAction::SendFiles(SendFilesAct::Spoiler(Some(i))),
                file.spoiler,
            ));
        }
        if let Some(b) = open.filter(|b| b.edit.is_some())
            && list::has_large_option(&b.files, b.way.images_as_photos)
        {
            let of = MenuAction::SendFiles(SendFilesAct::Large);
            let large = b.way.large_photos;
            let entry = Entry::checked("High Quality", Icon::MenuQualityHd, of, large);
            entries.insert(1, entry);
        }
        self.open_popup(PopupMenu::new(entries, true, at).top_right_origin());
    }

    /// `SingleFilePreview`, `AlbumThumbnail::paintFile`.
    fn render_attached_file(
        &self,
        i: usize,
        file: &PreparedFile,
        (picture, edits): (Option<&Shown>, bool),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let song = file.kind == FileType::Music;
        let [thumb, skip, name_top, status_top] = match picture {
            Some(_) if !song => THUMB_LAYOUT,
            _ => FILE_LAYOUT,
        };
        // `FormatSongName`.
        let name = match local_view(0, file, (false, false), false) {
            MediaView::Document { doc, .. } => file_name(&doc),
            _ => file.name.clone(),
        };
        let status = if file.path.is_none() && file.original.0 > 0 && !song {
            format!("{}x{}", file.original.0, file.original.1)
        } else {
            format_size(file.size as i64)
        };
        let glyph = match (file.kind, &file.media) {
            (FileType::Music, _) => Icon::HistoryFilePlay,
            (_, Media::Image { .. }) => Icon::HistoryFileImage,
            _ if file.mime.starts_with("image/") => Icon::HistoryFileImage,
            _ => Icon::HistoryFileDocument,
        };
        let left = match picture {
            // `PrepareSongCoverForThumbnail`.
            Some(picture) if song => div()
                .relative()
                .size_full()
                .child(cover(picture, Corners::all(px(thumb / 2.))))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded_full()
                        .bg(c(p.song_cover_overlay_fg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(glyph, p.history_file_thumb_icon_fg, window)),
                )
                .into_any_element(),
            Some(picture) => cover(picture, Corners::all(px(RADIUS_SMALL))),
            None => div()
                .size_full()
                .rounded_full()
                .bg(c(p.msg_file_in_bg))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(glyph, p.history_file_in_icon_fg, window))
                .into_any_element(),
        };
        let font = scale::font(13.);
        let text_left = thumb + skip;
        let text_w = PREVIEW - text_left - 2. * FILE_BUTTON - FILE_BUTTON_SKIP - FILE_BUTTON_RIGHT;
        let line = |top: f32| {
            div()
                .absolute()
                .left(px(text_left))
                .top(px(top))
                .w(px(text_w))
                .text_size(font.size)
                .line_height(font.line_height())
        };
        let button = |id: &'static str, right: f32, glyph: Icon, cx: &mut Context<Self>| {
            let key = SharedString::from(format!("{id}-{i}"));
            let side = lg(FILE_BUTTON);
            div()
                .id((id, i))
                .absolute()
                .top(px(FILE_BUTTON_TOP))
                .right(px(right))
                .size(px(FILE_BUTTON))
                .cursor_pointer()
                .children(self.ripple_layer(&key, side, side, p.window_bg_ripple, true))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(glyph, p.menu_icon_fg, window)),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.press_button(key.clone(), (side / 2., side / 2.));
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.release_buttons();
                        cx.notify();
                    }),
                )
        };
        let cross = button(
            "send-file-cross",
            FILE_BUTTON_RIGHT,
            Icon::SendMediaCross,
            cx,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.release_buttons();
            this.remove_file(i);
            cx.notify();
        }));
        let more = button(
            "send-file-more",
            if edits {
                FILE_BUTTON_RIGHT
            } else {
                FILE_BUTTON_RIGHT + FILE_BUTTON + FILE_BUTTON_SKIP
            },
            Icon::SendMediaMore,
            cx,
        )
        .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
            this.release_buttons();
            this.open_file_menu(i, e.position());
            cx.notify();
        }));
        div()
            .relative()
            .flex_none()
            .w(px(PREVIEW))
            .h(px(thumb))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(px(thumb))
                    .child(left),
            )
            .child(
                line(name_top)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.history_file_name_in_fg))
                    .child(one_line(name).middle()),
            )
            .child(
                line(status_top)
                    .text_color(c(p.media_in_fg))
                    .child(one_line(status)),
            )
            .child(more)
            .children((!edits).then_some(cross))
            .into_any_element()
    }

    /// `FileSizeLimitBox`.
    fn render_too_large(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let gigabytes = |premium| format!("{} GB", file_size_limit(premium) / 1000 / (1024 * 1024));
        let premium = self.have_premium(cx);
        let about = format!(
            "The document can't be sent, because it is larger than {}.",
            gigabytes(premium)
        );
        let double = (!premium).then(|| {
            format!(
                "You can double this limit to {} per document by subscribing to Telegram Premium.",
                gigabytes(true)
            )
        });
        let [pl, pt, pr, pb] = ABOUT_PADDING;
        let (font, title_font) = (scale::font(14.), scale::font(TITLE_FONT));
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .pl(px(pl))
            .pr(px(pr))
            .pt(px(pt))
            .pb(px(pb))
            .text_size(font.size)
            .line_height(px(22.))
            .text_color(c(p.box_text_fg))
            .child(
                div()
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.box_title_fg))
                    .child("File Too Large"),
            )
            .child(about)
            .children(double);
        let ok = self.box_button("send-files-ok", "OK", false, window, cx, |this, _, _| {
            this.layers.hide_layer();
        });
        self.box_frame(ABOUT_WIDTH, body, vec![ok])
            .into_any_element()
    }
}

/// A picture filling its element, cropped at the middle.
fn cover((image, (w, h)): &Shown, corners: Corners<Pixels>) -> AnyElement {
    let (image, size) = (image.clone(), (*w as f32, *h as f32));
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| paint_cover(window, bounds, corners, image.clone(), size),
    )
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(kind: FileType) -> PreparedFile {
        let mut file = tdr_attach::prepare_content(Arc::from(&b"text"[..]), 10, false);
        file.kind = kind;
        file
    }

    #[test]
    fn titles_count_what_is_chosen() {
        use FileType as T;
        let files = |kinds: &[T]| kinds.iter().map(|k| file(*k)).collect::<Vec<_>>();
        assert_eq!(title(&files(&[T::Photo])), "Send an image");
        assert_eq!(title(&files(&[T::File])), "Send as a file");
        assert_eq!(title(&files(&[T::Photo; 3])), "3 images selected");
        assert_eq!(title(&files(&[T::Photo, T::File])), "2 files selected");
    }

    #[test]
    fn photos_in_a_row_stand_together() {
        use FileType as T;
        let mut kinds = vec![T::File];
        kinds.extend([T::Photo; 12]);
        kinds.extend([T::Music, T::Music]);
        let files: Vec<_> = kinds.into_iter().map(file).collect();
        let sizes: Vec<_> = blocks(&files).iter().map(|b| b.len()).collect();
        assert_eq!(sizes, [1, 10, 2, 1, 1]);
    }

    #[test]
    fn a_copy_is_known_until_its_message_comes() {
        let mut ui = SendFilesUi::default();
        let echo = Echo {
            random_id: 77,
            ..Default::default()
        };
        ui.echoes.insert(-3, echo);
        assert_eq!((ui.echo(-3), ui.echo(-4)), (Some(None), None));
        assert_eq!(ui.echo_of(77), Some(-3));
        ui.forget(-3);
        assert_eq!(ui.echo(-3), None);
    }
}
