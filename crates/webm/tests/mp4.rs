//! H.264 in MP4 through Media Foundation (a synthetic 1 s test pattern,
//! 320x180 at 30 fps, made by ffmpeg's `testsrc`).

#[cfg(windows)]
#[test]
fn reads_and_loops_mp4() {
    let bytes = include_bytes!("data/test.mp4");
    let mut reader = tdr_webm::Reader::open(bytes, 160).expect("open");
    let (w, h) = reader.size();
    assert!(w <= 160 && h <= 160 && w > 0 && h > 0, "{w}x{h}");
    let mut frames = 0;
    let mut last = 0;
    while let Some(frame) = reader.next_frame().expect("frame") {
        assert_eq!(frame.bgra.len(), (frame.width * frame.height * 4) as usize);
        assert!(frame.time_ms >= last);
        last = frame.time_ms;
        frames += 1;
    }
    assert!((25..=31).contains(&frames), "{frames} frames");
    // The pattern is colorful: not a blank frame.
    reader.rewind().expect("rewind");
    let first = reader
        .next_frame()
        .expect("frame")
        .expect("a frame after rewind");
    assert!(first.time_ms < 100);
    let distinct: std::collections::HashSet<[u8; 3]> = first
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| [p[0], p[1], p[2]])
        .collect();
    assert!(distinct.len() > 20, "{} colors", distinct.len());
}

/// A file that comes in parts: reads wait until a thread "downloads" them.
#[cfg(windows)]
struct Slow {
    bytes: Vec<u8>,
    have: std::sync::Mutex<usize>,
    came: std::sync::Condvar,
}

#[cfg(windows)]
impl tdr_webm::Source for Slow {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Option<usize> {
        let offset = offset as usize;
        if offset >= self.bytes.len() {
            return Some(0);
        }
        let mut have = self.have.lock().unwrap();
        while *have <= offset {
            have = self.came.wait(have).unwrap();
        }
        let n = buf.len().min(*have - offset);
        buf[..n].copy_from_slice(&self.bytes[offset..offset + n]);
        Some(n)
    }
}

#[cfg(windows)]
#[test]
fn reads_mp4_while_it_downloads() {
    let source = std::sync::Arc::new(Slow {
        bytes: include_bytes!("data/test.mp4").to_vec(),
        have: std::sync::Mutex::new(0),
        came: std::sync::Condvar::new(),
    });
    let feeder = source.clone();
    let thread = std::thread::spawn(move || {
        while *feeder.have.lock().unwrap() < feeder.bytes.len() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let mut have = feeder.have.lock().unwrap();
            *have = (*have + 1024).min(feeder.bytes.len());
            feeder.came.notify_all();
        }
    });
    let mut reader = tdr_webm::Reader::open_source(source, 160).expect("open");
    let mut frames = 0;
    while reader.next_frame().expect("frame").is_some() {
        frames += 1;
    }
    thread.join().unwrap();
    assert!((25..=31).contains(&frames), "{frames} frames");
}

#[cfg(windows)]
#[test]
fn reads_mp4_sound_or_reports_none() {
    let bytes = include_bytes!("data/test.mp4");
    // The test clip may have no sound track: then an error, never a panic.
    if let Ok((samples, rate)) = tdr_webm::audio(bytes) {
        assert!(rate > 0);
        eprintln!("{} samples at {rate} Hz", samples.len());
    }
}

/// The clip as a phone keeps it: stored as it is, shown turned clockwise.
#[cfg(windows)]
fn turned(degrees: i32) -> Vec<u8> {
    let mut bytes = include_bytes!("data/test.mp4").to_vec();
    let at = bytes.windows(4).position(|w| w == b"tkhd").unwrap() + 4;
    assert_eq!(bytes[at], 0, "a version with short times");
    let matrix = at + 40;
    let (w, h) = (320, 180);
    let (a, b, c, d, x, y) = match degrees {
        90 => (0, 1, -1, 0, h, 0),
        180 => (-1, 0, 0, -1, w, h),
        _ => (0, -1, 1, 0, 0, w),
    };
    for (i, v) in [a, b, 0, c, d, 0, x, y].into_iter().enumerate() {
        let v: i32 = v << 16;
        bytes[matrix + i * 4..][..4].copy_from_slice(&v.to_be_bytes());
    }
    bytes
}

#[cfg(windows)]
#[test]
fn a_turned_video_is_upright_and_full() {
    let first = |bytes: &[u8]| {
        let mut reader = tdr_webm::Reader::open(bytes, 320).expect("open");
        reader.next_frame().expect("frame").expect("a frame")
    };
    let lying = first(include_bytes!("data/test.mp4"));
    assert_eq!((lying.width, lying.height), (320, 180));
    for degrees in [90, 180, 270] {
        let frame = first(&turned(degrees));
        let (w, h) = (frame.width as usize, frame.height as usize);
        let sides = if degrees == 180 {
            (320, 180)
        } else {
            (180, 320)
        };
        assert_eq!((w, h), sides, "{degrees}");
        // Every picture's point is where it is stored, turned: no stripes either.
        let (mut off, mut count) = (0u64, 0);
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = match degrees {
                    90 => (y, 179 - x),
                    180 => (319 - x, 179 - y),
                    _ => (319 - y, x),
                };
                let (a, b) = ((y * w + x) * 4, (sy * 320 + sx) * 4);
                for i in 0..3 {
                    off += u64::from(frame.bgra[a + i].abs_diff(lying.bgra[b + i]));
                    count += 1;
                }
            }
        }
        assert!(off / count < 12, "{degrees}: {}", off / count);
    }
}
