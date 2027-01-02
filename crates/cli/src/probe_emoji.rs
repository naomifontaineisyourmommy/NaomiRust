//! Emoji, stickers and GIFs.

use super::*;

/// The account's folders: per folder its icon, rule sizes and how many cached chats
/// it holds (no titles, no chat names).
/// The custom emoji pipeline on real data: installed emoji sets, the first set's
/// documents, a few files downloaded and decoded. Prints counts, formats and
/// timings only.
pub(super) async fn probe_emoji() -> Result<()> {
    use tdr_data::emoji_sets::{self, EmojiFormat, SetRef};
    let client = logged_in()?;
    let sets = emoji_sets::installed_emoji_sets(&client).await?;
    println!("installed emoji sets: {}", sets.len());
    let featured = emoji_sets::featured_emoji_sets(&client).await?;
    println!("featured emoji sets: {}", featured.len());
    let mut by_docs = std::collections::BTreeMap::<usize, usize>::new();
    for f in &featured {
        *by_docs.entry(f.documents.len()).or_default() += 1;
    }
    println!("featured sets by documents given: {by_docs:?}");
    println!(
        "featured already installed: {}",
        featured
            .iter()
            .filter(|f| sets.iter().any(|s| s.id == f.info.id))
            .count()
    );
    let Some(first) = sets.first().or(featured.first().map(|f| &f.info)) else {
        return Ok(());
    };
    let raw = emoji_sets::sticker_set(&client, &SetRef::Id(first.id, first.access_hash)).await?;
    let full = emoji_sets::full_set(&raw).ok_or_else(|| anyhow::anyhow!("no set"))?;
    println!(
        "first set: {} documents, {} packs",
        full.documents.len(),
        full.packs.len()
    );
    let mut docs: Vec<_> = Vec::new();
    for set in sets.iter().chain(featured.iter().map(|f| &f.info).take(30)) {
        let raw = emoji_sets::sticker_set(&client, &SetRef::Id(set.id, set.access_hash)).await?;
        if let Some(full) = emoji_sets::full_set(&raw) {
            let all: Vec<_> = full
                .documents
                .iter()
                .filter_map(emoji_sets::emoji_document)
                .collect();
            docs.extend(all.iter().take(1).cloned());
            docs.extend(
                all.iter()
                    .filter(|d| d.format == EmojiFormat::Webm)
                    .take(1)
                    .cloned(),
            );
        }
    }
    let mut seen = std::collections::HashSet::new();
    for doc in docs
        .iter()
        .filter(|d| seen.insert(format!("{:?}", d.format)))
        .chain(docs.iter().take(2))
    {
        let t = std::time::Instant::now();
        let bytes = emoji_sets::download_document(&client, doc).await?;
        let downloaded = t.elapsed();
        let t = std::time::Instant::now();
        let frames = match doc.format {
            EmojiFormat::Tgs => tdr_lottie::Animation::from_tgs(&bytes)
                .map(|a| a.frame_count())
                .map_err(|e| e.to_string()),
            EmojiFormat::Webm => tdr_webm::decode(&bytes, 200)
                .map(|d| {
                    d.frames.len() * 1000 + tdr_webm::demux(&bytes).map_or(0, |v| v.blocks.len())
                })
                .map_err(|e| e.to_string()),
            EmojiFormat::Webp => Ok(1),
        };
        println!(
            "{:?} {} bytes in {downloaded:?}, text_color {}, decoded {frames:?} in {:?}",
            doc.format,
            bytes.len(),
            doc.text_color,
            t.elapsed()
        );
    }
    let ids: Vec<i64> = docs.iter().take(3).map(|d| d.id).collect();
    let again = emoji_sets::custom_emoji_documents(&client, &ids).await?;
    println!("documents by id: {} of {}", again.len(), ids.len());
    Ok(())
}

