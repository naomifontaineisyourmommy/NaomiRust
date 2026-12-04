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
