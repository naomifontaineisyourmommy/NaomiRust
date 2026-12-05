//! On-device speech recognition's models and choices, shared by every
//! account (tdesktop's `Speech::Catalog`, `Speech::Store` and
//! `speech_settings`): the server's list of models
//! (`messages.getTranscriptionModels`, cached in `data/speech/list`, asked for
//! again daily), the files in `data/speech` (each with its `.id` sidecar),
//! their downloads with progress, the loaded recognizers and the language
//! identifier, and the Transcription box's choices
//! (`data/speech/settings.txt`).
//!
//! The list and the downloads go through the active account's client (the
//! catalog's `source`), which its data thread hands over (`attach`). The UI
//! reads the state when it paints; changes ask for a repaint.
//!
//! One intended difference: "Voice message transcription" is "On device"
//! until Cloud-based is chosen (tdesktop's `speech.voice_cloud` defaults to
//! true, so Premium users get the cloud).

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use tdr_api::Client;
use tdr_speech::rules::{
    self, Document, Entry, EntryKind, InstalledEntry, ListStamps, ListedEntry, ModelList,
};
use tdr_speech::{Engine, Identifier};

const VAD_KEY: &str = "silero-vad";
const LID_KEY: &str = "tinylid";
const VAD_NAME: &str = "silero_vad.onnx";
const LID_NAME: &str = "tinylid.bin";
const ID_SUFFIX: &str = ".id";
const STAGING_SUFFIX: &str = ".new";
/// `kRecordFormat`, `kMaxRecordSize`, `kMaxSidecarSize`.
const RECORD_FORMAT: u32 = 4;
const MAX_RECORD_SIZE: usize = 4 * 1024 * 1024;
const MAX_SIDECAR_SIZE: u64 = 64 * 1024;
/// `kLanguageIdentifierCheck`: the identifier asks for the list again when it
/// is older than an hour.
const LANGUAGE_IDENTIFIER_CHECK: i64 = 3600 * 1000;

/// Where the models are.
pub fn folder() -> PathBuf {
    crate::data_dir().join("speech")
}

fn list_path() -> PathBuf {
    folder().join("list")
}

fn settings_path() -> PathBuf {
    folder().join("settings.txt")
}

fn wall_now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// `AppVersion` as tdesktop counts it (7005001 for 7.5.1).
fn app_version() -> i32 {
    let mut parts = env!("CARGO_PKG_VERSION")
        .split('.')
        .map(|p| p.parse::<i32>().unwrap_or(0));
    let (a, b, c) = (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    );
    a * 1_000_000 + b * 1000 + c
}

/// A download's bytes so far and in all (`Speech::Progress`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub ready: i64,
    pub total: i64,
}

/// The choices of the Transcription box (`speech.*` prefs).
#[derive(Clone, Debug)]
struct Prefs {
    live_text: bool,
    voice_cloud: bool,
    languages: Vec<String>,
    variants: BTreeMap<String, String>,
    /// `speech.last_language`: the language live text was last sure of.
    last_language: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            live_text: true,
            voice_cloud: false,
            languages: Vec::new(),
            variants: BTreeMap::new(),
            last_language: String::new(),
        }
    }
}

impl Prefs {
    fn parse(text: &str) -> Self {
        let mut prefs = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "live_text" => prefs.live_text = value != "0",
                "voice_cloud" => prefs.voice_cloud = value == "1",
                "last_language" => prefs.last_language = value.to_string(),
                "languages" => {
                    prefs.languages = value
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                }
                _ => {
                    if let Some(base) = key.strip_prefix("variant.") {
                        prefs.variants.insert(base.to_string(), value.to_string());
                    }
                }
            }
        }
        prefs
    }

    fn serialize(&self) -> String {
        let mut out = format!(
            "live_text={}\nvoice_cloud={}\nlanguages={}\nlast_language={}\n",
            u8::from(self.live_text),
            u8::from(self.voice_cloud),
            self.languages.join(","),
            self.last_language,
        );
        for (base, code) in &self.variants {
            out += &format!("variant.{base}={code}\n");
        }
        out
    }
}

/// The cached list (`Catalog::Record`).
#[derive(Clone, Debug, Default)]
struct Record {
    blob: Vec<u8>,
    fetched_at: i64,
    app_version: i32,
    library_version: i32,
}

impl Record {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let take = |at: &mut usize, n: usize| -> Option<&[u8]> {
            let slice = bytes.get(*at..*at + n)?;
            *at += n;
            Some(slice)
        };
        let mut at = 0;
        let format = u32::from_le_bytes(take(&mut at, 4)?.try_into().ok()?);
        let fetched_at = i64::from_le_bytes(take(&mut at, 8)?.try_into().ok()?);
        let app_version = i32::from_le_bytes(take(&mut at, 4)?.try_into().ok()?);
        let library_version = i32::from_le_bytes(take(&mut at, 4)?.try_into().ok()?);
        let blob = bytes[at..].to_vec();
        (format == RECORD_FORMAT && fetched_at > 0).then_some(Self {
            blob,
            fetched_at,
            app_version,
            library_version,
        })
    }

    fn serialize(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20 + self.blob.len());
        out.extend_from_slice(&RECORD_FORMAT.to_le_bytes());
        out.extend_from_slice(&self.fetched_at.to_le_bytes());
        out.extend_from_slice(&self.app_version.to_le_bytes());
        out.extend_from_slice(&self.library_version.to_le_bytes());
        out.extend_from_slice(&self.blob);
        out
    }

    fn listed(&self) -> Vec<ListedEntry> {
        let Some(models) = tdr_data::speech_models::parse_models(&self.blob) else {
            return Vec::new();
        };
        tdr_data::speech_models::listed_models(&models)
            .into_iter()
            .map(|m| ListedEntry {
                codes: m.codes,
                document: Document {
                    id: m.id as u64,
                    access_hash: m.access_hash as u64,
                    file_reference: m.file_reference,
                    size: m.size,
                    dc_id: m.dc_id,
                },
                version: m.version,
            })
            .collect()
    }
}

/// An account's client the list and the downloads may use.
struct Source {
    client: Client,
    runtime: tokio::runtime::Handle,
    premium: bool,
    /// The app config's `speech_to_text` once known.
    gate: Option<String>,
}

/// A document being downloaded (`Store::Loader`).
struct Loader {
    entry: Entry,
    ready: i64,
    cancel: Arc<AtomicBool>,
    serial: u64,
    /// Its file reference was asked for again once.
    refreshed: bool,
}

struct Part {
    key: String,
    id: u64,
    size: i64,
    finished: bool,
}

type Waiter = Box<dyn FnOnce(bool) + Send>;

/// A model being downloaded with its VAD (`Store::Download`).
struct Download {
    parts: Vec<Part>,
    waiters: Vec<Waiter>,
}

/// Loaded files' ids: a model is loaded again when they change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Ids {
    model: u64,
    vad: u64,
}

struct State {
    demo: bool,
    prefs: Prefs,
    record: Record,
    listed: Vec<ListedEntry>,
    installed: Vec<InstalledEntry>,
    list: ModelList,
    sources: HashMap<u32, Source>,
    active: u32,
    requesting: bool,
    /// No request before this (wall ms): `kListRequestInterval` or a flood wait.
    guard_until: i64,
    explicit: bool,
    /// Waiting for the list asked for again: `true` when it came.
    list_waiters: Vec<Waiter>,
    /// Wakes the catalog's loop (an explicit refresh, a new source).
    wake: Arc<tokio::sync::Notify>,
    loop_token: u64,
    downloads: BTreeMap<String, Download>,
    loaders: HashMap<u64, Loader>,
    serial: u64,
    recognizers: HashMap<String, (Ids, Arc<Engine>)>,
    identifier: Option<(u64, Arc<Identifier>)>,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn state() -> MutexGuard<'static, State> {
    STATE
        .get_or_init(|| Mutex::new(State::new(false)))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Something shown changed: paint again.
fn changed() {
    crate::repaint::after_ms(0);
}

impl State {
    fn new(demo: bool) -> Self {
        Self {
            demo,
            prefs: Prefs::default(),
            record: Record::default(),
            listed: Vec::new(),
            installed: Vec::new(),
            list: ModelList::default(),
            sources: HashMap::new(),
            active: 1,
            requesting: false,
            guard_until: 0,
            explicit: false,
            list_waiters: Vec::new(),
            wake: Arc::new(tokio::sync::Notify::new()),
            loop_token: 0,
            downloads: BTreeMap::new(),
            loaders: HashMap::new(),
            serial: 0,
            recognizers: HashMap::new(),
            identifier: None,
        }
    }

