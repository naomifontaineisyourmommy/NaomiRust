//! NaomiRust's own settings (not tdesktop's), shown in Settings under
//! "NaomiRust Settings": `key=value` lines in `data/naomirust.txt`
//! (`naomirust-demo.txt` for the demo).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static DEMO: AtomicBool = AtomicBool::new(false);
/// "Highlight monospaced text": the band under one-line code at the mouse and
/// its "Click to copy" hint.
static HIGHLIGHT_MONO: AtomicBool = AtomicBool::new(true);
/// "Local offline voice transcription": voice messages to text on this
/// computer (`tdr_speech`) instead of `messages.transcribeAudio`.
static LOCAL_TRANSCRIPTION: AtomicBool = AtomicBool::new(true);
/// "Local transcription languages": two-letter codes; `None` until loaded.
static TRANSCRIPTION_LANGS: Mutex<Option<Vec<String>>> = Mutex::new(None);

fn path() -> std::path::PathBuf {
    crate::data_dir().join(if DEMO.load(Ordering::Relaxed) {
        "naomirust-demo.txt"
    } else {
        "naomirust.txt"
    })
}

/// Reads the settings (defaults for what is missing).
pub fn load(demo: bool) {
    DEMO.store(demo, Ordering::Relaxed);
    let text = std::fs::read_to_string(path()).unwrap_or_default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let on = value.trim() != "0";
        match key.trim() {
            "highlight_mono" => HIGHLIGHT_MONO.store(on, Ordering::Relaxed),
            "local_transcription" => LOCAL_TRANSCRIPTION.store(on, Ordering::Relaxed),
            "transcription_langs" => {
                let langs: Vec<String> = value
                    .split(',')
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect();
                if !langs.is_empty() {
                    *TRANSCRIPTION_LANGS.lock().unwrap() = Some(langs);
                }
            }
            "keep_local_drafts" => {
                tdr_data::KEEP_LOCAL_DRAFTS.store(on, Ordering::Relaxed);
            }
            _ => {}
        }
    }
    // First launch on this computer: the system's languages are checked.
    if TRANSCRIPTION_LANGS.lock().unwrap().is_none() {
        *TRANSCRIPTION_LANGS.lock().unwrap() = Some(system_langs());
        save();
    }
}

fn save() {
    let text = format!(
        "highlight_mono={}\nkeep_local_drafts={}\nlocal_transcription={}\n",
        u8::from(highlight_mono()),
        u8::from(keep_local_drafts()),
        u8::from(local_transcription()),
    ) + &format!("transcription_langs={}\n", transcription_langs().join(","));
    if let Err(e) = tdr_api::write_atomic(&path(), text.as_bytes()) {
        tracing::error!("settings: {e}");
    }
}

pub fn highlight_mono() -> bool {
    HIGHLIGHT_MONO.load(Ordering::Relaxed)
}

pub fn set_highlight_mono(on: bool) {
    HIGHLIGHT_MONO.store(on, Ordering::Relaxed);
    save();
}

/// The languages of the user's system and keyboard layouts the recognizer
/// knows (`emoji_suggest::languages`); English when none.
fn system_langs() -> Vec<String> {
    let known: Vec<&str> = crate::transcribe::LANGUAGES.iter().map(|l| l.0).collect();
    let mut out: Vec<String> = Vec::new();
    for l in crate::emoji_suggest::languages() {
        let code = l.get(..2).unwrap_or(&l).to_ascii_lowercase();
        if known.contains(&code.as_str()) && !out.contains(&code) {
            out.push(code);
        }
    }
    if out.is_empty() {
        out.push("en".into());
    }
    out
}

/// The languages voice messages are recognized in (`LANGUAGES` codes).
pub fn transcription_langs() -> Vec<String> {
    TRANSCRIPTION_LANGS
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_else(|| vec!["en".into()])
}

pub fn set_transcription_langs(langs: Vec<String>) {
    *TRANSCRIPTION_LANGS.lock().unwrap() = Some(langs);
    save();
}

pub fn local_transcription() -> bool {
    LOCAL_TRANSCRIPTION.load(Ordering::Relaxed)
}

pub fn set_local_transcription(on: bool) {
    LOCAL_TRANSCRIPTION.store(on, Ordering::Relaxed);
    save();
}

/// "Ignore empty drafts from server": our fix for drafts
/// (`tdr_data::drafts`, `Drafts::keep_local_on_empty_cloud`).
pub fn keep_local_drafts() -> bool {
    tdr_data::KEEP_LOCAL_DRAFTS.load(Ordering::Relaxed)
}

pub fn set_keep_local_drafts(on: bool) {
    tdr_data::KEEP_LOCAL_DRAFTS.store(on, Ordering::Relaxed);
    save();
}
