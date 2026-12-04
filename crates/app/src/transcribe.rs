//! Local offline voice transcription (NaomiRust's, `app_settings::
//! local_transcription`): the recognizer's files in `data/speech`, fetched at
//! start when missing (`tdr_speech::models::ensure`), and one worker thread
//! that turns voice messages into text, one at a time (the recognizer takes
//! every core it is given).

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

use tdr_speech::{Engine, models};

/// Where the models are kept (shared by every account).
fn dir() -> std::path::PathBuf {
    crate::data_dir().join("speech")
}

/// The recognizer's languages: code, English name, own name
/// ("Local transcription languages").
pub const LANGUAGES: &[(&str, &str, &str)] = &[
    ("en", "English", "English"),
    ("ru", "Russian", "Русский"),
    ("uk", "Ukrainian", "Українська"),
    ("es", "Spanish", "Español"),
    ("it", "Italian", "Italiano"),
    ("pt", "Portuguese", "Português"),
    ("fr", "French", "Français"),
    ("de", "German", "Deutsch"),
    ("tr", "Turkish", "Türkçe"),
    ("az", "Azerbaijani", "Azərbaycan"),
    ("uz", "Uzbek", "Oʻzbek"),
    ("ar", "Arabic", "العربية"),
    ("fa", "Persian", "فارسی"),
    ("hi", "Hindi", "हिन्दी"),
    ("mr", "Marathi", "मराठी"),
    ("ur", "Urdu", "اردو"),
    ("id", "Indonesian", "Bahasa Indonesia"),
    ("ms", "Malay", "Bahasa Melayu"),
    ("km", "Khmer", "ខ្មែរ"),
    ("zh", "Chinese", "中文"),
];

/// The pack for the chosen languages and those of them it has: only they
/// are heard (with Russian alone, a Russian voice message never comes out
/// Ukrainian, which the pack's three languages let happen).
fn chosen() -> (&'static str, Vec<String>) {
    models::pack_of(&crate::app_settings::transcription_langs())
}

fn files() -> Vec<String> {
    vec![models::pack_file(chosen().0), models::VAD.to_string()]
}

/// One download at a time: the start's and a transcription's wait for it.
static DOWNLOAD: Mutex<()> = Mutex::new(());

fn ensure() -> Result<(), String> {
    let _one = DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner());
    models::ensure(&dir(), &files(), &mut |_, _| {})
}

/// At start (and when the languages change): the models that are missing
/// (or older than our library) are downloaded in the background.
pub fn prefetch() {
    if !crate::app_settings::local_transcription() {
        return;
    }
    let names = files();
    if names.iter().all(|n| models::ready(&dir(), n)) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("speech models".into())
        .spawn(|| {
            if let Err(e) = ensure() {
                tracing::warn!("speech models: {e}");
            }
        });
}

/// What a transcription reports.
pub enum Event {
    /// The text so far (pieces come one after another).
    Partial(String),
    Done(String),
    Failed(String),
}

struct Job {
    ogg: Vec<u8>,
    report: Box<dyn FnMut(Event) + Send>,
}

fn worker() -> &'static Mutex<Sender<Job>> {
    static WORKER: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        let _ = std::thread::Builder::new()
            .name("transcription".into())
            .spawn(move || {
                // The loaded pack (another one when the languages change).
                let mut engine: Option<(&'static str, Arc<Engine>)> = None;
                while let Ok(mut job) = rx.recv() {
                    let (pack, langs) = chosen();
                    let ready = match &engine {
                        Some((p, e)) if *p == pack => Ok(e.clone()),
                        _ => {
                            engine = None;
                            ensure().and_then(|()| {
                                let threads =
                                    std::thread::available_parallelism().map_or(1, |n| n.get());
                                Engine::load(&dir(), pack, threads).map(Arc::new)
                            })
                        }
                    };
                    let e = match ready {
                        Ok(e) => e,
                        Err(e) => {
                            (job.report)(Event::Failed(e));
                            continue;
                        }
                    };
                    engine = Some((pack, e.clone()));
                    let langs: Vec<&str> = langs.iter().map(String::as_str).collect();
                    let report = &mut job.report;
                    let mut progress = |text: &str| report(Event::Partial(text.to_string()));
                    // Voice messages are Ogg/Opus, round videos MP4 with AAC.
                    let result = if job.ogg.starts_with(b"OggS") {
                        e.transcribe(&job.ogg, &langs, &mut progress)
                    } else {
                        video_audio(&job.ogg)
                            .and_then(|audio| e.transcribe_samples(&audio, &langs, &mut progress))
                    };
                    (job.report)(match result {
                        Ok(text) => Event::Done(text),
                        Err(e) => Event::Failed(e),
                    });
                }
            });
        Mutex::new(tx)
    })
}

/// A round video's sound at 16 kHz.
fn video_audio(bytes: &[u8]) -> Result<Vec<f32>, String> {
    #[cfg(windows)]
    {
        let (samples, rate) = tdr_webm::audio(bytes).map_err(|e| format!("sound: {e}"))?;
        Ok(tdr_speech::resample_16k(&samples, rate))
    }
    #[cfg(not(windows))]
    {
        let _ = bytes;
        Err("no video sound decoder here".into())
    }
}

/// Transcribes a voice message (Ogg/Opus) or a round video (MP4) on the
/// worker; `report` is called from it.
pub fn start(ogg: Vec<u8>, report: impl FnMut(Event) + Send + 'static) {
    let job = Job {
        ogg,
        report: Box::new(report),
    };
    if let Err(mut e) = worker().lock().unwrap_or_else(|e| e.into_inner()).send(job) {
        (e.0.report)(Event::Failed("the transcription thread is gone".into()));
    }
}
