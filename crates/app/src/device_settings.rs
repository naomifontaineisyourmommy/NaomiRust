//! The chosen media devices (tdesktop's `Core::Settings` `playbackDeviceId`,
//! `captureDeviceId`, `cameraDeviceId`): `key=value` lines in
//! `data/devices.txt` (`devices-demo.txt` for the demo). A missing or empty id
//! is `tdr_devices::DEFAULT_ID`, the system's default device.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use tdr_devices::{DEFAULT_ID, Kind};

static DEMO: AtomicBool = AtomicBool::new(false);
/// Playback, capture, camera.
static IDS: Mutex<[String; 3]> = Mutex::new([String::new(), String::new(), String::new()]);

const KEYS: [&str; 3] = ["playback", "capture", "camera"];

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
        }
    }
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
    let text = {
        let mut ids = IDS.lock().unwrap_or_else(|e| e.into_inner());
        // Line breaks would split the file's lines (ids never have them).
        ids[slot(kind)] = id.replace(['\r', '\n'], "");
        KEYS.iter()
            .zip(ids.iter())
            .map(|(k, v)| format!("{k}={v}\n"))
            .collect::<String>()
    };
    if let Err(e) = tdr_api::write_atomic(&path(), text.as_bytes()) {
        tracing::error!("devices: {e}");
    }
}
