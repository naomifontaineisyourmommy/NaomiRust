//! Sending files: uploading them from the disk or memory, `messages.sendMedia` and
//! `messages.sendMultiMedia` (`Storage::Uploader`, `ApiWrap::sendFiles`,
//! `ApiWrap::sendAlbumIfReady`). What the files are is decided by `tdr-attach`.

use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::*;

/// `kFileSizeLimit`, `kFileSizePremiumLimit`.
pub const FILE_SIZE_LIMIT: u64 = 2_000 * 1024 * 1024;
pub const FILE_SIZE_PREMIUM_LIMIT: u64 = 4_000 * 1024 * 1024;

/// The largest file an account may send.
pub fn file_size_limit(premium: bool) -> u64 {
    if premium {
        FILE_SIZE_PREMIUM_LIMIT
    } else {
        FILE_SIZE_LIMIT
    }
}

/// `caption_length_limit_*`: the longest caption.
pub fn caption_limit(premium: bool) -> usize {
    if premium { 4096 } else { 1024 }
}

/// What is uploaded.
#[derive(Debug, Clone)]
pub enum UploadSource {
    Bytes(Arc<[u8]>),
    /// Read part by part: it may be larger than the memory.
    File {
        path: PathBuf,
        size: u64,
    },
}

impl UploadSource {
    pub fn size(&self) -> u64 {
        match self {
            UploadSource::Bytes(bytes) => bytes.len() as u64,
            UploadSource::File { size, .. } => *size,
        }
    }
}

/// Files past this go with `upload.saveBigFilePart` (the API asks for it from 10 MB).
const BIG: u64 = 10 * 1024 * 1024;

/// `Uploader::Entry::setDocSize`: the size of a part, so that there are no more parts
/// than the server takes.
pub fn part_size(size: u64) -> usize {
    const MAX_PARTS: u64 = 4000;
    const MB: u64 = 1024 * 1024;
    let fits = |part: usize| size.div_ceil(part as u64) <= MAX_PARTS;
    const KB: usize = 1024;
    if size < MB {
        32 * KB
    } else if size <= 32 * MB {
        64 * KB
    } else {
        [128 * KB, 256 * KB]
            .into_iter()
            .find(|p| fits(*p))
            .unwrap_or(512 * KB)
    }
}

/// A file being read part by part.
enum Opened {
    Bytes(Arc<[u8]>),
    /// Kept open: it stays the same file whatever happens to its name.
    File(Arc<std::sync::Mutex<std::fs::File>>),
}

impl Opened {
    async fn open(source: &UploadSource) -> Result<Self> {
        Ok(match source {
            UploadSource::Bytes(bytes) => Opened::Bytes(bytes.clone()),
            UploadSource::File { path, .. } => {
                let path = path.clone();
                let file = blocking(move || std::fs::File::open(path)).await?;
                Opened::File(Arc::new(std::sync::Mutex::new(file)))
            }
        })
    }

    /// One part; the file must still be as long as it was.
    async fn part(&self, at: u64, len: usize) -> Result<Vec<u8>> {
        match self {
            Opened::Bytes(bytes) => {
                let at = at as usize;
                Ok(bytes[at..at + len].to_vec())
            }
            Opened::File(file) => {
                let file = file.clone();
                blocking(move || {
                    let mut file = file.lock().unwrap_or_else(|e| e.into_inner());
                    file.seek(SeekFrom::Start(at))?;
                    let mut part = vec![0; len];
                    file.read_exact(&mut part)?;
                    Ok(part)
                })
                .await
            }
        }
    }
}

async fn blocking<T: Send + 'static>(
    read: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|e| Error::Io(std::io::Error::other(format!("read task: {e}"))))?
        .map_err(Error::Io)
}

/// How much is on its way: more while the answers come quickly, less when they don't, so
/// that on a slow line messages don't wait behind a file (tdesktop adds and removes upload
/// sessions by the same times, `kFastRequestThreshold`, `kSlowRequestThreshold`).
struct Window {
    bytes: usize,
}

impl Window {
    const LEAST: usize = 64 * 1024;
    /// `kMaxUploadPerSession`.
    const START: usize = 1024 * 1024;
    const MOST: usize = 4 * 1024 * 1024;
    const FAST: Duration = Duration::from_secs(1);
    const SLOW: Duration = Duration::from_secs(3);

