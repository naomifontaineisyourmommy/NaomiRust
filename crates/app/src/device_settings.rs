//! The chosen media devices (tdesktop's `Core::Settings` `playbackDeviceId`,
//! `captureDeviceId`, `cameraDeviceId`): `key=value` lines in
//! `data/devices.txt` (`devices-demo.txt` for the demo). A missing or empty id
//! is `tdr_devices::DEFAULT_ID`, the system's default device. Also the
//! record button's type (`recordVideoMessages`), whether the Play Once
//! tip was seen (`ttlVoiceClickTooltipHidden`) and the other `readPref`
//! values of `Core::Settings` ([`pref`]: the AI tooltips, the AI apply
//! hotkey and its style).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use tdr_devices::{DEFAULT_ID, Kind};

static DEMO: AtomicBool = AtomicBool::new(false);
/// Playback, capture, camera.
static IDS: Mutex<[String; 3]> = Mutex::new([String::new(), String::new(), String::new()]);

const KEYS: [&str; 3] = ["playback", "capture", "camera"];

static RECORD_VIDEO: AtomicBool = AtomicBool::new(false);
static TTL_TIP_HIDDEN: AtomicBool = AtomicBool::new(false);
const RECORD_VIDEO_KEY: &str = "record_video_messages";
const TTL_TIP_KEY: &str = "ttl_voice_tip_hidden";
/// Other `key=value` prefs, kept as they are.
static PREFS: Mutex<std::collections::BTreeMap<String, String>> =
    Mutex::new(std::collections::BTreeMap::new());

fn slot(kind: Kind) -> usize {
    match kind {
        Kind::Playback => 0,
        Kind::Capture => 1,
        Kind::Camera => 2,
    }
}

fn path() -> std::path::PathBuf {
    crate::data_dir().join(if demo() {
        "devices-demo.txt"
    } else {
        "devices.txt"
    })
}

/// The demo shows made-up devices (never films or hears the user).
pub fn demo() -> bool {
    DEMO.load(Ordering::Relaxed)
}

/// Reads the choices (the defaults for what is missing).
pub fn load(demo: bool) {
    DEMO.store(demo, Ordering::Relaxed);
    let text = std::fs::read_to_string(path()).unwrap_or_default();
    let mut ids = IDS.lock().unwrap_or_else(|e| e.into_inner());
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if let Some(i) = KEYS.iter().position(|k| *k == key.trim()) {
            ids[i] = value.trim().to_string();
        } else if key.trim() == RECORD_VIDEO_KEY {
            RECORD_VIDEO.store(value.trim() == "1", Ordering::Relaxed);
        } else if key.trim() == TTL_TIP_KEY {
            TTL_TIP_HIDDEN.store(value.trim() == "1", Ordering::Relaxed);
        } else if !key.trim().is_empty() {
            PREFS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    drop(ids);
    apply_playback();
}

/// Everything plays to the chosen speakers; the demo is silent.
fn apply_playback() {
    tdr_audio::set_output(if demo() {
        tdr_audio::Output::Silent
    } else {
        tdr_audio::Output::Device(id(Kind::Playback))
    });
}

/// The chosen device of a kind, `DEFAULT_ID` when none is.
pub fn id(kind: Kind) -> String {
    let ids = IDS.lock().unwrap_or_else(|e| e.into_inner());
    match ids[slot(kind)].as_str() {
        "" => DEFAULT_ID.to_string(),
        id => id.to_string(),
    }
}

pub fn set(kind: Kind, id: &str) {
    {
        let mut ids = IDS.lock().unwrap_or_else(|e| e.into_inner());
        // Line breaks would split the file's lines (ids never have them).
        ids[slot(kind)] = id.replace(['\r', '\n'], "");
    }
    if kind == Kind::Playback {
        apply_playback();
    }
    save();
}

/// The record button records round videos (`recordVideoMessages`).
pub fn record_video() -> bool {
    RECORD_VIDEO.load(Ordering::Relaxed)
}

pub fn set_record_video(on: bool) {
    RECORD_VIDEO.store(on, Ordering::Relaxed);
    save();
}

/// The Play Once button's first tip was clicked away.
pub fn ttl_tip_hidden() -> bool {
    TTL_TIP_HIDDEN.load(Ordering::Relaxed)
}

pub fn set_ttl_tip_hidden() {
    TTL_TIP_HIDDEN.store(true, Ordering::Relaxed);
    save();
}

/// A `Core::Settings` pref (`readPref`), empty when unset.
pub fn pref(key: &str) -> String {
    PREFS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .cloned()
        .unwrap_or_default()
}

/// A boolean pref (`readPref<bool>`).
pub fn flag(key: &str) -> bool {
    pref(key) == "1"
}

/// `writePref`: an empty value removes it.
pub fn set_pref(key: &str, value: &str) {
    {
        let mut prefs = PREFS.lock().unwrap_or_else(|e| e.into_inner());
        let value = value.replace(['\r', '\n'], "");
        if value.is_empty() {
            prefs.remove(key);
        } else {
            prefs.insert(key.to_string(), value);
        }
    }
    save();
}

fn save() {
    let mut text = {
        let ids = IDS.lock().unwrap_or_else(|e| e.into_inner());
        KEYS.iter()
            .zip(ids.iter())
            .map(|(k, v)| {
                format!(
                    "{k}={v}
"
                )
            })
            .collect::<String>()
    };
    text.push_str(&format!(
        "{RECORD_VIDEO_KEY}={}
{TTL_TIP_KEY}={}
",
        u8::from(record_video()),
        u8::from(ttl_tip_hidden())
    ));
    for (key, value) in PREFS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        text.push_str(&format!("{key}={value}\n"));
    }
    if let Err(e) = tdr_api::write_atomic(&path(), text.as_bytes()) {
        tracing::error!("devices: {e}");
    }
}