    fn source(&self) -> Option<&Source> {
        self.sources.get(&self.active)
    }

    /// `Catalog::rebuild`: no source, no models.
    fn rebuild(&mut self) {
        self.list = if self.source().is_some() || self.demo {
            rules::build_model_list(&self.listed, &self.installed)
        } else {
            ModelList::default()
        };
    }

    /// `Catalog::supported`.
    fn supported(&self) -> bool {
        if self.demo {
            return !self.list.empty();
        }
        let Some(source) = self.source() else {
            return false;
        };
        if self.list.empty() {
            return false;
        }
        match source.gate.as_deref() {
            Some("enabled") => true,
            Some("premium") => source.premium,
            _ => false,
        }
    }

    fn premium(&self) -> bool {
        self.source().is_some_and(|s| s.premium)
    }

    /// `AutoDownload`: voice messages download by themselves in private
    /// chats (the defaults: 8 MB).
    fn auto_download(&self) -> bool {
        use tdr_data::auto_download::{Source as From, Type, bytes_limit};
        bytes_limit(From::User, Type::VoiceMessage) > 0
    }

    fn installed_entry(&self, key: &str) -> Option<&InstalledEntry> {
        self.installed
            .iter()
            .find(|e| rules::set_key(&e.codes) == key)
    }

    /// `Store::installedIds`: a recognizer needs the VAD too.
    fn installed_ids(&self, key: &str) -> Ids {
        let Some(model) = self.installed_entry(key) else {
            return Ids::default();
        };
        if rules::kind_of(key) != EntryKind::Recognizer {
            return Ids {
                model: model.document.id,
                vad: 0,
            };
        }
        match self.installed_entry(VAD_KEY) {
            Some(vad) => Ids {
                model: model.document.id,
                vad: vad.document.id,
            },
            None => Ids::default(),
        }
    }

    fn downloaded(&self, key: &str) -> bool {
        self.installed_ids(key).model != 0
    }

    /// `Store::wanted`: what to download for a key (with the VAD), `None`
    /// when the list doesn't have it.
    fn wanted(&self, key: &str, update: bool) -> Option<Vec<Entry>> {
        let mut result = Vec::new();
        let mut add = |listed: Option<&Entry>, installed: Option<&InstalledEntry>| match listed {
            None => installed.is_some(),
            Some(listed) => {
                if installed.is_none_or(|i| update && i.document.id != listed.document.id) {
                    result.push(listed.clone());
                }
                true
            }
        };
        let ok = add(self.list.entry(key), self.installed_entry(key))
            && (rules::kind_of(key) != EntryKind::Recognizer
                || add(self.list.vad_entry(), self.installed_entry(VAD_KEY)));
        ok.then_some(result)
    }

    fn update_available(&self, key: &str) -> bool {
        self.downloaded(key) && self.wanted(key, true).is_some_and(|e| !e.is_empty())
    }

    fn progress(&self, key: &str) -> Progress {
        let Some(download) = self.downloads.get(key) else {
            return Progress::default();
        };
        let mut result = Progress::default();
        for part in &download.parts {
            result.total += part.size;
            result.ready += if part.finished {
                part.size
            } else {
                self.loaders
                    .get(&part.id)
                    .filter(|l| l.entry.key == part.key)
                    .map_or(0, |l| l.ready)
            };
        }
        result
    }

    /// `Store::usable`.
    fn usable(&self) -> bool {
        self.supported()
            && (self.auto_download() || self.list.models.iter().any(|m| self.downloaded(&m.key)))
    }

    /// `EnabledLanguages`: the chosen ones whose model is downloaded.
    fn enabled_languages(&self) -> Vec<String> {
        self.prefs
            .languages
            .iter()
            .filter(|base| {
                self.list
                    .model(base)
                    .is_some_and(|m| self.downloaded(&m.key))
            })
            .cloned()
            .collect()
    }

