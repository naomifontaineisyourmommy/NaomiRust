//! Files saved to the system's Downloads folder: photos, videos, files and
//! music of the chats, whether they were downloaded by themselves or by a
//! click (docs/IMPROVEMENTS.md: tdesktop puts only some of them there). Voice
//! messages, round videos, GIFs, stickers and previews stay in the file cache.
//!
//! Names follow tdesktop's `DocumentFileNameForSave`. A file is written as
//! `<name>.part` and renamed once whole; a file the user deleted is never put
//! back by itself.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tdr_data::describe;
use tdr_data::media::{DocKind, DocRef, MediaView};
use tdr_data::tdr_storage::{DownloadRow, DownloadStore, MessageRow, PeerKey, SavedFile, Storage};
use tracing::{debug, error};

/// `kMaxFileSize`.
const MAX_FILE_SIZE: u64 = 4000 * 1024 * 1024;
const PART: &str = ".part";

/// The system's Downloads folder and ours in it (`File::DefaultDownloadPath`).
pub fn default_folder() -> PathBuf {
    system_downloads().join(crate::APP_NAME)
}

#[cfg(windows)]
fn system_downloads() -> PathBuf {
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        if let Ok(path) = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) {
            let text = path.to_string().ok();
            windows::Win32::System::Com::CoTaskMemFree(Some(path.as_ptr().cast()));
            if let Some(text) = text.filter(|t| !t.is_empty()) {
                return PathBuf::from(text);
            }
        }
    }
    home_downloads("USERPROFILE")
}

#[cfg(not(windows))]
fn system_downloads() -> PathBuf {
    home_downloads("HOME")
}

fn home_downloads(var: &str) -> PathBuf {
    std::env::var_os(var)
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("Downloads")
}

/// `Core::NameType`, what matters here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameType {
    Executable,
    /// Opened without a question.
    Known,
    /// An unknown extension: asked about before opening.
    Other,
}

const EXECUTABLE: &str = "ad ade adp ahk app application appref-ms asp aspx asx bas bat bin cab \
cdxml cer cfg cgi chi chm cmd cnt com conf cpl crt csh der diagcab dll drv eml exe fon fxp gadget \
grp hlp hpj hta htt inf ini ins inx isp isu its jar jnlp job js jse jsp key ksh lexe library-ms \
lnk local lua mad maf mag mam manifest maq mar mas mat mau mav maw mcf mda mdb mde mdt mdw mdz mht \
mhtml mjs mmc mof msc msg msh msh1 msh2 msh1xml msh2xml mshxml msi msp mst ops osd paf pcd phar \
php php3 php4 php5 php7 phps php-s pht phtml pif pl plg pm pod prf prg ps1 ps2 ps1xml ps2xml psc1 \
psc2 psd1 psm1 pssc pst py py3 pyc pyd pyi pyo pyw pyzw pyz rb reg rgs scf scr sct search-ms \
settingcontent-ms sh shb shs slk sys swf t tmp u3p url vb vbe vbp vbs vbscript vdx vsmacros vsd \
vsdm vsdx vss vssm vssx vst vstm vstx vsw vsx vtx website wlua ws wsc wsf wsh xbap xll xlsb xlsm \
xnk xs";
const KNOWN: &str = "afdesign ai avif bmp dng gif heic icns ico jfif jpeg jpg jpg-large jxl nef \
png png-large psd qoi raw sketch tga tif tiff webp \
3g2 3gp 3gpp aep avi flv h264 m4s m4v mkv mov mp4 mpeg mpg ogv srt tgs tgv vob webm wmv \
aac ac3 aif amr caf cda cue flac m4a m4b mid midi mp3 ogg opus wav wma \
pdf doc docx ppt pptx pps ppsx xls xlsx txt rtf odt ods odp csv text log tl tex xspf xml djvu diag \
ps ost kml pub epub mobi cbr cbz fb2 prc ris pem p7b m3u m3u8 wpd wpl htm html xhtml \
7z arj bz2 gz rar tar xz z zip zst \
tdesktop-theme tdesktop-palette tgios-theme attheme \
c cc cpp cxx h m mm swift cs ts class java css ninja cmake patch diff plist gyp gitignore strings \
asoundrc torrent csr json xaml md keylayout sql sln xib mk dmg img iso vcd pdb eot ics ips ipa \
core mem pcap ovpn part pcapng dmp pkpass dat zxp crash file bak gbr plain dlc fnt otf ttc ttf \
gpx db rss cur";

