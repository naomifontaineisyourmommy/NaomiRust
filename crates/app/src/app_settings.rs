//! NaomiRust's own settings (not tdesktop's), shown in Settings under
//! "NaomiRust Settings": `key=value` lines in `data/naomirust.txt`
//! (`naomirust-demo.txt` for the demo).

use std::sync::atomic::{AtomicBool, Ordering};

static DEMO: AtomicBool = AtomicBool::new(false);
/// "Highlight monospaced text": the band under one-line code at the mouse and
/// its "Click to copy" hint.
static HIGHLIGHT_MONO: AtomicBool = AtomicBool::new(true);
/// "Local offline voice transcription": voice messages to text on this
/// computer (`tdr_speech`) instead of `messages.transcribeAudio`.
static LOCAL_TRANSCRIPTION: AtomicBool = AtomicBool::new(true);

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
    let Ok(text) = std::fs::read_to_string(path()) else {
        return;
    };
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let on = value.trim() != "0";
        match key.trim() {
            "highlight_mono" => HIGHLIGHT_MONO.store(on, Ordering::Relaxed),
            "local_transcription" => LOCAL_TRANSCRIPTION.store(on, Ordering::Relaxed),
            "keep_local_drafts" => {
                tdr_data::KEEP_LOCAL_DRAFTS.store(on, Ordering::Relaxed);
            }
            _ => {}
        }
    }
}

fn save() {
    let text = format!(
        "highlight_mono={}\nkeep_local_drafts={}\nlocal_transcription={}\n",
        u8::from(highlight_mono()),
        u8::from(keep_local_drafts()),
        u8::from(local_transcription()),
    );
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
