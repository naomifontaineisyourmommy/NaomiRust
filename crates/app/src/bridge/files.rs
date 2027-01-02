//! Files: pictures, userpics, custom emoji, streamed videos and downloads to the disk, on a
//! thread of their own.

use super::*;

/// Documents downloaded like custom emoji though `getCustomEmojiDocuments`
/// does not know them (reaction animations, stickers): their ids are enough.
pub(super) static KNOWN_DOCS: std::sync::LazyLock<
    std::sync::Mutex<HashMap<i64, tdr_data::tdr_tl::enums::Document>>,
> = std::sync::LazyLock::new(Default::default);

/// The message each sticker came in (its file reference is refreshed from it).
pub(super) static KNOWN_ORIGINS: std::sync::LazyLock<
    std::sync::Mutex<HashMap<i64, (PeerKey, i32)>>,
> = std::sync::LazyLock::new(Default::default);

/// Downloads a media picture (its progress to the window); an expired file
/// reference asks for the message again (`origin`).
pub(super) fn spawn_media_download(
    client: &Client,
    loc: tdr_data::media::FileLoc,
    origin: Option<(PeerKey, i32)>,
    (done, tx, refresh): (
        &std::sync::mpsc::Sender<PicJob>,
        &mpsc::UnboundedSender<Update>,
        &mpsc::UnboundedSender<Command>,
    ),
    downloads: Arc<tokio::sync::Semaphore>,
) {
    let (client, done, tx, refresh) = (client.clone(), done.clone(), tx.clone(), refresh.clone());
    tokio::spawn(async move {
        let _permit = downloads.acquire().await;
        let key = loc.key();
        let progress_tx = tx.clone();
        let progress_key = key.clone();
        let mut progress = move |loaded: usize| {
            let _ = progress_tx.send(Update::MediaProgress {
                key: progress_key.clone(),
                loaded,
            });
        };
        match tdr_data::media::download_with_progress(&client, &loc, &mut progress).await {
            Ok(bytes) => {
                let _ = done.send(PicJob::MediaDownloaded { loc, origin, bytes });
            }
            Err(e) => {
                tracing::debug!("media file: {e}");
                match origin.filter(|_| tdr_data::media::is_file_reference_error(&e)) {
                    Some(origin) => {
                        let _ = refresh.send(Command::RefreshFileReference {
                            loc: Some(loc),
                            doc: None,
                            download: None,
                            origin,
                        });
                    }
                    None => {
                        let _ = tx.send(Update::MediaFailed(key));
                    }
                }
            }
        }
    });
}

/// Streams a video (`Media::Streaming::Loader`): part by part, the part its
/// player waits for first; stored in the file cache once complete. It stops
/// when nobody holds the file anymore (the window let it go).
pub(super) fn spawn_stream_download(
    client: &Client,
    loc: tdr_data::media::FileLoc,
    origin: Option<(PeerKey, i32)>,
    file: Arc<crate::stream::StreamFile>,
    (done, tx, refresh): (
        &std::sync::mpsc::Sender<PicJob>,
        &mpsc::UnboundedSender<Update>,
        &mpsc::UnboundedSender<Command>,
    ),
) {
    // Several downloaders, each on its own part (the one the player waits
    // for first): the last to finish hands the whole file over.
    let workers = Arc::new(std::sync::atomic::AtomicUsize::new(STREAM_DOWNLOADERS));
    for _ in 0..STREAM_DOWNLOADERS {
        spawn_stream_downloader(
            client,
            loc.clone(),
            origin,
            file.clone(),
            workers.clone(),
            (done, tx, refresh),
        );
    }
}

/// Streamed files up to this size keep their parts between runs (a bigger one
/// would push everything else out of the file cache).
pub(super) const STREAM_KEPT_MAX: usize = 128 * 1024 * 1024;

/// A part of a file not downloaded whole yet, in the file cache.
pub(super) fn stream_part_key(key: &str, part: usize) -> String {
    format!("part:{key}:{part}")
}

pub(super) fn stream_parts(files: &FileCache, key: &str) -> Vec<usize> {
    let prefix = format!("part:{key}:");
    let keys = files.keys(&prefix, 10_000).unwrap_or_default();
    (keys.iter())
        .filter_map(|k| k.strip_prefix(&prefix)?.parse().ok())
        .collect()
}