    fn save_prefs(&self) {
        if self.demo {
            return;
        }
        let _ = std::fs::create_dir_all(folder());
        if let Err(e) = tdr_api::write_atomic(&settings_path(), self.prefs.serialize().as_bytes()) {
            tracing::warn!("speech settings: {e}");
        }
    }
}

/// Reads what is on disk: the files (`Store::scan`), the cached list and the
/// choices. The demo gets a made-up list and keeps everything in memory.
pub fn init(demo: bool) {
    let mut s = State::new(demo);
    if demo {
        s.listed = demo_list();
        s.installed = Vec::new();
    } else {
        s.prefs = std::fs::read_to_string(settings_path())
            .map(|t| Prefs::parse(&t))
            .unwrap_or_default();
        s.installed = scan();
        if let Ok(bytes) = std::fs::read(list_path()) {
            match (bytes.len() <= MAX_RECORD_SIZE)
                .then(|| Record::parse(&bytes))
                .flatten()
            {
                Some(record) => {
                    s.listed = record.listed();
                    s.record = record;
                }
                None => tracing::warn!("speech: the model list cache is malformed"),
            }
        }
    }
    s.rebuild();
    let _ = STATE.set(Mutex::new(s));
}

fn is_payload_name(name: &str) -> bool {
    name == VAD_NAME || name == LID_NAME || name.ends_with(".tzf")
}

fn is_temporary_name(name: &str) -> bool {
    name.ends_with(".download")
        || name.ends_with(".part")
        || name.ends_with(STAGING_SUFFIX)
        || name.ends_with(".tmp")
}

fn payload_name(entry: &Entry) -> String {
    match entry.kind {
        EntryKind::Vad => VAD_NAME.into(),
        EntryKind::LanguageIdentifier => LID_NAME.into(),
        EntryKind::Recognizer => rules::model_file_name(&entry.codes),
    }
}

/// `SpareName`: "en-ca.tzf" names both ["en-ca"] and ["en", "ca"].
fn spare_name(codes: &[String]) -> String {
    codes.join("+") + "+.tzf"
}

/// `Describes`: a file's name fits its sidecar's codes.
fn describes(name: &str, key: &str) -> bool {
    let kind = rules::kind_of(key);
    if kind != EntryKind::Recognizer {
        return match kind {
            EntryKind::Vad => name == VAD_NAME,
            _ => name == LID_NAME,
        };
    }
    let Some(stem) = name.strip_suffix(".tzf") else {
        return false;
    };
    let spare = stem.ends_with('+');
    let joined = stem.strip_suffix('+').unwrap_or(stem).to_lowercase();
    let parsed = |separator: char| {
        let mut codes: Vec<&str> = joined.split(separator).collect();
        codes.sort();
        codes.join(",")
    };
    !joined.is_empty() && (parsed('+') == key || (!spare && parsed('-') == key))
}

/// `ParseSidecar`: "id size codes name".
fn parse_sidecar(name: &str, text: &str) -> Option<InstalledEntry> {
    let fields: Vec<&str> = text.split(' ').collect();
    if fields.len() != 4 || fields[3] != name {
        return None;
    }
    let id: u64 = fields[0].parse().ok()?;
    let size: i64 = fields[1].parse().ok()?;
    let codes: Vec<String> = fields[2].split(',').map(str::to_string).collect();
    let ok = id != 0
        && size > 0
        && size <= rules::MAX_DOCUMENT_SIZE
        && codes.iter().all(|c| rules::is_safe_code(c))
        && describes(name, &rules::set_key(&codes));
    ok.then(|| InstalledEntry {
        codes,
        file_codes: Vec::new(),
        file_name: name.to_string(),
        document: Document {
            id,
            size,
            ..Default::default()
        },
    })
}

/// `WriteMetadata`: written next to it, then renamed over it.
fn write_metadata(path: &std::path::Path, bytes: &[u8]) -> bool {
    tdr_api::write_atomic(path, bytes).is_ok()
}

fn write_sidecar(name: &str, entry: &Entry) -> bool {
    let line = format!(
        "{} {} {} {}",
        entry.document.id,
        entry.document.size,
        entry.codes.join(","),
        name
    );
    write_metadata(
        &folder().join(format!("{name}{ID_SUFFIX}")),
        line.as_bytes(),
    )
}

/// `Store::scan`: payloads with a valid sidecar; temporary files and
/// payloads without one go.
fn scan() -> Vec<InstalledEntry> {
    let dir = folder();
    let Ok(read) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let names: Vec<String> = read
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    let mut result = Vec::new();
    for name in &names {
        if is_temporary_name(name) {
            let _ = std::fs::remove_file(dir.join(name));
            continue;
        } else if !is_payload_name(name) {
            continue;
        }
        let sidecar = format!("{name}{ID_SUFFIX}");
        let text = if names.contains(&sidecar) {
            let Ok(file) = std::fs::File::open(dir.join(&sidecar)) else {
                continue;
            };
            let mut text = String::new();
            if file
                .take(MAX_SIDECAR_SIZE)
                .read_to_string(&mut text)
                .is_err()
            {
                continue;
            }
            text
        } else {
            String::new()
        };
        match parse_sidecar(name, &text) {
            Some(entry) => result.push(entry),
            None => {
                let _ = std::fs::remove_file(dir.join(&sidecar));
                let _ = std::fs::remove_file(dir.join(name));
            }
        }
    }
    result
}

/// `Unpack`: the downloaded file, gunzipped when it is gzipped.
fn unpack(from: &std::path::Path, to: &std::path::Path, size: i64) -> bool {
    let result = (|| -> std::io::Result<bool> {
        let mut input = std::fs::File::open(from)?;
        if input.metadata()?.len() as i64 != size {
            return Ok(false);
        }
        let mut head = [0u8; 2];
        let gzipped = input.read_exact(&mut head).is_ok() && head == [0x1f, 0x8b];
        drop(input);
        let input = std::io::BufReader::new(std::fs::File::open(from)?);
        let mut output = std::fs::File::create(to)?;
        let limit = rules::MAX_DOCUMENT_SIZE as u64;
        let written = if gzipped {
            std::io::copy(
                &mut flate2::read::MultiGzDecoder::new(input).take(limit + 1),
                &mut output,
            )?
        } else {
            std::io::copy(&mut input.take(limit + 1), &mut output)?
        };
        output.flush()?;
        output.sync_all()?;
        Ok(written > 0 && written <= limit)
    })()
    .unwrap_or(false);
    let _ = std::fs::remove_file(from);
    if !result {
        let _ = std::fs::remove_file(to);
    }
    result
}

// ---------------------------------------------------------------------------
// Sources and the catalog.

/// An account's data thread hands over its client (and the runtime it runs
/// on) once it is connected; the catalog uses the active account's.
pub fn attach(account: u32, client: Client, premium: bool) {
    let runtime = tokio::runtime::Handle::current();
    {
        let mut s = state();
        if s.demo {
            return;
        }
        s.sources.insert(
            account,
            Source {
                client: client.clone(),
                runtime: runtime.clone(),
                premium,
                gate: None,
            },
        );
        if s.active == account {
            s.rebuild();
            start_loop(&mut s);
        }
    }
    // The gate, once per connection.
    runtime.spawn(async move {
        match tdr_data::speech_models::speech_to_text(&client).await {
            Ok(gate) => {
                let mut s = state();
                if let Some(source) = s.sources.get_mut(&account) {
                    source.gate = Some(gate);
                }
                drop(s);
                changed();
            }
            Err(e) => tracing::warn!("speech: app config: {e}"),
        }
    });
}

/// The account's data thread is gone.
pub fn detach(account: u32) {
    let mut s = state();
    if s.sources.remove(&account).is_some() && s.active == account {
        source_changed(s);
    }
}

/// Which account is shown (`Domain::active`).
pub fn set_active(account: u32) {
    let mut s = state();
    if s.active != account {
        s.active = account;
        source_changed(s);
    }
}

pub fn set_premium(account: u32, premium: bool) {
    let mut s = state();
    let Some(source) = s.sources.get_mut(&account) else {
        return;
    };
    if source.premium != premium {
        source.premium = premium;
        drop(s);
        changed();
    }
}

/// `Catalog::selectSource`: the downloads of the previous one stop.
fn source_changed(mut s: MutexGuard<'static, State>) {
    s.requesting = false;
    let pending = reset(&mut s);
    s.rebuild();
    let waiters = std::mem::take(&mut s.list_waiters);
    start_loop(&mut s);
    drop(s);
    for waiter in waiters {
        waiter(false);
    }
    fail_all(pending);
    changed();
}

/// The catalog's timer (`Catalog::check`) on the source's runtime.
fn start_loop(s: &mut State) {
    s.loop_token += 1;
    let token = s.loop_token;
    let Some(source) = s.source() else {
        return;
    };
    let wake = s.wake.clone();
    source.runtime.spawn(async move {
        loop {
            let delay = {
                let mut s = state();
                if s.loop_token != token {
                    return;
                }
                let now = wall_now();
                let due = if s.explicit || !s.list_waiters.is_empty() {
                    now
                } else {
                    rules::list_refresh_at(
                        ListStamps {
                            fetched_at: s.record.fetched_at,
                            app_version: s.record.app_version,
                            library_version: s.record.library_version,
                            empty: s.list.empty(),
                        },
                        app_version(),
                        tdr_speech::library_version(),
                        now,
                    )
                };
                let delay = (due - now).max(s.guard_until - now);
                if delay <= 0 && !s.requesting {
                    send(&mut s);
                    rules::LIST_REQUEST_INTERVAL
                } else {
                    delay.clamp(1000, rules::LIST_REFRESH)
                }
            };
            tokio::select! {
                () = tokio::time::sleep(std::time::Duration::from_millis(delay as u64)) => {}
                () = wake.notified() => {}
            }
        }
    });
}

/// `Catalog::send`.
fn send(s: &mut State) {
    let Some(source) = s.source() else {
        return;
    };
    let client = source.client.clone();
    let runtime = source.runtime.clone();
    let account = s.active;
    s.requesting = true;
    s.guard_until = wall_now() + rules::LIST_REQUEST_INTERVAL;
    runtime.spawn(async move {
        let version = tdr_speech::library_version();
        let result = tdr_data::speech_models::transcription_models(&client, version).await;
        let mut s = state();
        if s.active != account || !s.requesting {
            return;
        }
        s.requesting = false;
        s.explicit = false;
        match result {
            Ok((blob, _)) => {
                let waiters = received(&mut s, blob);
                drop(s);
                for waiter in waiters {
                    waiter(true);
                }
                changed();
            }
            Err(e) => {
                tracing::warn!("speech: model list request failed: {e}");
                let (temporary, flood) = match &e {
                    tdr_data::Error::Api(tdr_api::Error::Rpc(rpc)) => (
                        rpc.code == 420 || rpc.code >= 500 || rpc.code == 401,
                        rpc.is("FLOOD_WAIT").then(|| {
                            rpc.message
                                .rsplit('_')
                                .next()
                                .and_then(|n| n.parse::<i64>().ok())
                                .unwrap_or(0)
                        }),
                    ),
                    _ => (true, None),
                };
                if !temporary {
                    // An empty list: nothing on device (`received(empty)`).
                    use tdr_data::tdr_tl::Serializable;
                    let empty = Vec::<tdr_data::tdr_tl::enums::TranscriptionModel>::new();
                    let waiters = received(&mut s, empty.to_bytes());
                    drop(s);
                    for waiter in waiters {
                        waiter(true);
                    }
                    changed();
                    return;
                }
                if let Some(seconds) = flood {
                    s.guard_until = s.guard_until.max(wall_now() + seconds * 1000);
                }
                let waiters = std::mem::take(&mut s.list_waiters);
                drop(s);
                for waiter in waiters {
                    waiter(false);
                }
                changed();
            }
        }
    });
}

/// `Catalog::received`: kept, written, and the waiting downloads restart
/// with the fresh file references (`Store::answered`): the waiters are
/// returned, to be called once the lock is let go.
#[must_use]
fn received(s: &mut State, blob: Vec<u8>) -> Vec<Waiter> {
    s.record = Record {
        blob,
        fetched_at: wall_now(),
        app_version: app_version(),
        library_version: tdr_speech::library_version(),
    };
    s.listed = s.record.listed();
    let bytes = s.record.serialize();
    if bytes.len() > MAX_RECORD_SIZE
        || std::fs::create_dir_all(folder()).is_err()
        || !write_metadata(&list_path(), &bytes)
    {
        tracing::warn!("speech: could not write the model list cache");
    }
    s.rebuild();
    check_language_identifier(s);
    std::mem::take(&mut s.list_waiters)
}

/// `Catalog::refresh` (the Transcription box opens).
pub fn refresh() {
    let mut s = state();
    if s.source().is_some() && !s.requesting && wall_now() >= s.guard_until {
        s.explicit = true;
        s.wake.notify_one();
    }
}

/// `Catalog::refreshReferences`: the list again, `done(fresh)` (given back
/// without a source).
fn refresh_list(s: &mut State, done: Waiter) -> Result<(), Waiter> {
    if s.source().is_none() {
        return Err(done);
    }
    s.list_waiters.push(done);
    s.wake.notify_one();
    Ok(())
}

// ---------------------------------------------------------------------------
// Downloads.

/// `Clash`: the same key with another document, or the reverse.
fn clash(a: &Entry, b: &Entry) -> bool {
    (a.key == b.key) != (a.document.id == b.document.id)
}

fn clashes(s: &State, entry: &Entry) -> bool {
    s.loaders.values().any(|l| clash(entry, &l.entry))
}

/// `Store::startDownload`.
fn start_download(s: &mut State, key: &str, entries: Vec<Entry>, done: Option<Waiter>) {
    let has_source = s.source().is_some() || s.demo;
    let joins = |download: &Download| {
        entries.iter().all(|entry| {
            download
                .parts
                .iter()
                .any(|p| p.key == entry.key && p.id == entry.document.id)
        })
    };
    let started = if let Some(download) = s.downloads.get(key) {
        joins(download)
    } else if has_source
        && !entries.is_empty()
        && !entries
            .iter()
            .any(|e| clashes(s, e) || entries.iter().any(|o| clash(e, o)))
        && (s.demo || std::fs::create_dir_all(folder()).is_ok())
    {
        let parts = entries
            .iter()
            .map(|e| Part {
                key: e.key.clone(),
                id: e.document.id,
                size: e.document.size,
                finished: false,
            })
            .collect();
        s.downloads.insert(
            key.to_string(),
            Download {
                parts,
                waiters: Vec::new(),
            },
        );
        for entry in &entries {
            start_loader(s, entry.clone(), false);
        }
        changed();
        true
    } else {
        false
    };
    match (started, done) {
        (true, Some(done)) => {
            if let Some(d) = s.downloads.get_mut(key) {
                d.waiters.push(done);
            }
        }
        (false, Some(done)) => done(false),
        _ => {}
    }
}

/// `Store::startLoader`: the document to `<id>-<serial>.download`, then
/// unpacked to `.part`.
fn start_loader(s: &mut State, entry: Entry, refreshed: bool) {
    let id = entry.document.id;
    if s.loaders.contains_key(&id) {
        return;
    }
    s.serial += 1;
    let serial = s.serial;
    let cancel = Arc::new(AtomicBool::new(false));
    s.loaders.insert(
        id,
        Loader {
            entry: entry.clone(),
            ready: 0,
            cancel: cancel.clone(),
            serial,
            refreshed,
        },
    );
    if s.demo {
        demo_loader(entry, serial, cancel);
        return;
    }
    let Some(source) = s.source() else {
        return;
    };
    let client = source.client.clone();
    source.runtime.spawn(async move {
        let dir = folder();
        let download = dir.join(format!("{id}-{serial}.download"));
        let part = dir.join(format!("{id}-{serial}.part"));
        let model = tdr_data::speech_models::ListedModel {
            codes: entry.codes.clone(),
            id: id as i64,
            access_hash: entry.document.access_hash as i64,
            file_reference: entry.document.file_reference.clone(),
            size: entry.document.size,
            dc_id: entry.document.dc_id,
            version: entry.version,
        };
        let mut last = std::time::Instant::now();
        let mut progress = |ready: i64| {
            // At most ten repaints a second.
            if last.elapsed().as_millis() >= 100 {
                last = std::time::Instant::now();
                progressed(id, serial, ready);
            }
        };
        let result = tdr_data::speech_models::download_model(
            &client,
            &model,
            &download,
            &mut progress,
            &cancel,
        )
        .await;
        match result {
            Ok(()) => {
                progressed(id, serial, entry.document.size);
                let size = entry.document.size;
                let ok = tokio::task::spawn_blocking(move || unpack(&download, &part, size))
                    .await
                    .unwrap_or(false);
                unpacked(id, serial, ok);
            }
            Err(e) => {
                let reference = tdr_data::media::is_file_reference_error(&e);
                if !cancel.load(Ordering::Relaxed) {
                    tracing::warn!("speech: download of {id} failed: {e}");
                }
                failed(id, serial, reference);
            }
        }
    });
}

fn progressed(id: u64, serial: u64, ready: i64) {
    let mut s = state();
    if let Some(loader) = s.loaders.get_mut(&id).filter(|l| l.serial == serial)
        && ready > loader.ready
    {
        loader.ready = ready.min(loader.entry.document.size);
        drop(s);
        changed();
    }
}

/// `Store::unpacked`: installed under its name with a sidecar.
fn unpacked(id: u64, serial: u64, ok: bool) {
    let mut s = state();
    if !s.loaders.get(&id).is_some_and(|l| l.serial == serial) {
        let _ = std::fs::remove_file(folder().join(format!("{id}-{serial}.part")));
        return;
    }
    let entry = s.loaders.remove(&id).map(|l| l.entry).unwrap();
    let part = folder().join(format!("{id}-{serial}.part"));
    let installed = ok && finalize(&mut s, &entry, &part);
    if !installed {
        tracing::warn!("speech: could not install {id}");
        let _ = std::fs::remove_file(&part);
    }
    settle(s, &entry.key, id, installed, ok);
}

/// `Store::failed`: a stale file reference asks for the list again once and
/// restarts with the fresh one.
fn failed(id: u64, serial: u64, reference: bool) {
    let mut s = state();
    let Some(loader) = s.loaders.get(&id).filter(|l| l.serial == serial) else {
        return;
    };
    let key = loader.entry.key.clone();
    let retry = reference && !loader.refreshed && !loader.cancel.load(Ordering::Relaxed);
    s.loaders.remove(&id);
    if retry {
        // Keeps the download's row: its part starts again with the new list.
        let asked = refresh_list(
            &mut s,
            Box::new(move |fresh| {
                let mut s = state();
                let offered = s
                    .list
                    .entries
                    .iter()
                    .find(|e| !e.superseded && e.key == key && e.document.id == id)
                    .cloned();
                match offered.filter(|e| fresh && !clashes(&s, e)) {
                    Some(entry)
                        if s.downloads
                            .values()
                            .any(|d| d.parts.iter().any(|p| p.id == id)) =>
                    {
                        start_loader(&mut s, entry, true);
                    }
                    _ => settle(s, &key, id, false, false),
                }
            }),
        );
        match asked {
            Ok(()) => return,
            Err(done) => {
                drop(s);
                done(false);
                return;
            }
        }
    }
    settle(s, &key, id, false, false);
}

/// `Store::finalize`: the part renamed to its payload name, the sidecar
/// written, the installed list updated.
fn finalize(s: &mut State, entry: &Entry, part: &std::path::Path) -> bool {
    let dir = folder();
    let existing = s
        .installed
        .iter()
        .position(|i| rules::set_key(&i.codes) == entry.key);
    let taken = |name: &str| {
        s.installed
            .iter()
            .any(|i| i.file_name.eq_ignore_ascii_case(name))
    };
    let added = existing.is_none() && entry.kind == EntryKind::Recognizer;
    let mut name =
        existing.map_or_else(|| payload_name(entry), |i| s.installed[i].file_name.clone());
    if added && taken(&name) {
        name = spare_name(&entry.codes);
        if taken(&name) {
            return false;
        }
    }
    let path = dir.join(&name);
    let sidecar = dir.join(format!("{name}{ID_SUFFIX}"));
    if sidecar.exists() && ((added && path.exists()) || std::fs::remove_file(&sidecar).is_err()) {
        return false;
    }
    if let Some(i) = existing {
        s.installed.remove(i);
    }
    if std::fs::rename(part, &path).is_err() || !write_sidecar(&name, entry) {
        let _ = std::fs::remove_file(&path);
        return false;
    }
    s.installed.push(InstalledEntry {
        codes: entry.codes.clone(),
        file_codes: Vec::new(),
        file_name: name,
        document: Document {
            id: entry.document.id,
            size: entry.document.size,
            ..Default::default()
        },
    });
    true
}

/// `Store::settle`: a part ended; downloads with every part done (or one
/// failed) end, the list is rebuilt when files changed.
fn settle(mut s: MutexGuard<'static, State>, key: &str, id: u64, ok: bool, changed_files: bool) {
    let mut waiters = Vec::new();
    let mut ended = Vec::new();
    for (name, download) in s.downloads.iter_mut() {
        let Some(part) = download
            .parts
            .iter_mut()
            .find(|p| p.key == key && p.id == id)
        else {
            continue;
        };
        if part.finished {
            continue;
        }
        if ok {
            part.finished = true;
        }
        if !ok || download.parts.iter().all(|p| p.finished) {
            ended.push(name.clone());
        }
    }
    for name in ended {
        if let Some(download) = s.downloads.remove(&name) {
            // A failed part stops the rest of that download.
            if !ok {
                for part in &download.parts {
                    if !part.finished
                        && let Some(loader) = s.loaders.get(&part.id)
                        && !s
                            .downloads
                            .values()
                            .any(|d| d.parts.iter().any(|p| p.id == part.id))
                    {
                        loader.cancel.store(true, Ordering::Relaxed);
                    }
                }
            }
            waiters.extend(download.waiters);
        }
    }
    if changed_files {
        s.rebuild();
        refresh_owners(&mut s);
    }
    drop(s);
    changed();
    for waiter in waiters {
        waiter(ok);
    }
}

/// Loaded models whose files changed are dropped (loaded again when used).
fn refresh_owners(s: &mut State) {
    let current: Vec<(String, Ids)> = s
        .recognizers
        .keys()
        .map(|k| (k.clone(), s.installed_ids(k)))
        .collect();
    for (key, ids) in current {
        if s.recognizers
            .get(&key)
            .is_some_and(|(loaded, _)| *loaded != ids)
        {
            s.recognizers.remove(&key);
        }
    }
    let lid = s.installed_ids(LID_KEY).model;
    if s.identifier.as_ref().is_some_and(|(id, _)| *id != lid) {
        s.identifier = None;
    }
}

/// `Store::checkLanguageIdentifier`: a newer identifier downloads by itself.
fn check_language_identifier(s: &mut State) {
    if !s.supported() || !s.downloaded(LID_KEY) || s.downloads.contains_key(LID_KEY) {
        return;
    }
    if let Some(outdated) = s.wanted(LID_KEY, true).filter(|e| !e.is_empty()) {
        start_download(s, LID_KEY, outdated, None);
    }
}

struct Pending {
    downloads: Vec<Download>,
}

/// `Store::reset`: every download stops.
fn reset(s: &mut State) -> Pending {
    for loader in s.loaders.values() {
        loader.cancel.store(true, Ordering::Relaxed);
    }
    s.loaders.clear();
    Pending {
        downloads: std::mem::take(&mut s.downloads).into_values().collect(),
    }
}

fn fail_all(pending: Pending) {
    for download in pending.downloads {
        for waiter in download.waiters {
            waiter(false);
        }
    }
}

// ---------------------------------------------------------------------------
// The Transcription box.

/// "Download" / "Update" of a language's model (`Store::download`,
/// `Store::update`).
pub fn download(key: &str, update: bool) {
    let mut s = state();
    if !s.supported() {
        return;
    }
    if let Some(entries) = s.wanted(key, update).filter(|e| !e.is_empty()) {
        start_download(&mut s, key, entries, None);
    }
}

/// `Store::cancel`.
pub fn cancel(key: &str) {
    let mut s = state();
    let Some(download) = s.downloads.remove(key) else {
        return;
    };
    for part in &download.parts {
        let needed = s
            .downloads
            .values()
            .any(|d| d.parts.iter().any(|p| p.id == part.id && !p.finished));
        if part.finished || needed {
            continue;
        }
        if let Some(loader) = s.loaders.remove(&part.id) {
            loader.cancel.store(true, Ordering::Relaxed);
        }
    }
    drop(s);
    changed();
    for waiter in download.waiters {
        waiter(false);
    }
}

/// "Delete all languages" (`Store::deleteAll`), with the choices cleared.
pub fn delete_all() {
    let mut s = state();
    s.prefs.languages.clear();
    s.save_prefs();
    let pending = reset(&mut s);
    s.recognizers.clear();
    s.identifier = None;
    s.installed.clear();
    if !s.demo {
        let dir = folder();
        let mut ok = true;
        if let Ok(read) = std::fs::read_dir(&dir) {
            for name in read
                .filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
            {
                if name.ends_with(ID_SUFFIX) || is_payload_name(&name) || is_temporary_name(&name) {
                    ok = std::fs::remove_file(dir.join(&name)).is_ok() && ok;
                }
            }
        }
        if !ok {
            tracing::warn!("speech: could not delete every model file");
        }
    }
    s.rebuild();
    drop(s);
    changed();
    fail_all(pending);
}

/// A language row of "Supported languages".
#[derive(Clone, Debug)]
pub struct LanguageRow {
    pub base: String,
    pub key: String,
    /// The model's file size.
    pub size: i64,
    pub downloaded: bool,
    pub update: bool,
    pub progress: Progress,
    pub checked: bool,
    /// More than one variant: the "⋮" menu.
    pub variants: Vec<String>,
    /// The chosen variant (or the base).
    pub variant: String,
}

/// What the Transcription box shows.
#[derive(Clone, Debug, Default)]
pub struct BoxState {
    pub rows: Vec<LanguageRow>,
    pub auto_detect: bool,
    pub any_installed: bool,
    pub live_text: bool,
    pub on_device: bool,
    pub premium: bool,
}

pub fn box_state() -> BoxState {
    let s = state();
    let enabled = s.enabled_languages();
    let mut rows = Vec::new();
    for row in &s.list.rows {
        let Some(model) = s.list.model(&row.base) else {
            continue;
        };
        let key = model.key.clone();
        let variants = s.list.variants(&row.base);
        let picked = s.prefs.variants.get(&row.base).cloned().unwrap_or_default();
        rows.push(LanguageRow {
            base: row.base.clone(),
            size: model.document.size,
            downloaded: s.downloaded(&key),
            update: s.update_available(&key),
            progress: s.progress(&key),
            checked: enabled.contains(&row.base),
            variant: s.list.choose_variant(&row.base, &picked),
            variants: if variants.len() > 1 {
                variants
            } else {
                Vec::new()
            },
            key,
        });
    }
    BoxState {
        rows,
        auto_detect: enabled.is_empty(),
        any_installed: !s.installed.is_empty(),
        live_text: s.prefs.live_text,
        on_device: voice_on_device_in(&s),
        premium: s.premium(),
    }
}

/// `ToggleLanguage`.
pub fn toggle_language(base: &str) {
    let mut s = state();
    let mut bases = s.enabled_languages();
    match bases.iter().position(|b| b == base) {
        Some(i) => {
            bases.remove(i);
        }
        None => bases.push(base.to_string()),
    }
    s.prefs.languages = bases;
    s.save_prefs();
    drop(s);
    changed();
}

/// "Auto-Detect": no language chosen.
pub fn set_auto_detect() {
    let mut s = state();
    s.prefs.languages.clear();
    s.save_prefs();
    drop(s);
    changed();
}

/// `SetPickedVariant`.
pub fn set_variant(base: &str, code: &str) {
    let mut s = state();
    s.prefs.variants.insert(base.to_string(), code.to_string());
    s.save_prefs();
    drop(s);
    changed();
}

/// "Transcribe while recording" (`SetLiveTextEnabled`).
pub fn set_live_text(on: bool) {
    let mut s = state();
    s.prefs.live_text = on;
    s.save_prefs();
    drop(s);
    changed();
}

/// `SetVoiceCloudChosen`.
pub fn set_voice_cloud(cloud: bool) {
    let mut s = state();
    s.prefs.voice_cloud = cloud;
    s.save_prefs();
    drop(s);
    changed();
}

fn voice_on_device_in(s: &State) -> bool {
    s.supported() && !(s.premium() && s.prefs.voice_cloud)
}

/// `VoiceOnDevice`: voice messages are transcribed here.
pub fn voice_on_device() -> bool {
    voice_on_device_in(&state())
}

/// `Catalog::supported`: the Transcription row shows.
pub fn supported() -> bool {
    state().supported()
}

// ---------------------------------------------------------------------------
// Transcription (`Speech::Transcriber`).

/// Why a transcription didn't give text (`TranscriptionResult`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done(String),
    /// No model may be used: the Transcription box opens.
    Unavailable,
    TooLong,
    Failed(String),
}

