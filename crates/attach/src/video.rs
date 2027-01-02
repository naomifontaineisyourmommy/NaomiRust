//! Videos: their length, size, first picture, whether they have sound and can be played
//! while they download (`Media::Clip::PrepareForSending`).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use image::DynamicImage;

pub struct Video {
    pub duration_ms: u64,
    pub has_audio: bool,
    pub supports_streaming: bool,
    /// As it is seen.
    pub size: (u32, u32),
    /// The first picture, as it is seen; of a turned video a smaller one.
    pub frame: DynamicImage,
}

/// `kFindMoovBefore`.
const FIND_MOOV_BEFORE: u64 = 128 * 1024;
/// A larger index isn't read (it is a few bytes per picture).
const MAX_MOOV: u64 = 64 << 20;
/// How much of a WebM is searched for its tracks.
const WEBM_HEAD: u64 = 64 * 1024;

/// What the container says.
#[derive(Debug, Default, PartialEq)]
struct Container {
    has_audio: bool,
    supports_streaming: bool,
    /// Clockwise degrees the picture is turned by when it is shown.
    rotation: u32,
}

fn be(data: &[u8], at: usize, len: usize) -> Option<u64> {
    let bytes = data.get(at..at.checked_add(len)?)?;
    Some(bytes.iter().fold(0, |v, b| v << 8 | u64::from(*b)))
}

/// The boxes of an MP4 one after another: type and body.
fn boxes(mut data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let kind = data.get(4..8)?;
        let (head, size) = match be(data, 0, 4)? {
            0 => (8, data.len()),
            1 => (16, usize::try_from(be(data, 8, 8)?).ok()?),
            n => (8, n as usize),
        };
        let body = data.get(head..size)?;
        data = data.get(size..)?;
        Some((kind, body))
    })
}

fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |data, kind| {
        boxes(data).find(|(k, _)| *k == *kind).map(|(_, body)| body)
    })
}

/// The turn in a track header's matrix: of its a, b, c, d (16.16 numbers).
fn rotation(tkhd: &[u8]) -> u32 {
    let at = if tkhd.first() == Some(&1) { 52 } else { 40 };
    let value = |n: usize| be(tkhd, at + n * 4, 4).map_or(0, |v| (v as u32 as i32).signum());
    match (value(0), value(1), value(3), value(4)) {
        (0, 1, -1, 0) => 90,
        (-1, 0, 0, -1) => 180,
        (0, -1, 1, 0) => 270,
        _ => 0,
    }
}

fn of_moov(moov: &[u8]) -> (bool, u32) {
    let (mut sound, mut turned) = (false, None);
    for (_, track) in boxes(moov).filter(|(k, _)| *k == b"trak") {
        let handler = find(track, &[b"mdia", b"hdlr"]).and_then(|h| h.get(8..12));
        match handler {
            Some(b"soun") => sound = true,
            Some(b"vide") if turned.is_none() => {
                turned = find(track, &[b"tkhd"]).map(rotation);
            }
            _ => {}
        }
    }
    (sound, turned.unwrap_or(0))
}

/// `CheckStreamingSupport` and the tracks of an MP4. As there, the index may stand behind
/// the data when the box before it starts early: players ask for the file's end then.
fn of_mp4(file: &mut (impl Read + Seek), size: u64) -> std::io::Result<Container> {
    let mut result = Container::default();
    let (mut at, mut before) = (0, 0);
    while at + 8 <= size {
        let mut head = [0; 16];
        let n = head.len().min((size - at) as usize);
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut head[..n])?;
        let length = match be(&head, 0, 4) {
            Some(0) => size - at,
            Some(1) => be(&head, 8, 8).unwrap_or(0),
            n => n.unwrap_or(0),
        };
        if length < 8 || length > size - at {
            break;
        }
        if &head[4..8] == b"moov" {
            result.supports_streaming = before < FIND_MOOV_BEFORE;
            if length <= MAX_MOOV {
                let mut moov = vec![0; length as usize];
                file.seek(SeekFrom::Start(at))?;
                file.read_exact(&mut moov)?;
                let body = find(&moov, &[b"moov"]).unwrap_or_default();
                (result.has_audio, result.rotation) = of_moov(body);
            }
            break;
        }
        before = at;
        at += length;
    }
    Ok(result)
}

/// A WebM's sound is always Opus or Vorbis, named before the data starts.
fn webm_has_audio(head: &[u8]) -> bool {
    const CLUSTER: &[u8] = &[0x1F, 0x43, 0xB6, 0x75];
    let has = |what: &[u8]| head.windows(what.len()).position(|w| w == what);
    let sound = has(b"A_OPUS").or_else(|| has(b"A_VORBIS"));
    sound.is_some_and(|at| has(CLUSTER).is_none_or(|data| at < data))
}

fn container(path: &Path) -> std::io::Result<Container> {
    let mut file = File::open(path)?;
    let mut head = Vec::new();
    file.by_ref().take(WEBM_HEAD).read_to_end(&mut head)?;
    if head.starts_with(b"\x1A\x45\xDF\xA3") {
        return Ok(Container {
            has_audio: webm_has_audio(&head),
            ..Container::default()
        });
    }
    let size = file.metadata()?.len();
    of_mp4(&mut file, size)
}

