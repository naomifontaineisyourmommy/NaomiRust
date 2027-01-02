//! The chat list and histories in the terminal, live updates.

use super::*;

pub(super) fn truncate(s: &str, max: usize) -> String {
    let line = s.lines().next().unwrap_or("");
    if line.chars().count() > max {
        format!("{}…", line.chars().take(max).collect::<String>())
    } else {
        line.to_string()
    }
}

pub(super) fn print_dialogs(list: &[DialogView]) {
    for d in list {
        let kind = match (
            d.dialog.peer.kind,
            d.peer.as_ref().is_some_and(|p| p.is_megagroup),
        ) {
            (PeerKind::User, _) => "user",
            (PeerKind::Chat, _) | (PeerKind::Channel, true) => "group",
            (PeerKind::Channel, false) => "channel",
        };
        let name = d.peer.as_ref().map_or("?", |p| p.name.as_str());
        let unread = if d.dialog.unread_count > 0 {
            format!(" [{}]", d.dialog.unread_count)
        } else {
            String::new()
        };
        let pin = if d.dialog.pinned { "📌 " } else { "" };
        let last = d
            .top
            .as_ref()
            .map(|m| truncate(&m.text, 40))
            .unwrap_or_default();
        println!("{kind:<8} {pin}{}{unread}  — {last}", truncate(name, 40));
    }
}

pub(super) fn describe(applied: &Applied) -> String {
    format!(
        "{} new, {} edited, {} deleted{}",
        applied.new_messages.len(),
        applied.edited,
        applied.deleted,
        if applied.reloaded {
            ", chat list (re)loaded"
        } else {
            ""
        }
    )
}

pub(super) async fn dialogs(limit: i32) -> Result<()> {
    let started = Instant::now();
    let store = open_cache()?;
    let cached = store.dialogs(0, limit as usize)?;
    if !cached.is_empty() {
        print_dialogs(&cached);
        eprintln!(
            "\n{} chats from the cache in {}",
            cached.len(),
            ms(started.elapsed())
        );
    }

    let client = logged_in()?;
    let mut sync = Sync::new(client.clone(), store)?;
    let t = Instant::now();
    let applied = sync.start().await?;
    save_session(&client)?;
    eprintln!(
        "sync with the server: {} in {}",
        describe(&applied),
        ms(t.elapsed())
    );
    if cached.is_empty()
        || applied.reloaded
        || !applied.new_messages.is_empty()
        || applied.deleted > 0
    {
        let list = sync.store().dialogs(0, limit as usize)?;
        println!();
        print_dialogs(&list);
    }
    Ok(())
}

pub(super) fn sender_name(store: &Storage, m: &MessageRow) -> String {
    if m.out {
        return "you".into();
    }
    match m.from {
        Some(from) if from != m.peer => store
            .peer(from)
            .ok()
            .flatten()
            .map_or_else(|| format!("{from:?}"), |p| p.name),
        _ => String::new(),
    }
}

pub(super) fn print_history(store: &Storage, messages: &[MessageRow]) {
    for m in messages.iter().rev() {
        let time = (m.date.rem_euclid(86_400) / 60) as u32;
        let from = sender_name(store, m);
        let from = if from.is_empty() {
            String::new()
        } else {
            format!("{from}: ")
        };
        println!(
            "[{:02}:{:02} UTC] {from}{}",
            time / 60,
            time % 60,
            truncate(&m.text, 100)
        );
    }
}

pub(super) async fn history(index: usize, count: usize) -> Result<()> {
    let started = Instant::now();
    let store = open_cache()?;
    let list = store.dialogs(0, index.max(1))?;
    let Some(dialog) = index.checked_sub(1).and_then(|i| list.get(i)) else {
        bail!("no chat number {index} in the cached list; run `tdr dialogs` first");
    };
    let peer = dialog.dialog.peer;
    let cached = store.history(peer, count)?;
    if !cached.messages.is_empty() {
        print_history(&store, &cached.messages);
        eprintln!(
            "
{} messages from the cache in {}",
            cached.messages.len(),
            ms(started.elapsed())
        );
    }

    let client = logged_in()?;
    let mut sync = Sync::new(client.clone(), store)?;
    let t = Instant::now();
    let applied = sync.start().await?;
    eprintln!("sync: {} in {}", describe(&applied), ms(t.elapsed()));
    let t = Instant::now();
    let h = sync.history(peer, count).await?;
    save_session(&client)?;
    eprintln!(
        "history: {} messages ({} from the cache, {} loaded from the server) in {}",
        h.messages.len(),
        h.from_cache,
        h.fetched,
        ms(t.elapsed())
    );
    if h.messages.len() != cached.messages.len()
        || h.messages.first().map(|m| m.id) != cached.messages.first().map(|m| m.id)
    {
        println!();
        print_history(sync.store(), &h.messages);
    }
    Ok(())
}