/// `Core::FileExtension`, lower case.
pub fn extension(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    name.rsplit_once('.')
        .map(|(_, e)| e.trim().to_lowercase())
        .unwrap_or_default()
}

/// `Core::DetectNameType`.
pub fn name_type(name: &str) -> NameType {
    let ext = extension(name);
    if EXECUTABLE.split_whitespace().any(|e| e == ext) {
        NameType::Executable
    } else if KNOWN.split_whitespace().any(|e| e == ext) {
        NameType::Known
    } else {
        NameType::Other
    }
}

/// `base::FileNameFromUserString` and `DocumentData::setFileName`: a name the
/// sender chose, made a plain file name (no folders, no reserved names, no
/// characters turning the text around).
pub fn safe_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|ch| match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            '\u{61c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    // Windows drops these from a name's end.
    out.truncate(out.trim_end_matches(['.', ' ']).len());
    let mut out = out.trim_start().to_string();
    let lower = out.to_lowercase();
    if lower.ends_with(".lnk") || lower.ends_with(".scf") {
        out.push_str(".download");
    }
    let stem = out.split('.').next().unwrap_or("").trim_end();
    let numbered = |prefix: &str| {
        stem.len() == 4
            && stem.is_char_boundary(3)
            && stem[..3].eq_ignore_ascii_case(prefix)
            && matches!(stem.as_bytes()[3], b'1'..=b'9')
    };
    if ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|b| stem.eq_ignore_ascii_case(b))
        || numbered("COM")
        || numbered("LPT")
    {
        out.insert(0, '_');
    }
    // A path's part is at most 255 long; " (99)" and ".part" must fit too.
    if out.encode_utf16().count() > 200 {
        let ext = out
            .rsplit_once('.')
            .map(|(_, e)| format!(".{e}"))
            .filter(|e| e.chars().count() <= 20)
            .unwrap_or_default();
        let mut units = 0;
        let mut base = String::new();
        for ch in out.chars() {
            units += ch.len_utf16();
            if units > 200 - ext.len().min(100) {
                break;
            }
            base.push(ch);
        }
        out = base + &ext;
    }
    out
}

/// `filedialogDefaultName`: "photo_2026-12-28_04-25-11.jpg".
pub fn dated_name(prefix: &str, ext: &str, date: i32) -> String {
    let at = chrono::DateTime::from_timestamp(i64::from(date), 0)
        .unwrap_or_default()
        .with_timezone(&chrono::Local);
    format!("{prefix}_{}{ext}", at.format("%Y-%m-%d_%H-%M-%S"))
}

/// The usual extension of a type (`mimeType.globPatterns().front()`).
fn mime_extension(mime: &str) -> Option<&'static str> {
    Some(match mime.to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => ".jpg",
        "image/png" => ".png",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "image/heic" => ".heic",
        "image/svg+xml" => ".svg",
        "video/mp4" => ".mp4",
        "video/quicktime" => ".mov",
        "video/webm" => ".webm",
        "video/x-matroska" => ".mkv",
        "audio/mpeg" | "audio/mp3" => ".mp3",
        "audio/mp4" | "audio/x-m4a" => ".m4a",
        "audio/ogg" => ".ogg",
        "audio/flac" | "audio/x-flac" => ".flac",
        "audio/wav" | "audio/x-wav" => ".wav",
        "application/pdf" => ".pdf",
        "application/zip" => ".zip",
        "application/x-rar" | "application/vnd.rar" => ".rar",
        "application/x-7z-compressed" => ".7z",
        "application/json" => ".json",
        "text/plain" => ".txt",
        _ => return None,
    })
}

