//! NaomiRust's own settings (not tdesktop's), shown in Settings under
//! "NaomiRust Settings": `key=value` lines in `data/naomirust.txt`
//! (`naomirust-demo.txt` for the demo).

use std::sync::atomic::{AtomicBool, Ordering};

static DEMO: AtomicBool = AtomicBool::new(false);
/// "Highlight monospaced text": the band under one-line code at the mouse and
/// its "Click to copy" hint.
static HIGHLIGHT_MONO: AtomicBool = AtomicBool::new(true);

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
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == "highlight_mono"
        {
            HIGHLIGHT_MONO.store(value.trim() != "0", Ordering::Relaxed);
        }
    }
}

fn save() {
    let text = format!(
        "highlight_mono={}\n",
        u8::from(HIGHLIGHT_MONO.load(Ordering::Relaxed))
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
