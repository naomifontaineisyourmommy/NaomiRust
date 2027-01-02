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
use tdr_data::send_files::{OutOptions, file_size_limit, random_id};
use tdr_data::tdr_storage::PeerKey;

use super::gif_caption_box::CaptionLook;
use super::layers::{LayerBox, TITLE_FONT, TITLE_POSITION};
use super::media::{MAX_MEDIA_SIZE, format_size, paint_cover, sizes_layout};
use super::{MainView, c};
use crate::bridge::send_files::{Answer, Part, Request, Sending, local_view, picture, refused};
use crate::bridge::{Command, FailedText};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::popup_menu::{Entry, MenuAction, PopupMenu};
use crate::scale::{self, lg, px};
use crate::text_input::{FieldMenu, Submit, SubmitEmpty, TagSpan, TextInput};

/// boxWideWidth, boxPhotoPadding, sendMediaPreviewSize.
const WIDTH: f32 = 364.;
const LEFT: f32 = 28.;
const PREVIEW: f32 = 308.;
/// boxTitleHeight, sendMediaRowSkip, boxPhotoCompressedSkip, boxPhotoCaptionSkip.
const TITLE_HEIGHT: f32 = 48.;
const ROW_SKIP: f32 = 10.;
const CHECK_SKIP: f32 = 20.;
const CAPTION_SKIP: f32 = 8.;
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
}

/// What the files being chosen are for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    Open,
    Add,
    Replace(usize),
}

type Shown = (Arc<RenderImage>, (u32, u32));

struct Chosen {
    file: PreparedFile,
    picture: Option<Shown>,
}

/// The open box.
struct SendBox {
    serial: u64,
    peer: PeerKey,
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
    emoji_at: Rc<Cell<Bounds<Pixels>>>,
    emoji_over: bool,
}

#[derive(Default)]
pub(super) struct SendFilesUi {
    open: Option<SendBox>,
    serial: u64,
    /// The system's dialog is open.
    choosing: bool,
    /// Local copies: their `random_id` and, once sent, their message.
    echoes: HashMap<i32, (i64, Option<i32>)>,
}

impl SendFilesUi {
    /// A local copy of a file of ours: its message, if it is sent already.
    pub(super) fn echo(&self, id: i32) -> Option<Option<i32>> {
        self.echoes.get(&id).map(|e| e.1)
    }

    pub(super) fn forget(&mut self, id: i32) {
        self.echoes.remove(&id);
    }

    fn echo_of(&self, random: i64) -> Option<i32> {
        let found = self.echoes.iter().find(|(_, e)| e.0 == random);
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
    let mut file = tdr_attach::prepare_file(path, width, large, premium)?;
    let preview = file.preview.take().map(Arc::unwrap_or_clone);
    Ok(Chosen {
        file,
        picture: preview.map(picture),
    })
}

impl MainView {
    fn send_bans(&self, peer: PeerKey) -> SendBans {
        self.chat_item(peer)
            .map(|c| c.rights.send)
            .unwrap_or_default()
    }

    /// Slow mode and a message of ours is not sent yet.
    fn slowmode_waits(&self, peer: PeerKey) -> bool {
        self.send_bans(peer).slowmode && self.pending_sends.iter().any(|(p, ..)| *p == peer)
    }

    /// Whether the "Send files" box is open.
    pub(super) fn send_files_shown(&self) -> bool {
        self.layers.current() == Some(LayerBox::SendFiles(SendFilesLayer::Box))
    }