    fn new() -> Self {
        Window { bytes: Self::START }
    }

    /// How many parts may be on their way: one at least.
    fn parts(&self, part: usize) -> usize {
        (self.bytes / part).max(1)
    }

    fn answered(&mut self, part: usize, took: Duration) {
        if took < Self::FAST {
            self.bytes = (self.bytes + part / 4).min(Self::MOST);
        } else if took > Self::SLOW {
            self.bytes = (self.bytes / 2).max(Self::LEAST);
        }
    }
}

/// The right to hand out parts. Files of an album take it one after another, each gives it
/// to the next once its own parts are all on their way (`chooseEntryForNextRequest`).
pub type Turn = tokio::sync::OwnedMutexGuard<()>;

/// A part is sent again after the server's own errors and a lost connection: an hour of
/// uploading isn't thrown away for one of them.
const RETRIES: u32 = 6;

fn worth_retrying(error: &ApiError) -> bool {
    match error {
        ApiError::Rpc(e) => e.code >= 500 || e.code < 0,
        e => e.is_network(),
    }
}

async fn send_part(
    client: &Client,
    (file_id, file_part): (i64, i32),
    big: Option<i32>,
    bytes: Vec<u8>,
) -> Result<()> {
    use tdr_tl::Serializable;
    let bytes = bytes.into();
    let body = match big {
        Some(file_total_parts) => functions::upload::SaveBigFilePart {
            file_id,
            file_part,
            file_total_parts,
            bytes,
        }
        .to_bytes(),
        None => functions::upload::SaveFilePart {
            file_id,
            file_part,
            bytes,
        }
        .to_bytes(),
    };
    let mut attempt = 0;
    loop {
        match client.invoke_raw(&body).await {
            Ok(_) => return Ok(()),
            Err(e) if attempt < RETRIES && worth_retrying(&e) => {
                tracing::debug!("upload part {file_part}: {e}");
                tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
                attempt += 1;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Uploads a file (`upload.saveFilePart`, `upload.saveBigFilePart`), several parts at a
/// time; `progress(bytes sent)` after each. Dropping the future stops it.
pub async fn upload(
    client: &Client,
    source: &UploadSource,
    name: &str,
    progress: &(dyn Fn(u64) + Send + std::marker::Sync),
) -> Result<Uploaded> {
    upload_in_turn(client, source, name, progress, None).await
}

async fn upload_in_turn(
    client: &Client,
    source: &UploadSource,
    name: &str,
    progress: &(dyn Fn(u64) + Send + std::marker::Sync),
    mut turn: Option<Turn>,
) -> Result<Uploaded> {
    let file_id = i64::from_le_bytes(tdr_crypto_random());
    let size = source.size();
    let part = part_size(size);
    let total = size.div_ceil(part as u64).max(1) as i32;
    let big = (size > BIG).then_some(total);
    let opened = Opened::open(source).await?;
    let mut window = Window::new();
    let mut running = tokio::task::JoinSet::new();
    let mut next = 0i32;
    let mut sent = 0u64;
    loop {
        while running.len() < window.parts(part) && next < total {
            let at = next as u64 * part as u64;
            let len = (size - at).min(part as u64) as usize;
            let bytes = opened.part(at, len).await?;
            let client = client.clone();
            let file_part = next;
            next += 1;
            running.spawn(async move {
                let since = std::time::Instant::now();
                send_part(&client, (file_id, file_part), big, bytes).await?;
                Ok::<_, Error>((len, since.elapsed()))
            });
        }
        if next >= total {
            turn = None;
        }
        let Some(done) = running.join_next().await else {
            break;
        };
        let (len, took) =
            done.map_err(|e| Error::Io(std::io::Error::other(format!("upload task: {e}"))))??;
        window.answered(part, took);
        sent += len as u64;
        progress(sent);
    }
    drop(turn);
    Ok(Uploaded(if big.is_some() {
        types::InputFileBig {
            id: file_id,
            parts: total,
            name: name.to_string(),
        }
        .into()
    } else {
        types::InputFile {
            id: file_id,
            parts: total,
            name: name.to_string(),
            md5_checksum: String::new(),
        }
        .into()
    }))
}

/// What a document says about itself (`DocumentAttribute`).
#[derive(Debug, Clone, PartialEq)]
pub enum OutAttribute {
    ImageSize {
        w: u32,
        h: u32,
    },
    Animated,
    Sticker,
    Audio {
        duration: i32,
        title: String,
        performer: String,
    },
    Video {
        duration: f64,
        w: u32,
        h: u32,
        supports_streaming: bool,
        nosound: bool,
    },
}

impl OutAttribute {
    fn to_tl(&self) -> enums::DocumentAttribute {
        match self {
            OutAttribute::ImageSize { w, h } => types::DocumentAttributeImageSize {
                w: *w as i32,
                h: *h as i32,
            }
            .into(),
            OutAttribute::Animated => enums::DocumentAttribute::Animated,
            OutAttribute::Sticker => types::DocumentAttributeSticker {
                mask: false,
                alt: String::new(),
                stickerset: enums::InputStickerSet::Empty,
                mask_coords: None,
            }
            .into(),
            OutAttribute::Audio {
                duration,
                title,
                performer,
            } => types::DocumentAttributeAudio {
                voice: false,
                duration: *duration,
                title: Some(title.clone()),
                performer: Some(performer.clone()),
                waveform: None,
            }
            .into(),
            OutAttribute::Video {
                duration,
                w,
                h,
                supports_streaming,
                nosound,
            } => types::DocumentAttributeVideo {
                round_message: false,
                supports_streaming: *supports_streaming,
                nosound: *nosound,
                duration: *duration,
                w: *w as i32,
                h: *h as i32,
                preload_prefix_size: None,
                video_start_ts: None,
                video_codec: None,
                display_metadata: None,
            }
            .into(),
        }
    }
}

/// What a file is sent as.
#[derive(Debug, Clone, PartialEq)]
pub enum FileKind {
    Photo {
        w: u32,
        h: u32,
    },
    Document {
        mime: String,
        attributes: Vec<OutAttribute>,
        /// A video sent as a file (`force_file`).
        force_file: bool,
    },
}

/// A file ready to be uploaded (`FilePrepareResult`).
#[derive(Debug, Clone)]
pub struct OutFile {
    pub source: UploadSource,
    pub name: String,
    pub kind: FileKind,
    /// A JPEG the server can't make itself (`FileThumbnailUploadRequired`).
    pub thumb: Option<Arc<[u8]>>,
    pub spoiler: bool,
}

/// An `InputMedia` ready to be sent.
#[derive(Debug, Clone)]
pub struct OutMedia(enums::InputMedia);

impl OutMedia {
    /// Of a file that was never uploaded (the demo's sends).
    pub fn demo(file: &OutFile) -> Self {
        uploaded_media(file, Uploaded::demo(), None, false)
    }
}

/// `PrepareUploadedPhoto`, `PrepareUploadedDocument`; `grouped`: it is a part of an album.
pub fn uploaded_media(
    file: &OutFile,
    uploaded: Uploaded,
    thumb: Option<Uploaded>,
    grouped: bool,
) -> OutMedia {
    OutMedia(match &file.kind {
        FileKind::Photo { .. } => types::InputMediaUploadedPhoto {
            spoiler: file.spoiler,
            live_photo: false,
            file: uploaded.0,
            stickers: None,
            ttl_seconds: None,
            video: None,
        }
        .into(),
        FileKind::Document {
            mime,
            attributes,
            force_file,
        } => {
            let animated = attributes.contains(&OutAttribute::Animated);
            let silent = attributes
                .iter()
                .any(|a| matches!(a, OutAttribute::Video { nosound: true, .. }));
            let name = types::DocumentAttributeFilename {
                file_name: file.name.clone(),
            };
            types::InputMediaUploadedDocument {
                // Without it a silent video of an album becomes a GIF.
                nosound_video: !animated && (grouped || silent),
                force_file: *force_file,
                spoiler: file.spoiler,
                file: uploaded.0,
                thumb: thumb.map(|t| t.0),
                mime_type: mime.clone(),
                attributes: std::iter::once(name.into())
                    .chain(attributes.iter().map(OutAttribute::to_tl))
                    .collect(),
                stickers: None,
                video_cover: None,
                video_timestamp: None,
                ttl_seconds: None,
            }
            .into()
        }
    })
}

/// Uploads a file with its thumbnail; `turn` goes to the next one as soon as it can.
pub async fn upload_out(
    client: &Client,
    file: &OutFile,
    grouped: bool,
    progress: &(dyn Fn(u64) + Send + std::marker::Sync),
    turn: Option<Turn>,
) -> Result<OutMedia> {
    let thumb = match &file.thumb {
        Some(bytes) => {
            let source = UploadSource::Bytes(bytes.clone());
            Some(upload(client, &source, "thumb.jpg", &|_| {}).await?)
        }
        None => None,
    };
    let uploaded = upload_in_turn(client, &file.source, &file.name, progress, turn).await?;
    Ok(uploaded_media(file, uploaded, thumb, grouped))
}

/// `messages.uploadMedia` (`ApiWrap::uploadAlbumMedia`): an album is made only of media
/// the server already has.
pub async fn upload_album_media(
    client: &Client,
    peer: enums::InputPeer,
    media: OutMedia,
) -> Result<OutMedia> {
    let spoiler = match &media.0 {
        enums::InputMedia::UploadedPhoto(m) => m.spoiler,
        enums::InputMedia::UploadedDocument(m) => m.spoiler,
        _ => false,
    };
    let answer = client
        .invoke(&functions::messages::UploadMedia {
            business_connection_id: None,
            peer,
            media: media.0,
        })
        .await?;
    known_media(&answer, spoiler).ok_or(Error::Unsupported("an album's file the server lost"))
}

fn known_media(media: &enums::MessageMedia, spoiler: bool) -> Option<OutMedia> {
    Some(OutMedia(match media {
        enums::MessageMedia::Photo(m) => {
            let Some(enums::Photo::Photo(photo)) = &m.photo else {
                return None;
            };
            types::InputMediaPhoto {
                spoiler,
                live_photo: false,
                id: types::InputPhoto {
                    id: photo.id,
                    access_hash: photo.access_hash,
                    file_reference: photo.file_reference.clone(),
                }
                .into(),
                ttl_seconds: m.ttl_seconds,
                video: None,
            }
            .into()
        }
        enums::MessageMedia::Document(m) => {
            let Some(enums::Document::Document(document)) = &m.document else {
                return None;
            };
            types::InputMediaDocument {
                spoiler,
                id: types::InputDocument {
                    id: document.id,
                    access_hash: document.access_hash,
                    file_reference: document.file_reference.clone(),
                }
                .into(),
                video_cover: None,
                video_timestamp: m.video_timestamp,
                ttl_seconds: m.ttl_seconds,
                query: None,
            }
            .into()
        }
        _ => return None,
    }))
}

/// One file of a message or an album.
#[derive(Debug, Clone)]
pub struct OutItem {
    pub media: OutMedia,
    pub caption: String,
    pub entities: Vec<OutEntity>,
    /// Ties the sent message to its local copy.
    pub random_id: i64,
}

/// A new `random_id`.
pub fn random_id() -> i64 {
    i64::from_le_bytes(tdr_crypto_random())
}

/// `Api::SendOptions`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutOptions {
    pub reply_to: Option<OutReply>,
    pub silent: bool,
    /// The caption stands above (`invertCaption`).
    pub invert_media: bool,
    pub effect: Option<i64>,
    /// The field's text went with the files: the cloud draft goes away.
    pub clear_draft: bool,
}

/// What sending gave.
#[derive(Debug, Default)]
pub struct Sent {
    pub applied: Applied,
    /// The messages' ids by their `random_id`.
    pub ids: Vec<(i64, i32)>,
}

/// `updateMessageID` of an answer.
fn sent_ids(updates: &enums::Updates) -> Vec<(i64, i32)> {
    let list = match updates {
        enums::Updates::Updates(u) => &u.updates,
        enums::Updates::Combined(u) => &u.updates,
        _ => return Vec::new(),
    };
    list.iter()
        .filter_map(|u| match u {
            enums::Update::MessageID(u) => Some((u.random_id, u.id)),
            _ => None,
        })
        .collect()
}

fn entities(list: &[OutEntity]) -> Option<Vec<enums::MessageEntity>> {
    (!list.is_empty()).then(|| list.iter().map(out_entity).collect())
}

fn single(item: OutItem) -> enums::InputSingleMedia {
    types::InputSingleMedia {
        media: item.media.0,
        random_id: item.random_id,
        entities: entities(&item.entities),
        message: item.caption,
    }
    .into()
}

impl Sync {
    /// Sends uploaded files: one as a message, several as an album (their media made by
    /// [`upload_album_media`]).
    pub async fn send_files(
        &mut self,
        peer: PeerKey,
        mut items: Vec<OutItem>,
        options: OutOptions,
    ) -> Result<Sent> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Sent::default());
        };
        if items.is_empty() {
            return Ok(Sent::default());
        }
        let clear_draft = options.clear_draft;
        if clear_draft {
            self.drafts.message_sent(peer);
        }
        let reply_to = options.reply_to.map(input_reply);
        let send_as = self.send_as_input(peer)?;
        let mut only = None;
        let updates = if items.len() == 1 {
            let item = items.remove(0);
            only = Some(item.random_id);
            self.client
                .invoke(&functions::messages::SendMedia {
                    transcribed: false,
                    transcription_timestamps: None,
                    silent: options.silent,
                    background: false,
                    clear_draft,
                    noforwards: false,
                    update_stickersets_order: false,
                    invert_media: options.invert_media,
                    allow_paid_floodskip: false,
                    peer: input,
                    reply_to,
                    media: item.media.0,
                    entities: entities(&item.entities),
                    message: item.caption,
                    random_id: item.random_id,
                    reply_markup: None,
                    schedule_date: None,
                    schedule_repeat_period: None,
                    send_as,
                    quick_reply_shortcut: None,
                    effect: options.effect,
                    allow_paid_stars: None,
                    suggested_post: None,
                })
                .await?
        } else {
            self.client
                .invoke(&functions::messages::SendMultiMedia {
                    silent: options.silent,
                    background: false,
                    clear_draft,
                    noforwards: false,
                    update_stickersets_order: false,
                    invert_media: options.invert_media,
                    allow_paid_floodskip: false,
                    peer: input,
                    reply_to,
                    multi_media: items.into_iter().map(single).collect(),
                    schedule_date: None,
                    send_as,
                    quick_reply_shortcut: None,
                    effect: options.effect,
                    allow_paid_stars: None,
                })
                .await?
        };
        if clear_draft {
            self.store.write(|w| w.set_draft(peer, None))?;
        }
        let mut ids = sent_ids(&updates);
        // The compact answer has no message: it is asked for.
        let short = match &updates {
            enums::Updates::UpdateShortSentMessage(sent) => Some(sent.id),
            _ => None,
        };
        let mut applied = self.feed(updates).await?;
        if let Some(id) = short {
            ids.extend(only.map(|random| (random, id)));
            if let Some(row) = self.fetch_message(peer, id).await? {
                self.store.write(|w| w.message_arrived(&row))?;
                applied.new_messages.push(row);
            }
        }
        Ok(Sent { applied, ids })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(attributes: Vec<OutAttribute>) -> OutFile {
        OutFile {
            source: UploadSource::Bytes(Arc::from(&b"x"[..])),
            name: "a.mp4".into(),
            kind: FileKind::Document {
                mime: "video/mp4".into(),
                attributes,
                force_file: false,
            },
            thumb: None,
            spoiler: true,
        }
    }

    fn sent(file: &OutFile, grouped: bool) -> types::InputMediaUploadedDocument {
        match uploaded_media(file, Uploaded::demo(), None, grouped).0 {
            enums::InputMedia::UploadedDocument(m) => m.as_ref().clone(),
            _ => panic!("not a document"),
        }
    }

    #[test]
    fn parts_never_exceed_what_the_server_takes() {
        const MB: u64 = 1024 * 1024;
        assert_eq!(part_size(0), 32 * 1024);
        assert_eq!(part_size(MB - 1), 32 * 1024);
        assert_eq!(part_size(MB), 64 * 1024);
        assert_eq!(part_size(33 * MB), 128 * 1024);
        assert_eq!(part_size(500 * MB), 128 * 1024);
        assert_eq!(part_size(501 * MB), 256 * 1024);
        assert_eq!(part_size(FILE_SIZE_LIMIT), 512 * 1024);
        // The server takes twice as many parts from Premium accounts.
        let parts = FILE_SIZE_PREMIUM_LIMIT.div_ceil(part_size(FILE_SIZE_PREMIUM_LIMIT) as u64);
        assert!(parts <= 8000);
        assert_eq!(FILE_SIZE_LIMIT.div_ceil(512 * 1024), 4000);
    }

    #[test]
    fn the_window_follows_the_line() {
        let mut window = Window::new();
        const PART: usize = 512 * 1024;
        assert_eq!(window.parts(PART), 2);
        for _ in 0..100 {
            window.answered(PART, Duration::from_millis(200));
        }
        assert_eq!(window.parts(PART), 8);
        // Neither fast nor slow: it stays.
        window.answered(PART, Duration::from_secs(2));
        assert_eq!(window.parts(PART), 8);
        for _ in 0..100 {
            window.answered(PART, Duration::from_secs(4));
        }
        assert_eq!(window.parts(PART), 1);
        assert_eq!(window.parts(32 * 1024), 2);
    }

    #[tokio::test]
    async fn a_file_is_read_by_parts_and_notices_the_end() {
        let path = std::env::temp_dir().join(format!("tdr-upload-{}", std::process::id()));
        std::fs::write(&path, b"0123456789").unwrap();
        let source = UploadSource::File {
            path: path.clone(),
            size: 12,
        };
        let opened = Opened::open(&source).await.unwrap();
        assert_eq!(opened.part(8, 2).await.unwrap(), b"89");
        assert_eq!(opened.part(0, 4).await.unwrap(), b"0123");
        // It became shorter than it was when it was chosen.
        assert!(opened.part(8, 4).await.is_err());
        drop(opened);
        std::fs::remove_file(&path).unwrap();
        assert!(Opened::open(&source).await.is_err());
    }

    #[test]
    fn silent_videos_stay_videos_in_albums() {
        let video = |nosound| OutAttribute::Video {
            duration: 1.5,
            w: 10,
            h: 20,
            supports_streaming: true,
            nosound,
        };
        assert!(sent(&document(vec![video(true)]), false).nosound_video);
        assert!(!sent(&document(vec![video(false)]), false).nosound_video);
        assert!(sent(&document(vec![video(false)]), true).nosound_video);
        let gif = document(vec![video(true), OutAttribute::Animated]);
        let gif = sent(&gif, false);
        assert!(!gif.nosound_video && gif.spoiler);
        // The name goes first.
        assert_eq!(gif.attributes.len(), 3);
        assert!(matches!(
            &gif.attributes[0],
            enums::DocumentAttribute::Filename(n) if n.file_name == "a.mp4"
        ));
    }

    #[test]
    fn ids_come_from_the_answer() {
        let id = |random_id, id| enums::Update::from(types::UpdateMessageID { id, random_id });
        let updates: enums::Updates = types::Updates {
            updates: vec![id(7, 100), id(8, 101)],
            users: Vec::new(),
            chats: Vec::new(),
            date: 0,
            seq: 0,
        }
        .into();
        assert_eq!(sent_ids(&updates), [(7, 100), (8, 101)]);
        assert!(sent_ids(&enums::Updates::TooLong).is_empty());
    }

    #[tokio::test]
    async fn files_are_read_in_parts() {
        let path = std::env::temp_dir().join(format!("tdr-upload-{}", random_id()));
        std::fs::write(&path, b"0123456789").unwrap();
        let source = UploadSource::File {
            path: path.clone(),
            size: 10,
        };
        assert_eq!(read_part(&source, 4, 3).await.unwrap(), b"456");
        // It became shorter since it was chosen.
        assert!(read_part(&source, 8, 5).await.is_err());
        std::fs::remove_file(&path).unwrap();
        assert!(read_part(&source, 0, 1).await.is_err());
    }
}