/// Parts of a streamed video downloaded at once.
pub(super) const STREAM_DOWNLOADERS: usize = 4;

pub(super) fn spawn_stream_downloader(
    client: &Client,
    loc: tdr_data::media::FileLoc,
    origin: Option<(PeerKey, i32)>,
    file: Arc<crate::stream::StreamFile>,
    workers: Arc<std::sync::atomic::AtomicUsize>,
    (done, tx, refresh): (
        &std::sync::mpsc::Sender<PicJob>,
        &mpsc::UnboundedSender<Update>,
        &mpsc::UnboundedSender<Command>,
    ),
) {
    let (client, done, tx, refresh) = (client.clone(), done.clone(), tx.clone(), refresh.clone());
    tokio::spawn(async move {
        let key = loc.key();
        let finish = |file: &Arc<crate::stream::StreamFile>| {
            workers.fetch_sub(1, std::sync::atomic::Ordering::AcqRel) == 1
                && !file.failed()
                && file.is_complete()
        };
        while let Some(part) = file.take_part() {
            // Nobody but the downloaders holds it: the player went away.
            if Arc::strong_count(&file) <= workers.load(std::sync::atomic::Ordering::Acquire) {
                file.stop(false);
                return;
            }
            let offset = crate::stream::StreamFile::part_offset(part);
            match tdr_data::media::download_part(&client, &loc, offset).await {
                Ok(bytes) if !bytes.is_empty() => {
                    file.put(part, &bytes);
                    if file.size() <= STREAM_KEPT_MAX {
                        let key = key.clone();
                        let _ = done.send(PicJob::StreamPart { key, part, bytes });
                    }
                }
                result => {
                    file.release(part);
                    if file.stopped() {
                        workers.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                        return;
                    }
                    file.stop(true);
                    match result {
                        Err(e) => {
                            tracing::debug!("video stream: {e}");
                            if let Some(origin) =
                                origin.filter(|_| tdr_data::media::is_file_reference_error(&e))
                            {
                                // Downloaded whole with the new reference, then
                                // played from the cache.
                                let _ = refresh.send(Command::RefreshFileReference {
                                    loc: Some(loc),
                                    doc: None,
                                    download: None,
                                    origin,
                                });
                                return;
                            }
                        }
                        Ok(_) => tracing::debug!("video stream: an empty part"),
                    }
                    let _ = tx.send(Update::MediaFailed(key));
                    workers.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                    return;
                }
            }
        }
        if finish(&file)
            && let Some(bytes) = file.bytes()
        {
            let _ = done.send(PicJob::MediaDownloaded { loc, origin, bytes });
        }
    });
}

pub(crate) fn know_document(doc: &tdr_data::tdr_tl::enums::Document) {
    if let tdr_data::tdr_tl::enums::Document::Document(d) = doc {
        KNOWN_DOCS.lock().unwrap().insert(d.id, doc.clone());
    }
}

/// Userpics are drawn at up to 46 px (dialogs) on screens up to 2x: decode once at this
/// size, off the UI thread.
pub(super) const USERPIC_SIZE: u32 = 96;

pub(crate) fn userpic_image(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let decoded = image::load_from_memory(bytes).ok()?.to_rgba8();
    let mut scaled = image::imageops::resize(
        &decoded,
        USERPIC_SIZE,
        USERPIC_SIZE,
        image::imageops::FilterType::Triangle,
    );
    for px in scaled.pixels_mut() {
        px.0.swap(0, 2); // GPUI wants BGRA
    }
    Some(Arc::new(RenderImage::new(smallvec::smallvec![
        image::Frame::new(scaled)
    ])))
}

/// Starts the data thread.
/// An emoji set with its emoji.
#[derive(Clone, Debug)]
pub struct EmojiSet {
    pub info: tdr_data::emoji_sets::SetInfo,
    pub emoji: Vec<tdr_data::emoji_sets::EmojiDocument>,
}

pub(super) fn emoji_set_of(full: &tdr_data::emoji_sets::FullSet) -> EmojiSet {
    EmojiSet {
        info: full.info.clone(),
        emoji: full
            .documents
            .iter()
            .filter_map(tdr_data::emoji_sets::emoji_document)
            .collect(),
    }
}

