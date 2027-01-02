//! Files being sent, between the window and the server (`Storage::Uploader`,
//! `ApiWrap::sendFiles`): a queue uploads one message or album after another beside the
//! data loop, which sends each once all of it is uploaded, so they keep their order.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};

use tdr_attach::{FileType, Media, PreparedFile, photo};
use tdr_data::media::{DocKind, DocRef, FileLoc, MediaView, PhotoRef, SizeRef};
use tdr_data::message_actions::MediaChange;
use tdr_data::send_files::{self, OutFile, OutItem, OutMedia, OutOptions, Turn};
use tdr_data::tdr_tl::enums::InputPeer;

use super::files::PicJob;
use super::*;

/// A sent file up to this size goes to the file cache (`kMaxFileInMemory`).
const CACHED_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Debug, Clone)]
pub enum Request {
    Send(Box<Sending>),
    /// Its files are uploaded (sent by the upload task to the loop).
    Uploaded(Box<Uploaded>),
}

#[derive(Debug, Clone)]
pub enum Answer {
    /// The local copy with this file key: how much is uploaded in all (a photo's size is
    /// known once it is encoded).
    Size { key: String, size: usize },
    /// Sent: the messages by their `random_id` (`None`: the server didn't tell). Comes
    /// before the history with them.
    Sent(Vec<(i64, Option<i32>)>),
    /// Not sent: the local copies stay with what they have; without them the caption
    /// goes back to the field.
    Failed {
        peer: PeerKey,
        random_ids: Vec<i64>,
        caption: Option<FailedText>,
    },
    /// A message has its new media (the history with it comes next), or why it hasn't.
    Edited {
        peer: PeerKey,
        id: i32,
        error: Option<String>,
    },
    /// Whether anything is uploaded or waits for it (`uploadsInProgress`).
    Active(bool),
}

/// One message with a file, or an album.
#[derive(Debug, Clone)]
pub struct Sending {
    pub peer: PeerKey,
    pub parts: Vec<Part>,
    /// Pictures go as photos, 2560 px large when `large`.
    pub compress: bool,
    pub large: bool,
    pub options: OutOptions,
    /// Its only file goes into this message (`replaceMediaOf`).
    pub edit: Option<EditOf>,
}

/// A message whose media is replaced.
#[derive(Debug, Clone, Copy)]
pub struct EditOf {
    pub id: i32,
    /// It is in an album.
    pub grouped: bool,
}

impl Sending {
    fn grouped(&self) -> bool {
        self.parts.len() > 1 || self.edit.is_some_and(|e| e.grouped)
    }
}

#[derive(Debug, Clone)]
pub struct Part {
    pub file: PreparedFile,
    pub caption: String,
    pub entities: Vec<tdr_data::OutEntity>,
    pub random_id: i64,
    /// The local copy's file key: its progress comes as `Update::MediaProgress`, and
    /// `Command::CancelUpload` stops it.
    pub key: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Uploaded {
    sending: Sending,
    /// The media of the parts that were not cancelled.
    result: Result<Vec<(usize, OutMedia)>, String>,
}

/// Tells an upload to stop.
#[derive(Debug, Default)]
struct Stop {
    stopped: AtomicBool,
    wake: tokio::sync::Notify,
}

impl Stop {
    fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.wake.notify_one();
    }

    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }
}

/// The stops of a message's parts, by their keys.
type Stops = Vec<(Option<String>, Arc<Stop>)>;

/// What is uploaded now and what waits for it.
#[derive(Default)]
pub struct State {
    queue: VecDeque<(Sending, Stops)>,
    running: Option<Stops>,
}

impl State {
    fn add(&mut self, sending: Sending) {
        let stops = (sending.parts.iter())
            .map(|p| (p.key.clone(), Arc::default()))
            .collect();
        self.queue.push_back((sending, stops));
    }

    /// `Uploader::cancel`: whether the key was ours.
    pub fn cancel(&mut self, key: &str) -> bool {
        let all = self.queue.iter().map(|(_, stops)| stops);
        let mut all = all.chain(&self.running).flatten();
        let Some((_, stop)) = all.find(|(k, _)| k.as_deref() == Some(key)) else {
            return false;
        };
        stop.stop();
        self.queue
            .retain(|(_, stops)| !stops.iter().all(|(_, s)| s.stopped()));
        true
    }

