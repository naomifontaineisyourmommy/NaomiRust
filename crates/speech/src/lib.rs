//! Voice messages to text on this computer, with the recognizer Telegram's
//! mobile apps use for on-device dictation and voice message transcription
//! (`VoiceTranscriber`): tinyasr's full-context pass over the whole
//! recording, in every language of the pack at once (it keeps, piece by piece,
//! the transcript it is surest of: no separate language ID).

pub mod ogg;
pub mod routing;
pub mod rules;

use std::path::Path;

/// `tinyasr_version()`: the model files' format this library reads, sent
/// with `messages.getTranscriptionModels`.
pub fn library_version() -> i32 {
    tinyasr::version() as i32
}

/// `Beam`: 2 on machines with fewer than 4 physical cores, else 4.
pub fn beam() -> usize {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    if cores < 4 { 2 } else { 4 }
}

/// `Threads`: the cores for the bigger steps, at most 4.
pub fn threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, 4)
}

/// A loaded recognizer (`tinyasr_models`) with Silero VAD.
pub struct Engine {
    models: tinyasr::Models,
}

/// Speech within the first 20 ms (about -38 dBFS) needs a 160 ms lead of
/// silence (`kOnsetSamples`, `kOnsetLevel`, `kLeadSamples`).
const ONSET_SAMPLES: usize = 20 * 16;
const ONSET_LEVEL: f32 = 400. / 32768.;
const LEAD_SAMPLES: usize = 160 * 16;

impl Engine {
    /// `LoadRecognizer`: the model file and the VAD.
    pub fn load(model: &Path, vad: &Path) -> Result<Engine, String> {
        let read = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
        let asr = read(model)?;
        let vad = read(vad)?;
        let mut models = tinyasr::Models::load(tinyasr::Files {
            asr: &asr,
            vad: &vad,
        })
        .map_err(|e| format!("tinyasr_load: {e}"))?;
        models.set_threads(threads());
        Ok(Engine { models })
    }

    /// The model's own language codes.
    pub fn langs(&self) -> Vec<String> {
        self.models
            .langs()
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// `Transcriber::Recognize`: the text of 16 kHz mono samples in the
    /// route's codes (empty: all of the model's); `progress(text so far)`
    /// after each piece, `stop` checked between them.
    pub fn transcribe_samples(
        &self,
        audio: &[f32],
        codes: &[&str],
        progress: &mut dyn FnMut(&str),
        stop: &dyn Fn() -> bool,
    ) -> Result<String, String> {
        let speaking = audio
            .iter()
            .take(ONSET_SAMPLES)
            .any(|s| s.abs() >= ONSET_LEVEL);
        let lead = if speaking { LEAD_SAMPLES } else { 0 };
        let mut pcm = vec![0f32; audio.len() + lead];
        pcm[lead..].copy_from_slice(audio);
        let run = tinyasr::Transcription::new(&self.models, &pcm, codes, beam());
        let mut text = String::new();
        for words in run {
            if stop() {
                break;
            }
            for w in words {
                if w.text.is_empty() {
                    continue;
                }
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

/// The language identifier (`tinylid`).
pub struct Identifier {
    model: tinylid::Model,
}

/// `kIdentifierSamples`: the first 90 s are heard.
const IDENTIFIER_SAMPLES: usize = 90 * 16_000;

impl Identifier {
    pub fn load(path: &Path) -> Result<Identifier, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let model = tinylid::Model::from_bytes(&bytes).map_err(|e| format!("tinylid_load: {e}"))?;
        Ok(Identifier { model })
    }

    /// `LanguageLabels`.
    pub fn labels(&self) -> Vec<String> {
        self.model.languages().to_vec()
    }

    /// `Identify`: the languages' probabilities from the speech of the first
    /// 90 s, empty with too little speech.
    pub fn identify(&self, audio: &[f32]) -> Vec<f32> {
        let count = audio.len().min(IDENTIFIER_SAMPLES);
        let samples: Vec<i16> = audio[..count]
            .iter()
            .map(|s| (s * 32768.).clamp(-32768., 32767.) as i16)
            .collect();
        let speech = routing::speech_only(&samples);
        if !routing::final_check_due(speech.len() / 16) {
            return Vec::new();
        }
        let probs = self.model.predict(&speech, tinylid::Mode::Fast);
        self.model.restrict(&probs, &[])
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