/// The installed sets with their emoji (fetched together) and the featured ones.
pub(super) async fn load_emoji_sets(
    client: &tdr_api::Client,
) -> anyhow::Result<(Vec<EmojiSet>, Vec<EmojiSet>)> {
    use tdr_data::emoji_sets::{self, SetRef};
    let infos = emoji_sets::installed_emoji_sets(client).await?;
    let mut tasks = Vec::new();
    for info in infos {
        let client = client.clone();
        tasks.push(tokio::spawn(async move {
            let raw =
                emoji_sets::sticker_set(&client, &SetRef::Id(info.id, info.access_hash)).await;
            raw.ok()
                .and_then(|r| emoji_sets::full_set(&r))
                .map(|f| emoji_set_of(&f))
        }));
    }
    let mut installed = Vec::new();
    for t in tasks {
        if let Ok(Some(set)) = t.await {
            installed.push(set);
        }
    }
    let listed: Vec<_> = emoji_sets::featured_emoji_sets(client)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|f| !installed.iter().any(|i| i.info.id == f.info.id))
        .collect();
    // Most trending sets come without their emoji (`stickerSetNoCovered`):
    // they are asked for, as tdesktop's `scheduleStickerSetRequest`, a few at
    // a time.
    let limit = std::sync::Arc::new(tokio::sync::Semaphore::new(8));
    let mut tasks = Vec::new();
    for f in listed {
        let client = client.clone();
        let limit = limit.clone();
        tasks.push(tokio::spawn(async move {
            let mut emoji: Vec<_> = f
                .documents
                .iter()
                .filter_map(emoji_sets::emoji_document)
                .collect();
            if emoji.len() < f.info.count.max(1) as usize {
                let _permit = limit.acquire().await;
                let raw =
                    emoji_sets::sticker_set(&client, &SetRef::Id(f.info.id, f.info.access_hash))
                        .await;
                if let Some(full) = raw.ok().and_then(|r| emoji_sets::full_set(&r)) {
                    emoji = emoji_set_of(&full).emoji;
                }
            }
            EmojiSet {
                info: f.info,
                emoji,
            }
        }));
    }
    let mut featured = Vec::new();
    for t in tasks {
        if let Ok(set) = t.await {
            featured.push(set);
        }
    }
    Ok((installed, featured))
}

/// Work for the userpic thread.
pub(super) enum PicJob {
    /// The user downloads a file.
    Download {
        loc: tdr_data::media::FileLoc,
        origin: (PeerKey, i32),
        save_as: Option<PathBuf>,
    },
    ListDownloads,
    DeleteDownloads(Vec<i64>),
    /// A file of this computer was sent: the message's document is there.
    SentFile {
        key: String,
        path: PathBuf,
        size: u64,
    },
    /// The UI wants to know whether this document is downloaded.
    WantDocument {
        loc: tdr_data::media::FileLoc,
        origin: Option<(PeerKey, i32)>,
        autoload: bool,
    },
    /// The UI wants this media picture.
    WantMedia(tdr_data::media::FileLoc, Option<(PeerKey, i32)>),
    /// The media viewer wants it at its full size.
    WantFull(tdr_data::media::FileLoc, Option<(PeerKey, i32)>),
    /// The UI wants a video to play: from the cache, else streamed.
    WantStream {
        loc: tdr_data::media::FileLoc,
        origin: Option<(PeerKey, i32)>,
        size: usize,
    },
    /// A media picture was downloaded: store it and show it.
    MediaDownloaded {
        loc: tdr_data::media::FileLoc,
        origin: Option<(PeerKey, i32)>,
        bytes: Vec<u8>,
    },
    /// A part of a streamed video came: kept for the next run.
    StreamPart {
        key: String,
        part: usize,
        bytes: Vec<u8>,
    },
    /// The UI wants this userpic.
    Want {
        peer: PeerKey,
        photo_id: i64,
        dc_id: i32,
    },
    /// The UI wants these custom emoji.
    WantEmoji(Vec<i64>),
    /// A custom emoji's document and file were downloaded: store and show them.
    EmojiDownloaded {
        doc_blob: Vec<u8>,
        bytes: Vec<u8>,
    },
    /// It was downloaded: store it and show it.
    Downloaded {
        peer: PeerKey,
        photo_id: i64,
        bytes: Vec<u8>,
    },
}

