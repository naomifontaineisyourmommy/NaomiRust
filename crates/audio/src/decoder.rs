//! Sound files to stereo samples: symphonia's demuxers and decoders, `opus-rs`
//! for Opus and Media Foundation for the AAC symphonia doesn't know (HE-AAC,
//! more than two channels).

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use opus_rs::OpusDecoder;
#[cfg(windows)]
use symphonia::core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::packet::Packet;
use symphonia::core::units::{Time, TimeBase};

use crate::{Frame, Sound, Source};

/// A [`Source`] as symphonia reads it.
struct Reader {
    source: Arc<dyn Source>,
    cancel: Arc<AtomicBool>,
    at: u64,
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("cancelled"));
        }
        let n = self
            .source
            .read_at(self.at, buf, &self.cancel)
            .ok_or_else(|| io::Error::other("the file is gone"))?;
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.source.size().checked_add_signed(by),
        };
        self.at = at.ok_or_else(|| io::Error::other("a seek before the start"))?;
        Ok(self.at)
    }
}

impl MediaSource for Reader {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.source.size())
    }
}

enum Codec {
    Symphonia(Box<dyn AudioDecoder>),
    Opus {
        decoder: Box<OpusDecoder>,
        channels: usize,
    },
    #[cfg(windows)]
    Windows(crate::aac::AacDecoder),
}

/// Opus always plays at 48 kHz; its longest packet is 120 ms.
const OPUS_RATE: u32 = 48_000;
const OPUS_MAX: usize = OPUS_RATE as usize * 120 / 1000;

fn codec_of(params: &AudioCodecParameters) -> Result<(Codec, u32), String> {
    if params.codec == CODEC_ID_OPUS {
        let channels = params.channels.as_ref().map_or(1, |c| c.count());
        if channels > 2 {
            return Err("surround Opus".into());
        }
        let channels = channels.max(1);
        let decoder = OpusDecoder::new(OPUS_RATE as i32, channels)?;
        let decoder = Box::new(decoder);
        return Ok((Codec::Opus { decoder, channels }, OPUS_RATE));
    }
    match symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
    {
        Ok(decoder) => {
            let rate = decoder.codec_params().sample_rate.or(params.sample_rate);
            let rate = rate.filter(|r| *r > 0).ok_or("no sample rate")?;
            Ok((Codec::Symphonia(decoder), rate))
        }
        #[cfg(windows)]
        Err(Error::Unsupported(_)) if params.codec == CODEC_ID_AAC => {
            let config = params.extra_data.as_deref().unwrap_or_default();
            let decoder = crate::aac::AacDecoder::new(config)?;
            let rate = decoder.rate();
            Ok((Codec::Windows(decoder), rate))
        }
        Err(e) => Err(e.to_string()),
    }
}

/// A seek goes this much earlier: what a decoder gives first depends on the
/// packets before (80 ms for Opus, several packets for a low bitrate MP3).
const WARM_UP: f64 = 0.2;

/// A sound file being decoded.
pub struct Decoder {
    source: Arc<dyn Source>,
    cancel: Arc<AtomicBool>,
    format: Box<dyn FormatReader>,
    codec: Codec,
    track: u32,
    time_base: TimeBase,
    rate: u32,
    duration: Option<Duration>,
    /// Seconds of the track's time at zero.
    offset: f64,
    /// The demuxer stands at its end, or in the middle of a read cut off:
    /// a seek opens the file anew.
    broken: bool,
    ended: bool,
    samples: Vec<f32>,
}

impl Decoder {
    /// Opens a file; waits for its header. `cancel` makes reads give up, after
    /// that only `seek` goes on.
    pub fn open(source: Arc<dyn Source>, cancel: Arc<AtomicBool>) -> Result<Decoder, String> {
        let mut reader = Reader {
            source: source.clone(),
            cancel: cancel.clone(),
            at: 0,
        };
        let offset = crate::edits::offset(&mut reader, source.size());
        reader.at = 0;
        let stream = MediaSourceStream::new(Box::new(reader), Default::default());
        let format = symphonia::default::get_probe()
            .probe(&Hint::new(), stream, Default::default(), Default::default())
            .map_err(|e| e.to_string())?;
        let track = format.default_track(TrackType::Audio).ok_or("no sound")?;
        let params = track.codec_params.as_ref().and_then(|p| p.audio());
        let (codec, rate) = codec_of(params.ok_or("an unknown codec")?)?;
        let time_base = track
            .time_base
            .or_else(|| TimeBase::try_from_recip(rate))
            .ok_or("no time base")?;
        let duration = track
            .duration
            .and_then(|d| time_base.calc_duration(d))
            .map(|t| Duration::from_secs_f64((t.as_secs_f64() - offset).max(0.)))
            .filter(|d| !d.is_zero());
        Ok(Decoder {
            track: track.id,
            source,
            cancel,
            format,
            codec,
            time_base,
            rate,
            duration,
            offset,
            broken: false,
            ended: false,
            samples: Vec::new(),
        })
    }

