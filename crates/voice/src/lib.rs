//! Voice messages as tdesktop records them (`Media::Capture::Instance`):
//! 48 kHz mono, the first 400 ms silent and the next 300 ms faded in, the
//! last 300 ms faded out, Opus at 32 kbps in 20 ms frames muxed into Ogg
//! (RFC 7845), and the waveform: the loudest sample of every 10 ms, then 100
//! bars of 5 bits (`CollectWaveform`, `documentWaveformEncode5bit`).
//!
//! The encoded packets are kept, so a paused recording can be listened to
//! (`Recording::snapshot`) and then go on.

use opus_rs::{Application, OpusEncoder};

/// `kCaptureFrequency` (`Player::kDefaultFrequency`).
pub const RATE: u32 = 48_000;
/// 20 ms, libopus's default frame in ffmpeg.
const FRAME: usize = 960;
/// `kCaptureSkipDuration`, `kCaptureFadeInDuration` in samples.
const SKIP: usize = 400 * 48;
const FADE: usize = 300 * 48;
/// The waveform's peak is taken every 10 ms (`kCaptureFrequency / 100`).
const WAVEFORM_EACH: usize = RATE as usize / 100;
/// `Player::kWaveformSamplesCount`.
pub const WAVEFORM_BARS: usize = 100;
/// ffmpeg's libopus `bit_rate` in tdesktop.
const BITRATE: i32 = 32_000;
/// Pages hold about a second of packets (ffmpeg's `page_duration`).
const PAGE_PACKETS: usize = 50;
/// The longest Opus packet we ask for.
const MAX_PACKET: usize = 4000;

/// A finished (or paused) recording.
#[derive(Clone, Debug, Default)]
pub struct Voice {
    /// The Ogg file.
    pub ogg: Vec<u8>,
    /// 100 bars of 0..=31 (empty for a too short recording).
    pub waveform: Vec<u8>,
    pub duration_ms: u64,
}

/// A recording in progress: feed it 48 kHz mono samples in [-1, 1].
pub struct Recording {
    encoder: OpusEncoder,
    pre_skip: u16,
    /// Samples not encoded yet: the last `FADE` wait for the fade out.
    pending: Vec<f32>,
    packets: Vec<Vec<u8>>,
    /// Samples encoded (`fullSamples`), and fed in all.
    encoded: usize,
    fed: usize,
    /// The peak of every 10 ms (`d->waveform`, 0..=255).
    peaks: Vec<u8>,
    peak: u16,
    peak_count: usize,
}

impl Recording {
    pub fn new() -> Result<Recording, String> {
        let mut encoder = OpusEncoder::new(RATE as i32, 1, Application::Audio)
            .map_err(|e| format!("opus encoder: {e}"))?;
        encoder.bitrate_bps = BITRATE;
        let pre_skip = u16::try_from(encoder.lookahead()).unwrap_or(312);
        Ok(Recording {
            encoder,
            pre_skip,
            pending: Vec::new(),
            packets: Vec::new(),
            encoded: 0,
            fed: 0,
            peaks: Vec::new(),
            peak: 0,
            peak_count: 0,
        })
    }

    /// Samples fed in so far.
    pub fn samples(&self) -> usize {
        self.fed
    }

    /// The level of new samples as tdesktop shows it (0..=32767): the start
    /// is silent and fades in like the recording.
    pub fn level_of(&self, samples: &[f32]) -> u16 {
        let mut max = 0u16;
        for (i, s) in samples.iter().enumerate() {
            let at = self.fed + i;
            if at <= SKIP {
                continue;
            }
            let mut value = to_i16(*s).unsigned_abs();
            if at < SKIP + FADE {
                value = (f32::from(value) * (at - SKIP) as f32 / FADE as f32).round() as u16;
            }
            max = max.max(value);
        }
        max
    }

    /// Feeds samples; every whole frame but the last 300 ms is encoded.
    pub fn push(&mut self, samples: &[f32]) {
        for s in samples {
            let at = self.fed;
            self.fed += 1;
            // `processFrame`: zeroes, then the fade in.
            let value = if at < SKIP {
                0.
            } else if at < SKIP + FADE {
                s * (at - SKIP) as f32 / FADE as f32
            } else {
                *s
            };
            self.pending.push(value.clamp(-1., 1.));
        }
        while self.pending.len() >= FRAME + FADE {
            let frame: Vec<f32> = self.pending.drain(..FRAME).collect();
            self.encode(&frame);
        }
    }

    fn encode(&mut self, frame: &[f32]) {
        for s in frame {
            self.peak = self.peak.max(to_i16(*s).unsigned_abs());
            self.peak_count += 1;
            if self.peak_count == WAVEFORM_EACH {
                self.peak_count = 0;
                self.peaks.push((self.peak / 256) as u8);
                self.peak = 0;
            }
        }
        let mut out = vec![0u8; MAX_PACKET];
        // A frame the encoder refuses is left out (never seen).
        if let Ok(n) = self.encoder.encode(frame, FRAME, &mut out) {
            out.truncate(n);
            self.packets.push(out);
            self.encoded += FRAME;
        }
    }