    fn tell(&self, tx: &mpsc::UnboundedSender<Update>) {
        let active = self.running.is_some() || !self.queue.is_empty();
        let _ = tx.send(Update::SendFiles(Answer::Active(active)));
    }

    /// The next one to upload, if nothing is uploaded now.
    fn next(&mut self) -> Option<(Sending, Stops)> {
        if self.running.is_some() {
            return None;
        }
        let (sending, stops) = self.queue.pop_front()?;
        self.running = Some(stops.clone());
        Some((sending, stops))
    }

    /// An upload is over: which of its parts were cancelled meanwhile.
    fn finished(&mut self) -> Vec<bool> {
        let stops = self.running.take().unwrap_or_default();
        stops.iter().map(|(_, s)| s.stopped()).collect()
    }
}

/// Encodes what is uploaded, off the async threads.
async fn encode(
    part: &Part,
    (compress, large): (bool, bool),
    grouped: bool,
) -> Result<OutFile, String> {
    let file = part.file.clone();
    tokio::task::spawn_blocking(move || tdr_attach::outgoing(&file, compress, large, grouped))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| refused(&e))
}

/// `showSendingFilesError` of a file that can't be read.
pub fn refused(error: &tdr_attach::PrepareError) -> String {
    use tdr_attach::PrepareError as E;
    match error {
        E::Directory(_) => "Sorry, no valid files found.".into(),
        E::Empty(name) => format!("File: {name} is empty and can't be sent."),
        E::TooLarge { name, .. } => format!("File: {name} is too large."),
    }
}

fn report(tx: &mpsc::UnboundedSender<Update>, key: &Option<String>, loaded: u64) {
    if let Some(key) = key {
        let _ = tx.send(Update::MediaProgress {
            key: key.clone(),
            loaded: loaded as usize,
        });
    }
}

fn tell_size(tx: &mpsc::UnboundedSender<Update>, key: &Option<String>, file: &OutFile) {
    if let Some(key) = key {
        let _ = tx.send(Update::SendFiles(Answer::Size {
            key: key.clone(),
            size: file.source.size() as usize,
        }));
    }
}

/// One file: encoded, uploaded and, in an album, known to the server.
async fn upload_part(
    client: &tdr_api::Client,
    album: Option<InputPeer>,
    part: &Part,
    (way, grouped): ((bool, bool), bool),
    tx: &mpsc::UnboundedSender<Update>,
    turn: Turn,
) -> Result<OutMedia, String> {
    let file = encode(part, way, grouped).await?;
    tell_size(tx, &part.key, &file);
    let progress = |loaded: u64| report(tx, &part.key, loaded);
    let media = send_files::upload_out(client, &file, grouped, &progress, Some(turn))
        .await
        .map_err(|e| format!("Not sent: {e}"))?;
    match album {
        Some(peer) => send_files::upload_album_media(client, peer, media)
            .await
            .map_err(|e| format!("Not sent: {e}")),
        None => Ok(media),
    }
}

/// Uploads the files of a message: an album's next one starts when all of the one before
/// is on its way.
async fn upload_all(
    client: &tdr_api::Client,
    album: Option<InputPeer>,
    (sending, stops): (&Sending, &Stops),
    tx: &mpsc::UnboundedSender<Update>,
) -> Result<Vec<(usize, OutMedia)>, String> {
    let way = ((sending.compress, sending.large), sending.grouped());
    let turns = Arc::new(tokio::sync::Mutex::new(()));
    let mut running = tokio::task::JoinSet::new();
    let mut all = Vec::new();
    let mut take = |done: Result<Result<Option<_>, String>, tokio::task::JoinError>| {
        all.extend(done.map_err(|e| e.to_string())??);
        Ok::<_, String>(())
    };
    for (i, (part, (_, stop))) in sending.parts.iter().zip(stops).enumerate() {
        let turn = turns.clone().lock_owned().await;
        while let Some(done) = running.try_join_next() {
            take(done)?;
        }
        if stop.stopped() {
            continue;
        }
        let (client, album, tx) = (client.clone(), album.clone(), tx.clone());
        let (part, stop) = (part.clone(), stop.clone());
        running.spawn(async move {
            tokio::select! {
                biased;
                () = stop.wake.notified() => Ok(None),
                media = upload_part(&client, album, &part, way, &tx, turn) => {
                    media.map(|media| Some((i, media)))
                }
            }
        });
    }
    while let Some(done) = running.join_next().await {
        take(done)?;
    }
    all.sort_by_key(|(i, _)| *i);
    Ok(all)
}

