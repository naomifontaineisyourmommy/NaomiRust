//! Voice messages transcribed on this computer (tdesktop's
//! `Speech::Transcriber`, run by `Api::Transcribes::transcribeLocally`): one
//! worker thread decodes the sound to 16 kHz, and `speech::transcribe`
//! identifies the language, picks the model and runs it. One transcription
//! at a time: a new one stops the one going on (`transcribeLocally` forgets
//! the previous), and the button stops a running one.
//!
//! Round videos are transcribed here too (NaomiRust's: tdesktop sends them to
//! the server).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

use tdr_data::tdr_storage::PeerKey;

use crate::speech::Outcome;

/// What a transcription reports.
pub enum Event {
    /// The text so far (pieces come one after another).
    Partial(String),
    Done(String),
    /// No model may be used here: the Transcription box opens
    /// (`ShowDictationSettings`).
    Unavailable,
    TooLong,
    Failed(String),
    /// Another one took its place, or the button stopped it.
    Stopped,
}

struct Job {
    bytes: Vec<u8>,
    stop: Arc<AtomicBool>,
    report: Box<dyn FnMut(Event) + Send>,
}

/// The message being transcribed and its stop flag.
type Current = Option<((PeerKey, i32), Arc<AtomicBool>)>;
static CURRENT: Mutex<Current> = Mutex::new(None);

fn worker() -> &'static Mutex<Sender<Job>> {
    static WORKER: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        let _ = std::thread::Builder::new()
            .name("transcription".into())
            .spawn(move || {
                while let Ok(mut job) = rx.recv() {
                    let stop = job.stop.clone();
                    if stop.load(Ordering::Relaxed) {
                        (job.report)(Event::Stopped);
                        continue;
                    }
                    // Voice messages are Ogg/Opus, round videos MP4 with AAC.
                    let audio = if job.bytes.starts_with(b"OggS") {
                        tdr_speech::ogg::decode(&job.bytes)
                    } else {
                        video_audio(&job.bytes)
                    };
                    job.bytes = Vec::new();
                    let audio = match audio {
                        Ok(audio) => audio,
                        Err(e) => {
                            (job.report)(Event::Failed(e));
                            continue;
                        }
                    };
                    let report = &mut job.report;
                    let mut progress = |text: &str| report(Event::Partial(text.to_string()));
                    let stopped = || stop.load(Ordering::Relaxed);
                    let outcome = crate::speech::transcribe(&audio, &mut progress, &stopped);
                    (job.report)(if stop.load(Ordering::Relaxed) {
                        Event::Stopped
                    } else {
                        match outcome {
                            Outcome::Done(text) => Event::Done(text),
                            Outcome::Unavailable => Event::Unavailable,
                            Outcome::TooLong => Event::TooLong,
                            Outcome::Failed(e) => Event::Failed(e),
                        }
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
/// worker, stopping the one going on; `report` is called from it.
pub fn start(message: (PeerKey, i32), bytes: Vec<u8>, report: impl FnMut(Event) + Send + 'static) {
    let stop = Arc::new(AtomicBool::new(false));
    if let Some((_, previous)) = CURRENT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace((message, stop.clone()))
    {
        previous.store(true, Ordering::Relaxed);
    }
    let job = Job {
        bytes,
        stop,
        report: Box::new(report),
    };
    if let Err(mut e) = worker().lock().unwrap_or_else(|e| e.into_inner()).send(job) {
        (e.0.report)(Event::Failed("the transcription thread is gone".into()));
    }
}

/// The button stopped a running transcription (`Transcribes::forget`).
pub fn stop(message: (PeerKey, i32)) {
    let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    if current.as_ref().is_some_and(|(m, _)| *m == message)
        && let Some((_, flag)) = current.take()
    {
        flag.store(true, Ordering::Relaxed);
    }
}
