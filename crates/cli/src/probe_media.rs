//! Media, devices, recording and recognition.

use super::*;

/// Downloads the pictures of the media in Saved Messages' cached history and
/// prints each media's kind and the result (sizes or error codes only).
pub(super) async fn probe_media() -> Result<()> {
    use tdr_data::media::{MediaView as V, of_message};
    let client = logged_in()?;
    let store = open_cache()?;
    let self_id = store.meta_i64("self_id")?.unwrap_or(0);
    let peer = tdr_data::tdr_storage::PeerKey::user(self_id);
    let history = store.history(peer, 200)?;
    let mut done = 0;
    for m in &history.messages {
        let Some(view) = of_message(&m.raw) else {
            continue;
        };
        let (kind, loc) = match &view {
            V::Photo { photo, .. } => ("photo", photo.large().map(|s| photo.file(s))),
            V::Document { doc, .. } => ("document", doc.thumb().map(|t| doc.thumb_file(t))),
            V::WebPage(w) => (
                "webpage",
                w.photo.as_ref().and_then(|p| p.large().map(|s| p.file(s))),
            ),
            _ => continue,
        };
        let Some(loc) = loc else {
            println!("#{} {kind}: no picture", m.id);
            continue;
        };
        match tdr_data::media::download(&client, &loc).await {
            Ok(bytes) => {
                println!("#{} {kind}: {} bytes", m.id, bytes.len());
            }
            Err(e) => println!("#{} {kind}: error {e}", m.id),
        }
        done += 1;
        if done >= 25 {
            break;
        }
    }
    Ok(())
}

/// The invoices in the cached chats: whether their pictures (on
/// the bot's own servers, through `upload.getWebFile`) load. Sizes only.
pub(super) async fn probe_invoices() -> Result<()> {
    use tdr_data::media::{MediaView as V, of_message};
    let client = logged_in()?;
    let store = open_cache()?;
    let mut messages = Vec::new();
    // The main list and the archive.
    for folder in [0, 1] {
        for d in store.dialogs(folder, 100_000)? {
            messages.extend(store.history(d.dialog.peer, 200)?.messages);
        }
    }
    println!("{} messages", messages.len());
    for m in &messages {
        let Some(V::Invoice { photo, .. }) = of_message(&m.raw) else {
            continue;
        };
        let Some(photo) = photo else {
            println!("#{}: no picture", m.id);
            continue;
        };
        let loc = photo.large().map(|s| photo.file(s)).context("a size")?;
        match tdr_data::media::download(&client, &loc).await {
            Ok(bytes) => println!("#{}: {:?}, {} bytes", m.id, photo.dimensions(), bytes.len()),
            Err(e) => println!("#{}: error {e}", m.id),
        }
    }
    Ok(())
}

/// Times the biggest file of Saved Messages' last messages downloaded part
/// by part and in parallel (sizes and timings only).
pub(super) async fn probe_download_speed() -> Result<()> {
    use tdr_data::media::{DOWNLOAD_PART, MediaView as V, of_message};
    let client = logged_in()?;
    let store = open_cache()?;
    let self_id = store.meta_i64("self_id")?.unwrap_or(0);
    let peer = tdr_data::tdr_storage::PeerKey::user(self_id);
    let history = store.history(peer, 500)?;
    let biggest = history
        .messages
        .iter()
        .filter_map(|m| match of_message(&m.raw)? {
            V::Document { doc, .. } => Some((m.id, doc.size)),
            _ => None,
        })
        .max_by_key(|(_, size)| *size);
    let Some((id, _)) = biggest else {
        println!("no documents");
        return Ok(());
    };
    // A fresh file reference.
    let mut sync = Sync::new(client.clone(), open_cache()?)?;
    sync.fetch_messages(peer, &[id]).await?;
    let row = open_cache()?.message(peer, id)?.context("message")?;
    let Some(V::Document { doc, .. }) = of_message(&row.raw) else {
        println!("no document");
        return Ok(());
    };
    let loc = doc.file();
    let mb = doc.size as f64 / 1048576.;
    let started = std::time::Instant::now();
    let mut got = 0;
    loop {
        let part = tdr_data::media::download_part(&client, &loc, got).await?;
        got += part.len();
        if part.len() < DOWNLOAD_PART {
            break;
        }
    }
    let one = started.elapsed().as_secs_f64();
    println!(
        "{mb:.1} MB one part at a time: {one:.2} s ({:.2} MB/s), {got} bytes",
        mb / one
    );
    let started = std::time::Instant::now();
    let bytes = tdr_data::media::download(&client, &loc).await?;
    let many = started.elapsed().as_secs_f64();
    println!(
        "{mb:.1} MB in parallel: {many:.2} s ({:.2} MB/s), {} bytes",
        mb / many,
        bytes.len()
    );
    Ok(())
}