/// Blocks until `f` gives the result to its callback.
fn wait<T: Send + 'static>(f: impl FnOnce(Box<dyn FnOnce(T) + Send>)) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    f(Box::new(move |v| {
        let _ = tx.send(v);
    }));
    rx.recv().ok()
}

/// `Store::acquire`: a downloaded key (updated by itself when the list has a
/// newer file and auto-download is on), or downloaded first; `false` when
/// it can't be had.
fn acquire_files(key: &str) -> bool {
    let entries = {
        let mut s = state();
        if !s.supported() {
            return false;
        }
        let auto = s.auto_download();
        if s.downloaded(key) {
            let lid = rules::kind_of(key) == EntryKind::LanguageIdentifier;
            if (auto || lid)
                && let Some(outdated) = s.wanted(key, true).filter(|e| !e.is_empty())
            {
                start_download(&mut s, key, outdated, None);
            }
            return true;
        }
        if auto {
            s.wanted(key, true)
        } else if s.downloads.contains_key(key) {
            Some(Vec::new())
        } else {
            None
        }
    };
    let Some(entries) = entries else {
        return false;
    };
    let key = key.to_string();
    wait(|done| {
        let mut s = state();
        if entries.is_empty() {
            match s.downloads.get_mut(&key) {
                Some(d) => d.waiters.push(done),
                None => done(s.downloaded(&key)),
            }
        } else {
            start_download(&mut s, &key, entries, Some(done));
        }
    })
    .unwrap_or(false)
}