/// `DocumentFileNameForSave` (without the "Save As" dialog's filters).
pub fn document_name(doc: &DocRef, date: i32) -> String {
    let by_mime = || mime_extension(&doc.mime);
    if doc.kind == DocKind::Voice {
        let mp3 = doc.mime == "audio/mp3" || doc.mime == "audio/mpeg";
        return dated_name("audio", if mp3 { ".mp3" } else { ".ogg" }, date);
    }
    let name = safe_name(&doc.name);
    if !name.is_empty() && !name.starts_with('.') {
        return name;
    }
    let (prefix, unknown) = match doc.kind {
        DocKind::Video | DocKind::Gif => ("video", ".mov"),
        DocKind::Round => ("round", ".mp4"),
        _ => ("doc", ".unknown"),
    };
    let ext = if name.is_empty() {
        by_mime().unwrap_or(unknown).to_string()
    } else {
        name
    };
    dated_name(prefix, &ext, date)
}

/// A free name in `dir`: "a.zip", "a (2).zip"...
fn free_path(dir: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let (stem, ext) = match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    };
    let mut path = dir.join(name);
    let mut n = 2;
    while taken(&path) {
        path = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    path
}

fn part_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(PART);
    PathBuf::from(name)
}

/// `Platform::File::PostprocessDownloaded`: the file came from the internet
/// (Windows asks before it runs one).
fn mark_downloaded(path: &Path) {
    if cfg!(windows) {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        if let Err(e) = std::fs::write(PathBuf::from(stream), "[ZoneTransfer]\r\nZoneId=3\r\n") {
            debug!("zone mark: {e}");
        }
    }
}

/// Where a file is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Located {
    Saved(PathBuf),
    /// It was saved, and the user deleted it since.
    Deleted,
    Unknown,
}

/// A chat's media to save: its name, and its message.
pub struct Target {
    pub name: String,
    pub row: MessageRow,
    /// The whole size the server told (0: a photo's).
    pub size: u64,
}

/// A file being written.
pub struct Writing {
    pub key: String,
    path: PathBuf,
    part: PathBuf,
    file: File,
    written: u64,
    /// The user chose the place ("Save As...").
    chosen: bool,
}

impl Writing {
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)?;
        self.written += bytes.len() as u64;
        Ok(())
    }

    pub fn written(&self) -> u64 {
        self.written
    }
}

/// An entry of the Downloads list for the window.
#[derive(Debug, Clone, PartialEq)]
pub struct DownloadItem {
    /// ms; its id in the list.
    pub started: i64,
    pub key: String,
    pub path: PathBuf,
    pub size: u64,
    pub peer: PeerKey,
    pub msg_id: i32,
    pub doc: Option<Arc<DocRef>>,
    /// Its message as the chat shows it (forwarding, "Go To Message").
    pub message: Option<Arc<crate::bridge::MessageItem>>,
}