/// Speakers, microphones and cameras as Settings lists them, then 3 s of the
/// default microphone's level and of the default camera's frames (levels,
/// frame counts and sizes only).
/// Records 3 s from the default microphone into a voice message and reads
/// it back (sizes, durations and the loudest bar only; nothing is kept).
pub(super) fn probe_record() -> Result<()> {
    use std::sync::{Arc, Mutex};
    let recording = Arc::new(Mutex::new(
        tdr_voice::Recording::new().map_err(anyhow::Error::msg)?,
    ));
    let fed = recording.clone();
    let started = std::time::Instant::now();
    let recorder = tdr_devices::Recorder::start(
        tdr_devices::DEFAULT_ID,
        Box::new(move |samples| {
            if let Ok(mut r) = fed.lock() {
                r.push(samples);
            }
        }),
    );
    std::thread::sleep(std::time::Duration::from_secs(3));
    drop(recorder);
    std::thread::sleep(std::time::Duration::from_millis(100));
    let recording = Arc::try_unwrap(recording)
        .map_err(|_| anyhow::anyhow!("the recorder still holds the recording"))?
        .into_inner()
        .map_err(|_| anyhow::anyhow!("poisoned"))?;
    let samples = recording.samples();
    println!(
        "recorded {samples} samples in {:.2} s ({:.2} s of audio)",
        started.elapsed().as_secs_f32(),
        samples as f32 / tdr_voice::RATE as f32
    );
    let encode = std::time::Instant::now();
    let Some(voice) = recording.finish() else {
        println!("too short");
        return Ok(());
    };
    println!(
        "ogg {} bytes, {} ms, {} bars (loudest {}), finished in {} ms",
        voice.ogg.len(),
        voice.duration_ms,
        voice.waveform.len(),
        voice.waveform.iter().max().copied().unwrap_or(0),
        encode.elapsed().as_millis()
    );
    let decoded =
        tdr_speech::ogg::decode_at(&voice.ogg, tdr_voice::RATE).map_err(anyhow::Error::msg)?;
    println!("decoded back: {} samples", decoded.len());
    Ok(())
}

pub(super) fn probe_devices() -> Result<()> {
    use tdr_devices::{Camera, DEFAULT_ID, Kind, LevelTester, devices};
    for kind in [Kind::Playback, Kind::Capture, Kind::Camera] {
        let started = std::time::Instant::now();
        let list = devices(kind);
        println!(
            "{kind:?}: {} devices in {} ms, default {}",
            list.len(),
            started.elapsed().as_millis(),
            if tdr_devices::default_id(kind).is_some() {
                "known"
            } else {
                "none"
            }
        );
        for d in list {
            println!(
                "  {}{}",
                d.name,
                if d.inactive { " (inactive)" } else { "" }
            );
        }
    }
    let mut inputs = vec![(DEFAULT_ID.to_string(), "default".to_string())];
    inputs.extend(
        devices(Kind::Capture)
            .into_iter()
            .filter(|d| !d.inactive)
            .map(|d| (d.id, d.name)),
    );
    for (id, name) in inputs {
        let tester = LevelTester::start(&id);
        let mut max = 0f32;
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            max = max.max(tester.take_level());
        }
        println!("microphone {name}: max level {max:.4} over 2 s");
    }
    let camera = Camera::start(DEFAULT_ID, false, Box::new(|| {}));
    let (mut frames, mut size) = (0, (0, 0));
    let started = std::time::Instant::now();
    while started.elapsed() < std::time::Duration::from_secs(8) && !camera.ended() {
        if let Some(f) = camera.take_frame() {
            frames += 1;
            size = (f.width, f.height);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    println!(
        "camera: {frames} frames of {}x{}{}",
        size.0,
        size.1,
        if camera.ended() { ", ended" } else { "" }
    );
    Ok(())
}

/// A listed speech model in `dir` (`data/speech-probe`, apart from the app's
/// store): downloaded and gunzipped once.
pub(super) async fn probe_model(
    client: &tdr_api::Client,
    model: &tdr_data::speech_models::ListedModel,
    dir: &std::path::Path,
) -> Result<std::path::PathBuf> {
    use std::io::{Read, Write};
    let path = dir.join(tdr_speech::rules::model_file_name(&model.codes));
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 0) {
        return Ok(path);
    }
    let download = path.with_extension("download");
    let mut last = 0;
    let mut progress = |bytes: i64| {
        if bytes >= last + 8 * 1024 * 1024 {
            last = bytes;
            println!("{} MB", bytes / 1048576);
        }
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    tdr_data::speech_models::download_model(client, model, &download, &mut progress, &cancel)
        .await?;
    let bytes = std::fs::read(&download)?;
    let unpacked = if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        flate2::read::MultiGzDecoder::new(bytes.as_slice()).read_to_end(&mut out)?;
        out
    } else {
        bytes
    };
    std::fs::File::create(&path)?.write_all(&unpacked)?;
    let _ = std::fs::remove_file(&download);
    Ok(path)
}