/// The loaded language identifier, if it can be had.
fn identifier() -> Option<Arc<Identifier>> {
    {
        let mut s = state();
        let age = wall_now() - s.record.fetched_at;
        if age >= LANGUAGE_IDENTIFIER_CHECK && !s.requesting && wall_now() >= s.guard_until {
            s.explicit = true;
            s.wake.notify_one();
        }
    }
    if !acquire_files(LID_KEY) {
        return None;
    }
    let (id, path) = {
        let s = state();
        if let Some((id, loaded)) = &s.identifier
            && *id == s.installed_ids(LID_KEY).model
        {
            return Some(loaded.clone());
        }
        let entry = s.installed_entry(LID_KEY)?;
        (entry.document.id, folder().join(&entry.file_name))
    };
    match Identifier::load(&path) {
        Ok(loaded) => {
            let loaded = Arc::new(loaded);
            state().identifier = Some((id, loaded.clone()));
            Some(loaded)
        }
        Err(e) => {
            tracing::warn!("speech: {e}");
            None
        }
    }
}

/// `Store::acquireRecognizer`: the model of a route, loaded.
fn recognizer(key: &str) -> Option<Arc<Engine>> {
    if !state().list.models.iter().any(|m| m.key == key) || !acquire_files(key) {
        return None;
    }
    let (ids, model, vad) = {
        let s = state();
        let ids = s.installed_ids(key);
        if let Some((loaded_ids, engine)) = s.recognizers.get(key)
            && *loaded_ids == ids
        {
            return Some(engine.clone());
        }
        let model = s.installed_entry(key)?.file_name.clone();
        let vad = s.installed_entry(VAD_KEY)?.file_name.clone();
        (ids, folder().join(model), folder().join(vad))
    };
    match Engine::load(&model, &vad) {
        Ok(engine) => {
            let engine = Arc::new(engine);
            let mut s = state();
            // One model in memory at a time: each is tens of megabytes.
            s.recognizers.clear();
            s.recognizers.insert(key.to_string(), (ids, engine.clone()));
            if let Some(entry) = s
                .installed
                .iter_mut()
                .find(|e| rules::set_key(&e.codes) == key)
            {
                entry.file_codes = engine.langs();
            }
            Some(engine)
        }
        Err(e) => {
            tracing::warn!("speech: {e}");
            None
        }
    }
}

