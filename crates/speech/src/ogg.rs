//! A voice message (Ogg with Opus, as Telegram records them) to 16 kHz mono
//! samples: the pages' packets (RFC 3533), the Opus header's pre-skip
//! (RFC 7845), every audio packet through a pure-Rust Opus decoder (`opus-rs`, a port of libopus).

use opus_rs::OpusDecoder;

/// The recognizer's sample rate.
pub const RATE: u32 = 16_000;

/// The packets of an Ogg stream (one logical stream; others are skipped),
/// in order, joined across pages.
fn packets(data: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let mut out = Vec::new();
    let mut partial: Vec<u8> = Vec::new();
    let mut serial = None;
    let mut at = 0;
    while at + 27 <= data.len() {
        if &data[at..at + 4] != b"OggS" {
            return Err(format!("not an Ogg page at {at}"));
        }
        let page_serial =
            u32::from_le_bytes([data[at + 14], data[at + 15], data[at + 16], data[at + 17]]);
        let segments = data[at + 26] as usize;
        let table = at + 27;
        let body = table + segments;
        if body > data.len() {
            return Err("a cut Ogg page".into());
        }
        let lacing = &data[table..body];
        let size: usize = lacing.iter().map(|&l| l as usize).sum();
        if body + size > data.len() {
            return Err("a cut Ogg page".into());
        }
        let ours = *serial.get_or_insert(page_serial) == page_serial;
        if ours {
            let mut pos = body;
            for &l in lacing {
                partial.extend_from_slice(&data[pos..pos + l as usize]);
                pos += l as usize;
                // A segment under 255 bytes ends its packet.
                if l < 255 {
                    out.push(std::mem::take(&mut partial));
                }
            }
        }
        at = body + size;
    }
    Ok(out)
}

/// The whole recording as 16 kHz mono samples in [-1, 1].
pub fn decode(data: &[u8]) -> Result<Vec<f32>, String> {
    decode_at(data, RATE)
}

/// The same decoded at `rate` (8, 12, 16, 24 or 48 kHz).
pub fn decode_at(data: &[u8], rate: u32) -> Result<Vec<f32>, String> {
    let packets = packets(data)?;
    let head = packets.first().ok_or("an empty Ogg stream")?;
    if head.len() < 19 || &head[..8] != b"OpusHead" {
        return Err("not an Opus stream".into());
    }
    let channels = head[9].max(1) as usize;
    // Samples at 48 kHz to drop at the start (the encoder's delay).
    let pre_skip = u16::from_le_bytes([head[10], head[11]]) as usize;
    let channels = channels.min(2);
    let mut decoder =
        OpusDecoder::new(rate as i32, channels).map_err(|e| format!("opus decoder: {e}"))?;
    // 120 ms, the longest packet.
    let max = rate as usize * 120 / 1000;
    let mut frame = vec![0f32; max * channels];
    let mut audio = Vec::new();
    // The second packet is OpusTags; audio follows.
    for packet in packets.iter().skip(2) {
        if packet.is_empty() {
            continue;
        }
        let n = decoder
            .decode(packet, max, &mut frame)
            .map_err(|e| format!("opus packet: {e}"))?;
        for i in 0..n {
            let sample = if channels == 2 {
                (frame[2 * i] + frame[2 * i + 1]) / 2.
            } else {
                frame[i]
            };
            audio.push(sample);
        }
    }
    let skip = (pre_skip * rate as usize / 48_000).min(audio.len());
    audio.drain(..skip);
    Ok(audio)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An Ogg page of `packets` (each under 255 bytes).
    fn page(serial: u32, packets: &[&[u8]]) -> Vec<u8> {
        let mut p = b"OggS".to_vec();
        p.extend_from_slice(&[0, 0]);
        p.extend_from_slice(&[0; 8]);
        p.extend_from_slice(&serial.to_le_bytes());
        p.extend_from_slice(&[0; 8]);
        p.push(packets.len() as u8);
        for packet in packets {
            p.push(packet.len() as u8);
        }
        for packet in packets {
            p.extend_from_slice(packet);
        }
        p
    }

    #[test]
    fn packets_of_pages() {
        let mut data = page(7, &[b"OpusHead", b"OpusTags"]);
        data.extend(page(9, &[b"other"]));
        data.extend(page(7, &[b"a", b"bc"]));
        let got = packets(&data).unwrap();
        assert_eq!(
            got,
            vec![
                b"OpusHead".to_vec(),
                b"OpusTags".to_vec(),
                b"a".to_vec(),
                b"bc".to_vec()
            ]
        );
    }

    #[test]
    fn a_packet_across_pages() {
        // 255 bytes then 3: one packet of 258.
        let mut p = b"OggS".to_vec();
        p.extend_from_slice(&[0; 22]);
        p.push(1);
        p.push(255);
        p.extend_from_slice(&[1; 255]);
        p.extend(page(0, &[&[2, 2, 2]]));
        let got = packets(&p).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].len(), 258);
    }

    #[test]
    fn not_opus() {
        let data = page(1, &[b"vorbis..something"]);
        assert!(decode(&data).is_err());
    }
}