/// Downloads the Russian model and the VAD from the server's list
/// (`messages.getTranscriptionModels`) and transcribes Saved Messages' newest
/// voice message on this computer (timings, word and character counts only:
/// never the text).
pub(super) async fn probe_transcribe(round: bool, live: bool) -> Result<()> {
    use tdr_data::media::{DocKind, MediaView as V, of_message};
    use tdr_speech::rules::{EntryKind, kind_of, set_key};
    let client = logged_in()?;
    let dir = data_dir().join("speech-probe");
    std::fs::create_dir_all(&dir)?;
    let (_, list) =
        tdr_data::speech_models::transcription_models(&client, tdr_speech::library_version())
            .await?;
    let listed = tdr_data::speech_models::listed_models(&list);
    println!("{} models listed", listed.len());
    let find = |kind: EntryKind, code: Option<&str>| {
        listed.iter().find(|m| {
            kind_of(&set_key(&m.codes)) == kind
                && code.is_none_or(|c| m.codes.iter().any(|x| x == c))
        })
    };
    let model = find(EntryKind::Recognizer, Some("ru")).context("no model for ru")?;
    let vad = find(EntryKind::Vad, None).context("no VAD")?;
    let started = std::time::Instant::now();
    let model_path = probe_model(&client, model, &dir).await?;
    let vad_path = probe_model(&client, vad, &dir).await?;
    println!("models ready in {:.1} s", started.elapsed().as_secs_f64());
    let started = std::time::Instant::now();
    let engine =
        tdr_speech::Engine::load(&model_path, &vad_path).map_err(|e| anyhow::anyhow!(e))?;
    println!(
        "loaded in {:.2} s ({} threads)",
        started.elapsed().as_secs_f64(),
        tdr_speech::threads()
    );
    let store = open_cache()?;
    let self_id = store.meta_i64("self_id")?.unwrap_or(0);
    let mut peers = vec![tdr_data::tdr_storage::PeerKey::user(self_id)];
    peers.extend(store.dialogs(0, 60)?.iter().map(|d| d.dialog.peer));
    // A voice message, or up to three round videos (one may be silent).
    let wanted = if round {
        DocKind::Round
    } else {
        DocKind::Voice
    };
    let limit = if live {
        12
    } else if round {
        3
    } else {
        1
    };
    let mut found = Vec::new();
    for peer in peers {
        let history = store.history(peer, 300)?;
        found.extend(
            history
                .messages
                .iter()
                .filter_map(|m| match of_message(&m.raw)? {
                    V::Document { doc, .. } if doc.kind == wanted => Some((peer, m.id)),
                    _ => None,
                }),
        );
        if found.len() >= limit {
            break;
        }
    }
    found.truncate(limit);
    if found.is_empty() {
        println!(
            "no {} messages",
            if round { "round video" } else { "voice" }
        );
        return Ok(());
    }
    let mut sync = Sync::new(client.clone(), open_cache()?)?;
    for (peer, id) in found {
        sync.fetch_messages(peer, &[id]).await?;
        let row = open_cache()?.message(peer, id)?.context("message")?;
        let Some(V::Document { doc, .. }) = of_message(&row.raw) else {
            bail!("no document");
        };
        let bytes = tdr_data::media::download(&client, &doc.file()).await?;
        let started = std::time::Instant::now();
        let audio = if round {
            let (samples, rate) = round_audio(&bytes)?;
            let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs()));
            println!(
                "sound: {} samples at {rate} Hz, peak {peak:.3}",
                samples.len()
            );
            tdr_speech::resample_16k(&samples, rate)
        } else {
            tdr_speech::ogg::decode(&bytes).map_err(|e| anyhow::anyhow!(e))?
        };
        let seconds = audio.len() as f64 / 16000.;
        let peak = audio.iter().fold(0f32, |m, s| m.max(s.abs()));
        if live && peak < 0.05 {
            println!("{seconds:.1} s, peak {peak:.3}: too quiet, skipped");
            continue;
        }
        println!(
            "{} bytes, {seconds:.1} s of audio, decoded in {:.2} s",
            bytes.len(),
            started.elapsed().as_secs_f64()
        );
        if live {
            let langs = engine.langs();
            println!("model languages: {}", langs.len());
            probe_live(&engine, &audio, &["ru"]);
            if langs.iter().any(|l| l == "en") {
                probe_live(&engine, &audio, &["ru", "en"]);
            }
            probe_live(&engine, &audio, &[]);
            continue;
        }
        let started = std::time::Instant::now();
        let text = engine
            .transcribe_samples(&audio, &["ru"], &mut |_| {}, &|| false)
            .map_err(|e| anyhow::anyhow!(e))?;
        println!(
            "transcribed in {:.2} s: {} words, {} characters",
            started.elapsed().as_secs_f64(),
            text.split_whitespace().count(),
            text.chars().count()
        );
    }
    Ok(())
}