/// Uploads the next message of the queue.
fn start(
    sync: &tdr_data::Sync,
    state: &mut State,
    back: &mpsc::UnboundedSender<Command>,
    tx: &mpsc::UnboundedSender<Update>,
) {
    let Some((sending, stops)) = state.next() else {
        return;
    };
    let (client, back, tx) = (sync.client().clone(), back.clone(), tx.clone());
    let input = sync.input_peer(sending.peer);
    tokio::spawn(async move {
        let album = input.filter(|_| sending.parts.len() > 1);
        let result = upload_all(&client, album, (&sending, &stops), &tx).await;
        let done = Uploaded { sending, result };
        let _ = back.send(Command::SendFiles(Request::Uploaded(Box::new(done))));
    });
}

/// The parts left to send, or why not.
fn left(uploaded: Uploaded, cancelled: &[bool]) -> (Sending, Result<Vec<OutItem>, String>) {
    let Uploaded { sending, result } = uploaded;
    let gone = |i: usize| cancelled.get(i).copied().unwrap_or(false);
    let items = result.map(|media| {
        media
            .into_iter()
            .filter(|(i, _)| !gone(*i))
            .filter_map(|(i, media)| {
                let part = sending.parts.get(i)?;
                Some(OutItem {
                    media,
                    caption: part.caption.clone(),
                    entities: part.entities.clone(),
                    random_id: part.random_id,
                })
            })
            .collect()
    });
    (sending, items)
}

fn fail(sending: &Sending, error: String, tx: &mpsc::UnboundedSender<Update>) {
    if let Some(edit) = sending.edit {
        tell_edited(sending.peer, edit.id, Some(error), tx);
        return;
    }
    let caption = (sending.parts.iter())
        .find(|p| !p.caption.is_empty())
        .map(|p| FailedText {
            text: p.caption.clone(),
            entities: p.entities.clone(),
            typed: true,
        });
    let _ = tx.send(Update::Toast(error));
    let _ = tx.send(Update::SendFiles(Answer::Failed {
        peer: sending.peer,
        random_ids: sending.parts.iter().map(|p| p.random_id).collect(),
        caption,
    }));
}

fn tell_edited(peer: PeerKey, id: i32, error: Option<String>, tx: &mpsc::UnboundedSender<Update>) {
    let _ = tx.send(Update::SendFiles(Answer::Edited { peer, id, error }));
}

/// `EditMessageWithUploadedMedia`.
async fn put_into(
    edit: EditOf,
    sending: &Sending,
    item: OutItem,
    sync: &mut tdr_data::Sync,
    (tx, pics): (
        &mpsc::UnboundedSender<Update>,
        &std::sync::mpsc::Sender<PicJob>,
    ),
) -> Option<(PeerKey, tdr_data::Applied)> {
    let (peer, id) = (sending.peer, edit.id);
    let change = MediaChange {
        media: Some(item.media),
        invert: Some(sending.options.invert_media),
        ..Default::default()
    };
    let edited = sync.edit_message(peer, id, &item.caption, &item.entities, change);
    match edited.await {
        Ok(applied) => {
            tell_edited(peer, id, None, tx);
            let row = sync.store().message(peer, id).ok().flatten();
            if let Some(MediaView::Document { doc, .. }) =
                row.and_then(|row| tdr_data::media::of_message(&row.raw))
                && let Some(part) = sending.parts.first()
            {
                keep(&part.file, doc.file(), pics);
            }
            Some((peer, applied))
        }
        Err(e) => {
            error!("edit media: {e}");
            tell_edited(peer, id, Some(e.to_string()), tx);
            None
        }
    }
}