impl DownloadItem {
    /// The file's name on disk.
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

fn document_of(raw: &Option<(i32, Vec<u8>)>) -> Option<DocRef> {
    match tdr_data::media::of_message(raw)? {
        MediaView::Document { doc, .. } => Some(doc),
        MediaView::WebPage(page) => page.document,
        _ => None,
    }
}

/// Files on this computer, by key (saved ones and the file cache's): shown
/// without a download ring while they are read, before the answer comes.
static HERE: std::sync::LazyLock<Mutex<HashSet<String>>> =
    std::sync::LazyLock::new(Default::default);

pub fn known(key: &str) -> bool {
    HERE.lock().unwrap().contains(key)
}

pub fn remember_files(keys: impl IntoIterator<Item = String>) {
    HERE.lock().unwrap().extend(keys);
}

/// It turned out not to be there.
pub fn forget_file(key: &str) {
    HERE.lock().unwrap().remove(key);
}

/// Messages shown but not in the cache (the search's results), so that their
/// files can be downloaded.
static OUTSIDE: std::sync::LazyLock<Mutex<HashMap<(PeerKey, i32), MessageRow>>> =
    std::sync::LazyLock::new(Default::default);

pub fn remember_messages<'a>(rows: impl IntoIterator<Item = &'a MessageRow>) {
    let mut known = OUTSIDE.lock().unwrap();
    // Far more than the search shows at once.
    if known.len() > 20_000 {
        known.clear();
    }
    for row in rows {
        known.insert((row.peer, row.id), row.clone());
    }
}

pub fn remembered_message(peer: PeerKey, id: i32) -> Option<MessageRow> {
    OUTSIDE.lock().unwrap().get(&(peer, id)).cloned()
}

/// An account's saved files and Downloads list.
pub struct Downloads {
    store: DownloadStore,
    folder: PathBuf,
    cache: PathBuf,
    reader: Option<Storage>,
    /// Final paths of files being written.
    taken: HashSet<PathBuf>,
    last_started: i64,
    /// Downloads running now, by the file's key.
    pub running: HashMap<String, Running>,
}

/// A download on its way.
pub struct Running {
    pub abort: Option<tokio::task::AbortHandle>,
    /// When the user asked for it (0: it came by itself, not in the list).
    pub started: i64,
    /// Its row in the list (told again to a window opened later).
    pub item: Option<DownloadItem>,
}

/// What a document shown in a chat does by itself (`automaticLoad`).
pub enum Auto {
    Save(Box<Target>),
    /// Into the file cache (GIFs, protected chats).
    Cache,
    /// Programs are never downloaded by themselves.
    Never,
}

pub type Shared = Arc<Mutex<Downloads>>;

impl Downloads {
    /// Opens the account's list at `db` with the files all accounts saved at
    /// `saved`; `cache` is its message cache.
    pub fn open(db: &Path, saved: &Path, cache: PathBuf, folder: PathBuf) -> Shared {
        let store = DownloadStore::open_shared(db, saved)
            .or_else(|e| {
                error!("downloads: {e}");
                DownloadStore::open_in_memory()
            })
            .expect("sqlite in memory");
        Self::with_store(store, cache, folder)
    }

    fn with_store(store: DownloadStore, cache: PathBuf, folder: PathBuf) -> Shared {
        // Left by a run that was killed: only our own unfinished files.
        for part in store.take_parts().unwrap_or_default() {
            if part.as_os_str().to_string_lossy().ends_with(PART) {
                let _ = std::fs::remove_file(part);
            }
        }
        remember_files(
            (store
                .files(crate::app_settings::share_files())
                .unwrap_or_default()
                .into_iter())
            .map(|(key, _)| key),
        );
        Arc::new(Mutex::new(Downloads {
            store,
            folder,
            cache,
            reader: None,
            taken: HashSet::new(),
            last_started: 0,
            running: HashMap::new(),
        }))
    }

    /// `DocumentData::filepath(true)`: where the account saved the file, or
    /// (with "Share files between accounts") any of them.
    pub fn locate(&self, key: &str) -> Located {
        self.locate_in(key, crate::app_settings::share_files())
    }

    /// `DocumentData::setLocation`: a file we sent is opened from where it is.
    pub fn file_sent(&self, key: &str, path: &Path, size: u64) {
        let path = path.to_path_buf();
        if let Err(e) = self.store.put_file(key, &SavedFile { path, size }) {
            tracing::error!("the place of a sent file: {e}");
        }
    }