pub(super) fn open_files() -> Result<FileCache> {
    Ok(FileCache::open(
        data_dir().join("files"),
        FileCacheConfig::default(),
    )?)
}

pub(super) fn files_info() -> Result<()> {
    let s = open_files()?.stats()?;
    println!(
        "{} files, {:.1} MB (limit {} MB)",
        s.files,
        s.bytes as f64 / 1048576.0,
        FileCacheConfig::default().size_limit / 1048576
    );
    Ok(())
}

pub(super) fn files_clear() -> Result<()> {
    open_files()?.clear()?;
    println!("File cache cleared.");
    Ok(())
}

/// Prints new messages as they arrive. `seconds`: stop after that long (for tests).
pub(super) async fn watch(seconds: Option<u64>) -> Result<()> {
    let client = logged_in()?;
    let mut sync = Sync::new(client.clone(), open_cache()?)?;
    let t = Instant::now();
    let applied = sync.start().await?;
    save_session(&client)?;
    eprintln!("caught up: {} in {}", describe(&applied), ms(t.elapsed()));
    eprintln!("waiting for messages (Ctrl+C to stop)…");
    let until = seconds.map(|s| Instant::now() + Duration::from_secs(s));
    loop {
        if until.is_some_and(|u| Instant::now() >= u) {
            break;
        }
        let applied = tokio::select! {
            r = sync.next(Duration::from_secs(1)) => r?,
            _ = tokio::signal::ctrl_c() => break,
        };
        for m in &applied.new_messages {
            let chat = sync
                .store()
                .peer(m.peer)?
                .map_or_else(|| "?".into(), |p| p.name);
            let from = sender_name(sync.store(), m);
            let from = if from.is_empty() {
                String::new()
            } else {
                format!("{from}: ")
            };
            println!("[{}] {from}{}", truncate(&chat, 30), truncate(&m.text, 80));
        }
        if applied.edited + applied.deleted > 0 || applied.reloaded {
            eprintln!("  ({})", describe(&applied));
        }
    }
    save_session(&client)?;
    Ok(())
}

pub(super) async fn avatar() -> Result<()> {
    let client = logged_in()?;
    let t = Instant::now();
    let user = get_me(&client).await?;
    let enums::User::User(u) = &user else {
        bail!("no user")
    };
    let Some(enums::UserProfilePhoto::UserProfilePhoto(photo)) = &u.photo else {
        println!("You have no profile photo.");
        return Ok(());
    };
    let home = client.home_dc();
    println!("Profile photo is on DC {} (home DC {home}).", photo.dc_id);

    let location: enums::InputFileLocation = types::InputPeerPhotoFileLocation {
        big: true,
        peer: enums::InputPeer::InputPeerSelf,
        photo_id: photo.photo_id,
    }
    .into();
    let mut files = open_files()?;
    let key = format!("avatar:{}:big", photo.photo_id);
    let t_cache = Instant::now();
    if let Some(data) = files.get(&key)? {
        let path = data_dir().join("avatar.jpg");
        std::fs::write(&path, &data)?;
        println!(
            "Saved {} KB to {} (from the file cache)",
            data.len() / 1024,
            path.display()
        );
        eprintln!(
            "\nfile cache hit: {}; total with getUsers: {}",
            ms(t_cache.elapsed()),
            ms(t.elapsed())
        );
        return Ok(());
    }
    // upload.getFile: the limit must divide 1 MiB and offsets must be multiples of it.
    const PART: i32 = 512 * 1024;
    let mut data = Vec::new();
    let t_file = Instant::now();
    let mut first_part = None;
    loop {
        let request = functions::upload::GetFile {
            precise: false,
            cdn_supported: false,
            location: location.clone(),
            offset: data.len() as i64,
            limit: PART,
        };
        let part = match client.invoke_in(photo.dc_id, &request).await? {
            enums::upload::File::File(f) => f.bytes,
            enums::upload::File::CdnRedirect(_) => bail!("CDN downloads are not supported yet"),
        };
        first_part.get_or_insert(t_file.elapsed());
        let done = part.len() < PART as usize;
        data.extend_from_slice(&part);
        if done {
            break;
        }
    }
    files.put(&key, &data)?;
    let path = data_dir().join("avatar.jpg");
    std::fs::write(&path, &data)?;
    save_session(&client)?;
    println!("Saved {} KB to {}", data.len() / 1024, path.display());
    eprintln!(
        "\nfirst part from DC {} (incl. connecting there): {}\nwhole file: {}; total with getUsers: {}",
        photo.dc_id,
        ms(first_part.unwrap_or_default()),
        ms(t_file.elapsed()),
        ms(t.elapsed())
    );
    Ok(())
}