/// The chat and what came when something was sent.
pub(super) async fn handle(
    request: Request,
    sync: &mut tdr_data::Sync,
    state: &mut State,
    back: &mpsc::UnboundedSender<Command>,
    out: (
        &mpsc::UnboundedSender<Update>,
        &std::sync::mpsc::Sender<PicJob>,
    ),
) -> Option<(PeerKey, tdr_data::Applied)> {
    let came = handle_request(request, sync, state, back, out).await;
    state.tell(out.0);
    came
}

async fn handle_request(
    request: Request,
    sync: &mut tdr_data::Sync,
    state: &mut State,
    back: &mpsc::UnboundedSender<Command>,
    (tx, pics): (
        &mpsc::UnboundedSender<Update>,
        &std::sync::mpsc::Sender<PicJob>,
    ),
) -> Option<(PeerKey, tdr_data::Applied)> {
    let uploaded = match request {
        Request::Send(sending) => {
            state.add(*sending);
            start(sync, state, back, tx);
            return None;
        }
        Request::Uploaded(uploaded) => *uploaded,
    };
    let cancelled = state.finished();
    start(sync, state, back, tx);
    let (sending, items) = left(uploaded, &cancelled);
    let peer = sending.peer;
    let mut items = match items {
        Ok(items) if items.is_empty() => return None,
        Ok(items) => items,
        Err(e) => {
            error!("upload: {e}");
            fail(&sending, e, tx);
            return None;
        }
    };
    if let Some(edit) = sending.edit {
        let item = items.pop()?;
        return put_into(edit, &sending, item, sync, (tx, pics)).await;
    }
    let random_ids: Vec<i64> = items.iter().map(|i| i.random_id).collect();
    match sync.send_files(peer, items, sending.options.clone()).await {
        Ok(sent) => {
            let id_of = |random: i64| (sent.ids.iter()).find(|(r, _)| *r == random).map(|s| s.1);
            let ids = random_ids.iter().map(|r| (*r, id_of(*r))).collect();
            let _ = tx.send(Update::SendFiles(Answer::Sent(ids)));
            for part in &sending.parts {
                let row = id_of(part.random_id)
                    .and_then(|id| sent.applied.new_messages.iter().find(|m| m.id == id));
                if let Some(MediaView::Document { doc, .. }) =
                    row.and_then(|row| tdr_data::media::of_message(&row.raw))
                {
                    keep(&part.file, doc.file(), pics);
                }
            }
            Some((peer, sent.applied))
        }
        Err(e) => {
            error!("send files: {e}");
            fail(&sending, format!("Not sent: {e}"), tx);
            None
        }
    }
}

/// The file we have is the sent document's (`DocumentData::setLocation`,
/// `setDataAndCache`): it isn't downloaded to be opened.
fn keep(file: &PreparedFile, loc: FileLoc, pics: &std::sync::mpsc::Sender<PicJob>) {
    let (path, content, pics) = (file.path.clone(), file.content.clone(), pics.clone());
    let size = file.size;
    tokio::task::spawn_blocking(move || {
        let bytes = match (content, &path) {
            _ if size > CACHED_BYTES => Vec::new(),
            (Some(content), _) => content.to_vec(),
            (None, Some(path)) => std::fs::read(path).unwrap_or_default(),
            (None, None) => Vec::new(),
        };
        let key = loc.key();
        if !bytes.is_empty() {
            let _ = pics.send(PicJob::MediaDownloaded {
                loc,
                origin: None,
                bytes,
            });
        }
        if let Some(path) = path {
            let _ = pics.send(PicJob::SentFile { key, path, size });
        }
    });
}