/// `kMaxSamples`: 300 MB of floats at 16 kHz.
const MAX_SAMPLES: usize = 300 * 1024 * 1024 / 4;

/// `Transcriber` on 16 kHz mono samples: the language identified, the route
/// chosen, its model acquired (downloaded when allowed) and run;
/// `progress(text so far)` after each piece.
pub fn transcribe(
    audio: &[f32],
    progress: &mut dyn FnMut(&str),
    stop: &dyn Fn() -> bool,
) -> Outcome {
    if state().demo {
        return Outcome::Failed("no models in the demo".into());
    }
    if !state().usable() {
        return Outcome::Unavailable;
    }
    if audio.len() >= MAX_SAMPLES {
        return Outcome::TooLong;
    }
    if audio.is_empty() {
        return Outcome::Failed("no sound".into());
    }
    let (labels, probabilities) = match identifier() {
        Some(lid) => (lid.labels(), lid.identify(audio)),
        None => (Vec::new(), Vec::new()),
    };
    if stop() {
        return Outcome::Failed("stopped".into());
    }
    let (route, codes) = {
        let s = state();
        let downloaded = |key: &str| s.downloaded(key);
        let Some(route) =
            tdr_speech::routing::recorded_route(&s.list, &downloaded, &labels, &probabilities)
        else {
            return Outcome::Done(String::new());
        };
        if !s.downloaded(&route.key) && !s.auto_download() {
            return Outcome::Unavailable;
        }
        // `Codes`: each language's picked variant.
        let codes: Vec<String> = route
            .bases
            .iter()
            .map(|base| {
                let picked = s.prefs.variants.get(base).cloned().unwrap_or_default();
                s.list
                    .models
                    .iter()
                    .find(|m| m.key == route.key)
                    .map_or_else(|| base.clone(), |m| rules::choose_variant(m, base, &picked))
            })
            .collect();
        (route, codes)
    };
    let Some(engine) = recognizer(&route.key) else {
        return Outcome::Failed("the model could not be loaded".into());
    };
    let codes: Vec<&str> = codes.iter().map(String::as_str).collect();
    match engine.transcribe_samples(audio, &codes, progress, stop) {
        Ok(text) => Outcome::Done(text),
        Err(e) => Outcome::Failed(e),
    }
}

