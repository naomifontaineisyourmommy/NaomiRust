//! Where the sound of an MP4 starts: its track's edit list (`elst`). Encoders
//! put their delay (20-50 ms of nothing for AAC) before the start and say so
//! there; symphonia reads the list but doesn't apply it.

use std::io::{Read, Seek, SeekFrom};

/// A larger `moov` isn't read (it is a few bytes per frame).
const MAX_MOOV: u64 = 64 << 20;

/// The next box of `data`: its type, its body, the rest.
fn next_box(data: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let size = u32::from_be_bytes(data.get(..4)?.try_into().ok()?) as usize;
    let kind = data.get(4..8)?;
    let (head, size) = match size {
        0 => (8, data.len()),
        1 => (
            16,
            u64::from_be_bytes(data.get(8..16)?.try_into().ok()?) as usize,
        ),
        n => (8, n),
    };
    Some((kind, data.get(head..size)?, data.get(size..)?))
}

fn find<'a>(mut data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    let Some((first, rest)) = path.split_first() else {
        return Some(data);
    };
    while let Some((kind, body, after)) = next_box(data) {
        if kind == *first {
            return find(body, rest);
        }
        data = after;
    }
    None
}

fn be(data: &[u8], at: usize, len: usize) -> Option<u64> {
    let bytes = data.get(at..at + len)?;
    Some(bytes.iter().fold(0, |v, b| v << 8 | u64::from(*b)))
}

/// The units a second of `mvhd` and `mdhd`.
fn timescale(header: &[u8]) -> Option<f64> {
    let at = if *header.first()? == 1 { 20 } else { 12 };
    be(header, at, 4).filter(|v| *v > 0).map(|v| v as f64)
}

/// Seconds of the sound track's own time at the movie's zero.
fn offset_in(moov: &[u8]) -> Option<f64> {
    let movie_scale = timescale(find(moov, &[b"mvhd"])?)?;
    let mut rest = moov;
    while let Some((kind, trak, after)) = next_box(rest) {
        rest = after;
        let sound = kind == b"trak"
            && find(trak, &[b"mdia", b"hdlr"]).is_some_and(|h| h.get(8..12) == Some(b"soun"));
        if !sound {
            continue;
        }
        let scale = timescale(find(trak, &[b"mdia", b"mdhd"])?)?;
        let list = find(trak, &[b"edts", b"elst"])?;
        let wide = *list.first()? == 1;
        let (width, entry) = if wide { (8, 20) } else { (4, 12) };
        let mut shown_later = 0.;
        for i in 0..be(list, 4, 4)?.min(16) as usize {
            let length = be(list, 8 + i * entry, width)?;
            let start = be(list, 8 + i * entry + width, width)?;
            let empty = start == if wide { u64::MAX } else { u64::from(u32::MAX) };
            if empty {
                shown_later += length as f64 / movie_scale;
            } else {
                return Some(start as f64 / scale - shown_later);
            }
        }
        return None;
    }
    None
}

/// The offset of a file (zero when it isn't an MP4 or has no edits).
pub fn offset(file: &mut (impl Read + Seek), size: u64) -> f64 {
    let mut at = 0;
    let mut first = true;
    while at + 8 <= size {
        let mut head = [0; 16];
        let n = head.len().min((size - at) as usize);
        if file.seek(SeekFrom::Start(at)).is_err() || file.read_exact(&mut head[..n]).is_err() {
            return 0.;
        }
        let kind = &head[4..8];
        if first && kind != b"ftyp" {
            return 0.;
        }
        first = false;
        let length = match be(&head, 0, 4) {
            Some(0) => size - at,
            Some(1) => be(&head, 8, 8).unwrap_or(0),
            n => n.unwrap_or(0),
        };
        if length < 8 || length > size - at {
            return 0.;
        }
        if kind == b"moov" {
            if length > MAX_MOOV {
                return 0.;
            }
            let mut moov = vec![0; length as usize];
            let read = file.seek(SeekFrom::Start(at)).is_ok() && file.read_exact(&mut moov).is_ok();
            let body = if read { find(&moov, &[b"moov"]) } else { None };
            return body.and_then(offset_in).unwrap_or(0.);
        }
        at += length;
    }
    0.
}