    fn locate_in(&self, key: &str, all: bool) -> Located {
        let own = self.store.file(key).ok().flatten();
        let shared = (all.then(|| self.store.shared_file(key).ok().flatten())).flatten();
        // The Downloads folder may have been moved with what is in it.
        let moved = |file: &SavedFile| {
            Some(SavedFile {
                path: self.folder.join(file.path.file_name()?),
                size: file.size,
            })
        };
        let known = [own.clone(), shared.clone()];
        let found = (known.iter().flatten().cloned())
            .chain(known.iter().flatten().filter_map(moved))
            .find(SavedFile::exists);
        match found {
            Some(file) => {
                if own.as_ref() != Some(&file) {
                    let _ = self.store.put_file(key, &file);
                }
                Located::Saved(file.path)
            }
            None if own.is_some() || shared.is_some() => Located::Deleted,
            None => Located::Unknown,
        }
    }

    /// The message's row: from the cache, or one shown by the search.
    pub fn message(&mut self, (peer, id): (PeerKey, i32)) -> Option<MessageRow> {
        if self.reader.is_none() {
            self.reader = Storage::open_reader(&self.cache).ok();
        }
        self.reader
            .as_ref()
            .and_then(|s| s.message(peer, id).ok().flatten())
            .filter(|row| row.raw.is_some())
            .or_else(|| remembered_message(peer, id))
    }

    /// What `key` of the message `origin` is saved as: by itself (`manual`
    /// false) only photos, videos, music and files that are not programs;
    /// never what may not be saved (`forbidsFileSave`).
    pub fn target(&mut self, key: &str, origin: (PeerKey, i32), manual: bool) -> Option<Target> {
        let row = self.message(origin)?;
        if describe::message_info(&row).noforwards || tdr_data::media::self_destructs(&row.raw) {
            return None;
        }
        let peer = self
            .reader
            .as_ref()
            .and_then(|s| s.peer(origin.0).ok().flatten());
        if peer.is_some_and(|p| describe::peer_info(&p).noforwards) {
            return None;
        }
        // Without "Show all media in Downloads folder" only files come by
        // themselves, as in tdesktop (photos and videos stay in its cache).
        let all_media = manual || crate::app_settings::all_media_in_downloads();
        let (name, size) = match tdr_data::media::of_message(&row.raw)? {
            MediaView::Photo { photo, .. } if all_media => {
                let large = photo.large()?;
                (photo.file(large).key() == key).then_some(())?;
                (dated_name("photo", ".jpg", row.date), 0)
            }
            MediaView::Document { doc, .. } => {
                (doc.file().key() == key).then_some(())?;
                let by_itself = doc.kind == DocKind::File
                    || (all_media && matches!(doc.kind, DocKind::Video | DocKind::Audio));
                let name = document_name(&doc, row.date);
                if !manual && (!by_itself || name_type(&name) == NameType::Executable) {
                    return None;
                }
                (name, doc.size.max(0) as u64)
            }
            MediaView::WebPage(page) if manual => {
                let doc = page.document.filter(|d| d.file().key() == key)?;
                (document_name(&doc, row.date), doc.size.max(0) as u64)
            }
            _ => return None,
        };
        Some(Target { name, row, size })
    }

    /// What to do with a document the rules download by themselves.
    pub fn auto(&mut self, key: &str, origin: Option<(PeerKey, i32)>) -> Auto {
        let Some(origin) = origin else {
            return Auto::Cache;
        };
        if let Some(target) = self.target(key, origin, false) {
            return Auto::Save(Box::new(target));
        }
        let program = self
            .message(origin)
            .and_then(|row| document_of(&row.raw))
            .is_some_and(|doc| {
                doc.kind == DocKind::File
                    && name_type(&document_name(&doc, 0)) == NameType::Executable
            });
        if program { Auto::Never } else { Auto::Cache }
    }