    /// What is encoded so far, for listening while paused (the last 300 ms
    /// wait for more samples).
    pub fn snapshot(&self) -> Voice {
        self.voice_of(&self.packets, self.encoded, &self.peaks)
    }

    /// The whole recording (the end faded out); `None` when under a second
    /// (`d->fullSamples + capturedSamples < kCaptureFrequency`).
    pub fn finish(mut self) -> Option<Voice> {
        if self.fed < RATE as usize {
            return None;
        }
        self.flush();
        Some(self.voice_of(&self.packets, self.encoded, &self.peaks))
    }

    /// The capture pauses (`Instance::pause`): what waits is faded out and
    /// encoded, so listening hears all of it; samples pushed later continue
    /// the same stream.
    pub fn pause(&mut self) -> Voice {
        self.flush();
        self.snapshot()
    }

    /// Fades out the samples waiting for more (the last 300 ms at most) and
    /// encodes them, the last frame padded with silence.
    fn flush(&mut self) {
        let fade = self.pending.len().min(FADE);
        for (i, s) in self.pending.iter_mut().rev().take(fade).enumerate() {
            *s *= i as f32 / fade as f32;
        }
        let mut rest = std::mem::take(&mut self.pending);
        rest.resize(rest.len().div_ceil(FRAME) * FRAME, 0.);
        for frame in rest.chunks(FRAME) {
            self.encode(frame);
        }
    }

    fn voice_of(&self, packets: &[Vec<u8>], samples: usize, peaks: &[u8]) -> Voice {
        if packets.is_empty() {
            return Voice::default();
        }
        Voice {
            ogg: mux(packets, self.pre_skip),
            waveform: collect_waveform(peaks),
            duration_ms: samples as u64 * 1000 / u64::from(RATE),
        }
    }
}

fn to_i16(s: f32) -> i16 {
    (s.clamp(-1., 1.) * 32767.).round() as i16
}

/// `CollectWaveform`: 100 bars of the 10 ms peaks, scaled to 1.8 times their
/// mean (at least 2500) and cut to 0..=31.
pub fn collect_waveform(peaks: &[u8]) -> Vec<u8> {
    let count = peaks.len();
    if count < WAVEFORM_BARS {
        return Vec::new();
    }
    let mut bars: Vec<u16> = Vec::with_capacity(WAVEFORM_BARS);
    let mut peak = 0u16;
    let mut sum = 0usize;
    for &p in peaks {
        peak = peak.max(u16::from(p) * 256);
        sum += WAVEFORM_BARS;
        if sum >= count {
            sum -= count;
            bars.push(peak);
            peak = 0;
        }
    }
    let total: u64 = bars.iter().map(|&b| u64::from(b)).sum();
    let top = ((total as f64 * 1.8 / bars.len() as f64) as u32).max(2500);
    bars.iter()
        .map(|&b| (31u32.min(u32::from(b).min(top) * 31 / top)) as u8)
        .collect()
}

/// `documentWaveformEncode5bit`: 5-bit values packed little-endian.
pub fn encode_waveform(waveform: &[u8]) -> Vec<u8> {
    let bits = waveform.len() * 5;
    let mut out = vec![0u8; bits.div_ceil(8) + 1];
    for (i, &v) in waveform.iter().enumerate() {
        let bit = i * 5;
        let value = u16::from(v & 0x1f) << (bit % 8);
        out[bit / 8] |= value as u8;
        out[bit / 8 + 1] |= (value >> 8) as u8;
    }
    out.truncate(bits.div_ceil(8));
    out
}