pub(super) async fn probe_stickers(set: &str) -> Result<()> {
    use std::time::Instant;
    use tdr_data::emoji_sets::{self, SetRef};
    use tdr_data::stickers::{self as data, Cache};
    let client = logged_in()?;
    let dir = tempfile_dir("naomirust-probe-stickers")?;
    let cache = Cache::new(dir.clone());
    let at = Instant::now();
    let installed = data::installed(&client, &cache).await?;
    println!("sets: {} in {:?}", installed.len(), at.elapsed());
    if let Some(first) = installed.first() {
        let at = Instant::now();
        let full = data::load_set(&client, &cache, first).await?;
        let count = full.map_or(0, |f| f.documents.len());
        println!("the first set: {count} stickers in {:?}", at.elapsed());
    }
    println!("recent: {}", data::recent(&client, &cache).await?.len());
    println!(
        "favorites: {}",
        data::favorites(&client, &cache).await?.len()
    );
    let gifs = data::saved_gifs(&client, &cache).await?;
    let shown = gifs.iter().filter_map(data::gif).count();
    println!("gifs: {} ({shown} shown)", gifs.len());
    println!("featured: {}", data::featured(&client).await?.len());
    let groups = data::groups(&client, &cache).await?;
    let premium = groups.iter().filter(|g| g.premium).count();
    println!("groups: {} ({premium} premium)", groups.len());
    let (effects, _) = data::effects(&client).await?;
    let own = effects.iter().filter(|e| e.animation.is_some()).count();
    println!(
        "effects: {} ({own} with their own animation)",
        effects.len()
    );
    let limits = data::limits(&client).await?;
    println!("gif emoji: {}", limits.gif_emoji.len());
    println!(
        "by emoji: {}",
        data::by_emoji(&client, "\u{1f44d}").await?.len()
    );
    let at = Instant::now();
    let (found, next) = data::search(&client, "cat", vec!["en".into()], 0).await?;
    println!(
        "search: {} next {next:?} in {:?}",
        found.len(),
        at.elapsed()
    );
    println!(
        "sets found: {}",
        data::search_sets(&client, "cat").await?.len()
    );
    if let Some(bot) = data::gif_bot(&client).await? {
        let at = Instant::now();
        let found = data::search_gifs(
            &client,
            &bot,
            tdr_tl::enums::InputPeer::InputPeerSelf,
            "cat",
            "",
        )
        .await?;
        println!(
            "gifs found: {} more {} in {:?}",
            found.gifs.len(),
            found.next_offset.is_some(),
            at.elapsed()
        );
    }
    let found = emoji_sets::sticker_set(&client, &SetRef::ShortName(set.into())).await?;
    if let Some(f) = emoji_sets::full_set(&found) {
        let stickers = f.documents.iter().filter_map(data::sticker).count();
        println!(
            "by name: {stickers} of {}, emojis {}",
            f.info.count, f.info.emojis
        );
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

pub(super) fn tempfile_dir(name: &str) -> Result<std::path::PathBuf> {
    let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub(super) async fn probe_emoji_speed() -> Result<()> {
    use std::time::{Duration, Instant};
    use tdr_data::emoji_sets::{self, EmojiFormat, SetRef};
    let client = logged_in()?;
    let sets = emoji_sets::installed_emoji_sets(&client).await?;
    let mut docs = Vec::new();
    let webm_only = std::env::var("PROBE_WEBM").is_ok();
    let featured = emoji_sets::featured_emoji_sets(&client).await?;
    let all_sets: Vec<_> = sets
        .iter()
        .cloned()
        .chain(featured.iter().map(|f| f.info.clone()))
        .collect();
    for set in all_sets.iter().take(if webm_only { 40 } else { 3 }) {
        let t = Instant::now();
        let raw = emoji_sets::sticker_set(&client, &SetRef::Id(set.id, set.access_hash)).await?;
        if let Some(full) = emoji_sets::full_set(&raw) {
            println!(
                "set: {} documents in {:?}",
                full.documents.len(),
                t.elapsed()
            );
            let list = full.documents.iter().filter_map(emoji_sets::emoji_document);
            if webm_only {
                docs.extend(list.filter(|d| d.format == EmojiFormat::Webm).take(2));
            } else {
                docs.extend(list.take(24));
            }
        }
        if webm_only && docs.len() >= 24 {
            break;
        }
    }
    let ids: Vec<i64> = docs.iter().map(|d| d.id).collect();
    let t = Instant::now();
    let again = emoji_sets::custom_emoji_documents(&client, &ids).await?;
    println!(
        "getCustomEmojiDocuments: {} in {:?}",
        again.len(),
        t.elapsed()
    );
    let dcs: std::collections::BTreeSet<i32> = docs.iter().map(|d| d.dc_id).collect();
    println!("document dcs: {dcs:?}");
    let mut files: Vec<Vec<u8>> = vec![Vec::new(); docs.len()];
    for concurrency in [1usize, 4, 16] {
        let chunk: Vec<usize> = (0..docs.len()).collect();
        let t = Instant::now();
        let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(concurrency));
        let mut tasks = Vec::new();
        for &k in chunk.iter().take(16) {
            let client = client.clone();
            let doc = docs[k].clone();
            let sem = sem.clone();
            tasks.push(tokio::spawn(async move {
                let _p = sem.acquire().await;
                let t = Instant::now();
                let r = emoji_sets::download_document(&client, &doc).await;
                (k, r, t.elapsed())
            }));
        }
        let mut lat: Vec<Duration> = Vec::new();
        for task in tasks {
            let (k, r, d) = task.await?;
            lat.push(d);
            if let Ok(bytes) = r {
                files[k] = bytes;
            }
        }
        lat.sort();
        println!(
            "download 16 at concurrency {concurrency}: total {:?}, latency min {:?} median {:?} max {:?}",
            t.elapsed(),
            lat[0],
            lat[lat.len() / 2],
            lat[lat.len() - 1]
        );
    }
    for (k, doc) in docs.iter().enumerate().skip(16) {
        files[k] = emoji_sets::download_document(&client, doc)
            .await
            .unwrap_or_default();
    }
    let side = 34u32;
    for (doc, bytes) in docs.iter().zip(&files) {
        if bytes.is_empty() {
            continue;
        }
        let t = Instant::now();
        match doc.format {
            EmojiFormat::Tgs => {
                let Ok(anim) = tdr_lottie::Animation::from_tgs(bytes) else {
                    println!("tgs: bad");
                    continue;
                };
                let parsed = t.elapsed();
                let mut pixmap = tdr_lottie::tiny_skia::Pixmap::new(side, side).unwrap();
                let t1 = Instant::now();
                anim.render_into(0, &mut pixmap);
                let first = t1.elapsed();
                let mut prev: Vec<u8> = Vec::new();
                let (mut raw_total, mut packed_total) = (0usize, 0usize);
                for k in 0..anim.frame_count() {
                    pixmap.fill(tdr_lottie::tiny_skia::Color::TRANSPARENT);
                    anim.render_into(k, &mut pixmap);
                    let cur = pixmap.data().to_vec();
                    raw_total += cur.len();
                    packed_total += packed_size(&cur, (k % 8 != 0).then_some(&prev[..]));
                    prev = cur;
                }
                println!("  frames {raw_total} B raw, {packed_total} B packed");
                println!(
                    "tgs {} B: ip {} op {} fr {} -> {} frames {:.0} ms; parse {parsed:?}, first frame {first:?}, all {:?}",
                    bytes.len(),
                    anim.in_point,
                    anim.out_point,
                    anim.frame_rate,
                    anim.frame_count(),
                    anim.frame_count() as f64 * 1000. / f64::from(anim.frame_rate),
                    t1.elapsed()
                );
            }
            EmojiFormat::Webm => {
                let video = tdr_webm::demux(bytes);
                match tdr_webm::decode(bytes, 200) {
                    Ok(d) => println!(
                        "webm {} B {}x{}: blocks {} container {} ms, decoded {} frames {} ms in {:?}",
                        bytes.len(),
                        d.width,
                        d.height,
                        video.as_ref().map_or(0, |v| v.blocks.len()),
                        video.as_ref().map_or(0, |v| v.duration_ms),
                        d.frames.len(),
                        d.frames.iter().map(|f| f.duration_ms).sum::<u32>(),
                        t.elapsed()
                    ),
                    Err(e) => println!("webm: {e}"),
                }
            }
            EmojiFormat::Webp => println!("webp {} B", bytes.len()),
        }
    }
    Ok(())
}

/// The size of a frame packed like the app's custom emoji frames (XOR the previous
/// frame, zero runs with varint counts).
pub(super) fn packed_size(cur: &[u8], prev: Option<&[u8]>) -> usize {
    let byte = |i: usize| cur[i] ^ prev.map_or(0, |p| p[i]);
    let var = |v: usize| (usize::BITS - v.max(1).leading_zeros()).div_ceil(7) as usize;
    let (n, mut i, mut size) = (cur.len(), 0, 0);
    while i < n {
        let start = i;
        while i < n && byte(i) == 0 {
            i += 1;
        }
        let lit = i;
        while i < n && !(byte(i) == 0 && i + 2 < n && byte(i + 1) == 0 && byte(i + 2) == 0) {
            i += 1;
        }
        size += var(lit - start) + var(i - lit) + (i - lit);
    }
    size
}

/// The custom emoji of the last message in Saved Messages (ids and the Lottie
/// features they use, no text): their files go to `dir` for contact sheets.
pub(super) async fn probe_saved_emoji(dir: &str) -> Result<()> {
    use std::io::Read;
    let client = logged_in()?;
    let r = client
        .invoke(&functions::messages::GetHistory {
            peer: enums::InputPeer::InputPeerSelf,
            offset_id: 0,
            offset_date: 0,
            add_offset: 0,
            limit: 1,
            max_id: 0,
            min_id: 0,
            hash: 0,
        })
        .await?;
    let messages = match r {
        enums::messages::Messages::Messages(m) => m.messages,
        enums::messages::Messages::Slice(m) => m.messages,
        enums::messages::Messages::ChannelMessages(m) => m.messages,
        enums::messages::Messages::NotModified(_) => vec![],
    };
    let mut ids: Vec<i64> = Vec::new();
    for m in &messages {
        if let enums::Message::Message(m) = m {
            for e in m.entities.iter().flatten() {
                if let enums::MessageEntity::CustomEmoji(e) = e
                    && !ids.contains(&e.document_id)
                {
                    ids.push(e.document_id);
                }
            }
        }
    }
    println!("custom emoji in the last saved message: {}", ids.len());
    let docs = tdr_data::emoji_sets::custom_emoji_documents(&client, &ids).await?;
    std::fs::create_dir_all(dir)?;
    for raw in docs {
        let Some(doc) = tdr_data::emoji_sets::emoji_document(&raw) else {
            continue;
        };
        let bytes = tdr_data::emoji_sets::download_document(&client, &doc).await?;
        let ext = match doc.format {
            tdr_data::emoji_sets::EmojiFormat::Tgs => "tgs",
            tdr_data::emoji_sets::EmojiFormat::Webm => "webm",
            tdr_data::emoji_sets::EmojiFormat::Webp => "webp",
        };
        std::fs::write(format!("{dir}/{}.{ext}", doc.id), &bytes)?;
        if ext != "tgs" {
            println!("{} {ext}", doc.id);
            continue;
        }
        let mut json = String::new();
        flate2::read::GzDecoder::new(&bytes[..]).read_to_string(&mut json)?;
        let v: serde_json::Value = serde_json::from_str(&json)?;
        let mut features = std::collections::BTreeMap::<String, usize>::new();
        fn walk(
            v: &serde_json::Value,
            f: &mut std::collections::BTreeMap<String, usize>,
            in_layer: bool,
        ) {
            match v {
                serde_json::Value::Object(o) => {
                    if in_layer && o.contains_key("ty") && o.contains_key("ip") {
                        *f.entry(format!("layer ty {}", o["ty"])).or_default() += 1;
                        for k in [
                            "tt", "tp", "td", "hasMask", "ef", "sy", "ao", "ct", "hd", "sr", "tm",
                            "parent",
                        ] {
                            if o.contains_key(k) {
                                *f.entry(format!("layer.{k}={}", o[k])).or_default() += 1;
                            }
                        }
                        if let Some(b) = o.get("bm")
                            && b != 0
                        {
                            *f.entry(format!("layer.bm={b}")).or_default() += 1;
                        }
                        if let Some(st) = o.get("st")
                            && st != 0
                        {
                            *f.entry("layer.st!=0".into()).or_default() += 1;
                        }
                        if let Some(m) = o.get("masksProperties").and_then(|m| m.as_array()) {
                            for m in m {
                                *f.entry(format!(
                                    "mask mode {} inv {}",
                                    m["mode"],
                                    m.get("inv").unwrap_or(&serde_json::Value::Null)
                                ))
                                .or_default() += 1;
                            }
                        }
                    }
                    if let Some(ty) = o.get("ty").and_then(|t| t.as_str()) {
                        *f.entry(format!("shape {ty}")).or_default() += 1;
                        if o.get("hd") == Some(&serde_json::Value::Bool(true)) {
                            *f.entry(format!("shape {ty} hidden")).or_default() += 1;
                        }
                        if ty == "tm" && o.contains_key("m") {
                            *f.entry(format!("tm.m={}", o["m"])).or_default() += 1;
                        }
                        if (ty == "fl" || ty == "gf") && o.contains_key("r") {
                            *f.entry(format!("{ty}.r={}", o["r"])).or_default() += 1;
                        }
                        if let Some(b) = o.get("bm")
                            && b != 0
                        {
                            *f.entry(format!("{ty}.bm={b}")).or_default() += 1;
                        }
                        if ty == "gr" && o.contains_key("np") {
                            // fine
                        }
                    }
                    for (k, x) in o {
                        walk(x, f, in_layer || k == "layers");
                    }
                }
                serde_json::Value::Array(a) => {
                    for x in a {
                        walk(x, f, in_layer);
                    }
                }
                _ => {}
            }
        }
        walk(&v, &mut features, false);
        println!(
            "{} tgs fr {} ip {} op {} w {} h {} assets {}",
            doc.id,
            v["fr"],
            v["ip"],
            v["op"],
            v["w"],
            v["h"],
            v["assets"].as_array().map_or(0, |a| a.len())
        );
        for (k, n) in features {
            println!("    {k}: {n}");
        }
    }
    Ok(())
}