    fn item(&mut self, row: &DownloadRow) -> DownloadItem {
        let message = self.message((row.peer, row.msg_id)).and_then(|m| {
            let store = self.reader.as_ref()?;
            crate::bridge::message_items(store, row.peer, &[m]).pop()
        });
        DownloadItem {
            started: row.started,
            key: row.key.clone(),
            path: row.path.clone(),
            size: row.size,
            peer: row.peer,
            msg_id: row.msg_id,
            doc: document_of(&row.raw).map(Arc::new),
            message: message.map(Arc::new),
        }
    }

    /// A row for a download not finished yet.
    pub fn pending_item(&mut self, started: i64, key: &str, target: &Target) -> DownloadItem {
        self.item(&DownloadRow {
            started,
            key: key.to_string(),
            path: self.folder.join(&target.name),
            size: target.size,
            peer: target.row.peer,
            msg_id: target.row.id,
            raw: target.row.raw.clone(),
        })
    }

    /// Opens a file to write; `save_as`: exactly there (the dialog asked
    /// about replacing).
    pub fn begin(
        &mut self,
        key: &str,
        name: &str,
        save_as: Option<PathBuf>,
    ) -> io::Result<Writing> {
        let chosen = save_as.is_some();
        let path = match save_as {
            Some(path) => path,
            None => {
                std::fs::create_dir_all(&self.folder)?;
                free_path(&self.folder, name, |p| {
                    self.taken.contains(p) || p.exists() || part_path(p).exists()
                })
            }
        };
        let part = part_path(&path);
        let file = File::create(&part)?;
        let _ = self.store.put_part(&part);
        self.taken.insert(path.clone());
        Ok(Writing {
            key: key.to_string(),
            path,
            part,
            file,
            written: 0,
            chosen,
        })
    }