/// The length and the first picture.
#[cfg(windows)]
fn first_frame(path: &Path) -> Option<(u64, DynamicImage)> {
    use std::sync::{Arc, Mutex};

    struct OnDisk(Mutex<File>, u64);

    impl tdr_webm::Source for OnDisk {
        fn size(&self) -> u64 {
            self.1
        }

        fn read_at(&self, offset: u64, buf: &mut [u8]) -> Option<usize> {
            let mut file = self.0.lock().ok()?;
            file.seek(SeekFrom::Start(offset)).ok()?;
            let mut read = 0;
            while read < buf.len() {
                match file.read(&mut buf[read..]).ok()? {
                    0 => break,
                    n => read += n,
                }
            }
            Some(read)
        }
    }

    let file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let source = Arc::new(OnDisk(Mutex::new(file), size));
    let read = || {
        let mut reader = tdr_webm::Reader::open_source(source, u32::MAX)?;
        let duration = reader.duration_ms();
        Ok::<_, tdr_webm::Error>((duration, reader.next_frame()?))
    };
    let (duration, frame) = read()
        .map_err(|e| tracing::debug!("video to send: {e}"))
        .ok()?;
    let mut frame = frame?;
    for pixel in frame.bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra)?;
    Some((duration, image.into()))
}

/// Only Windows decodes videos so far: elsewhere they go as files.
#[cfg(not(windows))]
fn first_frame(_: &Path) -> Option<(u64, DynamicImage)> {
    None
}

/// Media Foundation turns the picture itself, but keeps the sides of the stored one: a
/// picture lying on its side comes fitted in between black stripes.
fn without_stripes(frame: &DynamicImage) -> DynamicImage {
    let (w, h) = (frame.width(), frame.height());
    let fit = |side: u32, a: u32, b: u32| {
        let side = u64::from(side) * u64::from(a) / u64::from(b);
        (side as u32).max(1)
    };
    let (iw, ih) = if w > h {
        (fit(h, h, w), h)
    } else {
        (w, fit(w, w, h))
    };
    frame.crop_imm((w - iw) / 2, (h - ih) / 2, iw, ih)
}

/// `None`: it can't be shown, the file goes as a file.
pub fn read(path: &Path) -> Option<Video> {
    let (duration_ms, frame) = first_frame(path).filter(|(duration, _)| *duration > 0)?;
    let container = container(path).ok()?;
    let (w, h) = (frame.width(), frame.height());
    let on_side = container.rotation % 180 != 0;
    Some(Video {
        duration_ms,
        has_audio: container.has_audio,
        supports_streaming: container.supports_streaming,
        size: if on_side { (h, w) } else { (w, h) },
        frame: if on_side {
            without_stripes(&frame)
        } else {
            frame
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = (body.len() as u32 + 8).to_be_bytes().to_vec();
        out.extend(kind);
        out.extend(body);
        out
    }

    fn track(handler: &[u8; 4], matrix: [i32; 5]) -> Vec<u8> {
        let mut tkhd = vec![0; 40];
        for value in matrix {
            tkhd.extend((value << 16).to_be_bytes());
        }
        let hdlr = [&[0; 8][..], handler].concat();
        let mdia = boxed(b"mdia", &boxed(b"hdlr", &hdlr));
        boxed(b"trak", &[boxed(b"tkhd", &tkhd), mdia].concat())
    }

    fn read_mp4(bytes: &[u8]) -> Container {
        of_mp4(&mut std::io::Cursor::new(bytes), bytes.len() as u64).unwrap()
    }

    #[test]
    fn an_mp4_tells_its_sound_turn_and_streaming() {
        let plain = track(b"vide", [1, 0, 0, 0, 1]);
        let turned = track(b"vide", [0, 1, 0, -1, 0]);
        let sound = track(b"soun", [1, 0, 0, 0, 1]);
        let ftyp = boxed(b"ftyp", b"isom");
        let silent = [ftyp.clone(), boxed(b"moov", &plain)].concat();
        assert_eq!(
            read_mp4(&silent),
            Container {
                has_audio: false,
                supports_streaming: true,
                rotation: 0
            }
        );
        // The index behind two boxes of data.
        let data = boxed(b"mdat", &[0; 200 * 1024]);
        let late = [
            ftyp,
            data.clone(),
            data,
            boxed(b"moov", &[turned, sound].concat()),
        ]
        .concat();
        assert_eq!(
            read_mp4(&late),
            Container {
                has_audio: true,
                supports_streaming: false,
                rotation: 90
            }
        );
        // Cut short, and no MP4 at all.
        assert_eq!(read_mp4(&late[..300_000]), Container::default());
        assert_eq!(read_mp4(b"nothing of the kind"), Container::default());
    }

    #[test]
    fn a_webm_names_its_sound_before_the_data() {
        assert!(webm_has_audio(b"..V_VP9..A_OPUS..\x1F\x43\xB6\x75.."));
        assert!(!webm_has_audio(b"..V_VP9..\x1F\x43\xB6\x75..A_OPUS"));
        assert!(!webm_has_audio(b"..V_VP9.."));
    }
}
