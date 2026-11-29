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