    /// Decodes a packet to `out`; the moment of its first frame.
    fn decode(&mut self, packet: &Packet, out: &mut Vec<Frame>) -> Result<f64, String> {
        let pts = self
            .time_base
            .calc_time_saturating(packet.pts)
            .as_secs_f64()
            - self.offset;
        let seconds = |d| self.time_base.calc_duration_saturating(d).as_secs_f64();
        let trim_start = seconds(packet.trim_start);
        match &mut self.codec {
            Codec::Symphonia(decoder) => match decoder.decode(packet) {
                Ok(audio) => {
                    let channels = audio.spec().channels().count();
                    audio.copy_to_vec_interleaved(&mut self.samples);
                    to_stereo(&self.samples, channels, out);
                }
                // A damaged packet is skipped (the gap is played as silence).
                Err(Error::DecodeError(e)) => tracing::debug!("sound: {e}"),
                Err(Error::IoError(e)) => tracing::debug!("sound: {e}"),
                Err(e) => return Err(e.to_string()),
            },
            Codec::Opus { decoder, channels } => {
                self.samples.resize(OPUS_MAX * *channels, 0.);
                match decoder.decode(&packet.data, OPUS_MAX, &mut self.samples) {
                    Ok(n) => {
                        let rate = f64::from(OPUS_RATE);
                        let from = ((trim_start * rate).round() as usize).min(n);
                        let cut = (seconds(packet.trim_end) * rate).round() as usize;
                        let to = n.saturating_sub(cut).max(from);
                        let part = &self.samples[from * *channels..to * *channels];
                        to_stereo(part, *channels, out);
                    }
                    Err(e) => tracing::debug!("sound: {e}"),
                }
            }
            #[cfg(windows)]
            Codec::Windows(decoder) => {
                let at = decoder.decode(&packet.data, pts, &mut self.samples)?;
                to_stereo(&self.samples, decoder.channels(), out);
                return Ok(at);
            }
        }
        Ok(pts + trim_start)
    }

    fn reset_codec(&mut self) {
        match &mut self.codec {
            Codec::Symphonia(decoder) => decoder.reset(),
            Codec::Opus { decoder, channels } => {
                if let Ok(new) = OpusDecoder::new(OPUS_RATE as i32, *channels) {
                    **decoder = new;
                }
            }
            #[cfg(windows)]
            Codec::Windows(decoder) => decoder.reset(),
        }
    }

    fn reopen(&mut self) -> Result<(), String> {
        *self = Decoder::open(self.source.clone(), self.cancel.clone())?;
        Ok(())
    }

    /// Reads up to a moment from the start: for a file whose demuxer can't go
    /// there (an MP4 with another track that is shorter, a cover).
    fn skip_to(&mut self, seconds: f64) -> Result<(), String> {
        self.reopen()?;
        loop {
            match self.format.next_packet() {
                Ok(Some(p)) if p.track_id != self.track => {}
                Ok(Some(p)) => {
                    let at = self.time_base.calc_time_saturating(p.pts).as_secs_f64();
                    if at >= seconds {
                        return Ok(());
                    }
                }
                Ok(None) => {
                    self.ended = true;
                    return Ok(());
                }
                Err(e) => {
                    self.broken = true;
                    return Err(e.to_string());
                }
            }
        }
    }
}

impl Sound for Decoder {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn duration(&self) -> Option<Duration> {
        self.duration
    }

    fn read(&mut self, out: &mut Vec<Frame>) -> Result<Option<f64>, String> {
        let start = out.len();
        while !self.ended {
            match self.format.next_packet() {
                Ok(Some(packet)) => {
                    if packet.track_id != self.track {
                        continue;
                    }
                    let at = self.decode(&packet, out)?;
                    if out.len() > start {
                        return Ok(Some(at));
                    }
                }
                // (A second stream chained in an Ogg file isn't played.)
                Ok(None) | Err(Error::ResetRequired) => {
                    self.ended = true;
                    // (An MP4's demuxer doesn't go on after its end.)
                    self.broken = true;
                }
                Err(Error::IoError(e)) if e.kind() == io::ErrorKind::UnexpectedEof => {
                    self.ended = true;
                    self.broken = true;
                }
                Err(e) => {
                    self.broken = true;
                    return Err(e.to_string());
                }
            }
        }
        Ok(None)
    }