/// The Ogg CRC (polynomial 0x04c11db7, not reflected).
fn crc(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc ^= u32::from(b) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

const SERIAL: u32 = 0x5444_5256;

fn page(out: &mut Vec<u8>, seq: u32, granule: u64, flags: u8, packets: &[&[u8]]) {
    let start = out.len();
    out.extend_from_slice(b"OggS");
    out.push(0);
    out.push(flags);
    out.extend_from_slice(&granule.to_le_bytes());
    out.extend_from_slice(&SERIAL.to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    let mut lacing = Vec::new();
    for p in packets {
        let mut left = p.len();
        while left >= 255 {
            lacing.push(255u8);
            left -= 255;
        }
        lacing.push(left as u8);
    }
    out.push(lacing.len() as u8);
    out.extend_from_slice(&lacing);
    for p in packets {
        out.extend_from_slice(p);
    }
    let sum = crc(&out[start..]);
    out[start + 22..start + 26].copy_from_slice(&sum.to_le_bytes());
}

/// The lacing values a packet takes.
fn segments(packet: &[u8]) -> usize {
    packet.len() / 255 + 1
}

/// Opus packets of 20 ms (mono, 48 kHz) as an Ogg file.
pub fn mux(packets: &[Vec<u8>], pre_skip: u16) -> Vec<u8> {
    let mut out = Vec::new();
    let mut head = b"OpusHead".to_vec();
    head.push(1);
    head.push(1);
    head.extend_from_slice(&pre_skip.to_le_bytes());
    head.extend_from_slice(&RATE.to_le_bytes());
    head.extend_from_slice(&0i16.to_le_bytes());
    head.push(0);
    page(&mut out, 0, 0, 2, &[&head]);
    let vendor = b"NaomiRust";
    let mut tags = b"OpusTags".to_vec();
    tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    tags.extend_from_slice(vendor);
    tags.extend_from_slice(&0u32.to_le_bytes());
    page(&mut out, 1, 0, 0, &[&tags]);
    let mut seq = 2;
    let mut granule = u64::from(pre_skip);
    let mut at = 0;
    while at < packets.len() {
        let mut end = at;
        let mut used = 0;
        while end < packets.len()
            && end - at < PAGE_PACKETS
            && used + segments(&packets[end]) <= 255
        {
            used += segments(&packets[end]);
            end += 1;
        }
        // A packet too long for a page alone never comes from 20 ms frames.
        end = end.max(at + 1);
        granule += ((end - at) * FRAME) as u64;
        let flags = if end == packets.len() { 4 } else { 0 };
        let list: Vec<&[u8]> = packets[at..end].iter().map(Vec::as_slice).collect();
        page(&mut out, seq, granule, flags, &list);
        seq += 1;
        at = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f32) -> Vec<f32> {
        let n = (seconds * RATE as f32) as usize;
        (0..n)
            .map(|i| (i as f32 * 440. * std::f32::consts::TAU / RATE as f32).sin() * 0.5)
            .collect()
    }

    #[test]
    fn too_short_is_nothing() {
        let mut r = Recording::new().unwrap();
        r.push(&tone(0.5));
        assert!(r.finish().is_none());
    }

    #[test]
    fn encodes_a_readable_ogg() {
        let mut r = Recording::new().unwrap();
        for chunk in tone(3.).chunks(4410) {
            r.push(chunk);
        }
        let voice = r.finish().unwrap();
        assert_eq!(voice.waveform.len(), WAVEFORM_BARS);
        assert!(
            (3000..3040).contains(&voice.duration_ms),
            "{}",
            voice.duration_ms
        );
        let decoded = tdr_speech::ogg::decode_at(&voice.ogg, RATE).unwrap();
        let seconds = decoded.len() as f32 / RATE as f32;
        assert!((2.9..3.1).contains(&seconds), "{seconds}");
        // The start is silent, the middle is the tone.
        assert!(decoded[..SKIP / 2].iter().all(|s| s.abs() < 0.05));
        let mid = &decoded[RATE as usize * 3 / 2..RATE as usize * 3 / 2 + 960];
        assert!(mid.iter().any(|s| s.abs() > 0.3));
        // Bars: silent at the start, loud after.
        assert!(voice.waveform[0] < 5);
        assert!(voice.waveform[50] > 20);
    }

    #[test]
    fn pause_keeps_everything_and_continues() {
        let mut r = Recording::new().unwrap();
        for chunk in tone(1.5).chunks(4410) {
            r.push(chunk);
        }
        let paused = r.pause();
        assert!(
            (1500..1530).contains(&paused.duration_ms),
            "{}",
            paused.duration_ms
        );
        // A short piece after resuming still makes a whole message.
        r.push(&tone(0.1));
        let voice = r.finish().unwrap();
        assert!(voice.duration_ms > paused.duration_ms);
        let decoded = tdr_speech::ogg::decode_at(&voice.ogg, RATE).unwrap();
        assert!(decoded.len() as u64 >= voice.duration_ms * 48 - 960);
    }

    #[test]
    fn pages_have_valid_crc() {
        let packets = vec![vec![1u8; 300], vec![2u8; 10]];
        let ogg = mux(&packets, 312);
        let mut at = 0;
        let mut pages = 0;
        while at < ogg.len() {
            let segments = ogg[at + 26] as usize;
            let lacing = &ogg[at + 27..at + 27 + segments];
            let size: usize = lacing.iter().map(|&l| l as usize).sum();
            let end = at + 27 + segments + size;
            let mut copy = ogg[at..end].to_vec();
            let stored = u32::from_le_bytes([copy[22], copy[23], copy[24], copy[25]]);
            copy[22..26].fill(0);
            assert_eq!(crc(&copy), stored);
            at = end;
            pages += 1;
        }
        assert_eq!(pages, 3);
    }

    #[test]
    fn waveform_packs_five_bits() {
        let values: Vec<u8> = (0..100).map(|i| (i % 32) as u8).collect();
        let packed = encode_waveform(&values);
        assert_eq!(packed.len(), 63);
        // Unpacked like `documentWaveformDecode`.
        let unpacked: Vec<u8> = (0..100)
            .map(|i| {
                let bit = i * 5;
                let lo = u16::from(packed[bit / 8]);
                let hi = u16::from(*packed.get(bit / 8 + 1).unwrap_or(&0));
                (((hi << 8 | lo) >> (bit % 8)) & 0x1f) as u8
            })
            .collect();
        assert_eq!(unpacked, values);
    }
}
