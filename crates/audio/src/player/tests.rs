use super::*;

/// Every frame tells its number.
struct Ramp {
    at: i64,
    length: i64,
}

const RATE: i64 = 48_000;

fn ramp(seconds: f64) -> Ramp {
    Ramp {
        at: 0,
        length: (seconds * RATE as f64) as i64,
    }
}

fn value(frame: i64) -> f32 {
    (frame + 1) as f32 / 1e6
}

impl Sound for Ramp {
    fn rate(&self) -> u32 {
        RATE as u32
    }
    fn duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f64(self.length as f64 / RATE as f64))
    }
    fn read(&mut self, out: &mut Vec<Frame>) -> Result<Option<f64>, String> {
        let n = (self.length - self.at).min(1000);
        if n <= 0 {
            return Ok(None);
        }
        out.extend((self.at..self.at + n).map(|i| [value(i); 2]));
        self.at += n;
        Ok(Some((self.at - n) as f64 / RATE as f64))
    }
    fn seek(&mut self, seconds: f64) -> Result<(), String> {
        // As packets: a little before.
        self.at = (seconds * RATE as f64) as i64 / 1000 * 1000;
        Ok(())
    }
}

fn quiet() -> Options {
    Options {
        output: Some(Output::Silent),
        exclusive: false,
        ..Default::default()
    }
}

fn play(sound: impl Sound + 'static, options: Options) -> (Player, Capture) {
    let capture = Capture::default();
    let open: Open = Box::new(|_| Ok(Box::new(sound)));
    let player = Player::start(open, options, Some(capture.clone()));
    (player, capture)
}