/// How a file looks in the chat before the server has it: the local copy (and the demo's
/// sent message). Its files have DC 0, its picture stands under [`picture_key`]. `grouped`:
/// it is a part of an album.
pub fn local_view(
    id: i64,
    file: &PreparedFile,
    (compress, large): (bool, bool),
    grouped: bool,
) -> MediaView {
    if compress && file.kind == FileType::Photo {
        let (w, h) = photo::shown_size(file.original, photo::side_limit(large));
        return MediaView::Photo {
            photo: PhotoRef {
                id,
                access_hash: 0,
                file_reference: Vec::new(),
                dc_id: 0,
                sizes: vec![SizeRef {
                    kind: "y".into(),
                    w: w as i32,
                    h: h as i32,
                    size: 0,
                }],
                // (Its blurred picture is made by the window.)
                stripped: file.spoiler.then(Vec::new),
                web: None,
            },
            spoiler: file.spoiler,
        };
    }
    let (mut kind, mut duration) = (DocKind::File, 0.);
    let (mut title, mut performer) = Default::default();
    match &file.media {
        Media::Image { animated: true } => kind = DocKind::Gif,
        Media::Song {
            duration_ms,
            title: name,
            performer: by,
        } => {
            (kind, duration) = (DocKind::Audio, (duration_ms / 1000) as f64);
            (title, performer) = (name.clone(), by.clone());
        }
        Media::Video { duration_ms, .. } if compress => {
            let gif = file.goes_as_gif(grouped);
            kind = if gif { DocKind::Gif } else { DocKind::Video };
            duration = *duration_ms as f64 / 1000.;
        }
        _ => {}
    }
    let picture = file.original.0 > 0;
    let (w, h) = photo::shown_size(file.original, 320);
    MediaView::Document {
        doc: DocRef {
            id,
            access_hash: 0,
            file_reference: Vec::new(),
            dc_id: 0,
            size: file.size as i64,
            mime: file.mime.clone(),
            name: file.name.clone(),
            kind,
            w: file.original.0 as i32,
            h: file.original.1 as i32,
            duration,
            waveform: Vec::new(),
            performer,
            title,
            sticker: None,
            alt: String::new(),
            thumbs: if picture {
                vec![SizeRef {
                    kind: "m".into(),
                    w: w as i32,
                    h: h as i32,
                    size: 0,
                }]
            } else {
                Vec::new()
            },
            // (As of a photo.)
            stripped: file.spoiler.then(Vec::new),
            small_video: None,
            once: false,
            raw: None,
            qualities: Vec::new(),
        },
        spoiler: file.spoiler,
    }
}

/// The key of the file a message shows its upload by.
pub fn upload_key(view: &MediaView) -> Option<String> {
    match view {
        MediaView::Photo { photo, .. } => Some(photo.file(photo.large()?).key()),
        MediaView::Document { doc, .. } => Some(doc.file().key()),
        _ => None,
    }
}

/// The key of the picture a message shows: the photo or the file's thumbnail.
pub fn picture_key(view: &MediaView) -> Option<String> {
    match view {
        MediaView::Photo { photo, .. } => Some(photo.file(photo.large()?).key()),
        MediaView::Document { doc, .. } => Some(doc.thumb_file(doc.thumb()?).key()),
        _ => None,
    }
}

/// A decoded picture as GPUI draws it.
pub fn picture(image: image::RgbaImage) -> (Arc<RenderImage>, (u32, u32)) {
    super::files::bgra_image(image)
}

/// What was sent in the demo, by its ids: it is played for real.
static DEMO_FILES: std::sync::LazyLock<std::sync::Mutex<HashMap<i64, PathBuf>>> =
    std::sync::LazyLock::new(Default::default);

pub(super) fn demo_file(loc: &FileLoc) -> Option<Arc<crate::stream::StreamFile>> {
    let FileLoc::Demo { id, .. } = loc else {
        return None;
    };
    let path = DEMO_FILES.lock().unwrap().get(id).cloned()?;
    Some(crate::stream::StreamFile::complete(
        std::fs::read(path).ok()?,
    ))
}

/// The media of a demo's message, which plays for real.
fn demo_view(message: i32, sending: &Sending, file: &PreparedFile) -> MediaView {
    // (The demo's even files are downloaded.)
    let id = 900_000 + 2 * i64::from(message);
    let way = (sending.compress, sending.large);
    if let Some(path) = &file.path {
        DEMO_FILES.lock().unwrap().insert(id, path.clone());
    }
    local_view(id, file, way, sending.grouped())
}