/// Media pictures are decoded at most this long on their longer side: the
/// chat draws them at up to `maxMediaSize` (430 px) on screens up to 2x.
pub(super) const MEDIA_SIDE_MAX: u32 = 1024;

/// Decodes a media picture (BGRA for GPUI) and sends it to the window.
pub(super) fn send_media_image(tx: &mpsc::UnboundedSender<Update>, key: String, bytes: &[u8]) {
    match media_image(bytes) {
        Some((image, size)) => {
            let _ = tx.send(Update::MediaImage { key, image, size });
        }
        None => {
            let _ = tx.send(Update::MediaFailed(key));
        }
    }
}

pub(crate) fn media_image(bytes: &[u8]) -> Option<(Arc<RenderImage>, (u32, u32))> {
    let decoded = image::load_from_memory(bytes).ok()?.to_rgba8();
    Some(bgra_image(decoded))
}

pub(super) fn bgra_image(decoded: image::RgbaImage) -> (Arc<RenderImage>, (u32, u32)) {
    render_image(decoded, MEDIA_SIDE_MAX)
}

/// The picture for GPUI, at most `most` long on its longer side.
pub(super) fn render_image(decoded: image::RgbaImage, most: u32) -> (Arc<RenderImage>, (u32, u32)) {
    let (w, h) = decoded.dimensions();
    let side = w.max(h);
    let mut scaled = if side > most {
        let (nw, nh) = ((w * most / side).max(1), (h * most / side).max(1));
        image::imageops::resize(&decoded, nw, nh, image::imageops::FilterType::Triangle)
    } else {
        decoded
    };
    for px in scaled.pixels_mut() {
        px.0.swap(0, 2); // GPUI wants BGRA
    }
    let size = scaled.dimensions();
    (
        Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            scaled
        )])),
        size,
    )
}

pub(super) fn userpic_key(photo_id: i64) -> String {
    format!("userpic:{photo_id}:small")
}

/// Userpics come from the file cache on a thread of their own, from the first frame:
/// the data thread is busy catching up with the server at start (and once was the
/// only one reading the cache, so cached userpics waited for that). Misses go to the
/// data thread to download; downloads come back here to be stored.
pub(super) fn misses_tx_emoji(misses: &mpsc::UnboundedSender<Command>, ids: Vec<i64>) -> bool {
    misses.send(Command::FetchCustomEmoji(ids)).is_ok()
}

