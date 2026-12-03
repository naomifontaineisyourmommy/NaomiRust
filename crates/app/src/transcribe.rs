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

/// The pack for the user's languages (`emoji_suggest::languages`: the
/// system's and the keyboard layouts'), the first that is not English;
/// English, Russian and Ukrainian otherwise.
pub fn pack() -> &'static str {
    static PACK: OnceLock<&'static str> = OnceLock::new();
    PACK.get_or_init(|| {
        crate::emoji_suggest::languages()
            .iter()
            .filter(|l| !l.starts_with("en"))
            .map(|l| models::pack_for(l))
            .next()
            .unwrap_or("en-ru-uk")
    })
}

fn files() -> Vec<String> {
    vec![models::pack_file(pack()), models::VAD.to_string()]
}

/// One download at a time: the start's and a transcription's wait for it.
static DOWNLOAD: Mutex<()> = Mutex::new(());

fn ensure() -> Result<(), String> {
    let _one = DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner());
    models::ensure(&dir(), &files(), &mut |_, _| {})
}

/// At start: the models that are missing (or older than our library) are
/// downloaded in the background.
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
                let mut engine: Option<Arc<Engine>> = None;
                while let Ok(mut job) = rx.recv() {
                    let ready = match &engine {
                        Some(e) => Ok(e.clone()),
                        None => ensure().and_then(|()| {
                            let threads =
                                std::thread::available_parallelism().map_or(1, |n| n.get());
                            Engine::load(&dir(), pack(), threads).map(Arc::new)
                        }),
                    };
                    let e = match ready {
                        Ok(e) => e,
                        Err(e) => {
                            (job.report)(Event::Failed(e));
                            continue;
                        }
                    };
                    engine = Some(e.clone());
                    let report = &mut job.report;
                    let result = e.transcribe(&job.ogg, &mut |text| {
                        report(Event::Partial(text.to_string()));
                    });
                    (job.report)(match result {
                        Ok(text) => Event::Done(text),
                        Err(e) => Event::Failed(e),
                    });
                }
            });
        Mutex::new(tx)
    })
}

/// Transcribes a voice message (Ogg/Opus) on the worker; `report` is called
/// from it.
pub fn start(ogg: Vec<u8>, report: impl FnMut(Event) + Send + 'static) {
    let job = Job {
        ogg,
        report: Box::new(report),
    };
    if let Err(mut e) = worker().lock().unwrap_or_else(|e| e.into_inner()).send(job) {
        (e.0.report)(Event::Failed("the transcription thread is gone".into()));
    }
}