    /// The attach button (`HistoryWidget::chooseAttach`).
    pub(super) fn choose_attach(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(peer) = self.selected else {
            return;
        };
        let waits = self.slowmode_waits(peer).then_some(Refusal::Slowmode);
        if let Some(refusal) = restrict::nothing_allowed(&self.send_bans(peer)).or(waits) {
            self.show_toast(&refusal_text(refusal), None);
            return;
        }
        self.pick_files(Pick::Open, cx);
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
            multiple: !matches!(pick, Pick::Replace(_)),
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
        let Some(peer) = self.selected else {
            return;
        };
        if pick == Pick::Open {
            self.send_files.serial += 1;
        } else if let Some(b) = self.send_files.open.as_mut().filter(|b| !b.sent) {
            b.waiting += paths.len();
        } else {
            return;
        }
        let serial = self.send_files.serial;
        // Enough for the box and for the chat.
        let width = (lg(MAX_MEDIA_SIZE) * scale::get()).ceil() as u32;
        let large = self.send_way().large_photos;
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
        if opening && (pick != Pick::Open || self.selected != Some(peer)) {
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
        if opening {
            return self.open_send_files((serial, peer), chosen, left, cx);
        }
        self.add_files(pick, chosen);
        let pending = (self.send_files.open.as_ref())
            .filter(|b| b.waiting == 0 && b.send_pending)
            .is_some();
        if pending {
            self.submit_files(cx);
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
        let mut files = b.files.clone();
        let mut pictures = b.pictures.clone();
        for Chosen { file, picture } in chosen {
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
        let (files, pictures): (Vec<_>, Vec<_>) =
            chosen.into_iter().map(|c| (c.file, c.picture)).unzip();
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
        if bans.slowmode && files.len() > 1 {
            way.set_group_files(true, stickers);
        }
        if restrict::refusal(&files, waits, &bans, Some(way.images_as_photos)).is_some() {
            way.set_images_as_photos(!way.images_as_photos, stickers);
        }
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
            emoji_at: Rc::default(),
            emoji_over: false,
        });
        self.layers
            .show_layer(LayerBox::SendFiles(SendFilesLayer::Box));
        true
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
        if self.selected == Some(b.peer) {
            self.set_draft_text(text, tags, cx);
        }
        window.focus(&self.input.focus_handle(cx));
    }

    /// "Send" or Enter.
    fn submit_files(&mut self, cx: &mut Context<Self>) {
        if let Some(b) = self.send_files.open.as_ref().filter(|b| !b.sent) {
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
        let caption = list::can_add_caption(&b.files, b.way.images_as_photos);
        let wait = b.waiting > 0;
        b.send_pending = wait;
        // The field has emptied itself.
        if wait || (over > 0 && caption) {
            let (text, tags) = (e.text.clone(), e.tags.clone());
            b.field
                .update(cx, |f, cx| f.set_text_with_tags(text, tags, cx));
            if !wait {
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
            let entities = crate::text_input::out_entities_with(&e.text, &e.tags, &e.languages);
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
        let (files, pictures) = (b.files.clone(), b.pictures.clone());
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
        let reply = self.reply_line_for_echo(peer);
        let options = OutOptions {
            reply_to: self.take_reply_for_send(peer),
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
                    let view = local_view(id, &files[i], way.images_as_photos, way.large_photos);
                    self.upload_started(&view, pictures[i].clone());
                    self.send_files.echoes.insert(item.id, (random_id, None));
                    let key = crate::bridge::send_files::upload_key(&view);
                    item.grouped_id = album;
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

    pub(super) fn send_files_answer(&mut self, answer: Answer, cx: &mut Context<Self>) {
        match answer {
            Answer::Size { key, size } => self.upload_size_came(&key, size),
            Answer::Sent(ids) => {
                for (random, message) in ids {
                    let Some(id) = self.send_files.echo_of(random) else {
                        continue;
                    };
                    if message.is_some() {
                        self.send_files.echoes.insert(id, (random, message));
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
                let gone = self.drop_files(&ids);
                let reply = gone.into_iter().find_map(|m| m.reply);
                if let Some(caption) = caption {
                    self.text_back(peer, caption as FailedText, reply, cx);
                }
            }
        }
        cx.notify();
    }

    fn drop_files(&mut self, ids: &[i32]) -> Vec<crate::bridge::MessageItem> {
        let peer = (self.pending_sends.iter())
            .find(|(_, item, _)| ids.contains(&item.id))
            .map(|(p, ..)| *p);
        for id in ids {
            self.send_files.forget(*id);
        }
        peer.map(|peer| self.drop_echoes(peer, ids))
            .unwrap_or_default()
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
        if let Some(refusal) = restrict::refusal(&b.files, false, &bans, photos) {
            self.show_toast(&refusal_text(refusal), None);
        } else if let Some(b) = &mut self.send_files.open {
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
        if let SendFilesLayer::TooLarge { .. } = layer {
            return self.render_too_large(window, cx);
        }
        // (Taken out while the box is drawn: nothing below reads it.)
        let Some(mut b) = self.send_files.open.take() else {
            return div().into_any_element();
        };
        let element = self.render_send_files(&mut b, window, cx);
        self.send_files.open = Some(b);
        element
    }

    fn render_send_files(
        &mut self,
        b: &mut SendBox,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let slowmode = self.send_bans(b.peer).slowmode;
        let caption = list::can_add_caption(&b.files, b.way.images_as_photos);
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
            - lg(TITLE_HEIGHT + footer + BUTTONS);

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
            .h(px(TITLE_HEIGHT))
            .pl(px(LEFT))
            .pt(px(TITLE_POSITION.1))
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(p.box_title_fg))
            .child(title(&b.files));
        let more = list::has_large_option(&b.files, b.way.images_as_photos).then(|| {
            let large = b.way.large_photos;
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
                    let act = MenuAction::SendFiles(SendFilesAct::Large);
                    let entry = Entry::checked("High Quality", Icon::MenuQualityHd, act, large);
                    let menu = PopupMenu::new(vec![entry], true, window.mouse_position());
                    this.open_popup(menu.top_right_origin());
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

        let send = self.box_button(
            "send-files-send",
            "Send",
            false,
            window,
            cx,
            |this, _, cx| this.submit_files(cx),
        );
        let cancel = self.box_button(
            "send-files-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| this.layers.hide_layer(),
        );
        let add = self
            .box_button("send-files-add", "Add", false, window, cx, |this, _, cx| {
                this.pick_files(Pick::Add, cx)
            })
            .ml(px(10.));
        let space = div().id("send-files-space").flex_1();
        self.box_frame(WIDTH, body, vec![send, cancel, space, add])
            .track_focus(&b.focus)
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, _, cx| {
                let keys = &e.keystroke;
                if keys.modifiers.secondary() && keys.key == "o" {
                    this.pick_files(Pick::Add, cx);
                    cx.stop_propagation();
                } else if keys.key == "enter" {
                    // (The field takes Enter itself.)
                    this.submit_files(cx);
                    cx.stop_propagation();
                }
                cx.notify();
            }))
            .into_any_element()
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
        let photos = list::has_photos_option(&b.files, slowmode);
        let changed = (group && way.group_files != saved.group_files)
            || (photos && way.images_as_photos != saved.images_as_photos);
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
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let media = |i: usize| match b.files[i].kind {
            FileType::Photo => b.way.images_as_photos,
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
                    self.render_single(i, &b.files[i], picture, whole, window, cx)
                }
                None => {
                    self.render_attached_file(i, &b.files[i], b.pictures[i].as_ref(), window, cx)
                }
            });
        }
        column
    }

    /// `AlbumPreview`.
    fn render_files_album(
        &self,
        b: &SendBox,
        block: std::ops::Range<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sizes: Vec<(f32, f32)> = (b.files[block.clone()].iter())
            .map(|f| (f.shown.0.max(1) as f32, f.shown.1.max(1) as f32))
            .collect();
        let (cells, height) = sizes_layout(&sizes, lg(PREVIEW));
        let mut root = div().relative().flex_none().w(px(PREVIEW)).h(gpx(height));
        for (i, (x, y, w, h, sides)) in block.zip(cells) {
            let Some(picture) = &b.pictures[i] else {
                continue;
            };
            root = root.child(
                div()
                    .absolute()
                    .left(gpx(x))
                    .top(gpx(y))
                    .w(gpx(w))
                    .h(gpx(h))
                    .child(cover(picture, sides.corners(px(RADIUS_LARGE))))
                    .children(self.render_controls(i, (w, h), window, cx)),
            );
        }
        root.into_any_element()
    }

    /// One picture: `SingleMediaPreview`, or one of a column of them (`whole`,
    /// `AlbumThumbnail::paintPhoto`).
    fn render_single(
        &self,
        i: usize,
        file: &PreparedFile,
        picture: &Shown,
        whole: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let full = lg(PREVIEW);
        let (iw, ih) = (file.original.0.max(1) as f32, file.original.1.max(1) as f32);
        let w = (iw / window.scale_factor())
            .min(full)
            .max(lg(MEDIA_MIN_WIDTH));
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
                    .child(cover(picture, corners)),
            )
            .children(self.render_controls(i, (full, frame), window, cx))
            .into_any_element()
    }

    /// `AttachControls` over a picture: its menu and the cross (roundedBg is radialBg).
    fn render_controls(
        &self,
        i: usize,
        (w, h): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let p = self.palette();
        let vertical = lg(CONTROLS.0) > w;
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
                .when(vertical, |d| d.flex_col())
                .child(
                    half("send-media-more", Icon::SendMediaMore).on_click(cx.listener(
                        move |this, e: &gpui::ClickEvent, _, cx| {
                            this.open_file_menu(i, e.position());
                            cx.notify();
                        },
                    )),
                )
                .child(
                    half("send-media-cross", Icon::SendMediaCross).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.remove_file(i);
                            cx.notify();
                        },
                    )),
                ),
        )
    }