pub(super) fn spawn_userpics(
    (files_dir, base): (PathBuf, PathBuf),
    jobs: std::sync::mpsc::Receiver<PicJob>,
    misses: mpsc::UnboundedSender<Command>,
    tx: mpsc::UnboundedSender<Update>,
    downloads: crate::downloads::Shared,
) {
    let misses_cmd = misses.clone();
    std::thread::Builder::new()
        .name("userpics".into())
        .spawn(move || {
            let mut files = match Files::open(&files_dir, &base) {
                Ok(f) => f,
                Err(e) => {
                    error!("file cache: {e}");
                    return;
                }
            };
            for kind in ["photo:", "doc:", "thumb:", "map:"] {
                let keys = files.keys(kind, usize::MAX >> 1).unwrap_or_default();
                crate::downloads::remember_files(keys);
            }
            let mut from_cache = 0usize;
            // Pictures the media viewer waits for.
            let mut full = std::collections::HashSet::new();
            for job in jobs {
                match job {
                    PicJob::Want {
                        peer,
                        photo_id,
                        dc_id,
                    } => match files.get(&userpic_key(photo_id)) {
                        Some(bytes) if let Some(image) = userpic_image(&bytes) => {
                            from_cache += 1;
                            if from_cache == 1 || from_cache.is_multiple_of(10) {
                                tracing::info!(
                                    elapsed = ?crate::STARTED.elapsed(),
                                    from_cache,
                                    "userpics from the file cache"
                                );
                            }
                            let _ = tx.send(Update::Userpic {
                                peer,
                                photo_id,
                                image,
                                bytes: bytes.into(),
                            });
                        }
                        _ => {
                            let _ = misses.send(Command::LoadUserpic {
                                peer,
                                photo_id,
                                dc_id,
                            });
                        }
                    },
                    PicJob::WantMedia(loc, origin) => {
                        let key = loc.key();
                        match files.get(&key) {
                            Some(bytes) => {
                                if matches!(loc, tdr_data::media::FileLoc::Photo { .. }) {
                                    downloads.lock().unwrap().save_auto(&key, origin, &bytes);
                                }
                                send_media_image(&tx, key, &bytes);
                            }
                            _ => {
                                // Too old for the cache, or saved by another
                                // account: it is in the Downloads folder.
                                let saved = match downloads.lock().unwrap().locate(&key) {
                                    crate::downloads::Located::Saved(path) => {
                                        std::fs::read(path).ok()
                                    }
                                    _ => None,
                                };
                                if let Some(bytes) = saved {
                                    if let Err(e) = files.put(&key, &bytes) {
                                        error!("file cache: {e}");
                                    }
                                    send_media_image(&tx, key, &bytes);
                                } else {
                                    crate::downloads::forget_file(&key);
                                    let _ = misses_cmd.send(Command::FetchMedia(loc, origin));
                                }
                            }
                        }
                    }
                    PicJob::WantFull(loc, origin) => {
                        let key = loc.key();
                        let saved = || match downloads.lock().unwrap().locate(&key) {
                            crate::downloads::Located::Saved(path) => std::fs::read(path).ok(),
                            _ => None,
                        };
                        match files.get(&key).or_else(saved) {
                            Some(bytes) => {
                                let _ = tx.send(super::media_view::picture(key, &bytes));
                            }
                            None => {
                                full.insert(key);
                                let _ = misses_cmd.send(Command::FetchMedia(loc, origin));
                            }
                        }
                    }
                    PicJob::StreamPart { key, part, bytes } => {
                        if let Err(e) = files.put(&stream_part_key(&key, part), &bytes) {
                            error!("file cache: {e}");
                        }
                    }
                    PicJob::MediaDownloaded { loc, origin, bytes } => {
                        let key = loc.key();
                        if full.remove(&key) {
                            let _ = tx.send(super::media_view::picture(key.clone(), &bytes));
                        }
                        let path = downloads.lock().unwrap().save_auto(&key, origin, &bytes);
                        let document = matches!(loc, tdr_data::media::FileLoc::Document { .. });
                        // A video in the Downloads folder is played from there.
                        if (path.is_none() || !document)
                            && let Err(e) = files.put(&key, &bytes)
                        {
                            error!("file cache: {e}");
                        }
                        crate::downloads::remember_files([key.clone()]);
                        // The whole file is here: its parts aren't needed.
                        for part in stream_parts(&files, &key) {
                            let _ = files.remove(&stream_part_key(&key, part));
                        }
                        if document {
                            let _ = tx.send(Update::DocumentState {
                                key,
                                loaded: true,
                                path,
                            });
                        } else {
                            send_media_image(&tx, key, &bytes);
                        }
                    }
                    PicJob::SentFile { key, path, size } => {
                        downloads.lock().unwrap().file_sent(&key, &path, size);
                        crate::downloads::remember_files([key.clone()]);
                        let _ = tx.send(Update::DocumentState {
                            key,
                            loaded: true,
                            path: Some(path),
                        });
                    }
                    PicJob::WantStream { loc, origin, size } => {
                        let key = loc.key();
                        // A saved file may be large: it is read as it plays.
                        let saved = match downloads.lock().unwrap().locate(&key) {
                            crate::downloads::Located::Saved(path) => {
                                let opened = crate::stream::StreamFile::open(&path);
                                opened
                                    .inspect_err(|e| tracing::info!("a saved file: {e}"))
                                    .ok()
                            }
                            _ => None,
                        };
                        let file = saved.or_else(|| {
                            let bytes = files.get(&key)?;
                            downloads.lock().unwrap().save_auto(&key, origin, &bytes);
                            Some(crate::stream::StreamFile::complete(bytes))
                        });
                        match file {
                            Some(file) => {
                                let _ = tx.send(Update::VideoStream { key, file });
                            }
                            _ => {
                                // What came before the last run ended isn't
                                // downloaded again.
                                let parts = stream_parts(&files, &key)
                                    .into_iter()
                                    .filter_map(|n| {
                                        let bytes = files.get(&stream_part_key(&key, n))?;
                                        Some((n, bytes))
                                    })
                                    .collect();
                                crate::downloads::forget_file(&key);
                                let _ = misses_cmd.send(Command::FetchStream {
                                    loc,
                                    origin,
                                    size,
                                    parts,
                                });
                            }
                        }
                    }
                    PicJob::WantDocument {
                        loc,
                        origin,
                        autoload,
                    } => {
                        use crate::downloads::{Auto, Located};
                        let key = loc.key();
                        let located = downloads.lock().unwrap().locate(&key);
                        let state = |loaded, path| {
                            let _ = tx.send(Update::DocumentState {
                                key: key.clone(),
                                loaded,
                                path,
                            });
                        };
                        if let Located::Saved(path) = located {
                            state(true, Some(path));
                        } else if files.contains(&key) {
                            // Cached before (or protected): what the rules
                            // save goes to the folder now.
                            let path = files.get(&key).and_then(|bytes| {
                                downloads.lock().unwrap().save_auto(&key, origin, &bytes)
                            });
                            state(true, path);
                        } else if !autoload || located == Located::Deleted {
                            state(false, None);
                        } else {
                            let auto = downloads.lock().unwrap().auto(&key, origin);
                            match (auto, origin) {
                                (Auto::Save(target), Some(origin)) => {
                                    let target = *target;
                                    let _ = misses_cmd.send(Command::FetchDownload(Box::new(
                                        DownloadJob {
                                            loc,
                                            origin,
                                            save_as: None,
                                            name: target.name,
                                            row: target.row,
                                            size: target.size,
                                            refreshed: false,
                                        },
                                    )));
                                }
                                (Auto::Never, _) => state(false, None),
                                _ => {
                                    let _ = misses_cmd.send(Command::FetchMedia(loc, origin));
                                }
                            }
                        }
                    }
                    PicJob::Download {
                        loc,
                        origin,
                        save_as,
                    } => download_asked(
                        &mut files,
                        &downloads,
                        (loc, origin, save_as),
                        &misses_cmd,
                        &tx,
                    ),
                    PicJob::ListDownloads => {
                        let mut d = downloads.lock().unwrap();
                        let _ = tx.send(Update::Downloads(d.list()));
                        // A window opened now knows nothing of these.
                        for item in d.running.values().filter_map(|r| r.item.clone()) {
                            let _ = tx.send(Update::DownloadStarted(item));
                        }
                    }
                    PicJob::DeleteDownloads(started) => {
                        let mut d = downloads.lock().unwrap();
                        let gone: Vec<String> = d
                            .list()
                            .into_iter()
                            .filter(|i| started.contains(&i.started))
                            .map(|i| i.key)
                            .collect();
                        d.delete(&started);
                        for key in gone {
                            let _ = tx.send(Update::DocumentState {
                                key,
                                loaded: false,
                                path: None,
                            });
                        }
                        let _ = tx.send(Update::Downloads(d.list()));
                    }
                    PicJob::WantEmoji(ids) => {
                        let mut misses = Vec::new();
                        for id in ids {
                            let doc = files
                                .get(&format!("emoji-doc:{id}"))
                                .and_then(|b| tdr_data::emoji_sets::decode_document(&b));
                            let file = doc
                                .as_ref()
                                .and_then(|_| files.get(&format!("emoji-file:{id}")));
                            match (doc, file) {
                                (Some(doc), Some(bytes)) => {
                                    let _ = tx.send(Update::CustomEmoji { doc, bytes });
                                }
                                _ => misses.push(id),
                            }
                        }
                        if !misses.is_empty() {
                            let _ = misses_tx_emoji(&misses_cmd, misses);
                        }
                    }
                    PicJob::EmojiDownloaded { doc_blob, bytes } => {
                        let Some(doc) = tdr_data::emoji_sets::decode_document(&doc_blob) else {
                            continue;
                        };
                        if let Err(e) = files.put(&format!("emoji-doc:{}", doc.id), &doc_blob) {
                            error!("file cache: {e}");
                        }
                        if let Err(e) = files.put(&format!("emoji-file:{}", doc.id), &bytes) {
                            error!("file cache: {e}");
                        }
                        let _ = tx.send(Update::CustomEmoji { doc, bytes });
                    }
                    PicJob::Downloaded {
                        peer,
                        photo_id,
                        bytes,
                    } => {
                        if let Err(e) = files.put(&userpic_key(photo_id), &bytes) {
                            error!("file cache: {e}");
                        }
                        if let Some(image) = userpic_image(&bytes) {
                            let _ = tx.send(Update::Userpic {
                                peer,
                                photo_id,
                                image,
                                bytes: bytes.into(),
                            });
                        }
                    }
                }
            }
        })
        .expect("spawn userpic thread");
}

