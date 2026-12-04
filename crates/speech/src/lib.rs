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

/// Samples at `rate` brought to the recognizer's 16 kHz: each output sample
/// averages the input it covers (a box low-pass, enough for speech), then
/// linear between neighbours when upsampling.
pub fn resample_16k(samples: &[f32], rate: u32) -> Vec<f32> {
    const OUT: f64 = 16_000.;
    if rate == 0 || samples.is_empty() {
        return Vec::new();
    }
    if rate == 16_000 {
        return samples.to_vec();
    }
    let step = rate as f64 / OUT;
    let count = (samples.len() as f64 / step).floor() as usize;
    let last = samples.len() - 1;
    (0..count)
        .map(|i| {
            let from = i as f64 * step;
            if step <= 1. {
                let at = from.floor() as usize;
                let f = (from - at as f64) as f32;
                let (a, b) = (samples[at.min(last)], samples[(at + 1).min(last)]);
                a + (b - a) * f
            } else {
                let (a, b) = (from as usize, ((from + step) as usize).min(samples.len()));
                let part = &samples[a.min(last)..b.max(a + 1).min(samples.len())];
                part.iter().sum::<f32>() / part.len().max(1) as f32
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn resample_lengths() {
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.01).sin()).collect();
        assert_eq!(super::resample_16k(&tone, 48_000).len(), 16_000);
        assert_eq!(super::resample_16k(&tone[..44_100], 44_100).len(), 16_000);
        assert_eq!(super::resample_16k(&tone[..8_000], 8_000).len(), 16_000);
    }
}