    fn seek(&mut self, seconds: f64) -> Result<(), String> {
        if self.broken {
            self.reopen()?;
        }
        self.ended = false;
        let target = (seconds + self.offset - WARM_UP).max(0.);
        let mode = if self.source.is_complete() {
            SeekMode::Accurate
        } else {
            SeekMode::Coarse
        };
        let to = SeekTo::Time {
            time: Time::try_from_secs_f64(target).ok_or("a bad moment")?,
            track_id: Some(self.track),
        };
        if self.duration.is_some_and(|d| seconds >= d.as_secs_f64()) {
            self.ended = true;
            return Ok(());
        }
        let result = self.format.seek(mode, to);
        self.reset_codec();
        match result {
            Ok(_) => Ok(()),
            Err(Error::SeekError(_)) => self.skip_to(target),
            Err(e) => {
                self.broken = true;
                Err(e.to_string())
            }
        }
    }
}

/// Interleaved samples of any number of channels (in the usual order: front,
/// center, bass, then pairs) to stereo.
fn to_stereo(samples: &[f32], channels: usize, out: &mut Vec<Frame>) {
    const SIDE: f32 = std::f32::consts::FRAC_1_SQRT_2;
    match channels {
        0 => {}
        1 => out.extend(samples.iter().map(|&s| [s, s])),
        2 => out.extend(samples.as_chunks::<2>().0),
        n => {
            let center = (n != 4).then_some(2);
            let pairs = match n {
                4 => 2,
                5 => 3,
                _ => 4,
            };
            let count = n.saturating_sub(pairs) / 2;
            let whole = 1. + SIDE * (count as f32 + if center.is_some() { 1. } else { 0. });
            out.extend(samples.chunks_exact(n).map(|f| {
                let middle = center.map_or(0., |c| f[c] * SIDE);
                let side = |ch: usize| {
                    let around: f32 = (0..count).map(|i| f[pairs + 2 * i + ch] * SIDE).sum();
                    (f[ch] + middle + around) / whole
                };
                [side(0), side(1)]
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(bytes: &[u8]) -> Decoder {
        Decoder::open(Arc::new(bytes.to_vec()), Default::default()).unwrap()
    }

    /// Everything from a moment on, and the moment.
    fn rest(d: &mut Decoder) -> (f64, Vec<Frame>) {
        let mut all = Vec::new();
        let start = d.read(&mut all).unwrap().unwrap();
        loop {
            let want = start + all.len() as f64 / f64::from(d.rate());
            let Some(at) = d.read(&mut all).unwrap() else {
                return (start, all);
            };
            assert!((at - want).abs() < 0.003, "{at} after {want}");
        }
    }

    /// The tone's frequency by its zero crossings.
    fn pitch(frames: &[Frame], rate: u32) -> f64 {
        let up = frames.windows(2).filter(|w| w[0][0] < 0. && w[1][0] >= 0.);
        up.count() as f64 * f64::from(rate) / frames.len() as f64
    }

    /// Two seconds: 440 Hz, from the first second on 880 Hz.
    fn check(bytes: &[u8], rate: u32) {
        let mut d = open(bytes);
        assert_eq!(d.rate(), rate);
        let length = d.duration().unwrap().as_secs_f64();
        assert!((length - 2.02).abs() < 0.06, "{length} s");
        let (start, all) = rest(&mut d);
        assert!(start <= 0.001, "starts at {start}");
        let at = |s: f64| ((s - start) * f64::from(rate)) as usize;
        let peak = all.iter().fold(0f32, |m, f| m.max(f[0].abs()));
        assert!((0.12..0.3).contains(&peak), "peak {peak}");
        let low = pitch(&all[at(0.2)..at(0.97)], rate);
        let high = pitch(&all[at(1.03)..at(1.9)], rate);
        assert!((low - 440.).abs() < 5., "{low} Hz");
        assert!((high - 880.).abs() < 10., "{high} Hz");
        // After a seek the samples are those of the whole reading.
        for to in [1.5, 0.5] {
            d.seek(to).unwrap();
            let (from, part) = rest(&mut d);
            assert!(from <= to + 0.001 && from > to - 0.6, "{from} for {to}");
            let skip = ((to - from) * f64::from(rate)).round() as usize;
            let n = rate as usize / 10;
            let whole = &all[at(to)..at(to) + n];
            let best = (0..9)
                .map(|shift| {
                    let part = &part[(skip + shift).saturating_sub(4)..][..n];
                    let off = part.iter().zip(whole).map(|(a, b)| (a[0] - b[0]).abs());
                    off.fold(0f32, f32::max)
                })
                .fold(f32::MAX, f32::min);
            assert!(best < 0.03, "{best} off after a seek to {to}");
        }
        d.seek(2.5).unwrap();
        assert!(d.read(&mut Vec::new()).unwrap().is_none());
    }

    #[test]
    fn wav() {
        check(include_bytes!("../tests/data/tone.wav"), 8_000);
    }

    #[test]
    fn flac() {
        check(include_bytes!("../tests/data/tone.flac"), 44_100);
    }

    #[test]
    fn mp3() {
        check(include_bytes!("../tests/data/tone.mp3"), 44_100);
    }

    #[test]
    fn aac() {
        check(include_bytes!("../tests/data/tone.m4a"), 44_100);
    }

    #[test]
    fn vorbis() {
        check(include_bytes!("../tests/data/tone.ogg"), 44_100);
    }

    #[test]
    fn opus() {
        check(include_bytes!("../tests/data/tone.opus"), 48_000);
    }

    /// The system's AAC decoder gives what symphonia gives, at the same time.
    #[cfg(windows)]
    #[test]
    fn aac_of_windows() {
        let bytes = include_bytes!("../tests/data/tone.m4a");
        let (start, want) = rest(&mut open(bytes));
        let mut d = open(bytes);
        let params = d.format.tracks()[0].codec_params.clone().unwrap();
        let config = params.audio().unwrap().extra_data.clone().unwrap();
        d.codec = Codec::Windows(crate::aac::AacDecoder::new(&config).unwrap());
        let (from, got) = rest(&mut d);
        let shift = ((from - start) * 44_100.).round() as i64;
        for i in [20_000i64, 50_000, 80_000] {
            let (a, b) = (want[i as usize][0], got[(i - shift) as usize][0]);
            assert!((a - b).abs() < 0.01, "{a} and {b} at {i}");
        }
    }

    /// A voice message as this client records it.
    #[test]
    fn recorded_voice() {
        let mut recording = tdr_voice::Recording::new().unwrap();
        let tone: Vec<f32> = (0..48_000)
            .map(|i| 0.2 * (i as f32 * 440. * std::f32::consts::TAU / 48_000.).sin())
            .collect();
        recording.push(&tone);
        let voice = recording.finish().unwrap();
        let (start, all) = rest(&mut open(&voice.ogg));
        // (The recording's granules start after the encoder's delay, 6.5 ms.)
        assert!(start.abs() < 0.01, "{start}");
        assert!((all.len() as i64 - 48_000).abs() < 3_000, "{}", all.len());
        // (A recording starts with silence and a fade.)
        assert!((pitch(&all[22_000..42_000], 48_000) - 440.).abs() < 5.);
    }

    #[test]
    fn not_a_sound() {
        let junk = vec![7u8; 4096];
        assert!(Decoder::open(Arc::new(junk), Default::default()).is_err());
        assert!(Decoder::open(Arc::new(Vec::new()), Default::default()).is_err());
    }

    /// A read given up for a seek doesn't spoil the decoder.
    #[test]
    fn goes_on_after_a_cancelled_read() {
        struct Flaky(Vec<u8>, AtomicBool);
        impl Source for Flaky {
            fn size(&self) -> u64 {
                self.0.size()
            }
            fn read_at(&self, at: u64, buf: &mut [u8], cancel: &AtomicBool) -> Option<usize> {
                if self.1.load(Ordering::Relaxed) && at > 40_000 {
                    return None;
                }
                let n = buf.len().min(1000);
                self.0.read_at(at, &mut buf[..n], cancel)
            }
        }
        let bytes = include_bytes!("../tests/data/tone.flac").to_vec();
        let source = Arc::new(Flaky(bytes, AtomicBool::new(false)));
        let mut d = Decoder::open(source.clone(), Default::default()).unwrap();
        source.1.store(true, Ordering::Relaxed);
        let mut out = Vec::new();
        while d.read(&mut out).is_ok_and(|at| at.is_some()) {}
        assert!(d.broken);
        source.1.store(false, Ordering::Relaxed);
        d.seek(1.5).unwrap();
        let (from, _) = rest(&mut d);
        assert!((1.0..=1.5).contains(&from));
    }

    #[test]
    fn surround_to_stereo() {
        let mut out = Vec::new();
        // Only the left and its surround, then only the center.
        to_stereo(
            &[1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.],
            6,
            &mut out,
        );
        assert!(out[0][0] > 0.6 && out[0][1] == 0.);
        assert!((out[1][0] - out[1][1]).abs() < 1e-6 && out[1][0] > 0.2);
        to_stereo(&[1.; 8], 8, &mut out);
        assert!((out[2][0] - 1.).abs() < 1e-5);
    }
}