    /// The file is whole: it gets its name.
    pub fn finish(&mut self, writing: Writing) -> io::Result<SavedFile> {
        let Writing {
            key,
            path,
            part,
            file,
            written,
            chosen,
        } = writing;
        drop(file);
        // Another account finished the same file meanwhile: one copy is enough.
        if !chosen && let Located::Saved(there) = self.locate(&key) {
            let _ = std::fs::remove_file(&part);
            let _ = self.store.remove_part(&part);
            self.taken.remove(&path);
            return Ok(SavedFile {
                path: there,
                size: written,
            });
        }
        let done = std::fs::rename(&part, &path);
        self.taken.remove(&path);
        let _ = self.store.remove_part(&part);
        if let Err(e) = done {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        mark_downloaded(&path);
        let file = SavedFile {
            path,
            size: written,
        };
        if let Err(e) = self.store.put_file(&key, &file) {
            error!("downloads: {e}");
        }
        remember_files([key]);
        Ok(file)
    }

    /// Cancelled or failed: nothing is left on the disk.
    pub fn abort(&mut self, writing: Writing) {
        let Writing {
            path, part, file, ..
        } = writing;
        drop(file);
        let _ = std::fs::remove_file(&part);
        let _ = self.store.remove_part(&part);
        self.taken.remove(&path);
    }

    /// Saves a whole file.
    pub fn save(
        &mut self,
        key: &str,
        name: &str,
        save_as: Option<PathBuf>,
        bytes: &[u8],
    ) -> io::Result<SavedFile> {
        let mut writing = self.begin(key, name, save_as)?;
        if let Err(e) = writing.write(bytes) {
            self.abort(writing);
            return Err(e);
        }
        self.finish(writing)
    }

    /// Media that came by itself (or was in the file cache already): saved
    /// once, never again after the user deleted it. Its path if it is on disk.
    pub fn save_auto(
        &mut self,
        key: &str,
        origin: Option<(PeerKey, i32)>,
        bytes: &[u8],
    ) -> Option<PathBuf> {
        match self.locate(key) {
            Located::Saved(path) => return Some(path),
            Located::Deleted => return None,
            Located::Unknown => {}
        }
        let target = self.target(key, origin?, false)?;
        match self.save(key, &target.name, None, bytes) {
            Ok(file) => Some(file.path),
            Err(e) => {
                error!("save to the downloads folder: {e}");
                None
            }
        }
    }

    /// `computeNextStartDate`: unique, growing.
    pub fn next_started(&mut self) -> i64 {
        let now = chrono::Utc::now().timestamp_millis();
        self.last_started = now.max(self.last_started + 1);
        self.last_started
    }

    /// `addLoaded`: a download asked for joins the list.
    pub fn add_loaded(
        &mut self,
        started: i64,
        key: &str,
        row: &MessageRow,
        file: &SavedFile,
    ) -> Option<DownloadItem> {
        if file.size == 0 || file.size > MAX_FILE_SIZE {
            return None;
        }
        let row = DownloadRow {
            started,
            key: key.to_string(),
            path: file.path.clone(),
            size: file.size,
            peer: row.peer,
            msg_id: row.id,
            raw: row.raw.clone(),
        };
        if let Err(e) = self.store.add(&row) {
            error!("downloads: {e}");
        }
        Some(self.item(&row))
    }

    /// The Downloads list, newest first; files gone from the disk leave it
    /// (`DownloadManager::resolve`).
    pub fn list(&mut self) -> Vec<DownloadItem> {
        let mut out = Vec::new();
        for row in self.store.list().unwrap_or_default() {
            let file = SavedFile {
                path: row.path.clone(),
                size: row.size,
            };
            if file.exists() {
                out.push(self.item(&row));
            } else {
                let _ = self.store.remove(row.started);
            }
        }
        out
    }

    /// "Delete from disk" (`DownloadManager::deleteFiles`): only files of the
    /// list, only as they were saved.
    pub fn delete(&mut self, started: &[i64]) {
        for row in self.store.list().unwrap_or_default() {
            if !started.contains(&row.started) {
                continue;
            }
            let file = SavedFile {
                path: row.path.clone(),
                size: row.size,
            };
            if file.exists()
                && let Err(e) = std::fs::remove_file(&row.path)
            {
                error!("delete a download: {e}");
                continue;
            }
            let _ = self.store.remove(row.started);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tdr-downloads-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn downloads(dir: &Path) -> Shared {
        Downloads::with_store(
            DownloadStore::open_in_memory().unwrap(),
            dir.join("no-cache.sqlite"),
            dir.join("out"),
        )
    }

    #[test]
    fn names_are_plain_file_names() {
        assert_eq!(safe_name("../../a\\b:c.txt"), ".._.._a_b_c.txt");
        assert_eq!(safe_name("nul.txt"), "_nul.txt");
        assert_eq!(safe_name("com1"), "_com1");
        assert_eq!(safe_name("company.txt"), "company.txt");
        assert_eq!(safe_name("a.lnk"), "a.lnk.download");
        assert_eq!(safe_name("a.lnk. "), "a.lnk.download");
        assert_eq!(safe_name("Fil\u{202e}gepj.exe"), "Fil_gepj.exe");
        let long = safe_name(&format!("{}.zip", "я".repeat(400)));
        assert!(long.ends_with(".zip") && long.encode_utf16().count() <= 205);
    }

    #[test]
    fn name_types() {
        assert_eq!(name_type("setup.EXE"), NameType::Executable);
        assert_eq!(name_type("a.tar.gz"), NameType::Known);
        assert_eq!(name_type("noext"), NameType::Other);
        assert_eq!(name_type("dir.exe/file.pdf"), NameType::Known);
    }

    #[test]
    fn same_names_get_numbers() {
        let dir = temp("numbers");
        let d = downloads(&dir);
        let mut d = d.lock().unwrap();
        let a = d.save("doc:1", "a.tar.gz", None, b"one").unwrap();
        let b = d.save("doc:2", "a.tar.gz", None, b"two").unwrap();
        assert_eq!(a.path, dir.join("out").join("a.tar.gz"));
        assert_eq!(b.path, dir.join("out").join("a.tar (2).gz"));
        // One being written holds its name too.
        let w = d.begin("doc:3", "a.tar.gz", None).unwrap();
        let w2 = d.begin("doc:4", "a.tar.gz", None).unwrap();
        assert_ne!(w.path, w2.path);
        let part = w.part.clone();
        assert!(part.exists());
        d.abort(w);
        d.abort(w2);
        assert!(!part.exists());
        assert_eq!(d.locate("doc:1"), Located::Saved(a.path.clone()));
        std::fs::remove_file(&a.path).unwrap();
        assert_eq!(d.locate("doc:1"), Located::Deleted);
        // A deleted file is not put back by itself.
        assert_eq!(d.save_auto("doc:1", None, b"one"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn accounts_use_one_file() {
        let dir = temp("accounts");
        std::fs::create_dir_all(&dir).unwrap();
        let open = |n: u32| Downloads {
            store: DownloadStore::open_shared(dir.join(format!("{n}.db")), dir.join("all.db"))
                .unwrap(),
            folder: dir.join("out"),
            cache: dir.join("no-cache.sqlite"),
            reader: None,
            taken: HashSet::new(),
            last_started: 0,
            running: HashMap::new(),
        };
        let (mut one, two) = (open(1), open(2));
        let file = one.save("doc:1", "a.txt", None, b"one").unwrap();
        // Not shared: the second account knows nothing of it.
        assert_eq!(two.locate_in("doc:1", false), Located::Unknown);
        assert_eq!(
            two.locate_in("doc:1", true),
            Located::Saved(file.path.clone())
        );
        // Used once, it stays the second one's too, whatever the first does.
        assert_eq!(
            two.locate_in("doc:1", false),
            Located::Saved(file.path.clone())
        );
        // Deleted from the disk: gone for both, not downloaded by itself.
        std::fs::remove_file(&file.path).unwrap();
        assert_eq!(one.locate_in("doc:1", true), Located::Deleted);
        assert_eq!(two.locate_in("doc:1", true), Located::Deleted);
        drop((one, two));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_copy_of_a_file() {
        let dir = temp("copies");
        let d = downloads(&dir);
        let mut d = d.lock().unwrap();
        // Two downloads of one file (two accounts): the second gives way.
        let mut one = d.begin("doc:1", "a.txt", None).unwrap();
        let mut two = d.begin("doc:1", "a.txt", None).unwrap();
        one.write(b"one").unwrap();
        two.write(b"one").unwrap();
        let one = d.finish(one).unwrap();
        assert_eq!(d.finish(two).unwrap(), one);
        assert_eq!(std::fs::read_dir(dir.join("out")).unwrap().count(), 1);
        // The folder moved: its files are found at the new place.
        std::fs::rename(dir.join("out"), dir.join("moved")).unwrap();
        d.folder = dir.join("moved");
        assert_eq!(
            d.locate("doc:1"),
            Located::Saved(dir.join("moved").join("a.txt"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_listed_untouched_files_are_deleted() {
        let dir = temp("delete");
        let d = downloads(&dir);
        let mut d = d.lock().unwrap();
        let row = |id| MessageRow {
            peer: PeerKey::user(1),
            id,
            date: 0,
            from: None,
            out: false,
            text: String::new(),
            raw: None,
        };
        let a = d.save("doc:1", "a.txt", None, b"one").unwrap();
        let b = d.save("doc:2", "b.txt", None, b"two").unwrap();
        let (s1, s2) = (d.next_started(), d.next_started());
        assert!(s2 > s1);
        d.add_loaded(s1, "doc:1", &row(1), &a);
        d.add_loaded(s2, "doc:2", &row(2), &b);
        // Replaced by the user with something else: not ours to delete.
        std::fs::write(&a.path, b"the user's own text").unwrap();
        d.delete(&[s1, s2]);
        assert!(a.path.exists() && !b.path.exists());
        assert!(d.list().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