/// What edits changed in the demo's messages.
#[derive(Default)]
struct DemoChange {
    view: Option<Arc<MediaView>>,
    spoiler: Option<bool>,
    invert: Option<bool>,
}

static DEMO_CHANGES: std::sync::LazyLock<std::sync::Mutex<HashMap<(PeerKey, i32), DemoChange>>> =
    std::sync::LazyLock::new(Default::default);

pub(super) fn demo_change(peer: PeerKey, id: i32, change: &MediaChange) {
    let mut all = DEMO_CHANGES.lock().unwrap();
    let now = all.entry((peer, id)).or_default();
    now.spoiler = change.spoiler.or(now.spoiler);
    now.invert = change.invert.or(now.invert);
}

pub(super) fn demo_changed(peer: PeerKey, m: &mut MessageItem) {
    let all = DEMO_CHANGES.lock().unwrap();
    let Some(change) = all.get(&(peer, m.id)) else {
        return;
    };
    if let Some(view) = &change.view {
        m.media_view = Some(view.clone());
        m.media = None;
    }
    if let (Some(on), Some(view)) = (change.spoiler, &mut m.media_view)
        && let MediaView::Photo { spoiler, .. } | MediaView::Document { spoiler, .. } =
            Arc::make_mut(view)
    {
        *spoiler = on;
    }
    m.invert_media = change.invert.unwrap_or(m.invert_media);
}

/// The demo: files are encoded, their upload is made up (two seconds each), and the
/// messages come to the open chat (a file called "fail..." isn't sent). Whether the
/// history changed.
pub(super) fn demo(
    request: Request,
    state: &mut State,
    out: (&mut Vec<MessageItem>, &mut i32),
    back: &mpsc::WeakUnboundedSender<Command>,
    tx: &mpsc::UnboundedSender<Update>,
) -> bool {
    let changed = demo_request(request, state, out, back, tx);
    state.tell(tx);
    changed
}

fn demo_request(
    request: Request,
    state: &mut State,
    (history, next_id): (&mut Vec<MessageItem>, &mut i32),
    back: &mpsc::WeakUnboundedSender<Command>,
    tx: &mpsc::UnboundedSender<Update>,
) -> bool {
    let uploaded = match request {
        Request::Send(sending) => {
            state.add(*sending);
            demo_start(state, back, tx);
            return false;
        }
        Request::Uploaded(uploaded) => *uploaded,
    };
    let cancelled = state.finished();
    demo_start(state, back, tx);
    let (sending, items) = left(uploaded, &cancelled);
    let items = match items {
        Ok(items) => items,
        Err(e) => {
            fail(&sending, e, tx);
            return false;
        }
    };
    if let (Some(edit), Some(item)) = (sending.edit, items.first()) {
        *next_id += 1;
        let view = demo_view(*next_id, &sending, &sending.parts[0].file);
        let now = DemoChange {
            view: Some(Arc::new(view)),
            ..Default::default()
        };
        let of = (sending.peer, edit.id);
        DEMO_CHANGES.lock().unwrap().insert(of, now);
        tell_edited(sending.peer, edit.id, None, tx);
        // (Its text comes with the new history.)
        if let Some(back) = back.upgrade() {
            let _ = back.send(Command::Edit {
                peer: sending.peer,
                id: edit.id,
                text: item.caption.clone(),
                entities: item.entities.clone(),
                change: MediaChange {
                    invert: Some(sending.options.invert_media),
                    ..Default::default()
                },
            });
        }
        return false;
    }
    let album = (items.len() > 1).then(|| items[0].random_id);
    let mut ids = Vec::new();
    for item in &items {
        let Some(part) = (sending.parts.iter()).find(|p| p.random_id == item.random_id) else {
            continue;
        };
        *next_id += 1;
        let author = super::demo::demo_author(true);
        let mut message = local_echo(*next_id, &item.caption, &item.entities, author, None);
        let view = demo_view(*next_id, &sending, &part.file);
        message.media_view = Some(Arc::new(view));
        message.sending = false;
        message.grouped_id = album;
        message.invert_media = sending.options.invert_media;
        history.push(message);
        ids.push((item.random_id, Some(*next_id)));
    }
    let _ = tx.send(Update::SendFiles(Answer::Sent(ids)));
    !items.is_empty()
}