/// A round video's sound (Media Foundation: only on Windows for now).
#[cfg(windows)]
pub(super) fn round_audio(bytes: &[u8]) -> Result<(Vec<f32>, u32)> {
    Ok(tdr_webm::audio(bytes)?)
}

#[cfg(not(windows))]
pub(super) fn round_audio(_: &[u8]) -> Result<(Vec<f32>, u32)> {
    bail!("round videos are decoded only on Windows for now")
}

/// Live text over a recording pushed in real time (320 ms parts, as the
/// recorder gives them): when each word first shows, behind its end in the
/// audio. Counts and timings only.
pub(super) fn probe_live(engine: &tdr_speech::Engine, audio: &[f32], codes: &[&str]) {
    use tdr_speech::LiveEvent;
    const PART: usize = 16_000 * 320 / 1000;
    let mut session = engine.live(codes);
    let started = std::time::Instant::now();
    let mut shown = 0usize;
    let mut lags = Vec::new();
    let mut updates = 0;
    let mut busy = 0f64;
    let mut committed = 0usize;
    let mut words_now = 0usize;
    let mut languages = 0;
    for (i, part) in audio.chunks(PART).enumerate() {
        let due = std::time::Duration::from_secs_f64(((i + 1) * PART) as f64 / 16_000.);
        if let Some(wait) = due.checked_sub(started.elapsed()) {
            std::thread::sleep(wait);
        }
        let t = std::time::Instant::now();
        let events = session.push(part);
        busy += t.elapsed().as_secs_f64();
        let now = started.elapsed().as_secs_f64();
        for event in events {
            match event {
                LiveEvent::Commit(w) => {
                    committed += w.len();
                    words_now = committed;
                }
                LiveEvent::Partial(w) => {
                    words_now = committed + w.len();
                    updates += 1;
                    for word in w.iter().skip(shown.saturating_sub(committed)) {
                        lags.push(now - word.end);
                    }
                }
                LiveEvent::Language(_) => languages += 1,
            }
            if words_now > shown {
                shown = words_now;
            }
        }
    }
    let t = std::time::Instant::now();
    let rest = session.finish();
    let finish = t.elapsed().as_secs_f64();
    let total: usize = rest
        .iter()
        .map(|e| match e {
            LiveEvent::Commit(w) => w.len(),
            _ => 0,
        })
        .sum::<usize>()
        + committed;
    lags.sort_by(f64::total_cmp);
    let pick = |q: f64| lags.get(((lags.len() as f64 - 1.) * q) as usize).copied();
    println!(
        "live {:?}: {total} words, {updates} partials, {languages} language switches; word lag: median {:.2} s, p90 {:.2} s; push time {:.0}% of the audio, finish {:.2} s",
        codes,
        pick(0.5).unwrap_or(f64::NAN),
        pick(0.9).unwrap_or(f64::NAN),
        100. * busy / (audio.len() as f64 / 16_000.),
        finish,
    );
}