    fn open_file_menu(&mut self, i: usize, at: gpui::Point<Pixels>) {
        let act = MenuAction::SendFiles(SendFilesAct::Replace(i));
        let entry = Entry::action("Replace attachment", Icon::MenuReplace, act);
        self.open_popup(PopupMenu::new(vec![entry], true, at).top_right_origin());
    }

    /// `SingleFilePreview`, `AlbumThumbnail::paintFile`.
    fn render_attached_file(
        &self,
        i: usize,
        file: &PreparedFile,
        picture: Option<&Shown>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let [thumb, skip, name_top, status_top] = match picture {
            Some(_) => THUMB_LAYOUT,
            None => FILE_LAYOUT,
        };
        let status = if file.path.is_none() && file.original.0 > 0 {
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
            FILE_BUTTON_RIGHT + FILE_BUTTON + FILE_BUTTON_SKIP,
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
                    .child(one_line(file.name.clone()).middle()),
            )
            .child(
                line(status_top)
                    .text_color(c(p.media_in_fg))
                    .child(one_line(status)),
            )
            .child(more)
            .child(cross)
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
        ui.echoes.insert(-3, (77, None));
        assert_eq!((ui.echo(-3), ui.echo(-4)), (Some(None), None));
        assert_eq!(ui.echo_of(77), Some(-3));
        ui.forget(-3);
        assert_eq!(ui.echo(-3), None);
    }
}