fn demo_start(
    state: &mut State,
    back: &mpsc::WeakUnboundedSender<Command>,
    tx: &mpsc::UnboundedSender<Update>,
) {
    let Some((sending, stops)) = state.next() else {
        return;
    };
    let (back, tx) = (back.clone(), tx.clone());
    std::thread::spawn(move || {
        let mut media = Vec::new();
        let mut failed = None;
        for (i, (part, (_, stop))) in sending.parts.iter().zip(&stops).enumerate() {
            let grouped = sending.grouped();
            let way = (sending.compress, sending.large);
            let file = match tdr_attach::outgoing(&part.file, way.0, way.1, grouped) {
                Ok(file) => file,
                Err(e) => {
                    failed = Some(refused(&e));
                    break;
                }
            };
            tell_size(&tx, &part.key, &file);
            for step in 1..=10 {
                if stop.stopped() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
                report(&tx, &part.key, file.source.size() * step / 10);
            }
            if part.file.name.starts_with("fail") {
                failed = Some("Not sent: the demo's failure".into());
                break;
            }
            if !stop.stopped() {
                media.push((i, OutMedia::demo(&file)));
            }
        }
        if let Some(back) = back.upgrade() {
            let result = failed.map_or(Ok(media), Err);
            let done = Uploaded { sending, result };
            let _ = back.send(Command::SendFiles(Request::Uploaded(Box::new(done))));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(key: &str) -> Part {
        let file = tdr_attach::prepare_content(Arc::from(&b"text"[..]), 100, false);
        Part {
            file,
            caption: key.into(),
            entities: Vec::new(),
            random_id: key.len() as i64,
            key: Some(key.into()),
        }
    }

    fn sending(keys: &[&str]) -> Sending {
        Sending {
            peer: PeerKey::user(1),
            parts: keys.iter().map(|k| part(k)).collect(),
            compress: true,
            large: false,
            options: OutOptions::default(),
            edit: None,
        }
    }

    fn media(part: &Part) -> OutMedia {
        OutMedia::demo(&tdr_attach::outgoing(&part.file, true, false, false).unwrap())
    }

    #[test]
    fn one_message_is_uploaded_at_a_time() {
        let mut state = State::default();
        state.add(sending(&["a"]));
        state.add(sending(&["b"]));
        assert_eq!(state.next().unwrap().0.parts[0].caption, "a");
        assert!(state.next().is_none());
        assert_eq!(state.finished(), [false]);
        assert_eq!(state.next().unwrap().0.parts[0].caption, "b");
    }

    #[test]
    fn a_cancelled_message_leaves_the_queue() {
        let mut state = State::default();
        state.add(sending(&["a"]));
        state.add(sending(&["b"]));
        assert!(state.cancel("a"));
        assert!(!state.cancel("a") && !state.cancel("c"));
        assert_eq!(state.next().unwrap().0.parts[0].caption, "b");
    }

    #[test]
    fn an_album_goes_without_its_cancelled_part() {
        let mut state = State::default();
        state.add(sending(&["a", "bb", "ccc"]));
        let (sending, _) = state.next().unwrap();
        let result = Ok(sending.parts.iter().map(media).enumerate().collect());
        // Cancelled after it was uploaded.
        assert!(state.cancel("bb"));
        let (_, items) = left(Uploaded { sending, result }, &state.finished());
        let captions: Vec<String> = items.unwrap().into_iter().map(|i| i.caption).collect();
        assert_eq!(captions, ["a", "ccc"]);
    }

    #[test]
    fn a_text_file_looks_like_a_file() {
        let view = local_view(5, &part("a").file, (true, false), false);
        assert!(matches!(&view, MediaView::Document { doc, .. } if doc.size == 4));
        assert_eq!(upload_key(&view).unwrap(), "demo:5:0x0");
        assert_eq!(picture_key(&view), None);
    }
}