// ---------------------------------------------------------------------------
// Live text while recording (`Speech::Recognizer`'s side of the catalog).

/// `Recognizer::Allowed`: "Transcribe while recording" is on and a model
/// may be had (the demo makes its words up).
pub fn live_allowed() -> bool {
    let s = state();
    s.prefs.live_text && (s.demo || s.usable())
}

pub fn demo() -> bool {
    state().demo
}

/// A model and the languages it is told to hear, with their variants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveRoute {
    pub key: String,
    pub bases: Vec<String>,
    /// `Codes`: each base's picked variant.
    pub codes: Vec<String>,
}

fn live_route_of(s: &State, route: tdr_speech::routing::Route) -> LiveRoute {
    let codes = route
        .bases
        .iter()
        .map(|base| {
            let picked = s.prefs.variants.get(base).cloned().unwrap_or_default();
            s.list
                .models
                .iter()
                .find(|m| m.key == route.key)
                .map_or_else(|| base.clone(), |m| rules::choose_variant(m, base, &picked))
        })
        .collect();
    LiveRoute {
        key: route.key,
        bases: route.bases,
        codes,
    }
}

/// `Context`: the keyboard layouts' languages and the chosen ones
/// (`with_enabled: false` once "Auto-Detect" was picked in the panel).
fn live_context<'a>(
    s: &State,
    downloaded: &'a dyn Fn(&str) -> bool,
    with_enabled: bool,
) -> tdr_speech::routing::RouteContext<'a> {
    tdr_speech::routing::RouteContext {
        candidates: tdr_speech::routing::keyboard_candidates(
            &crate::emoji_suggest::keyboard_layouts(),
        ),
        enabled: if with_enabled {
            s.enabled_languages()
        } else {
            Vec::new()
        },
        downloaded,
        auto_download: s.auto_download(),
    }
}

fn plain_route(route: &LiveRoute) -> tdr_speech::routing::Route {
    tdr_speech::routing::Route {
        key: route.key.clone(),
        bases: route.bases.clone(),
    }
}

/// `InitialRoute` (the keyboard layouts' and the chosen languages lead, the
/// remembered language wins without chosen ones), or the route of a
/// language picked in the panel's menu. `None` with no model at all.
pub fn live_route(pick: Option<&str>) -> Option<LiveRoute> {
    let s = state();
    if let Some(base) = pick {
        let model = s.list.model(base)?;
        let route = tdr_speech::routing::Route {
            key: model.key.clone(),
            bases: vec![base.to_string()],
        };
        return Some(live_route_of(&s, route));
    }
    let downloaded = |key: &str| s.downloaded(key);
    let context = live_context(&s, &downloaded, true);
    let mut route = tdr_speech::routing::starting_route(&s.list, &context)?;
    if context.enabled.is_empty()
        && let Some(saved) =
            tdr_speech::routing::route_for(&s.list, &context, &route, &s.prefs.last_language)
    {
        route = saved;
    }
    Some(live_route_of(&s, route))
}

/// The language identifier for live text (`acquireLanguageIdentifier`):
/// blocks while it downloads; call on a worker.
pub fn live_identifier() -> Option<Arc<Identifier>> {
    if state().demo {
        return None;
    }
    identifier()
}

/// `RestrictLanguages` for the current route.
pub fn live_languages(current: &LiveRoute, labels: &[String], with_enabled: bool) -> Vec<String> {
    let s = state();
    let downloaded = |key: &str| s.downloaded(key);
    let context = live_context(&s, &downloaded, with_enabled);
    tdr_speech::routing::restrict_languages(&s.list, &context, &plain_route(current), labels)
}

/// `RouteFor`: the route for a language the identifier is sure of.
pub fn live_route_for(current: &LiveRoute, base: &str, with_enabled: bool) -> Option<LiveRoute> {
    let s = state();
    let downloaded = |key: &str| s.downloaded(key);
    let context = live_context(&s, &downloaded, with_enabled);
    let route = tdr_speech::routing::route_for(&s.list, &context, &plain_route(current), base)?;
    Some(live_route_of(&s, route))
}

/// `RouteAmong`: the model most of the likely languages go to.
pub fn live_route_among(
    current: &LiveRoute,
    labels: &[String],
    probabilities: &[f32],
    with_enabled: bool,
) -> Option<LiveRoute> {
    let s = state();
    let downloaded = |key: &str| s.downloaded(key);
    let context = live_context(&s, &downloaded, with_enabled);
    let route = tdr_speech::routing::route_among(
        &s.list,
        &context,
        &plain_route(current),
        labels,
        probabilities,
    )?;
    Some(live_route_of(&s, route))
}

/// `SetRememberedLanguage`.
pub fn set_remembered_language(base: &str) {
    let mut s = state();
    if s.prefs.last_language != base {
        s.prefs.last_language = base.to_string();
        s.save_prefs();
    }
}

/// The route's model is on disk (`Recognizer::downloaded`).
pub fn live_downloaded(key: &str) -> bool {
    let s = state();
    s.demo || s.downloaded(key)
}

/// `Store::acquireRecognizer` for live text: blocks while the model
/// downloads (when allowed); call on a worker.
pub fn live_engine(key: &str) -> Option<Arc<Engine>> {
    recognizer(key)
}

/// `SetEnabledLanguages`: exactly these (empty: "Auto-Detect").
pub fn set_enabled_languages(bases: Vec<String>) {
    let mut s = state();
    s.prefs.languages = bases;
    s.save_prefs();
    drop(s);
    changed();
}

// ---------------------------------------------------------------------------
// Names (`LanguageName`, `VariantName`).

/// A base language's English name (`Ui::LanguageName`).
pub fn language_name(base: &str) -> String {
    let code = rules::base_language(base);
    LANGUAGE_NAMES
        .iter()
        .find(|(c, _)| *c == code)
        .map_or(code, |(_, name)| (*name).to_string())
}

/// `VariantName`: "Uzbek (Latin)".
pub fn variant_name(code: &str) -> String {
    let language = language_name(code);
    if !code.contains('-') {
        return language;
    }
    format!("{language} ({})", variant_label(code))
}