/// A click on a file's download button or "Save As...": it may be on the disk
/// or in the file cache already.
pub(super) fn download_asked(
    files: &mut Files,
    downloads: &crate::downloads::Shared,
    (loc, origin, save_as): (tdr_data::media::FileLoc, (PeerKey, i32), Option<PathBuf>),
    data: &mpsc::UnboundedSender<Command>,
    tx: &mpsc::UnboundedSender<Update>,
) {
    use crate::downloads::Located;
    let key = loc.key();
    let mut d = downloads.lock().unwrap();
    let gone = |failed| {
        let _ = tx.send(Update::DownloadGone {
            key: key.clone(),
            failed,
        });
    };
    // Protected content is never saved.
    let Some(target) = d.target(&key, origin, true) else {
        gone(false);
        return;
    };
    let located = d.locate(&key);
    if let (Located::Saved(path), None) = (&located, &save_as) {
        let _ = tx.send(Update::DocumentState {
            key,
            loaded: true,
            path: Some(path.clone()),
        });
        return;
    }
    // "Save As" of a file on the disk copies it.
    if let (Located::Saved(path), Some(to)) = (&located, &save_as) {
        let (from, to, tx, key) = (path.clone(), to.clone(), tx.clone(), key.clone());
        std::thread::spawn(move || {
            if from != to
                && let Err(e) = std::fs::copy(&from, &to)
            {
                error!("save as: {e}");
                let _ = tx.send(Update::DownloadGone { key, failed: true });
            }
        });
        return;
    }
    if let Some(bytes) = files.get(&key) {
        match d.save(&key, &target.name, save_as, &bytes) {
            Ok(file) => {
                let photo = matches!(loc, tdr_data::media::FileLoc::Photo { .. });
                if !photo {
                    let started = d.next_started();
                    if let Some(item) = d.add_loaded(started, &key, &target.row, &file) {
                        let _ = tx.send(Update::DownloadDone(item));
                    }
                }
                let _ = tx.send(Update::DocumentState {
                    key,
                    loaded: true,
                    path: Some(file.path),
                });
            }
            Err(e) => {
                error!("save a file: {e}");
                gone(true);
            }
        }
        return;
    }
    // On its way by itself: now the user waits for it (`addLoading`).
    let started = d.next_started();
    let item = d.pending_item(started, &key, &target);
    if let Some(running) = d.running.get_mut(&key) {
        if running.started == 0 {
            running.started = started;
            running.item = Some(item.clone());
            let _ = tx.send(Update::DownloadStarted(item));
        }
        return;
    }
    d.running.insert(
        key,
        crate::downloads::Running {
            abort: None,
            started,
            item: Some(item.clone()),
        },
    );
    let _ = tx.send(Update::DownloadStarted(item));
    let _ = data.send(Command::FetchDownload(Box::new(DownloadJob {
        loc,
        origin,
        save_as,
        name: target.name,
        row: target.row,
        size: target.size,
        refreshed: false,
    })));
}

