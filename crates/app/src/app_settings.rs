//! NaomiRust's own settings (not tdesktop's), shown in Settings under
//! "NaomiRust Settings": `key=value` lines in `data/naomirust.txt`
//! (`naomirust-demo.txt` for the demo).

use std::sync::atomic::{AtomicBool, Ordering};

static DEMO: AtomicBool = AtomicBool::new(false);
/// "Highlight monospaced text": the band under one-line code at the mouse and
/// its "Click to copy" hint.
static HIGHLIGHT_MONO: AtomicBool = AtomicBool::new(true);
/// "Glow while transcribing": the light around a voice message or a round
/// video the local recognizer is working on. Off by default.
static TRANSCRIPT_GLOW: AtomicBool = AtomicBool::new(false);

/// "Show all media in Downloads folder": photos, videos and music shown in
/// chats are saved to the Downloads folder too. Off: only what tdesktop puts
/// there by itself (files up to 8 MB of private chats and groups) and what
/// the user downloads. On by default.
static ALL_MEDIA_IN_DOWNLOADS: AtomicBool = AtomicBool::new(true);
/// "Hide Third-Party Verification": no icons of organizations' own
/// verification (`botVerification`) by the names. Off by default.
static HIDE_THIRD_PARTY_VERIFICATION: AtomicBool = AtomicBool::new(false);
/// "Hide News in main menu". Off by default.
static HIDE_NEWS: AtomicBool = AtomicBool::new(false);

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
            "keep_local_drafts" => {
                tdr_data::KEEP_LOCAL_DRAFTS.store(on, Ordering::Relaxed);
            }
            "transcript_glow" => TRANSCRIPT_GLOW.store(on, Ordering::Relaxed),
            "all_media_in_downloads" => ALL_MEDIA_IN_DOWNLOADS.store(on, Ordering::Relaxed),
            "hide_third_party_verification" => {
                HIDE_THIRD_PARTY_VERIFICATION.store(on, Ordering::Relaxed);
            }
            "hide_news" => HIDE_NEWS.store(on, Ordering::Relaxed),
            _ => {}
        }
    }
}

fn save() {
    let text = format!(
        "highlight_mono={}\nkeep_local_drafts={}\ntranscript_glow={}\n\
         all_media_in_downloads={}\nhide_third_party_verification={}\nhide_news={}\n",
        u8::from(highlight_mono()),
        u8::from(keep_local_drafts()),
        u8::from(transcript_glow()),
        u8::from(all_media_in_downloads()),
        u8::from(hide_third_party_verification()),
        u8::from(hide_news()),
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

/// "Ignore empty drafts from server": our fix for drafts
/// (`tdr_data::drafts`, `Drafts::keep_local_on_empty_cloud`).
pub fn keep_local_drafts() -> bool {
    tdr_data::KEEP_LOCAL_DRAFTS.load(Ordering::Relaxed)
}

pub fn set_keep_local_drafts(on: bool) {
    tdr_data::KEEP_LOCAL_DRAFTS.store(on, Ordering::Relaxed);
    save();
}

pub fn transcript_glow() -> bool {
    TRANSCRIPT_GLOW.load(Ordering::Relaxed)
}

pub fn set_transcript_glow(on: bool) {
    TRANSCRIPT_GLOW.store(on, Ordering::Relaxed);
    save();
}

pub fn all_media_in_downloads() -> bool {
    ALL_MEDIA_IN_DOWNLOADS.load(Ordering::Relaxed)
}

pub fn set_all_media_in_downloads(on: bool) {
    ALL_MEDIA_IN_DOWNLOADS.store(on, Ordering::Relaxed);
    save();
}

pub fn hide_third_party_verification() -> bool {
    HIDE_THIRD_PARTY_VERIFICATION.load(Ordering::Relaxed)
}

pub fn set_hide_third_party_verification(on: bool) {
    HIDE_THIRD_PARTY_VERIFICATION.store(on, Ordering::Relaxed);
    save();
}

pub fn hide_news() -> bool {
    HIDE_NEWS.load(Ordering::Relaxed)
}

pub fn set_hide_news(on: bool) {
    HIDE_NEWS.store(on, Ordering::Relaxed);
    save();
}
