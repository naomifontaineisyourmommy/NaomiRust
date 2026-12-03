//! Voice messages to text on this computer, with the recognizer Telegram's
//! mobile apps use for on-device dictation and voice message transcription
//! (`VoiceTranscriber`): tinyasr's full-context pass over the whole
//! recording, in every language of the pack at once (it keeps, piece by piece,
//! the transcript it is surest of: no separate language ID).

pub mod models;
pub mod ogg;

use std::path::Path;

/// A loaded pack with Silero VAD.
pub struct Engine {
    models: tinyasr::Models,
}

impl Engine {
    /// Loads `pack` from `dir` (see [`models::ensure`]); `threads` for the
    /// bigger steps.
    pub fn load(dir: &Path, pack: &str, threads: usize) -> Result<Engine, String> {
        let read = |name: &str| std::fs::read(dir.join(name)).map_err(|e| format!("{name}: {e}"));
        let asr = read(&models::pack_file(pack))?;
        let vad = read(models::VAD)?;
        let mut models = tinyasr::Models::load(tinyasr::Files {
            asr: &asr,
            vad: &vad,
        })
        .map_err(|e| format!("{pack}: {e}"))?;
        models.set_threads(threads.max(1));
        Ok(Engine { models })
    }

    /// The text of a voice message (Ogg/Opus bytes); empty when nothing was
    /// said. `langs`: the ones it may be in (with several the recognizer
    /// picks for each piece; none: all of the pack's). `progress(text so
    /// far)` after each piece.
    pub fn transcribe(
        &self,
        ogg: &[u8],
        langs: &[&str],
        progress: &mut dyn FnMut(&str),
    ) -> Result<String, String> {
        let audio = ogg::decode(ogg)?;
        self.transcribe_samples(&audio, langs, progress)
    }

    /// The text of 16 kHz mono samples.
    pub fn transcribe_samples(
        &self,
        audio: &[f32],
        langs: &[&str],
        progress: &mut dyn FnMut(&str),
    ) -> Result<String, String> {
        let run = tinyasr::Transcription::new(&self.models, audio, langs, tinyasr::DEFAULT_BEAM);
        let mut text = String::new();
        for words in run {
            for w in words {
                if !text.is_empty() && !w.join {
                    text.push(' ');
                }
                text.push_str(&w.text);
            }
            progress(&text);
        }
        Ok(text)
    }
}