/// The file of a download that stops midway goes away with it.
pub(super) struct WritingGuard {
    pub(super) downloads: crate::downloads::Shared,
    pub(super) writing: Option<crate::downloads::Writing>,
}

impl Drop for WritingGuard {
    fn drop(&mut self) {
        if let Some(writing) = self.writing.take() {
            self.downloads.lock().unwrap().abort(writing);
        }
    }
}

/// Downloads a file to the disk part by part.
pub(super) fn spawn_download(
    client: &Client,
    job: DownloadJob,
    downloads: crate::downloads::Shared,
    tx: &mpsc::UnboundedSender<Update>,
    refresh: &mpsc::UnboundedSender<Command>,
    limit: Arc<tokio::sync::Semaphore>,
) {
    let key = job.loc.key();
    let (client, tx, refresh, shared) = (
        client.clone(),
        tx.clone(),
        refresh.clone(),
        downloads.clone(),
    );
    let mut d = downloads.lock().unwrap();
    let running = d
        .running
        .entry(key.clone())
        .or_insert(crate::downloads::Running {
            abort: None,
            started: 0,
            item: None,
        });
    if running.abort.is_some() && !job.refreshed {
        return;
    }
    let task = tokio::spawn(async move {
        let _permit = limit.acquire().await;
        let failed = |shared: &crate::downloads::Shared| {
            shared.lock().unwrap().running.remove(&key);
            let _ = tx.send(Update::DocumentState {
                key: key.clone(),
                loaded: false,
                path: None,
            });
            let _ = tx.send(Update::DownloadGone {
                key: key.clone(),
                failed: true,
            });
        };
        let begun = shared
            .lock()
            .unwrap()
            .begin(&key, &job.name, job.save_as.clone());
        let mut guard = WritingGuard {
            downloads: shared.clone(),
            writing: match begun {
                Ok(writing) => Some(writing),
                Err(e) => {
                    error!("download a file: {e}");
                    failed(&shared);
                    return;
                }
            },
        };
        let mut broken = None;
        let result = {
            let writing = guard.writing.as_mut().expect("writing");
            let (tx, key, broken) = (tx.clone(), key.clone(), &mut broken);
            tdr_data::media::download_into(&client, &job.loc, &mut move |bytes| {
                if let Err(e) = writing.write(bytes) {
                    *broken = Some(e);
                    return false;
                }
                let _ = tx.send(Update::MediaProgress {
                    key: key.clone(),
                    loaded: writing.written() as usize,
                });
                true
            })
            .await
        };
        if let Err(e) = &result
            && !job.refreshed
            && tdr_data::media::is_file_reference_error(e)
        {
            drop(guard);
            let origin = job.origin;
            let _ = refresh.send(Command::RefreshFileReference {
                loc: None,
                doc: None,
                download: Some(Box::new(DownloadJob {
                    refreshed: true,
                    ..job
                })),
                origin,
            });
            return;
        }
        let writing = guard.writing.take().expect("writing");
        let short = job.size > 0 && writing.written() != job.size;
        if result.is_err() || broken.is_some() || short {
            debug!(
                "download: {:?} {broken:?}, {} of {} bytes",
                result.err(),
                writing.written(),
                job.size
            );
            shared.lock().unwrap().abort(writing);
            failed(&shared);
            return;
        }
        let mut d = shared.lock().unwrap();
        match d.finish(writing) {
            Ok(file) => {
                let started = d.running.remove(&key).map_or(0, |r| r.started);
                let item = (started > 0)
                    .then(|| d.add_loaded(started, &key, &job.row, &file))
                    .flatten();
                drop(d);
                let _ = tx.send(Update::DocumentState {
                    key,
                    loaded: true,
                    path: Some(file.path),
                });
                if let Some(item) = item {
                    let _ = tx.send(Update::DownloadDone(item));
                }
            }
            Err(e) => {
                error!("finish a download: {e}");
                drop(d);
                failed(&shared);
            }
        }
    });
    running.abort = Some(task.abort_handle());
}

/// `DocumentData::cancel`.
pub(super) fn cancel_download(
    downloads: &crate::downloads::Shared,
    key: String,
    tx: &mpsc::UnboundedSender<Update>,
) {
    let running = downloads.lock().unwrap().running.remove(&key);
    if let Some(running) = running {
        if let Some(abort) = running.abort {
            abort.abort();
        }
        let _ = tx.send(Update::DownloadGone {
            key: key.clone(),
            failed: false,
        });
        let _ = tx.send(Update::DocumentState {
            key,
            loaded: false,
            path: None,
        });
    }
}