fn wait(what: &str, mut is: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is() {
        assert!(start.elapsed() < Duration::from_secs(10), "no {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn at(player: &Player) -> f64 {
    player.position().as_secs_f64()
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn frames(capture: &Capture) -> Vec<f32> {
    capture
        .lock()
        .unwrap()
        .frames
        .iter()
        .map(|f| f[0])
        .collect()
}

#[test]
fn plays_everything_by_the_clock() {
    let (player, capture) = play(ramp(0.7), quiet());
    wait("start", || at(&player) > 0.);
    let (start, from) = (Instant::now(), at(&player));
    let mut last = from;
    while !player.ended() {
        let now = at(&player);
        assert!(now >= last);
        last = now;
        if (0.1..0.6).contains(&now) {
            let off = now - from - start.elapsed().as_secs_f64();
            assert!(off.abs() < 0.08, "{off} s off at {now}");
        }
        std::thread::sleep(ms(3));
    }
    assert!((at(&player) - 0.7).abs() < 1e-3);
    let want: Vec<f32> = (0..33_600).map(value).collect();
    assert!(frames(&capture) == want);
}

#[test]
fn pause_holds_and_goes_on() {
    let (player, capture) = play(ramp(0.6), quiet());
    wait("start", || at(&player) > 0.1);
    player.pause();
    wait("rest", || {
        let before = at(&player);
        std::thread::sleep(ms(40));
        at(&player) == before
    });
    let held = at(&player);
    std::thread::sleep(ms(150));
    assert_eq!(at(&player), held);
    assert!(player.paused() && !player.ended());
    player.play();
    wait("end", || player.ended());
    // Nothing is lost or repeated.
    assert!(frames(&capture) == (0..28_800).map(value).collect::<Vec<_>>());
    // Played again from the start.
    player.play();
    wait("second start", || !player.ended() && at(&player) > 0.);
    assert!(at(&player) < 0.5);
}

#[test]
fn seek_is_exact() {
    let (player, capture) = play(ramp(60.), quiet());
    wait("start", || at(&player) > 0.05);
    player.seek(ms(40_123));
    assert!((at(&player) - 40.123).abs() < 1e-6);
    wait("going on", || at(&player) > 40.2);
    let all = frames(&capture);
    assert!(all.contains(&value(40_123 * 48)));
    assert!(!all.contains(&value(40_123 * 48 - 1)));
    // While paused too, and back.
    player.pause();
    player.seek(ms(1_000));
    std::thread::sleep(ms(60));
    assert_eq!(player.position(), ms(1_000));
    player.play();
    wait("going on", || at(&player) > 1.05);
    assert!(at(&player) < 5.);
    // To the end.
    player.seek(ms(99_000));
    wait("end", || player.ended());
    assert!((at(&player) - 60.).abs() < 1e-3);
}

#[test]
fn starts_from_a_moment() {
    let options = Options {
        from: ms(500),
        ..quiet()
    };
    let (player, capture) = play(ramp(0.7), options);
    assert_eq!(player.position(), ms(500));
    wait("end", || player.ended());
    assert!(frames(&capture) == (24_000..33_600).map(value).collect::<Vec<_>>());
}

#[test]
fn speed_and_its_change() {
    let options = Options {
        speed: 2.,
        ..quiet()
    };
    let (player, capture) = play(ramp(3.), options);
    wait("start", || at(&player) > 0.2);
    let (from, start) = (at(&player), Instant::now());
    std::thread::sleep(ms(300));
    let pace = (at(&player) - from) / start.elapsed().as_secs_f64();
    assert!((pace - 2.).abs() < 0.4, "{pace}");
    player.set_speed(1.);
    std::thread::sleep(ms(250));
    let (from, start) = (at(&player), Instant::now());
    std::thread::sleep(ms(300));
    let pace = (at(&player) - from) / start.elapsed().as_secs_f64();
    assert!((pace - 1.).abs() < 0.25, "{pace}");
    player.set_speed(2.5);
    wait("end", || player.ended());
    assert!((at(&player) - 3.).abs() < 1e-3);
    // The changes don't jump: a ramp's neighbours stay close.
    let all = frames(&capture);
    let jump = all.windows(2).map(|w| (w[1] - w[0]).abs());
    assert!(jump.fold(0., f32::max) < 1e-3);
}

#[test]
fn volume_is_cubed() {
    let options = Options {
        volume: 0.5,
        ..quiet()
    };
    let (player, capture) = play(ramp(5.), options);
    let gain = || capture.lock().unwrap().gain;
    wait("half", || (gain() - 0.125).abs() < 1e-6);
    player.set_volume(0.);
    wait("silence", || gain() == 0.);
    player.set_volume(1.);
    wait("whole", || gain() == 1.);
}

#[test]
fn a_video_outlasts_its_sound() {
    let options = Options {
        at_least: Some(ms(500)),
        ..quiet()
    };
    let (player, _) = play(ramp(0.1), options);
    wait("the file", || player.duration().is_some());
    assert_eq!(player.duration(), Some(ms(500)));
    wait("end", || player.ended());
    assert!((at(&player) - 0.5).abs() < 1e-3);
    let (player, _) = play(crate::Silence::new(ms(300)), quiet());
    wait("end", || player.ended());
    assert!((at(&player) - 0.3).abs() < 1e-3);
}

/// Exclusive players are common to the process: their tests go one by one.
static EXCLUSIVE: Mutex<()> = Mutex::new(());

#[test]
fn one_sounds_at_a_time() {
    let _one = EXCLUSIVE.lock().unwrap_or_else(|e| e.into_inner());
    let told = Arc::new(AtomicBool::new(false));
    let options = || Options {
        exclusive: true,
        ..quiet()
    };
    let tell = told.clone();
    let first = Options {
        on_change: Some(Box::new(move || tell.store(true, Ordering::Relaxed))),
        ..options()
    };
    let (first, _) = play(ramp(20.), first);
    wait("start", || at(&first) > 0.05);
    let (aside, _) = play(ramp(20.), quiet());
    assert!(!first.paused());
    told.store(false, Ordering::Relaxed);
    let (second, _) = play(ramp(20.), options());
    assert!(first.paused() && first.interrupted());
    assert!(told.load(Ordering::Relaxed));
    wait("second", || at(&second) > 0.05);
    first.play();
    assert!(!first.interrupted() && second.interrupted());
    assert!(!aside.paused());

    // Two of a group sound together, another one pauses both.
    let grouped = || Options {
        group: 1,
        ..options()
    };
    let starts = super::lone_starts();
    let (song, _) = play(ramp(20.), grouped());
    assert!(first.interrupted());
    let (voice, _) = play(ramp(20.), grouped());
    assert!(!song.paused() && !voice.paused());
    assert_eq!(super::lone_starts(), starts);
    second.play();
    assert_eq!(super::lone_starts(), starts + 1);
    assert!(song.interrupted() && voice.interrupted());
}

#[test]
fn exclusive_changes_on_the_go() {
    let _one = EXCLUSIVE.lock().unwrap_or_else(|e| e.into_inner());
    let options = || Options {
        exclusive: true,
        ..quiet()
    };
    let (video, _) = play(ramp(20.), options());
    wait("start", || at(&video) > 0.05);

    // No more: it goes on, and so does what starts beside it.
    video.set_exclusive(false);
    let (song, _) = play(ramp(20.), options());
    assert!(!video.paused() && !video.interrupted() && !song.paused());
    let was = at(&video);
    wait("the video", || at(&video) > was + 0.05);

    // Again, while it sounds: the other stops at once, and the reverse.
    video.set_exclusive(true);
    assert!(song.interrupted() && !video.paused());
    song.play();
    assert!(video.interrupted() && !song.paused());

    // While it is paused: once it plays.
    video.set_exclusive(false);
    video.pause();
    video.set_exclusive(true);
    assert!(video.paused() && !song.paused());
    video.play();
    assert!(song.interrupted() && !video.paused());
}

/// A file whose bytes come when the test says.
struct Growing {
    bytes: Vec<u8>,
    there: Mutex<usize>,
}

impl Source for Growing {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }
    fn read_at(&self, offset: u64, buf: &mut [u8], cancel: &AtomicBool) -> Option<usize> {
        loop {
            // The end is asked for first, as a download gives it.
            let there = *self.there.lock().unwrap();
            let last = self.bytes.len().saturating_sub(8_192);
            let (at, end) = (offset as usize, self.bytes.len());
            if at >= last || at < there {
                let upto = if at >= last { end } else { there };
                let n = buf.len().min(upto.saturating_sub(at));
                buf[..n].copy_from_slice(&self.bytes[at..at + n]);
                return Some(n);
            }
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            std::thread::sleep(ms(2));
        }
    }
    fn is_complete(&self) -> bool {
        *self.there.lock().unwrap() >= self.bytes.len()
    }
}

#[test]
fn waits_for_the_download() {
    let bytes = include_bytes!("../../tests/data/tone.flac").to_vec();
    let all = bytes.len();
    let source = Arc::new(Growing {
        bytes,
        there: Mutex::new(0),
    });
    let player = Player::file(source.clone(), quiet());
    std::thread::sleep(ms(60));
    assert!(player.buffering() && player.duration().is_none());
    // About half a second of it.
    *source.there.lock().unwrap() = all * 3 / 10;
    wait("start", || at(&player) > 0.);
    assert!(!player.buffering());
    wait("lack", || player.buffering());
    let held = at(&player);
    std::thread::sleep(ms(80));
    assert_eq!(at(&player), held);
    // A seek away from a waiting read, and back.
    player.seek(ms(1_500));
    std::thread::sleep(ms(50));
    player.seek(ms(100));
    *source.there.lock().unwrap() = all;
    wait("the seek", || at(&player) > 0.15);
    assert!(at(&player) < 1.);
    player.seek(ms(1_700));
    wait("end", || player.ended());
    assert!(player.error().is_none());
    assert!((at(&player) - 2.02).abs() < 0.01);
}

#[test]
fn dropped_while_waiting() {
    let source = Arc::new(Growing {
        bytes: include_bytes!("../../tests/data/tone.mp3").to_vec(),
        there: Mutex::new(2_000),
    });
    let player = Player::file(source.clone(), quiet());
    std::thread::sleep(ms(50));
    drop(player);
    wait("the threads' end", || Arc::strong_count(&source) == 1);
}

#[test]
fn a_bad_file_fails() {
    let player = Player::file(Arc::new(vec![1u8; 3000]), quiet());
    wait("failure", || player.ended());
    assert!(player.error().is_some());
    // And stays so.
    player.play();
    player.seek(ms(10));
    assert!(player.ended());
}

/// The real speakers, practically mute: the clock keeps the time.
/// `cargo test -p tdr-audio -- --ignored speakers`
#[cfg(windows)]
#[test]
#[ignore = "opens the computer's speakers"]
fn speakers() {
    // (Without speakers the player would pass silently.)
    crate::wasapi::prepare_thread();
    crate::wasapi::Speakers::open(DEFAULT_ID, 44_100)
        .map(drop)
        .unwrap();
    let options = Options {
        output: Some(Output::Device(DEFAULT_ID.into())),
        volume: 0.05,
        ..quiet()
    };
    let bytes = include_bytes!("../../tests/data/tone.m4a").to_vec();
    let player = Player::file(Arc::new(bytes), options);
    wait("start", || at(&player) > 0.1);
    let (from, start) = (at(&player), Instant::now());
    let mut worst = 0f64;
    while at(&player) < 0.9 {
        worst = worst.max((at(&player) - from - start.elapsed().as_secs_f64()).abs());
        std::thread::sleep(ms(3));
    }
    println!("the clock is off by at most {:.1} ms", worst * 1000.);
    assert!(worst < 0.03, "{worst}");
    player.pause();
    std::thread::sleep(ms(100));
    let held = at(&player);
    std::thread::sleep(ms(100));
    assert_eq!(at(&player), held);
    player.set_speed(2.);
    player.play();
    let start = Instant::now();
    wait("end", || player.ended());
    let took = start.elapsed().as_secs_f64();
    let want = (2.02 - held) / 2.;
    println!("the rest at double speed: {took:.2} s, {want:.2} s expected");
    assert!((took - want).abs() < 0.35);
}