fn variant_label(code: &str) -> String {
    if code.eq_ignore_ascii_case("uz-Latin-Russian") {
        return "Latin with Russian Words".into();
    }
    let subtags: Vec<&str> = code.split('-').skip(1).collect();
    let names: Vec<String> = subtags.iter().map_while(|s| subtag_name(s)).collect();
    if names.len() == subtags.len() {
        return names.join(", ");
    }
    subtags
        .iter()
        .map(|s| {
            let mut chars = s.chars();
            chars.next().map_or_else(String::new, |f| {
                f.to_uppercase().collect::<String>() + chars.as_str()
            })
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// `SystemSubtagName`: Qt's English names of scripts and territories.
fn subtag_name(subtag: &str) -> Option<String> {
    let letters = subtag.chars().all(|c| c.is_ascii_alphabetic());
    let digits = subtag.chars().all(|c| c.is_ascii_digit());
    if subtag.len() == 4 && letters {
        let lower = subtag.to_ascii_lowercase();
        SCRIPT_NAMES
            .iter()
            .find(|(c, _)| *c == lower)
            .map(|(_, n)| (*n).to_string())
    } else if (subtag.len() == 2 && letters) || (subtag.len() == 3 && digits) {
        let upper = subtag.to_ascii_uppercase();
        TERRITORY_NAMES
            .iter()
            .find(|(c, _)| *c == upper)
            .map(|(_, n)| (*n).to_string())
    } else {
        None
    }
}

const SCRIPT_NAMES: &[(&str, &str)] = &[
    ("arab", "Arabic"),
    ("armn", "Armenian"),
    ("beng", "Bangla"),
    ("cyrl", "Cyrillic"),
    ("deva", "Devanagari"),
    ("ethi", "Ethiopic"),
    ("geor", "Georgian"),
    ("grek", "Greek"),
    ("gujr", "Gujarati"),
    ("guru", "Gurmukhi"),
    ("hans", "Simplified Han"),
    ("hant", "Traditional Han"),
    ("hebr", "Hebrew"),
    ("jpan", "Japanese"),
    ("khmr", "Khmer"),
    ("knda", "Kannada"),
    ("kore", "Korean"),
    ("laoo", "Lao"),
    ("latn", "Latin"),
    ("mlym", "Malayalam"),
    ("mong", "Mongolian"),
    ("mymr", "Myanmar"),
    ("orya", "Odia"),
    ("sinh", "Sinhala"),
    ("taml", "Tamil"),
    ("telu", "Telugu"),
    ("thaa", "Thaana"),
    ("thai", "Thai"),
    ("tibt", "Tibetan"),
];

const TERRITORY_NAMES: &[(&str, &str)] = &[
    ("AR", "Argentina"),
    ("AT", "Austria"),
    ("AU", "Australia"),
    ("BE", "Belgium"),
    ("BR", "Brazil"),
    ("CA", "Canada"),
    ("CH", "Switzerland"),
    ("CN", "China"),
    ("CO", "Colombia"),
    ("DE", "Germany"),
    ("EG", "Egypt"),
    ("ES", "Spain"),
    ("FR", "France"),
    ("GB", "United Kingdom"),
    ("HK", "Hong Kong"),
    ("IE", "Ireland"),
    ("IN", "India"),
    ("IR", "Iran"),
    ("MX", "Mexico"),
    ("NZ", "New Zealand"),
    ("PK", "Pakistan"),
    ("PT", "Portugal"),
    ("SA", "Saudi Arabia"),
    ("SG", "Singapore"),
    ("TW", "Taiwan"),
    ("US", "United States"),
    ("ZA", "South Africa"),
    ("419", "Latin America"),
];

/// Qt's English language names (`QLocale::languageToString`).
const LANGUAGE_NAMES: &[(&str, &str)] = &[
    ("af", "Afrikaans"),
    ("am", "Amharic"),
    ("ar", "Arabic"),
    ("as", "Assamese"),
    ("az", "Azerbaijani"),
    ("be", "Belarusian"),
    ("bg", "Bulgarian"),
    ("bn", "Bangla"),
    ("bs", "Bosnian"),
    ("ca", "Catalan"),
    ("cs", "Czech"),
    ("cy", "Welsh"),
    ("da", "Danish"),
    ("de", "German"),
    ("el", "Greek"),
    ("en", "English"),
    ("eo", "Esperanto"),
    ("es", "Spanish"),
    ("et", "Estonian"),
    ("eu", "Basque"),
    ("fa", "Persian"),
    ("fi", "Finnish"),
    ("fil", "Filipino"),
    ("fr", "French"),
    ("ga", "Irish"),
    ("gl", "Galician"),
    ("gu", "Gujarati"),
    ("ha", "Hausa"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hr", "Croatian"),
    ("hu", "Hungarian"),
    ("hy", "Armenian"),
    ("id", "Indonesian"),
    ("ig", "Igbo"),
    ("is", "Icelandic"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("jv", "Javanese"),
    ("ka", "Georgian"),
    ("kk", "Kazakh"),
    ("km", "Khmer"),
    ("kn", "Kannada"),
    ("ko", "Korean"),
    ("ku", "Kurdish"),
    ("ky", "Kyrgyz"),
    ("lo", "Lao"),
    ("lt", "Lithuanian"),
    ("lv", "Latvian"),
    ("mk", "Macedonian"),
    ("ml", "Malayalam"),
    ("mn", "Mongolian"),
    ("mr", "Marathi"),
    ("ms", "Malay"),
    ("my", "Burmese"),
    ("nb", "Norwegian Bokmal"),
    ("ne", "Nepali"),
    ("nl", "Dutch"),
    ("no", "Norwegian Bokmal"),
    ("or", "Odia"),
    ("pa", "Punjabi"),
    ("pl", "Polish"),
    ("ps", "Pashto"),
    ("pt", "Portuguese"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sd", "Sindhi"),
    ("si", "Sinhala"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("so", "Somali"),
    ("sq", "Albanian"),
    ("sr", "Serbian"),
    ("sv", "Swedish"),
    ("sw", "Swahili"),
    ("ta", "Tamil"),
    ("te", "Telugu"),
    ("tg", "Tajik"),
    ("th", "Thai"),
    ("tk", "Turkmen"),
    ("tl", "Filipino"),
    ("tr", "Turkish"),
    ("tt", "Tatar"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("uz", "Uzbek"),
    ("vi", "Vietnamese"),
    ("xh", "Xhosa"),
    ("yo", "Yoruba"),
    ("yue", "Cantonese"),
    ("zh", "Chinese"),
    ("zu", "Zulu"),
];

// ---------------------------------------------------------------------------
// The demo.

/// A list like the server's, to look at the Transcription box.
fn demo_list() -> Vec<ListedEntry> {
    let mut id = 1000u64;
    let mut entry = |codes: &[&str], size: i64| {
        id += 1;
        ListedEntry {
            codes: codes.iter().map(|c| (*c).to_string()).collect(),
            document: Document {
                id,
                size,
                ..Default::default()
            },
            version: 1,
        }
    };
    vec![
        entry(&["silero-vad"], 2_243_022),
        entry(&["tinylid"], 4_718_592),
        entry(&["en"], 31_457_280),
        entry(&["ru", "uk"], 32_505_856),
        entry(&["es", "it", "pt"], 33_554_432),
        entry(&["de", "fr"], 32_505_856),
        entry(&["tr", "az", "uz-latn", "uz-cyrl"], 34_603_008),
        entry(&["ar", "fa"], 31_457_280),
        entry(&["hi", "mr", "ur"], 33_554_432),
        entry(&["id", "ms"], 30_408_704),
    ]
}

/// The demo's downloads take a few seconds and install nothing on disk.
fn demo_loader(entry: Entry, serial: u64, cancel: Arc<AtomicBool>) {
    let id = entry.document.id;
    std::thread::spawn(move || {
        let size = entry.document.size;
        for step in 1..=40 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            progressed(id, serial, size * step / 40);
        }
        let mut s = state();
        if !s.loaders.get(&id).is_some_and(|l| l.serial == serial) {
            return;
        }
        s.loaders.remove(&id);
        if let Some(i) = s
            .installed
            .iter()
            .position(|i| rules::set_key(&i.codes) == entry.key)
        {
            s.installed.remove(i);
        }
        s.installed.push(InstalledEntry {
            codes: entry.codes.clone(),
            file_codes: Vec::new(),
            file_name: payload_name(&entry),
            document: Document {
                id,
                size,
                ..Default::default()
            },
        });
        settle(s, &entry.key, id, true, true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecars_and_names() {
        let e = parse_sidecar("en.tzf", "12 345 en en.tzf").unwrap();
        assert_eq!(e.document.id, 12);
        assert!(parse_sidecar("en.tzf", "12 345 ru en.tzf").is_none());
        assert!(parse_sidecar("ru-uk.tzf", "5 10 ru,uk ru-uk.tzf").is_some());
        assert!(parse_sidecar("silero_vad.onnx", "5 10 silero-vad silero_vad.onnx").is_some());
        assert_eq!(variant_name("uz-latn"), "Uzbek (Latin)");
        assert_eq!(
            variant_name("uz-Latin-Russian"),
            "Uzbek (Latin with Russian Words)"
        );
        assert_eq!(variant_name("en"), "English");
        let prefs = Prefs::parse(&Prefs::default().serialize());
        assert!(prefs.live_text && !prefs.voice_cloud);
        let record = Record {
            blob: vec![1, 2, 3, 4],
            fetched_at: 5,
            app_version: 6,
            library_version: 7,
        };
        let back = Record::parse(&record.serialize()).unwrap();
        assert_eq!(back.blob, record.blob);
        assert_eq!(back.library_version, 7);
    }
}
