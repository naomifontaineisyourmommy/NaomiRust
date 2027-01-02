//! The data thread: its start and the loop over commands and updates.

use super::*;

pub fn start(
    config: Config,
    paths: Paths,
) -> (
    mpsc::UnboundedSender<Command>,
    mpsc::UnboundedReceiver<Update>,
) {
    let (cmd_tx, mut ui_rx) = mpsc::unbounded_channel::<Command>();
    let (data_tx, cmd_rx) = mpsc::unbounded_channel::<Command>();
    let (up_tx, up_rx) = mpsc::unbounded_channel();
    let (pics_tx, pics_rx) = std::sync::mpsc::channel::<PicJob>();
    let downloads = crate::downloads::Downloads::open(
        &paths.downloads,
        &paths.saved,
        paths.cache.clone(),
        crate::downloads::default_folder(),
    );
    let base = paths.saved.parent().unwrap_or(&paths.files).to_path_buf();
    spawn_userpics(
        (paths.files.clone(), base),
        pics_rx,
        data_tx.clone(),
        up_tx.clone(),
        downloads.clone(),
    );
    let cache_reader = spawn_cache_reader(paths.cache.clone(), up_tx.clone());
    let server = profile::reader::Server::default();
    let profiles = profile::reader::start(
        paths.cache.clone(),
        server.clone(),
        data_tx.clone(),
        up_tx.clone(),
    );
    let self_tx = data_tx.clone();
    // Userpic requests go to the userpic thread, everything else to the data thread.
    {
        let pics_tx = pics_tx.clone();
        let (downloads, up_tx) = (downloads.clone(), up_tx.clone());
        std::thread::Builder::new()
            .name("commands".into())
            .spawn(move || {
                while let Some(cmd) = ui_rx.blocking_recv() {
                    match cmd {
                        Command::LoadUserpic {
                            peer,
                            photo_id,
                            dc_id,
                        } => {
                            let _ = pics_tx.send(PicJob::Want {
                                peer,
                                photo_id,
                                dc_id,
                            });
                        }
                        Command::LoadCustomEmoji(ids) => {
                            let _ = pics_tx.send(PicJob::WantEmoji(ids));
                        }
                        Command::LoadMedia(loc, origin) => {
                            let _ = pics_tx.send(PicJob::WantMedia(loc, origin));
                        }
                        Command::Download {
                            loc,
                            origin,
                            save_as,
                        } => {
                            let _ = pics_tx.send(PicJob::Download {
                                loc,
                                origin,
                                save_as,
                            });
                        }
                        Command::CancelDownload(key) => cancel_download(&downloads, key, &up_tx),
                        Command::LoadDownloads => {
                            let _ = pics_tx.send(PicJob::ListDownloads);
                        }
                        Command::DeleteDownloads(started) => {
                            let _ = pics_tx.send(PicJob::DeleteDownloads(started));
                        }
                        Command::StreamVideo { loc, origin, size } => {
                            let _ = pics_tx.send(PicJob::WantStream { loc, origin, size });
                        }
                        Command::LoadDocument {
                            loc,
                            origin,
                            autoload,
                        } => {
                            let _ = pics_tx.send(PicJob::WantDocument {
                                loc,
                                origin,
                                autoload,
                            });
                        }
                        Command::MediaView(media_view::Request::Picture(loc, origin)) => {
                            let _ = pics_tx.send(PicJob::WantFull(loc, origin));
                        }
                        Command::MediaView(request) => {
                            use profile::reader::Job;
                            let request = profile::Request::MediaView(request);
                            let _ = profiles.send(Job::Ask(request, profiles.clone()));
                        }
                        cmd => {
                            use profile::reader::{Job, takes};
                            if let Command::Profile(request) = &cmd
                                && takes(request)
                            {
                                let job = Job::Ask(request.clone(), profiles.clone());
                                let _ = profiles.send(job);
                                // The loop keeps what is open up to date.
                                if !matches!(request, profile::Request::Open(_)) {
                                    continue;
                                }
                            }
                            if let Command::OpenChat(peer) = &cmd {
                                let _ = cache_reader.send(CacheJob::Chat(*peer));
                                let _ = profiles.send(Job::Preload(*peer, profiles.clone()));
                            }
                            if let Command::OpenForum(peer) = &cmd {
                                let _ = cache_reader.send(CacheJob::Forum(*peer));
                            }
                            if data_tx.send(cmd).is_err() {
                                break;
                            }
                        }
                    }
                }
            })
            .expect("spawn command thread");
    }
    std::thread::Builder::new()
        .name("data".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("tokio runtime");
            let account = paths.account;
            rt.block_on(async move {
                let channels = (cmd_rx, self_tx, server);
                if let Err(e) =
                    run(config, paths, channels, up_tx.clone(), pics_tx, downloads).await
                {
                    error!("data thread: {e:#}");
                    let _ = up_tx.send(Update::Fatal(format!("{e:#}")));
                }
            });
            crate::speech::detach(account);
        })
        .expect("spawn data thread");
    (cmd_tx, up_rx)
}

/// The full info of an opened supergroup or channel: its member count for the
/// header, then the list and the header data again (the gift button).
pub(super) async fn load_full(
    sync: &mut Sync,
    peer: PeerKey,
    shown_dialogs: usize,
    folders: &mut Folders,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<()> {
    load_pinned(sync, peer, tx).await;
    load_wallpaper(sync, peer, tx).await;
    // A basic group: its participants' online state and its full info (the
    // reactions it allows).
    if peer.kind == PeerKind::Chat {
        let members = sync
            .store()
            .peer(peer)
            .ok()
            .flatten()
            .and_then(|p| describe::peer_info(&p).members)
            .unwrap_or(0);
        send_online(sync, peer, members, tx).await;
        match sync.load_full(peer).await {
            Ok(Some(_)) => {
                if let Some(item) = chat_info(sync.store(), peer) {
                    let _ = tx.send(Update::ChatInfo(Box::new(item)));
                }
            }
            Ok(None) => {}
            Err(e) => error!("full chat: {e}"),
        }
        return Ok(());
    }
    match sync.load_full(peer).await {
        Ok(Some(full)) => {
            load_send_as(sync, peer, Some(&full), tx).await;
            if let Some(n) = full.members {
                let text = members_text(sync.store(), peer, n);
                let _ = tx.send(Update::Members { peer, text });
                let group = sync
                    .store()
                    .peer(peer)
                    .ok()
                    .flatten()
                    .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Group);
                if group && full.can_view_participants {
                    send_online(sync, peer, n, tx).await;
                }
            }
            send_dialogs(sync.store(), shown_dialogs, folders, tx)?;
            if let Some(item) = chat_info(sync.store(), peer) {
                let _ = tx.send(Update::ChatInfo(Box::new(item)));
            }
        }
        Ok(None) => {}
        Err(e) => error!("full info: {e}"),
    }
    Ok(())
}

/// The toast after a failed join (`ApiWrap::joinChannel`'s errors).
pub(super) fn join_error_text(kind: &str, channel: bool) -> Option<&'static str> {
    Some(match kind {
        "INVITE_REQUEST_SENT" if channel => {
            "You will be added to the channel once its admins approve your request."
        }
        "INVITE_REQUEST_SENT" => {
            "You will be added to the group once an admin approves your request."
        }
        "CHANNEL_PRIVATE" | "CHANNEL_PUBLIC_GROUP_NA" | "USER_BANNED_IN_CHANNEL" if channel => {
            "Sorry, this channel is not accessible."
        }
        "CHANNEL_PRIVATE" | "CHANNEL_PUBLIC_GROUP_NA" | "USER_BANNED_IN_CHANNEL" => {
            "Sorry, this group is not accessible."
        }
        "USERS_TOO_MUCH" => "Sorry, this group is full.",
        // tdesktop shows `ChannelsLimitBox` here (not done yet).
        "CHANNELS_TOO_MUCH" => "Too Many Communities. Please leave some before joining a new one.",
        _ => return None,
    })
}

pub(super) fn changed(a: &Applied) -> bool {
    !a.pinned_messages.is_empty()
        || !a.transcriptions.is_empty()
        || !a.new_messages.is_empty()
        || a.edited > 0
        || a.deleted > 0
        || a.reloaded
        || a.marks_changed
        || a.pinned_changed
        || a.statuses_changed
        || !a.draft_changes.is_empty()
}

/// Who is typing; a message ends what its sender was doing
/// (`History::newItemAdded`).
pub(super) fn send_user_actions(
    sync: &Sync,
    applied: &Applied,
    tx: &mpsc::UnboundedSender<Update>,
) {
    for a in &applied.send_actions {
        // Only users we know (`peerLoaded`).
        if !matches!(sync.store().peer(a.user), Ok(Some(_))) {
            continue;
        }
        let _ = tx.send(Update::SendAction {
            peer: a.peer,
            root: a.root,
            user: a.user,
            name: short_name(sync.store(), a.user, 0),
            action: a.action,
        });
    }
    for m in applied.new_messages.iter().filter(|m| !m.out) {
        let user = m.from.unwrap_or(m.peer);
        if user.kind == PeerKind::User {
            let _ = tx.send(Update::SendAction {
                peer: m.peer,
                root: 0,
                user,
                name: String::new(),
                action: None,
            });
        }
    }
}

/// What changed reaches the screen: the chat list, the open chat, its pinned
/// bar.
pub(super) async fn after_applied(
    sync: &mut Sync,
    applied: &Applied,
    open: Option<PeerKey>,
    shown: &mut Shown,
    shown_dialogs: usize,
    folders: &mut Folders,
    tx: &mpsc::UnboundedSender<Update>,
) -> anyhow::Result<()> {
    if let Some(balance) = applied.stars_balance {
        let answer = profile::Answer::Stars(stars::Answer::Balance(balance));
        let _ = tx.send(Update::Profile(answer));
    }
    for update in &applied.polls {
        let me = sync.store().meta_i64("self_id").ok().flatten();
        if let Some((view, at)) = polls::changed(update, me.unwrap_or(0)) {
            sync.apply_poll(update, &at)?;
            let _ = tx.send(Update::Poll(polls::Answer::Changed(Box::new(view))));
        }
    }
    send_changed_me(sync.store(), tx);
    if !changed(applied) && !applied.filters_changed {
        return Ok(());
    }
    // Server transcriptions going on (`Transcribes::apply`).
    for (id, pending, text) in &applied.transcriptions {
        let found = if *pending {
            SERVER_TRANSCRIPTS.lock().unwrap().get(id).copied()
        } else {
            SERVER_TRANSCRIPTS.lock().unwrap().remove(id)
        };
        if let Some((peer, msg_id)) = found {
            if !*pending {
                let _ = sync.save_transcript(peer, msg_id, "server", text);
            }
            let _ = tx.send(Update::Transcript {
                peer,
                msg_id,
                state: if *pending {
                    TranscriptState::Partial(text.clone())
                } else {
                    TranscriptState::Done(text.clone())
                },
            });
        }
    }
    for &peer in &applied.lost_tops {
        if let Err(e) = sync.load_dialog_entry(peer).await {
            debug!("dialog entry after a deleted top: {e}");
        }
    }
    send_dialogs(sync.store(), shown_dialogs, folders, tx)?;
    send_draft_changes(applied, tx);
    if let Some(peer) = open {
        absorb_into_thread(shown, peer, &applied.new_messages);
        forget_in_thread(shown, &applied.deleted_channel_messages);
        let ids: Vec<i32> = if peer.kind == PeerKind::Channel {
            (applied.deleted_channel_messages.iter())
                .filter(|(p, _)| *p == peer)
                .map(|&(_, id)| id)
                .collect()
        } else {
            applied.deleted_common_messages.clone()
        };
        if !ids.is_empty() {
            let _ = tx.send(Update::Deleted { peer, ids });
        }
        let touched = applied.new_messages.iter().any(|m| m.peer == peer)
            || applied.edited + applied.deleted > 0
            || applied.marks_changed;
        if touched {
            send_history(sync.store(), peer, shown, None, tx)?;
        }
        if applied.pinned_messages.contains(&peer) {
            load_pinned(sync, peer, tx).await;
        }
    }
    Ok(())
}

/// Drafts changed from another device go to the input fields.
pub(super) fn send_draft_changes(applied: &Applied, tx: &mpsc::UnboundedSender<Update>) {
    for (peer, text) in &applied.draft_changes {
        let _ = tx.send(Update::Draft {
            peer: *peer,
            text: text.clone(),
        });
    }
}

/// tdesktop's `kSaveCloudDraftTimeout`: drafts go to the server this long after the
/// chat is left (changes in the meantime are batched).
pub(super) const SAVE_CLOUD_DRAFT_DELAY: Duration = Duration::from_millis(1000);

pub(super) async fn run(
    config: Config,
    paths: Paths,
    (mut commands, self_tx, server): (
        mpsc::UnboundedReceiver<Command>,
        mpsc::UnboundedSender<Command>,
        profile::reader::Server,
    ),
    tx: mpsc::UnboundedSender<Update>,
    pics: std::sync::mpsc::Sender<PicJob>,
    disk: crate::downloads::Shared,
) -> anyhow::Result<()> {
    // 1. The cached chat list, before any network.
    if let Some(dir) = paths.cache.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let store = Storage::open(&paths.cache)?;
    // How many chats the list shows (grows as it is scrolled down).
    let mut shown_dialogs = DIALOGS;
    let mut folders = Folders::new(tdr_data::cached_dialog_filters(&store).unwrap_or_default());
    send_dialogs(&store, shown_dialogs, &mut folders, &tx)?;
    send_me(&store, &tx);
    info!(elapsed = ?crate::STARTED.elapsed(), "data: cached chat list sent");

    let session = match std::fs::read(&paths.session) {
        Ok(d) => SessionData::from_bytes(&d).map_err(|e| {
            anyhow::anyhow!(
                "The saved session is damaged ({e}). Run `tdr login` once, then start the app again."
            )
        })?,
        Err(_) => anyhow::bail!(
            "Not logged in. Run `tdr login` once (the console client), then start the app again."
        ),
    };
    if !session.is_authorized() {
        anyhow::bail!("Not logged in. Run `tdr login` once, then start the app again.");
    }
    let client = Client::new(config, session);
    let _ = server.set((client.clone(), tokio::runtime::Handle::current()));
    let sync_clock = |client: &Client| {
        present::set_server_time_offset(
            client.server_time() - chrono::Utc::now().timestamp() as i32,
        );
    };
    sync_clock(&client);
    let save = |client: &Client| {
        if let Err(e) = client.save_session(&paths.session) {
            error!("session save: {e}");
        }
    };

    // The "Connecting..." state follows the home DC's connection.
    {
        let mut connected = client.connected();
        let tx = tx.clone();
        tokio::spawn(async move {
            loop {
                let now = *connected.borrow_and_update();
                if tx.send(Update::Connected(now)).is_err() || connected.changed().await.is_err() {
                    break;
                }
            }
        });
    }

    // 2. Catch up with the server.
    let mut sync = Sync::new(client.clone(), store)?;
    let started = std::time::Instant::now();
    let applied = sync.start().await?;
    sync_clock(&client);
    info!(elapsed = ?started.elapsed(), "synced");
    save(&client);
    send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
    send_draft_changes(&applied, &tx);
    send_me(sync.store(), &tx);
    // On-device speech models come through the active account's client.
    crate::speech::attach(paths.account, client.clone(), self_premium(sync.store()));
    // The folders, and more addresses of the DCs for the next connections.
    match sync.dialog_filters().await {
        Ok(list) => {
            folders.set(list);
            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
        }
        Err(e) => error!("folders: {e}"),
    }
    if let Err(e) = client.refresh_dc_options().await {
        error!("config: {e}");
    }
    save(&client);
    if COUNTRIES.get().is_none() {
        let list = tdr_data::login::countries(&client).await;
        if !list.is_empty() {
            let _ = COUNTRIES.set(list);
            send_me(sync.store(), &tx);
        }
    }
    // The shown part of the cached list may be stale below what the start refreshed.
    if confirm_dialogs(&mut sync, shown_dialogs).await {
        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
    }
    // `ApiWrap::requestMoreDialogsIfNeeded`: the whole archive, when some of it
    // never came.
    {
        let store = sync.store();
        let archived = store.meta_i64(tdr_data::ARCHIVE_COUNT_KEY)?.unwrap_or(0);
        if (store.dialogs(tdr_data::ARCHIVE_FOLDER, ARCHIVE_SCAN)?.len() as i64) < archived {
            let _ = self_tx.send(Command::PreloadArchive);
        }
    }
    // When to save drafts to the cloud. Drafts left unsaved last time (the app quit
    // first) go up right away.
    let mut cloud_save_at = sync
        .has_unsaved_drafts()
        .then(|| tokio::time::Instant::now() + SAVE_CLOUD_DRAFT_DELAY);

    // Userpics: from the file cache, or downloaded in the background (a few at once).
    let (pics_tx, mut pics_rx) = mpsc::unbounded_channel::<(PeerKey, i64, Option<Vec<u8>>)>();
    let downloads = Arc::new(tokio::sync::Semaphore::new(4));
    // Custom emoji files are small and many on screen at once: their own, wider
    // limit, so they never wait behind userpics (8 at a time measured best).
    let emoji_downloads = Arc::new(tokio::sync::Semaphore::new(8));
    let media_downloads = Arc::new(tokio::sync::Semaphore::new(4));
    // Files written to the disk have their own limit: big ones must not hold
    // up the chat's pictures.
    let disk_downloads = Arc::new(tokio::sync::Semaphore::new(4));
    let mut media_loading: HashSet<String> = HashSet::new();
    // Videos streaming now (one download per file, shared by its players).
    let mut streams: HashMap<String, std::sync::Weak<crate::stream::StreamFile>> = HashMap::new();
    // Uploads of recorded messages by their local copy's key, and the copies
    // cancelled (maybe before their file was ready).
    let mut uploads: HashMap<String, tokio::task::AbortHandle> = HashMap::new();
    let mut cancelled_uploads: HashSet<String> = HashSet::new();
    let mut sending_files = send_files::State::default();
    // Documents known without `getCustomEmojiDocuments` (the reactions'
    // animations, stickers): downloaded like custom emoji when one is painted.
    let known_docs: &'static std::sync::Mutex<HashMap<i64, tdr_data::tdr_tl::enums::Document>> =
        &KNOWN_DOCS;
    let mut loading: HashSet<i64> = HashSet::new();

    // 3. Commands and live updates.
    let mut open: Option<PeerKey> = None;
    // How many messages of the open chat are shown (grows as the user scrolls up).
    let mut shown = Shown::Latest(HISTORY);
    // Chats `OpenChatAt` went away from, with what they showed (`Back` returns).
    let mut back: Vec<(PeerKey, Shown)> = Vec::new();
    // What chats left this session showed (`History::scrollTopItem` keeps the
    // place in tdesktop): `ReopenChat` shows it again.
    let mut remembered: HashMap<PeerKey, Shown> = HashMap::new();
    let mut search_state = search::State::default();
    let mut profile_state = profile::State::default();
    let stickers_state = stickers::State::new(&paths);
    let _ = self_tx.send(Command::Search(search::Request::LoadChats));
    // The prices are there before anything offers Premium.
    let _ = self_tx.send(Command::LoadPremium);
    let mut logging_out = false;
    let mut online = Online::new();
    // The open channel's next short poll (`Updates::addActiveChat`).
    let mut poll_at: Option<tokio::time::Instant> = None;
    loop {
        // Replied and pinned messages the previews name ("pinned a voice
        // message"): the chat list too (`requestDependentMessageItem`).
        if resolve_stories(&sync, &client).await
            && let Some(peer) = open
        {
            send_history(sync.store(), peer, &shown, None, &tx)?;
        }
        if resolve_replies(&mut sync, open, &shown, &tx).await? {
            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
        }
        // Polled while open, as tdesktop's active chats.
        if open.is_none_or(|p| p.kind != PeerKind::Channel) {
            poll_at = None;
        } else if poll_at.is_none() {
            poll_at = Some(tokio::time::Instant::now() + Duration::from_secs(1));
        }
        preload_forums(&mut sync, &self_tx, shown_dialogs, &mut folders, &tx).await?;
        stories::step(&mut sync, &self_tx, &tx);
        tokio::select! {
            cmd = commands.recv() => {
                let Some(cmd) = cmd else { break };
                if matches!(cmd, Command::LogOut) {
                    tdr_data::login::log_out(&client, LOG_OUT_TIMEOUT).await;
                    logging_out = true;
                    break;
                }
                let (cmd, restore) = match cmd {
                    Command::ReopenChat(peer) => (Command::OpenChat(peer), true),
                    cmd => (cmd, false),
                };
                let timing = crate::profile::thread_log().then(|| {
                    let name = format!("{cmd:?}");
                    let name = name.split(['(', ' ', '{']).next().unwrap_or("").to_string();
                    (name, std::time::Instant::now())
                });
                match cmd {
                    Command::Search(request) => {
                        search::handle(request, &mut sync, &mut search_state, &self_tx, &tx)
                            .await?;
                    }
                    Command::Stickers(stickers::Request::Send(sending)) => {
                        let stickers::Sending { peer, what, reply_to, options, .. } = *sending;
                        match sync.send_from_panel(peer, &what, reply_to, &options).await {
                            Ok(applied) => {
                                absorb_into_thread(&mut shown, peer, &applied.new_messages);
                                send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                if open == Some(peer) {
                                    send_history(sync.store(), peer, &shown, None, &tx)?;
                                }
                            }
                            Err(e) => {
                                error!("send from panel: {e}");
                                let _ = tx.send(Update::Toast(format!("Not sent: {e}")));
                                let _ = tx.send(Update::SendFailed { peer, text: None });
                            }
                        }
                    }
                    Command::SendFiles(request) => {
                        let out = (&tx, &pics);
                        if let Some((peer, applied)) =
                            send_files::handle(request, &mut sync, &mut sending_files, &self_tx, out).await
                        {
                            absorb_into_thread(&mut shown, peer, &applied.new_messages);
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                            if open == Some(peer) {
                                send_history(sync.store(), peer, &shown, None, &tx)?;
                            }
                        }
                    }
                    Command::Stickers(request) => {
                        let input = match &request {
                            stickers::Request::SearchGifs { peer, .. } => sync.input_peer(*peer),
                            _ => None,
                        };
                        stickers_state.ask(&client, input, request, &tx);
                    }
                    Command::Poll(polls::Request::Got(updates, poll)) => {
                        let applied = sync.feed((*updates).clone()).await?;
                        after_applied(&mut sync, &applied, open, &mut shown, shown_dialogs, &mut folders, &tx).await?;
                        if let Some(poll) = poll {
                            let _ = tx.send(Update::Poll(polls::Answer::Done(poll, None)));
                        }
                    }
                    Command::Player(request) => {
                        player::handle(request, &mut sync, &client, &self_tx, &tx)?;
                    }
                    Command::Poll(request) => {
                        let input = request.peer().and_then(|p| sync.input_peer(p));
                        polls::ask(client.clone(), input, request, self_tx.clone(), tx.clone());
                    }
                    Command::Profile(request) => {
                        // The full info of the person whose chat is open: what stands
                        // over its messages (a bot's text, a greeting) comes from it.
                        let about = request.of_person().filter(|p| open == Some(*p));
                        let changed = profile::handle(
                            request,
                            &mut sync,
                            &mut profile_state,
                            &mut folders.profiles,
                            &mut search_state,
                            &self_tx,
                            &tx,
                        )
                        .await?;
                        if changed {
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        }
                        if let Some(peer) = about
                            && !matches!(shown, Shown::Thread { .. })
                        {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                            if let Some(item) = chat_info(sync.store(), peer) {
                                let _ = tx.send(Update::ChatInfo(Box::new(item)));
                            }
                        }
                    }
                    Command::StoriesLoaded(loaded) => {
                        let now = sync.client().server_time();
                        if let Err(e) = sync.apply_loaded_stories(&loaded, now) {
                            error!("stories: {e}");
                        }
                    }
                    Command::ChatAction { peer, action } => {
                        match sync.chat_action(peer, action).await {
                            Ok(_) => {
                                send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                search_state.changed(&sync, &tx)?;
                            }
                            Err(e) => {
                                error!("chat action: {e}");
                                let _ = tx.send(Update::Toast(e.to_string()));
                            }
                        }
                    }
                    Command::Refresh => {
                        if let Some(previous) = open.take() {
                            remembered.insert(
                                previous,
                                keep_shown(std::mem::replace(&mut shown, Shown::Latest(HISTORY))),
                            );
                        }
                        folders.active = 0;
                        folders.sent = None;
                        folders.state_sent = None;
                        // The new window knows nothing of the archive.
                        folders.archive_sent = None;
                        folders.archive_open = false;
                        folders.communities.clear();
                        folders.profiles.clear();
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        send_me(sync.store(), &tx);
                        stories::send(&sync, &tx);
                        let _ = tx.send(Update::Connected(*client.connected().borrow()));
                    }
                    Command::SetMuted { peer, mute } => match sync.set_muted(peer, mute).await {
                        Ok(()) => send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?,
                        Err(e) => error!("mute: {e}"),
                    },
                    Command::SetTopicMuted { peer, topic, mute } => {
                        match sync.set_topic_muted(peer, topic, mute).await {
                            Ok(()) => {
                                let _ = self_tx.send(Command::OpenForum(peer));
                            }
                            Err(e) => error!("mute topic: {e}"),
                        }
                    }
                    Command::SelectFolder(id) => {
                        folders.active = id;
                        if folders.filter(id).is_none() {
                            folders.active = 0;
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                    }
                    Command::OpenArchive => {
                        folders.archive_open = true;
                        folders.archive_shown = DIALOGS;
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        if !sync.archive_complete() {
                            match sync.load_more_archive().await {
                                Ok(_) => send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?,
                                Err(e) => error!("archive: {e}"),
                            }
                        }
                    }
                    Command::CloseArchive => folders.archive_open = false,
                    Command::WatchCommunity { peer, on } => {
                        folders.communities.retain(|p| *p != peer);
                        if on {
                            folders.communities.push(peer);
                            community::send(sync.store(), &[peer], &tx)?;
                            if let Err(e) = community::load(&mut sync, peer).await {
                                error!("community: {e}");
                            }
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        }
                    }
                    Command::CollapseCommunity { peer, on } => {
                        match sync.toggle_community_collapsed(peer, on).await {
                            Ok(applied) => send_draft_changes(&applied, &tx),
                            Err(e) => {
                                error!("community: {e}");
                                let _ = tx.send(Update::Toast(e.to_string()));
                            }
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                    }
                    Command::Nothing => {}
                    Command::PreloadArchive => match sync.load_more_archive().await {
                        Ok(n) => {
                            if n > 0 && !sync.archive_complete() {
                                let _ = self_tx.send(Command::PreloadArchive);
                            }
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        }
                        Err(e) => error!("archive: {e}"),
                    },
                    Command::OpenComments { channel, post } => {
                        match sync.discussion(channel, post).await {
                            Ok(Some((group, roots))) => {
                                let root = roots.last().map_or(0, |m| m.id);
                                if let Some(previous) = open {
                                    back.push((previous, std::mem::replace(&mut shown, Shown::Latest(HISTORY))));
                                }
                                open = Some(group);
                                if let Some(item) = chat_info(sync.store(), group) {
                                    let _ = tx.send(Update::ChatInfo(Box::new(item)));
                                }
                                let (rows, count, done) = match sync.replies_page(group, root, 0, 0, WINDOW_PAGE).await {
                                    Ok((rows, count)) => {
                                        let done = (rows.len() as i32) < WINDOW_PAGE;
                                        (rows, count, done)
                                    }
                                    Err(e) => {
                                        error!("comments: {e}");
                                        (Vec::new(), 0, true)
                                    }
                                };
                                let _ = tx.send(Update::ThreadCount { peer: group, root, count });
                                shown = Shown::Thread {
                                    root,
                                    saved: None,
                                    rows,
                                    older_done: done,
                                    newer_done: true,
                                    roots,
                                };
                                send_history(sync.store(), group, &shown, None, &tx)?;
                            }
                            Ok(None) => {
                                let _ = tx.send(Update::CommentsFailed { channel });
                            }
                            Err(e) => {
                                error!("discussion: {e}");
                                if crate::profile::thread_log() {
                                    let cached = sync.store().message(channel, post).ok().flatten();
                                    eprintln!(
                                        "[thread] discussion failed: channel={channel:?} post={post} cached={} open={:?}",
                                        cached.is_some(),
                                        open
                                    );
                                }
                                // `showRepliesForMessage`'s fail: a toast for the
                                // known errors only (a post whose discussion copy is
                                // gone answers MSG_ID_INVALID in tdesktop too).
                                let error = e.to_string();
                                let toast = if error.contains("CHANNEL_PRIVATE")
                                    || error.contains("USER_BANNED_IN_CHANNEL")
                                {
                                    Some("Sorry, this group is not accessible.")
                                } else if error.contains("MSG_ID_INVALID") {
                                    Some("Message doesn't exist.")
                                } else {
                                    None
                                };
                                if let Some(text) = toast {
                                    let _ = tx.send(Update::Toast(text.into()));
                                }
                                let _ = tx.send(Update::CommentsFailed { channel });
                            }
                        }
                    }
                    Command::OpenThread { peer, root, msg_id } => {
                        // The thread open already, at another message: a post's
                        // comments keep their way back and the post over them.
                        let mut roots_were = Vec::new();
                        let same = open == Some(peer)
                            && match &mut shown {
                                Shown::Thread { root: r, roots, .. } if *r == root => {
                                    roots_were = std::mem::take(roots);
                                    true
                                }
                                _ => false,
                            };
                        // From the topics list, like a chat from the chat list: no
                        // way back to the chat open before.
                        if !same && let Some(previous) = open.take() {
                            remembered.insert(
                                previous,
                                keep_shown(std::mem::replace(&mut shown, Shown::Latest(HISTORY))),
                            );
                        }
                        if !same {
                            back.clear();
                        }
                        open = Some(peer);
                        if let Some(item) = chat_info(sync.store(), peer) {
                            let _ = tx.send(Update::ChatInfo(Box::new(item)));
                        }
                        // Around the asked message, or from the newest ones.
                        let page = match msg_id {
                            Some(id) => {
                                sync.replies_page(peer, root, id, -WINDOW_PAGE, WINDOW_PAGE * 2).await
                            }
                            None => sync.replies_page(peer, root, 0, 0, WINDOW_PAGE).await,
                        };
                        let (rows, count, done) = match page {
                            Ok((rows, count)) => {
                                let done = msg_id.is_none() && (rows.len() as i32) < WINDOW_PAGE;
                                (rows, count, done)
                            }
                            Err(e) => {
                                error!("topic: {e}");
                                (Vec::new(), 0, true)
                            }
                        };
                        let _ = tx.send(Update::ThreadCount { peer, root, count });
                        shown = Shown::Thread {
                            root,
                            saved: None,
                            newer_done: msg_id.is_none() || rows.is_empty(),
                            rows,
                            older_done: done,
                            roots: roots_were,
                        };
                        send_history(sync.store(), peer, &shown, msg_id, &tx)?;
                    }
                    Command::OpenSaved { from } => {
                        let me = PeerKey::user(sync.store().meta_i64("self_id").ok().flatten().unwrap_or(0));
                        if let Some(previous) = open {
                            back.push((previous, std::mem::replace(&mut shown, Shown::Latest(HISTORY))));
                        }
                        open = Some(me);
                        if let Some(item) = chat_info(sync.store(), me) {
                            let _ = tx.send(Update::ChatInfo(Box::new(item)));
                        }
                        let root = saved_root(from);
                        let (rows, count, failed) = match thread_page(&mut sync, me, (root, Some(from)), 0, 0).await {
                            Ok((rows, count)) => (rows, count, false),
                            Err(e) => {
                                error!("saved: {e}");
                                (Vec::new(), 0, true)
                            }
                        };
                        let _ = tx.send(Update::ThreadCount { peer: me, root, count });
                        shown = Shown::Thread {
                            root,
                            saved: Some(from),
                            older_done: failed || rows.len() as i32 >= count,
                            rows,
                            newer_done: true,
                            roots: Vec::new(),
                        };
                        send_history(sync.store(), me, &shown, None, &tx)?;
                    }
                    Command::OpenForum(peer) => match sync.forum_topics(peer, TOPICS_PAGE).await {
                        Ok(topics) => {
                            remember_forum(sync.store(), peer, Some(&topics));
                            // Its header's members (`_subsectionTopBar`).
                            load_full(&mut sync, peer, shown_dialogs, &mut folders, &tx).await?;
                            let ctx = Context::load(sync.store());
                            let topics = topic_items(sync.store(), peer, &topics, &ctx);
                            let _ = tx.send(Update::Topics { peer, topics });
                        }
                        Err(e) => error!("topics: {e}"),
                    },
                    Command::Join(peer) => {
                        match sync.join(peer).await {
                            Ok(Ok(applied)) => send_draft_changes(&applied, &tx),
                            Ok(Err(kind)) => {
                                let channel = sync
                                    .store()
                                    .peer(peer)
                                    .ok()
                                    .flatten()
                                    .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Channel);
                                if let Some(text) = join_error_text(&kind, channel) {
                                    let _ = tx.send(Update::Toast(text.into()));
                                }
                            }
                            Err(e) => error!("join: {e}"),
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        if let Some(item) = chat_info(sync.store(), peer) {
                            let _ = tx.send(Update::ChatInfo(Box::new(item)));
                        }
                        if open == Some(peer) {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::WindowActive(active) => {
                        online.window_active = active;
                        online.update(&mut sync, false).await;
                    }
                    // Asked for in a task: a slow answer (the server's -500s took
                    // ten seconds) held every command after it, scrolled-to
                    // history included.
                    Command::ViewMessages { peer, ids } => {
                        if let Some(input) = sync.input_peer(peer) {
                            let (client, back) = (client.clone(), self_tx.clone());
                            tokio::spawn(async move {
                                match tdr_data::fetch_message_views(&client, input, ids.clone()).await {
                                    Ok(answer) => {
                                        let _ = back.send(Command::ViewsLoaded {
                                            peer,
                                            ids,
                                            answer: Box::new(answer),
                                        });
                                    }
                                    Err(e) => error!("views: {e}"),
                                }
                            });
                        }
                    }
                    Command::ViewsLoaded { peer, ids, answer } => {
                        match sync.apply_message_views(peer, &ids, *answer) {
                            Ok(applied) => {
                                if applied.edited > 0 && open == Some(peer) {
                                    send_history(sync.store(), peer, &shown, None, &tx)?;
                                }
                            }
                            Err(e) => error!("views: {e}"),
                        }
                    }
                    Command::ReadThread { peer, root, max_id } => {
                        if let Err(e) = sync.read_discussion(peer, root, max_id).await {
                            error!("read thread: {e}");
                        }
                        // A forum's topics and the chat's own counter.
                        let forum = sync
                            .store()
                            .peer(peer)
                            .ok()
                            .flatten()
                            .is_some_and(|p| describe::peer_info(&p).forum);
                        if forum {
                            if let Err(e) = sync.request_dialog_entry(peer).await {
                                error!("dialog: {e}");
                            }
                            match sync.forum_topics(peer, TOPICS_PAGE).await {
                                Ok(topics) => {
                                    remember_forum(sync.store(), peer, Some(&topics));
                                    let ctx = Context::load(sync.store());
                                    let topics = topic_items(sync.store(), peer, &topics, &ctx);
                                    let _ = tx.send(Update::Topics { peer, topics });
                                }
                                Err(e) => error!("topics: {e}"),
                            }
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        }
                    }
                    Command::BotCallback { peer, msg_id, data } => {
                        match sync.bot_callback(peer, msg_id, data).await {
                            Ok((message, _alert, url)) => {
                                if let Some(text) = message.filter(|t| !t.is_empty()) {
                                    let _ = tx.send(Update::Toast(text));
                                }
                                if let Some(url) = url {
                                    let _ = tx.send(Update::OpenUrl(url));
                                }
                            }
                            Err(e) => error!("bot callback: {e}"),
                        }
                        let _ = tx.send(Update::BotAnswered { peer, msg_id });
                    }
                    Command::Pin {
                        peer,
                        id,
                        unpin,
                        silent,
                        one_side,
                    } => {
                        match sync.update_pinned(peer, id, unpin, silent, one_side).await {
                            Ok(applied) => send_draft_changes(&applied, &tx),
                            Err(e) => {
                                error!("pin: {e}");
                                let _ = tx.send(Update::Toast(format!("Couldn't pin: {e}")));
                            }
                        }
                        load_pinned(&mut sync, peer, &tx).await;
                        if open == Some(peer) {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::Delete { peer, ids, revoke } => {
                        let gone: Vec<_> = ids.iter().map(|&id| (peer, id)).collect();
                        forget_in_thread(&mut shown, &gone);
                        let at_once = |sync: &Sync, _: &Applied| {
                            if open == Some(peer) {
                                let _ = tx.send(Update::Deleted {
                                    peer,
                                    ids: ids.clone(),
                                });
                                let _ = send_history(sync.store(), peer, &shown, None, &tx);
                            }
                        };
                        match sync.delete_messages(peer, &ids, revoke, at_once).await {
                            Ok(applied) => {
                                after_applied(
                                    &mut sync,
                                    &applied,
                                    open,
                                    &mut shown,
                                    shown_dialogs,
                                    &mut folders,
                                    &tx,
                                )
                                .await?;
                            }
                            Err(e) => {
                                error!("delete: {e}");
                                let _ = tx.send(Update::Toast(format!("Couldn't delete: {e}")));
                                // They are still on the server: back again.
                                if let Err(e) = sync.fetch_messages(peer, &ids).await {
                                    error!("messages not deleted: {e}");
                                }
                                if let Err(e) = sync.load_dialog_entry(peer).await {
                                    error!("chat of messages not deleted: {e}");
                                }
                                send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                if open == Some(peer) {
                                    send_history(sync.store(), peer, &shown, None, &tx)?;
                                }
                            }
                        }
                    }
                    Command::DeleteDays {
                        peer,
                        from,
                        till,
                        revoke,
                    } => match sync.delete_days(peer, (from, till), revoke).await {
                        Ok(applied) => {
                            after_applied(
                                &mut sync,
                                &applied,
                                open,
                                &mut shown,
                                shown_dialogs,
                                &mut folders,
                                &tx,
                            )
                            .await?;
                        }
                        Err(e) => {
                            error!("delete days: {e}");
                            let _ = tx.send(Update::Toast(format!("Couldn't delete: {e}")));
                        }
                    },
                    Command::Edit {
                        peer,
                        id,
                        text,
                        entities,
                        change,
                    } => {
                        let edited = sync.edit_message(peer, id, &text, &entities, change).await;
                        let error = match edited {
                            Ok(applied) => {
                                after_applied(
                                    &mut sync,
                                    &applied,
                                    open,
                                    &mut shown,
                                    shown_dialogs,
                                    &mut folders,
                                    &tx,
                                )
                                .await?;
                                None
                            }
                            Err(e) => {
                                error!("edit: {e}");
                                Some(e.to_string())
                            }
                        };
                        let _ = tx.send(Update::Edited { peer, id, error });
                    }
                    Command::Forward {
                        to,
                        forward,
                        top_id,
                        toast,
                    } => match sync.forward_messages(to, &forward, top_id).await {
                        Ok(applied) => {
                            after_applied(
                                &mut sync,
                                &applied,
                                open,
                                &mut shown,
                                shown_dialogs,
                                &mut folders,
                                &tx,
                            )
                            .await?;
                            if let Some(text) = toast {
                                let _ = tx.send(Update::Toast(text));
                            }
                        }
                        Err(e) => {
                            error!("forward: {e}");
                            let _ = tx.send(Update::Toast(format!("Couldn't forward: {e}")));
                        }
                    },
                    Command::ForwardTargets => {
                        let (list, in_folders) = forward_targets(sync.store(), &folders)?;
                        let _ = tx.send(Update::ForwardTargets {
                            list,
                            folders: in_folders,
                        });
                    }
                    Command::Share {
                        to,
                        what,
                        comment,
                        toast,
                    } => {
                        let mut failed = None;
                        for (peer, topic) in to {
                            // In a topic a message replies to its root.
                            let reply = topic.filter(|t| *t != 1).map(|t| tdr_data::OutReply {
                                msg_id: t,
                                top_id: Some(t),
                                quote: None,
                            });
                            let mut all = Vec::new();
                            if let Shared::Link(link) = &what {
                                let (text, entities) = under_link(link, comment.as_ref());
                                let reply = reply.clone();
                                all.push(sync.share_text(peer, &text, &entities, reply).await);
                            } else if let Some((text, entities)) = &comment {
                                let reply = reply.clone();
                                all.push(sync.share_text(peer, text, entities, reply).await);
                            }
                            let topic = topic.filter(|t| *t != 1);
                            match &what {
                                Shared::Messages(forward) => {
                                    all.push(sync.forward_messages(peer, forward, topic).await);
                                }
                                Shared::Link(_) => {}
                                Shared::Picture { png, caption } => {
                                    let name = "image.png";
                                    let file =
                                        tdr_data::upload_file(&client, png, name, &|_| {}).await;
                                    all.push(match file {
                                        Ok(file) => {
                                            sync.send_photo(peer, file, caption, reply).await
                                        }
                                        Err(e) => Err(e),
                                    });
                                }
                            }
                            for result in all {
                                match result {
                                    Ok(applied) => {
                                        after_applied(
                                            &mut sync,
                                            &applied,
                                            open,
                                            &mut shown,
                                            shown_dialogs,
                                            &mut folders,
                                            &tx,
                                        )
                                        .await?;
                                    }
                                    Err(e) => {
                                        error!("share: {e}");
                                        failed = Some(format!("Couldn't send: {e}"));
                                    }
                                }
                            }
                        }
                        let _ = tx.send(Update::Toast(failed.unwrap_or(toast)));
                    }
                    Command::ShareTopics(peer) => {
                        let topics = match sync.forum_topics(peer, TOPICS_PAGE).await {
                            Ok(topics) => {
                                let ctx = Context::load(sync.store());
                                topic_items(sync.store(), peer, &topics, &ctx)
                            }
                            Err(e) => {
                                error!("topics: {e}");
                                Vec::new()
                            }
                        };
                        let _ = tx.send(Update::ShareTopics { peer, topics });
                    }
                    Command::PostLink { peer, id } => {
                        let row = sync.store().peer(peer)?;
                        let name = row.as_ref().and_then(describe::username);
                        let _ = tx.send(Update::PostLink(post_link(peer, id, name)));
                    }
                    Command::SaveSendAs { peer, chosen } => {
                        if let Err(e) = sync.save_send_as(peer, chosen).await {
                            error!("send as: {e}");
                        }
                    }
                    Command::Leave(peer) => {
                        match sync.leave(peer).await {
                            Ok(applied) => send_draft_changes(&applied, &tx),
                            Err(e) => {
                                error!("leave: {e}");
                                let _ = tx.send(Update::Toast(format!("Couldn't leave: {e}")));
                            }
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                    }
                    Command::SetPhoneHidden(hidden) => {
                        if let Err(e) = sync.set_phone_hidden(hidden) {
                            error!("phone setting: {e}");
                        }
                        send_me(sync.store(), &tx);
                    }
                    Command::ArchiveInMenu(in_menu) => {
                        if let Err(e) = sync.set_archive_in_menu(in_menu) {
                            error!("archive setting: {e}");
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                    }
                    Command::LoadMoreDialogs if folders.archive_open => {
                        folders.archive_shown += DIALOGS_STEP;
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        if !sync.archive_complete() {
                            match sync.load_more_archive().await {
                                Ok(_) => send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?,
                                Err(e) => error!("archive: {e}"),
                            }
                        }
                    }
                    Command::LoadMoreDialogs => {
                        shown_dialogs += DIALOGS_STEP;
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        if confirm_dialogs(&mut sync, shown_dialogs).await {
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        }
                    }
                    Command::ReorderPinned(order) => {
                        if let Err(e) = sync.reorder_pinned(order).await {
                            error!("pinned order: {e}");
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                    }
                    Command::OpenChat(peer) => {
                        back.clear();
                        if let Some(previous) = open.filter(|p| *p != peer) {
                            remembered.insert(
                                previous,
                                keep_shown(std::mem::replace(&mut shown, Shown::Latest(HISTORY))),
                            );
                        }
                        open = Some(peer);
                        // Where it was left: the same messages (a page more, so new
                        // ones at the bottom never push the shown ones out).
                        shown = match (restore, remembered.remove(&peer)) {
                            (true, Some(Shown::Latest(count))) => Shown::Latest(count + HISTORY),
                            (true, Some(window)) => window,
                            _ => Shown::Latest(open_count(sync.store(), peer)),
                        };
                        send_history(sync.store(), peer, &shown, None, &tx)?;
                        load_unread_reactions(&mut sync, peer, &tx).await;
                        if let Shown::Latest(count) = shown {
                            match sync.history(peer, count).await {
                                Ok(_) => send_history(sync.store(), peer, &shown, None, &tx)?,
                                Err(e) => error!("history: {e}"),
                            }
                        }
                        match sync.finish_previews(peer, HISTORY).await {
                            Ok(true) => send_history(sync.store(), peer, &shown, None, &tx)?,
                            Ok(false) => {}
                            Err(e) => error!("previews: {e}"),
                        }
                        // A private chat's status, fresh from the server.
                        if let Err(e) = sync.refresh_user(peer).await {
                            error!("user: {e}");
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        // Supergroups and channels: the full info (members, gifts).
                        load_full(&mut sync, peer, shown_dialogs, &mut folders, &tx).await?;
                        // A person's: what stands over the messages, whether they are blocked.
                        if peer.kind == PeerKind::User {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                            if let Some(item) = chat_info(sync.store(), peer) {
                                let _ = tx.send(Update::ChatInfo(Box::new(item)));
                            }
                        }
                        // A supergroup's admins for the badges by the names.
                        if load_admins(&mut sync, peer).await {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::Transcribe {
                        peer,
                        msg_id,
                        local,
                        refreshed,
                    } => {
                        let send = |state| {
                            let _ = tx.send(Update::Transcript {
                                peer,
                                msg_id,
                                state,
                            });
                        };
                        if let Some(text) = tdr_data::cached_transcript(
                            sync.store(),
                            peer,
                            msg_id,
                            &transcript_variant(local),
                        ) {
                            send(TranscriptState::Done(text));
                            continue;
                        }
                        if refreshed && let Err(e) = sync.fetch_messages(peer, &[msg_id]).await {
                            error!("transcription: {e}");
                        }
                        if local {
                            let Some(loc) = voice_file(sync.store(), peer, msg_id) else {
                                send(TranscriptState::Failed("No voice message here.".into()));
                                continue;
                            };
                            let (client, tx, back) = (client.clone(), tx.clone(), self_tx.clone());
                            tokio::spawn(async move {
                                let bytes = match tdr_data::media::download(&client, &loc).await {
                                    Ok(bytes) => bytes,
                                    Err(e) if !refreshed && tdr_data::media::is_file_reference_error(&e) => {
                                        let _ = back.send(Command::Transcribe {
                                            peer,
                                            msg_id,
                                            local,
                                            refreshed: true,
                                        });
                                        return;
                                    }
                                    Err(e) => {
                                        let _ = tx.send(Update::Transcript {
                                            peer,
                                            msg_id,
                                            state: TranscriptState::Failed(format!("Couldn't download it: {e}")),
                                        });
                                        return;
                                    }
                                };
                                crate::transcribe::start((peer, msg_id), bytes, move |event| {
                                    use crate::transcribe::Event as E;
                                    let send = |state| {
                                        let _ = tx.send(Update::Transcript { peer, msg_id, state });
                                    };
                                    match event {
                                        E::Partial(text) => {
                                            let _ = tx.send(Update::Transcript {
                                                peer,
                                                msg_id,
                                                state: TranscriptState::Partial(text),
                                            });
                                        }
                                        E::Done(text) => {
                                            let _ = back.send(Command::TranscriptDone { peer, msg_id, text });
                                        }
                                        E::Failed(e) => {
                                            tracing::warn!("local transcription: {e}");
                                            send(TranscriptState::Failed(format!("Couldn't transcribe: {e}")));
                                        }
                                        E::TooLong => send(TranscriptState::Failed(
                                            "This voice message is too long.".into(),
                                        )),
                                        E::Stopped => send(TranscriptState::Stopped),
                                        E::Unavailable => send(TranscriptState::Unavailable),
                                    }
                                });
                            });
                        } else {
                            match sync.transcribe_audio(peer, msg_id).await {
                                Ok(t) => {
                                    // `ShowTrialTranscribesToast`; none left: locked
                                    // until the week's refresh.
                                    if let Some((left, until)) = t.trial {
                                        let over = if left <= 0 { i64::from(until) } else { 0 };
                                        let _ = sync.set_trials_over(over);
                                        let _ = tx.send(Update::TranscribeTrials {
                                            left: Some(left),
                                            until: i64::from(until),
                                        });
                                    }
                                    if t.pending {
                                        SERVER_TRANSCRIPTS.lock().unwrap().insert(t.id, (peer, msg_id));
                                        send(TranscriptState::Partial(t.text));
                                    } else {
                                        let _ = sync.save_transcript(peer, msg_id, "server", &t.text);
                                        send(TranscriptState::Done(t.text));
                                    }
                                }
                                // Without Premium, `FLOOD_WAIT_X` is the week's free
                                // transcriptions used up: X seconds to their refresh.
                                Err(e) if flood_seconds(&e).is_some() && !self_premium(sync.store()) => {
                                    let until = chrono::Utc::now().timestamp()
                                        + flood_seconds(&e).unwrap_or(0);
                                    let _ = sync.set_trials_over(until);
                                    let _ = tx.send(Update::TranscribeTrials {
                                        left: Some(0),
                                        until,
                                    });
                                    send(TranscriptState::Failed("Failed".into()));
                                }
                                Err(e) if !refreshed && tdr_data::media::is_file_reference_error(&e) => {
                                    let _ = self_tx.send(Command::Transcribe {
                                        peer,
                                        msg_id,
                                        local,
                                        refreshed: true,
                                    });
                                }
                                Err(e) => send(TranscriptState::Failed(transcribe_error(&e))),
                            }
                        }
                    }
                    Command::TranscriptDone { peer, msg_id, text } => {
                        if let Err(e) = sync.save_transcript(peer, msg_id, &transcript_variant(true), &text) {
                            error!("transcription: {e}");
                        }
                        let heard = !text.trim().is_empty();
                        let _ = tx.send(Update::Transcript {
                            peer,
                            msg_id,
                            state: TranscriptState::Done(text),
                        });
                        // Listened only once there is text: an incoming voice
                        // message not played yet (`markContentsRead`).
                        let unread = sync.store().message(peer, msg_id).ok().flatten().is_some_and(|m| {
                            !m.out && describe::message_info(&m).media_unread
                        });
                        if heard && unread {
                            match sync.read_message_contents(peer, &[msg_id]).await {
                                Ok(_) => {
                                    send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                    if open == Some(peer) {
                                        send_history(sync.store(), peer, &shown, None, &tx)?;
                                    }
                                }
                                Err(e) => error!("read contents: {e}"),
                            }
                        }
                    }
                    Command::ReadContents { peer, ids } => {
                        match sync.read_message_contents(peer, &ids).await {
                            Ok(_) => {
                                send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                if open == Some(peer) {
                                    send_history(sync.store(), peer, &shown, None, &tx)?;
                                }
                            }
                            Err(e) => error!("read contents: {e}"),
                        }
                        load_unread_reactions(&mut sync, peer, &tx).await;
                    }
                    Command::Read { peer, max_id } => match sync.read_history(peer, max_id).await {
                        Ok(_) => send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?,
                        Err(e) => error!("read: {e}"),
                    },
                    Command::LoadCustomEmoji(_) => {}
                    Command::LoadMedia(..)
                    | Command::MediaView(_)
                    | Command::Download { .. }
                    | Command::CancelDownload(_)
                    | Command::LoadDownloads
                    | Command::DeleteDownloads(_)
                    | Command::LoadDocument { .. }
                    | Command::StreamVideo { .. } => {}
                    Command::LoadReactions => {
                        let client = client.clone();
                        let tx = tx.clone();
                        let known = known_docs;
                        tokio::spawn(async move {
                            match tdr_data::reactions::available(&client).await {
                                Ok((list, raw)) => {
                                    *REACTION_ORDER.lock().unwrap() =
                                        list.iter().map(|r| r.emoticon.clone()).collect();
                                    {
                                        let mut known = known.lock().unwrap();
                                        for doc in raw {
                                            if let tdr_data::tdr_tl::enums::Document::Document(d) = &doc {
                                                known.insert(d.id, doc);
                                            }
                                        }
                                    }
                                    let top = tdr_data::reactions::top(&client)
                                        .await
                                        .map_err(|e| tracing::debug!("top reactions: {e}"))
                                        .unwrap_or_default();
                                    let recent = tdr_data::reactions::recent(&client)
                                        .await
                                        .map_err(|e| tracing::debug!("recent reactions: {e}"))
                                        .unwrap_or_default();
                                    let tags = tdr_data::reactions::default_tags(&client)
                                        .await
                                        .map_err(|e| tracing::debug!("default tags: {e}"))
                                        .unwrap_or_default();
                                    let my_tags = tdr_data::reactions::saved_tags(&client)
                                        .await
                                        .map_err(|e| tracing::debug!("saved tags: {e}"))
                                        .unwrap_or_default();
                                    let _ = tx.send(Update::AvailableReactions {
                                        list,
                                        top,
                                        recent,
                                        tags,
                                        my_tags,
                                    });
                                }
                                Err(e) => tracing::debug!("available reactions: {e}"),
                            }
                        });
                    }
                    Command::LoadEmojiGroups => stickers_state.emoji_groups(&client, &tx),
                    Command::RefreshEmojiKeywords { languages, versions } => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            let remote = match tdr_data::emoji_keywords::languages(&client, languages).await {
                                Ok(remote) => remote,
                                Err(e) => {
                                    tracing::debug!("emoji keywords languages: {e}");
                                    return;
                                }
                            };
                            for lang in &remote {
                                let version = versions
                                    .iter()
                                    .find(|(l, _)| l == lang)
                                    .map_or(0, |(_, v)| *v);
                                match tdr_data::emoji_keywords::difference(&client, lang, version).await {
                                    Ok(d) if d.lang_code == *lang => {
                                        let _ = tx.send(Update::EmojiKeywords {
                                            remote: remote.clone(),
                                            lang: lang.clone(),
                                            version: d.version,
                                            changes: d.changes,
                                        });
                                    }
                                    Ok(_) => {}
                                    Err(e) => tracing::debug!("emoji keywords: {e}"),
                                }
                            }
                        });
                    }
                    Command::LoadEmojiSets => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            match load_emoji_sets(&client).await {
                                Ok((installed, featured)) => {
                                    let _ = tx.send(Update::EmojiSets { installed, featured });
                                }
                                Err(e) => tracing::debug!("emoji sets: {e}"),
                            }
                        });
                    }
                    Command::LoadEmojiSet(set) => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            let found = tdr_data::emoji_sets::sticker_set(&client, &set)
                                .await
                                .ok()
                                .and_then(|r| tdr_data::emoji_sets::full_set(&r))
                                .inspect(|f| f.documents.iter().for_each(know_document))
                                .map(|f| emoji_set_of(&f));
                            let _ = tx.send(Update::EmojiSetLoaded { set, found });
                        });
                    }
                    Command::ToggleEmojiSet { set, install } => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            let done = if install {
                                tdr_data::emoji_sets::install_set(&client, &set).await
                            } else {
                                tdr_data::emoji_sets::uninstall_set(&client, &set).await
                            };
                            if let Err(e) = done {
                                tracing::debug!("emoji set: {e}");
                            }
                            if let Ok((installed, featured)) = load_emoji_sets(&client).await {
                                let _ = tx.send(Update::EmojiSets { installed, featured });
                            }
                        });
                    }
                    // Not in the file cache (the file thread looked): fetch the
                    // documents (`getCustomEmojiDocuments`) and download the files.
                    Command::FetchCustomEmoji(ids) => {
                        let ids: Vec<i64> = ids.into_iter().filter(|id| loading.insert(*id)).collect();
                        let (known, ids) = {
                            let map = known_docs.lock().unwrap();
                            let known: Vec<tdr_data::tdr_tl::enums::Document> =
                                ids.iter().filter_map(|id| map.get(id).cloned()).collect();
                            let rest: Vec<i64> =
                                ids.into_iter().filter(|id| !map.contains_key(id)).collect();
                            (known, rest)
                        };
                        if !ids.is_empty() || !known.is_empty() {
                            let client = client.clone();
                            let done = pics.clone();
                            let downloads = emoji_downloads.clone();
                            let tx = tx.clone();
                            let refresh = self_tx.clone();
                            tokio::spawn(async move {
                                let mut docs = known;
                                if !ids.is_empty() {
                                    match tdr_data::emoji_sets::custom_emoji_documents(&client, &ids).await {
                                        Ok(more) => docs.extend(more),
                                        Err(e) => {
                                            tracing::debug!("custom emoji documents: {e}");
                                            for id in ids {
                                                let _ = tx.send(Update::CustomEmojiFailed(id));
                                            }
                                        }
                                    }
                                }
                                let mut tasks = Vec::new();
                                for raw in docs {
                                    let Some(doc) = tdr_data::emoji_sets::emoji_document(&raw) else {
                                        continue;
                                    };
                                    let blob = tdr_data::emoji_sets::encode(&raw);
                                    let client = client.clone();
                                    let done = done.clone();
                                    let downloads = downloads.clone();
                                    let tx = tx.clone();
                                    let refresh = refresh.clone();
                                    tasks.push(tokio::spawn(async move {
                                        let _permit = downloads.acquire().await;
                                        let known = KNOWN_ORIGINS.lock().unwrap().contains_key(&doc.id);
                                        let mut blob = blob;
                                        let mut loaded = tdr_data::emoji_sets::download_document(&client, &doc).await;
                                        // A sticker of a kept set: a new reference comes
                                        // from the set.
                                        if let Err(e) = &loaded
                                            && !known
                                            && doc.set.is_some()
                                            && tdr_data::media::is_file_reference_error(e)
                                        {
                                            let sticker = tdr_data::stickers::Known::sticker(&doc);
                                            if let Ok(Some(raw)) =
                                                tdr_data::stickers::refreshed(&client, &sticker).await
                                                && let Some(doc) = tdr_data::emoji_sets::emoji_document(&raw)
                                            {
                                                know_document(&raw);
                                                blob = tdr_data::emoji_sets::encode(&raw);
                                                loaded = tdr_data::emoji_sets::download_document(&client, &doc).await;
                                            }
                                        }
                                        match loaded {
                                            Ok(bytes) => {
                                                let _ = done.send(PicJob::EmojiDownloaded { doc_blob: blob, bytes });
                                            }
                                            Err(e) => {
                                                tracing::debug!("custom emoji file: {e}");
                                                // A sticker of a message: its reference
                                                // is refreshed once.
                                                let origin = tdr_data::media::is_file_reference_error(&e)
                                                    .then(|| KNOWN_ORIGINS.lock().unwrap().get(&doc.id).copied())
                                                    .flatten();
                                                match origin {
                                                    Some(origin) => {
                                                        let _ = refresh.send(Command::RefreshFileReference {
                                                            loc: None,
                                                            doc: Some(doc.id),
                                                            download: None,
                                                            origin,
                                                        });
                                                    }
                                                    None => {
                                                        let _ = tx.send(Update::CustomEmojiFailed(doc.id));
                                                    }
                                                }
                                            }
                                        }
                                    }));
                                }
                                for t in tasks {
                                    let _ = t.await;
                                }
                            });
                        }
                    }
                    Command::LoadVideoUserpic => match sync.self_video_userpic().await {
                        Ok(found) => {
                            let _ = tx.send(Update::VideoUserpic(found));
                        }
                        Err(e) => error!("video userpic: {e}"),
                    },
                    Command::FetchStream {
                        loc,
                        origin,
                        size,
                        parts,
                    } => {
                        let key = loc.key();
                        streams.retain(|_, file| {
                            file.upgrade().is_some_and(|f| !f.stopped())
                        });
                        let file = match streams.get(&key).and_then(|f| f.upgrade()) {
                            Some(file) => file,
                            None => {
                                let file = crate::stream::StreamFile::new(size);
                                for (part, bytes) in &parts {
                                    file.put(*part, bytes);
                                }
                                streams.insert(key.clone(), Arc::downgrade(&file));
                                spawn_stream_download(
                                    &client,
                                    loc,
                                    origin,
                                    file.clone(),
                                    (&pics, &tx, &self_tx),
                                );
                                file
                            }
                        };
                        let _ = tx.send(Update::VideoStream { key, file });
                    }
                    Command::FetchMedia(loc, origin) => {
                        let key = loc.key();
                        if media_loading.insert(key.clone()) {
                            spawn_media_download(
                                &client,
                                loc,
                                origin,
                                (&pics, &tx, &self_tx),
                                media_downloads.clone(),
                            );
                        }
                    }
                    Command::FetchDownload(job) => {
                        // Cancelled before it started: only one that nobody
                        // asked for has no entry yet.
                        spawn_download(
                            &client,
                            *job,
                            disk.clone(),
                            &tx,
                            &self_tx,
                            disk_downloads.clone(),
                        );
                    }
                    Command::RefreshFileReference {
                        loc,
                        doc,
                        download,
                        origin,
                    } => {
                        let (peer, msg_id) = origin;
                        if let Some(loc) = &loc {
                            media_loading.remove(&loc.key());
                        }
                        if let Some(id) = doc {
                            loading.remove(&id);
                        }
                        let about = about::is_about(msg_id);
                        let found = if about {
                            sync.load_full(peer).await.map(|_| ())
                        } else if msg_id > 0 {
                            sync.fetch_messages(peer, &[msg_id]).await.map(|_| ())
                        } else {
                            // A song of a profile: in no message.
                            Err(tdr_data::Error::Unsupported("no message"))
                        };
                        let row = match found {
                            Ok(()) if about => None,
                            Ok(()) => sync.store().message(peer, msg_id).ok().flatten(),
                            Err(e) => {
                                tracing::debug!("refresh file reference: {e}");
                                None
                            }
                        };
                        let fresh = (row.as_ref())
                            .and_then(|row| tdr_data::media::of_message(&row.raw));
                        let locations = if about {
                            let full = sync.store().peer_full(peer).ok().flatten();
                            (tdr_data::about::of_full(&full).and_then(|a| a.media))
                                .map(|media| tdr_data::media::locations(&media))
                        } else {
                            (row.as_ref())
                                .map(|row| tdr_data::media::message_locations(&row.raw))
                        }
                        .unwrap_or_default();
                        if let Some(loc) = loc {
                            let key = loc.key();
                            let again = locations.iter().find(|l| l.key() == key).cloned();
                            match again {
                                Some(again) if media_loading.insert(key.clone()) => {
                                    // Once: no origin, so no second refresh.
                                    spawn_media_download(
                                        &client,
                                        again,
                                        None,
                                        (&pics, &tx, &self_tx),
                                        media_downloads.clone(),
                                    );
                                }
                                _ => {
                                    let _ = tx.send(Update::MediaFailed(key));
                                }
                            }
                        }
                        if let Some(mut job) = download {
                            let key = job.loc.key();
                            let again = locations.iter().find(|l| l.key() == key).cloned();
                            let wanted = disk.lock().unwrap().running.contains_key(&key);
                            match again {
                                Some(again) if wanted => {
                                    job.loc = again;
                                    spawn_download(
                                        &client,
                                        *job,
                                        disk.clone(),
                                        &tx,
                                        &self_tx,
                                        disk_downloads.clone(),
                                    );
                                }
                                Some(_) => {}
                                None => {
                                    disk.lock().unwrap().running.remove(&key);
                                    let _ = tx.send(Update::DocumentState {
                                        key: key.clone(),
                                        loaded: false,
                                        path: None,
                                    });
                                    let _ = tx.send(Update::DownloadGone { key, failed: true });
                                }
                            }
                        }
                        if let Some(id) = doc {
                            if let Some(tdr_data::media::MediaView::Document { doc: d, .. }) = &fresh
                                && let Some(raw) = &d.raw
                            {
                                know_document(raw);
                                KNOWN_ORIGINS.lock().unwrap().remove(&id);
                                let _ = self_tx.send(Command::FetchCustomEmoji(vec![id]));
                            } else {
                                let _ = tx.send(Update::CustomEmojiFailed(id));
                            }
                        }
                        if open == Some(peer) {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::LoadStatuses => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            match tdr_data::emoji_sets::status_lists(&client).await {
                                Ok(lists) => drop(tx.send(Update::Statuses(lists))),
                                Err(e) => tracing::debug!("statuses: {e}"),
                            }
                        });
                    }
                    Command::SetEmojiStatus { choice, seconds } => {
                        let now = chrono::Utc::now().timestamp() as i32;
                        let until = seconds.map(|s| now + s);
                        match sync.set_emoji_status(choice.as_ref(), until).await {
                            Ok(()) => send_me(sync.store(), &tx),
                            Err(e) => {
                                error!("emoji status: {e}");
                                let _ = tx.send(Update::Toast(e.to_string()));
                            }
                        }
                    }
                    Command::LoadGiftBoxes => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            match tdr_data::gift_message::boxes(&client).await {
                                Ok((boxes, docs)) => {
                                    docs.iter().for_each(know_document);
                                    let _ = tx.send(Update::GiftBoxes(boxes));
                                }
                                Err(e) => tracing::debug!("gift boxes: {e}"),
                            }
                        });
                    }
                    Command::LoadDice(emoji) => {
                        let (client, tx) = (client.clone(), tx.clone());
                        tokio::spawn(async move {
                            match tdr_data::extras::dice(&client, &emoji).await {
                                Ok((list, docs)) => {
                                    docs.iter().for_each(know_document);
                                    let _ = tx.send(Update::Dice(emoji, list));
                                }
                                Err(e) => tracing::debug!("dice: {e}"),
                            }
                        });
                    }
                    Command::LoadGreetings => {
                        let (client, tx) = (client.clone(), tx.clone());
                        tokio::spawn(async move {
                            match tdr_data::extras::greetings(&client).await {
                                Ok(docs) => {
                                    docs.iter().for_each(know_document);
                                    let ids = docs.iter().filter_map(|d| match d {
                                        tdr_data::tdr_tl::enums::Document::Document(d) => Some(d.id),
                                        _ => None,
                                    });
                                    let _ = tx.send(Update::Greetings(ids.collect()));
                                }
                                Err(e) => tracing::debug!("greetings: {e}"),
                            }
                        });
                    }
                    Command::GiveawayInfo { peer, id } => {
                        let info = match sync.input_peer(peer) {
                            Some(input) => tdr_data::extras::giveaway_info(&client, input, id).await,
                            None => continue,
                        };
                        let info = info
                            .map_err(|e| tracing::debug!("giveaway: {e}"))
                            .ok()
                            .and_then(|info| card::giveaway_info(sync.store(), (peer, id), &info));
                        let _ = tx.send(Update::GiveawayInfo(info));
                    }
                    Command::ToggleTodo { peer, id, task, done } => {
                        if let Err(e) = sync.toggle_todo(peer, id, task, done).await {
                            error!("checklist: {e}");
                        }
                        if open == Some(peer) {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::LoadAnimatedEmoji => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            match tdr_data::emoji_sets::animated_emoji(&client).await {
                                Ok((list, raw)) => {
                                    for doc in &raw {
                                        know_document(doc);
                                    }
                                    let _ = tx.send(Update::AnimatedEmoji(list));
                                }
                                Err(e) => tracing::debug!("animated emoji: {e}"),
                            }
                        });
                    }
                    // Not in the file cache (the userpic thread looked): download.
                    Command::LoadUserpic { peer, photo_id, dc_id } => {
                        if loading.insert(photo_id)
                            && let Some(input) = sync.input_peer(peer)
                        {
                            let client = client.clone();
                            let done = pics_tx.clone();
                            let downloads = downloads.clone();
                            tokio::spawn(async move {
                                let _permit = downloads.acquire().await;
                                let bytes = tdr_data::download_userpic(&client, input, photo_id, dc_id)
                                    .await
                                    .map_err(|e| tracing::debug!("userpic: {e}"))
                                    .ok();
                                let _ = done.send((peer, photo_id, bytes));
                            });
                        }
                    }
                    Command::CloseChat => {
                        if let Some(previous) = open.take() {
                            remembered.insert(
                                previous,
                                keep_shown(std::mem::replace(&mut shown, Shown::Latest(HISTORY))),
                            );
                        }
                    }
                    // Handled before the match.
                    Command::LogOut => {}
                    Command::SaveDraft { peer, text, cloud } => {
                        if sync.set_draft(peer, &text)? {
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        }
                        if cloud && sync.has_unsaved_drafts() && cloud_save_at.is_none() {
                            cloud_save_at = Some(tokio::time::Instant::now() + SAVE_CLOUD_DRAFT_DELAY);
                        }
                    }
                    Command::LoadOlder(peer) if open == Some(peer) => match &mut shown {
                        Shown::Thread {
                            root,
                            saved,
                            rows,
                            older_done,
                            ..
                        } => {
                            if !*older_done {
                                let oldest = rows.last().map_or(0, |m| m.id);
                                match thread_page(&mut sync, peer, (*root, *saved), oldest, 0).await {
                                    Ok((page, _)) => {
                                        *older_done = page.is_empty();
                                        let before = rows.len();
                                        let got = page.len();
                                        rows.extend(page.into_iter().filter(|m| oldest == 0 || m.id < oldest));
                                        if crate::profile::thread_log() {
                                            eprintln!(
                                                "[thread] older page: oldest={oldest} got={got} added={}",
                                                rows.len() - before
                                            );
                                        }
                                    }
                                    Err(e) => error!("thread: {e}"),
                                }
                            }
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                        Shown::Latest(count) => {
                            *count += HISTORY;
                            let count = *count;
                            if let Err(e) = sync.history(peer, count).await {
                                error!("history: {e}");
                            }
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                        Shown::Window {
                            rows, older_done, ..
                        } => {
                            if let Some(oldest) = rows.last().map(|m| m.id) {
                                match sync.history_page(peer, oldest, 0, WINDOW_PAGE).await {
                                    Ok(page) => {
                                        // Only an empty page is the start.
                                        *older_done = page.is_empty();
                                        rows.extend(page.into_iter().filter(|m| m.id < oldest));
                                    }
                                    Err(e) => error!("history: {e}"),
                                }
                            }
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    },
                    Command::LoadOlder(peer) => {
                        if crate::profile::thread_log() {
                            eprintln!("[thread] load older ignored: {peer:?} open={open:?}");
                        }
                    }
                    Command::LoadNewer(peer) if open == Some(peer) => {
                        if let Shown::Thread {
                            root,
                            saved,
                            rows,
                            newer_done,
                            ..
                        } = &mut shown
                        {
                            let newest = rows.first().map_or(0, |m| m.id);
                            match thread_page(&mut sync, peer, (*root, *saved), newest, -WINDOW_PAGE)
                                .await
                            {
                                Ok((page, _)) => {
                                    let mut newer: Vec<MessageRow> =
                                        page.into_iter().filter(|m| m.id > newest).collect();
                                    *newer_done = newer.is_empty();
                                    newer.append(rows);
                                    *rows = newer;
                                }
                                Err(e) => error!("thread: {e}"),
                            }
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        } else if let Shown::Window {
                            rows, newer_done, ..
                        } = &mut shown
                            && let Some(newest) = rows.first().map(|m| m.id)
                        {
                            let mut got_newer = false;
                            match sync.history_page(peer, newest, -WINDOW_PAGE, WINDOW_PAGE).await {
                                Ok(page) => {
                                    let mut newer: Vec<MessageRow> =
                                        page.into_iter().filter(|m| m.id > newest).collect();
                                    got_newer = !newer.is_empty();
                                    newer.append(rows);
                                    *rows = newer;
                                }
                                Err(e) => error!("history: {e}"),
                            }
                            // The window met the newest message of the cached history:
                            // it joins it and the chat is shown as usual from here. A
                            // chat without a cached dialog (not in the chat list) stays
                            // a window, complete once nothing newer comes.
                            let top = sync.store().history(peer, 1)?.messages.first().map(|m| m.id);
                            let reached = top.is_some_and(|top| rows.first().is_some_and(|m| m.id >= top));
                            if top.is_none() && !got_newer {
                                *newer_done = true;
                            }
                            if reached {
                                let window = std::mem::take(rows);
                                if let Err(e) = sync.join_window(peer, &window) {
                                    error!("history: {e}");
                                }
                                shown = Shown::Latest(window.len().max(HISTORY));
                            }
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::LoadNewer(_) | Command::ReopenChat(_) => {}
                    Command::Back => {
                        if let Some((peer, was)) = back.pop() {
                            if let Some(previous) = open {
                                remembered.insert(
                                    previous,
                                    keep_shown(std::mem::replace(&mut shown, was)),
                                );
                            } else {
                                shown = was;
                            }
                            open = Some(peer);
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::OpenChatAt { peer, msg_id } => {
                        if let Some(previous) = open.filter(|p| *p != peer) {
                            back.push((previous, std::mem::replace(&mut shown, Shown::Latest(HISTORY))));
                        }
                        open = Some(peer);
                        if let Some(item) = chat_info(sync.store(), peer) {
                            let _ = tx.send(Update::ChatInfo(Box::new(item)));
                        }
                        // A chat never seen (a channel opened by its link): its row
                        // first, since its loaded history is read through it.
                        if !sync.store().has_dialog(peer)?
                            && let Err(e) = sync.request_dialog_entry(peer).await
                        {
                            error!("dialog entry: {e}");
                        }
                        // In the cached history: shown from the newest down to it.
                        let cached_from = match msg_id {
                            Some(id) => sync.store().count_from(peer, id)?,
                            None => None,
                        };
                        if let Some(n) = cached_from
                            && n > HISTORY * 2
                            && let Some(id) = msg_id
                        {
                            // Deep in the cached history: a window around it at
                            // once (`showAtPosition` loads around, not down to it).
                            let rows = sync.store().around(peer, id, WINDOW_PAGE as usize)?;
                            shown = Shown::Window {
                                rows,
                                older_done: false,
                                newer_done: false,
                            };
                        } else if let Some(n) = cached_from {
                            shown = Shown::Latest(open_count(sync.store(), peer).max(n + 30));
                        } else if msg_id.is_none() {
                            // The latest messages: the cached ones now, then fresh.
                            shown = Shown::Latest(open_count(sync.store(), peer));
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                            if let Err(e) = sync.history(peer, open_count(sync.store(), peer)).await {
                                error!("history: {e}");
                            }
                        } else {
                            let msg_id = msg_id.unwrap_or(0);
                            match sync.history_around(peer, msg_id, WINDOW_PAGE * 2).await {
                                Ok(Some(rows)) => {
                                    shown = Shown::Window {
                                        rows,
                                        older_done: false,
                                        newer_done: false,
                                    };
                                }
                                Ok(None) => {
                                    let n = sync.store().count_from(peer, msg_id)?.unwrap_or(0);
                                    shown = Shown::Latest(HISTORY.max(n + 30));
                                }
                                Err(e) => {
                                    error!("history: {e}");
                                    shown = Shown::Latest(open_count(sync.store(), peer));
                                }
                            }
                        }
                        send_history(sync.store(), peer, &shown, msg_id, &tx)?;
                        // Its peer came with the history if it was unknown.
                        if let Some(item) = chat_info(sync.store(), peer) {
                            let _ = tx.send(Update::ChatInfo(Box::new(item)));
                        }
                        // Not in the chat list: it joins it by its last message, as
                        // tdesktop lists every chat it loaded; the list shows far
                        // enough down to have it.
                        if let Err(e) = sync.request_dialog_entry(peer).await {
                            error!("dialog entry: {e}");
                        }
                        let mut all = sync.store().dialogs(0, usize::MAX >> 1)?;
                        all.retain(in_chat_list);
                        if let Some(pos) = all.iter().position(|d| d.dialog.peer == peer) {
                            shown_dialogs = shown_dialogs.max(pos + 1);
                        }
                        if let Err(e) = sync.refresh_user(peer).await {
                            error!("user: {e}");
                        }
                        send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                        // Supergroups and channels: the full info (members, gifts).
                        load_full(&mut sync, peer, shown_dialogs, &mut folders, &tx).await?;
                        // A person's: what stands over the messages, whether they are blocked.
                        if peer.kind == PeerKind::User {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                            if let Some(item) = chat_info(sync.store(), peer) {
                                let _ = tx.send(Update::ChatInfo(Box::new(item)));
                            }
                        }
                        // A supergroup's admins for the badges by the names.
                        if load_admins(&mut sync, peer).await {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::OpenUsername {
                        username,
                        post,
                        mention,
                    } => {
                        match sync.resolve_username(&username).await {
                            Ok(Some(peer)) => {
                                let person = mention
                                    && sync.store().peer(peer)?.is_some_and(|row| {
                                        describe::peer_info(&row).kind == ChatKind::User
                                    });
                                let _ = tx.send(Update::Resolved {
                                    peer,
                                    msg_id: post,
                                    profile: person,
                                });
                            }
                            Ok(None) => {
                                // tdesktop says it in a box (`lng_username_not_found`).
                                let _ = tx.send(Update::Toast(format!(
                                    "Username @{username} not found."
                                )));
                            }
                            Err(e) => error!("resolve: {e}"),
                        }
                    }
                    Command::ResolvePhone(phone) => match sync.resolve_phone(&phone).await {
                        Ok(found) => {
                            let user = found.map(|peer| {
                                (peer, peer_name(sync.store(), peer), author_of(sync.store(), peer))
                            });
                            let _ = tx.send(Update::PhoneResolved { phone, user });
                        }
                        Err(e) => error!("resolve phone: {e}"),
                    },
                    Command::BankCard(number) => {
                        let data = match sync.bank_card(&number).await {
                            Ok(data) => data,
                            Err(e) => {
                                error!("bank card: {e}");
                                None
                            }
                        };
                        let _ = tx.send(Update::BankCard { number, data });
                    }
                    Command::LoadPremium => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            for wait in [1, 5, 20] {
                                match tdr_data::premium::options(&client).await {
                                    Ok(options) => {
                                        let _ = tx.send(Update::PremiumOptions(options));
                                        return;
                                    }
                                    Err(e) => tracing::debug!("premium options: {e}"),
                                }
                                tokio::time::sleep(Duration::from_secs(wait)).await;
                            }
                        });
                    }
                    Command::OpenPremiumBot(url) => {
                        let bot = match tdr_data::premium::bot_of_url(&url) {
                            Some(bot) => Some(bot),
                            None => match tdr_data::premium::bot_username(&client).await {
                                Ok(name) => name.map(|n| (n, String::new())),
                                Err(e) => {
                                    error!("premium bot: {e}");
                                    None
                                }
                            },
                        };
                        let opened = match bot {
                            Some((name, param)) => match sync.resolve_username(&name).await {
                                Ok(Some(peer)) => {
                                    if let Err(e) = sync.start_bot(peer, &param).await {
                                        error!("start bot: {e}");
                                    }
                                    let _ = tx.send(Update::Resolved {
                                        peer,
                                        msg_id: None,
                                        profile: false,
                                    });
                                    send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                    true
                                }
                                Ok(None) => false,
                                Err(e) => {
                                    error!("premium bot: {e}");
                                    false
                                }
                            },
                            None => false,
                        };
                        if !opened {
                            let _ = tx.send(Update::Toast("Can't open the Premium bot now.".into()));
                        }
                    }
                    Command::LoadSavedTags => {
                        let client = client.clone();
                        let tx = tx.clone();
                        tokio::spawn(async move {
                            match tdr_data::reactions::saved_tags(&client).await {
                                Ok(tags) => {
                                    let _ = tx.send(Update::SavedTags(tags));
                                }
                                Err(e) => tracing::debug!("saved tags: {e}"),
                            }
                        });
                    }
                    Command::ToggleReaction { peer, msg_id, key } => {
                        // Shown at once, then sent.
                        let local = sync.toggle_reaction(peer, msg_id, &key).await;
                        if open == Some(peer) {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                        let sent = match local {
                            Ok(Some((keys, adding))) => sync
                                .send_reaction(peer, msg_id, &keys, adding)
                                .await
                                .map(|_| ()),
                            Ok(None) => Ok(()),
                            Err(e) => Err(e),
                        };
                        if let Err(e) = sent {
                            error!("reaction: {e}");
                        }
                        if open == Some(peer) {
                            send_history(sync.store(), peer, &shown, None, &tx)?;
                        }
                    }
                    Command::Send {
                        peer,
                        text,
                        entities,
                        reply_to,
                        typed,
                    } => {
                        match sync.send_text(peer, &text, &entities, reply_to).await {
                            Ok(applied) => {
                                absorb_into_thread(&mut shown, peer, &applied.new_messages);
                                send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                                if open == Some(peer) {
                                    send_history(sync.store(), peer, &shown, None, &tx)?;
                                }
                            }
                            Err(e) => {
                                error!("send: {e}");
                                let _ = tx.send(Update::Toast(format!("Not sent: {e}")));
                                let _ = tx.send(Update::SendFailed {
                                    peer,
                                    text: Some(FailedText {
                                        text,
                                        entities,
                                        typed,
                                    }),
                                });
                            }
                        }
                    }
                    Command::SendRecorded {
                        peer,
                        media,
                        reply_to,
                        progress_key,
                    } => {
                        if let Some(key) = &progress_key
                            && cancelled_uploads.remove(key)
                        {
                            continue;
                        }
                        play_recorded(&tx, &media, &progress_key);
                        // `FileUploader`: the upload runs beside the data
                        // loop (the local copy shows its progress), then the
                        // message is sent.
                        let (client, tx, back) = (client.clone(), tx.clone(), self_tx.clone());
                        let task_key = progress_key.clone();
                        let task = tokio::spawn(async move {
                            let (bytes, name) = media.file();
                            let report = |loaded: usize| {
                                if let Some(key) = &progress_key {
                                    let _ = tx.send(Update::MediaProgress {
                                        key: key.clone(),
                                        loaded,
                                    });
                                }
                            };
                            match tdr_data::upload_file(&client, bytes, name, &report).await {
                                Ok(file) => {
                                    let _ = back.send(Command::SendUploaded {
                                        peer,
                                        media,
                                        file,
                                        reply_to,
                                        progress_key,
                                    });
                                }
                                Err(e) => {
                                    error!("upload recorded: {e}");
                                    let _ = tx.send(Update::Toast(format!("Not sent: {e}")));
                                    let _ = tx.send(Update::SendFailed { peer, text: None });
                                }
                            }
                        });
                        if let Some(key) = task_key {
                            uploads.retain(|_, t: &mut tokio::task::AbortHandle| !t.is_finished());
                            uploads.insert(key, task.abort_handle());
                        }
                    }
                    Command::RecordedFailed { peer } => {
                        let _ = tx.send(Update::Toast("Not sent: the video could not be made".into()));
                        let _ = tx.send(Update::SendFailed { peer, text: None });
                    }
                    Command::CancelUpload { key } if sending_files.cancel(&key) => {}
                    Command::CancelUpload { key } => {
                        if let Some(task) = uploads.remove(&key) {
                            task.abort();
                        }
                        cancelled_uploads.insert(key);
                    }
                    Command::SendUploaded {
                        peer,
                        media,
                        file,
                        reply_to,
                        progress_key,
                    } => match progress_key.as_ref().is_some_and(|k| cancelled_uploads.remove(k)) {
                        true => {}
                        false => match sync.send_uploaded(peer, &media, file, reply_to).await {
                        Ok(applied) => {
                            if let Some(key) = &progress_key {
                                uploads.remove(key);
                            }
                            // The file we have is the sent document's
                            // (`Data::Document::setDataAndCache`): it plays
                            // from the cache instead of being downloaded.
                            for row in &applied.new_messages {
                                if row.peer == peer
                                    && row.out
                                    && let Some(tdr_data::media::MediaView::Document { doc, .. }) =
                                        tdr_data::media::of_message(&row.raw)
                                    && matches!(
                                        doc.kind,
                                        tdr_data::media::DocKind::Voice
                                            | tdr_data::media::DocKind::Round
                                    )
                                {
                                    let _ = pics.send(PicJob::MediaDownloaded {
                                        loc: doc.file(),
                                        origin: None,
                                        bytes: media.file().0.to_vec(),
                                    });
                                }
                            }
                            absorb_into_thread(&mut shown, peer, &applied.new_messages);
                            send_dialogs(sync.store(), shown_dialogs, &mut folders, &tx)?;
                            if open == Some(peer) {
                                send_history(sync.store(), peer, &shown, None, &tx)?;
                            }
                        }
                        Err(e) => {
                            error!("send recorded: {e}");
                            let _ = tx.send(Update::Toast(format!("Not sent: {e}")));
                            let _ = tx.send(Update::SendFailed { peer, text: None });
                        }
                    },
                    },
                    Command::SendAction { peer, action } => {
                        if let Err(e) = sync.send_action(peer, action).await {
                            debug!("send action: {e}");
                        }
                    }
                    Command::AiCompose { serial, request } => {
                        let (client, tx) = (client.clone(), tx.clone());
                        tokio::spawn(async move {
                            let result = tdr_data::ai_compose::compose(&client, &request)
                                .await
                                .map_err(rpc_error_type);
                            let _ = tx.send(Update::AiComposed { serial, result });
                        });
                    }
                    Command::AiTones => {
                        let (client, tx) = (client.clone(), tx.clone());
                        tokio::spawn(async move {
                            match tdr_data::ai_compose::tones(&client, 0).await {
                                Ok(Some((_, tones))) => {
                                    let _ = tx.send(Update::AiTones(tones));
                                }
                                Ok(None) => {}
                                Err(e) => debug!("AI tones: {e}"),
                            }
                        });
                    }
                    Command::AiCreateTone {
                        title,
                        prompt,
                        emoji_id,
                        display_author,
                    } => {
                        let (client, tx, back) = (client.clone(), tx.clone(), self_tx.clone());
                        tokio::spawn(async move {
                            let result = tdr_data::ai_compose::create_tone(
                                &client,
                                &title,
                                &prompt,
                                emoji_id,
                                display_author,
                            )
                            .await
                            .map_err(rpc_error_type);
                            let _ = tx.send(Update::AiToneCreated(result));
                            let _ = back.send(Command::AiTones);
                        });
                    }
                    Command::AiRemoveTone(tone) => {
                        let (client, back) = (client.clone(), self_tx.clone());
                        tokio::spawn(async move {
                            if let Err(e) = tdr_data::ai_compose::remove_tone(&client, &tone).await {
                                debug!("AI remove tone: {e}");
                            }
                            let _ = back.send(Command::AiTones);
                        });
                    }
                    Command::AiUpdateTone {
                        tone,
                        title,
                        prompt,
                        emoji_id,
                        display_author,
                    } => {
                        let (client, tx, back) = (client.clone(), tx.clone(), self_tx.clone());
                        tokio::spawn(async move {
                            let result = tdr_data::ai_compose::update_tone(
                                &client,
                                &tone,
                                &title,
                                &prompt,
                                emoji_id,
                                display_author,
                            )
                            .await
                            .map_err(rpc_error_type);
                            let _ = tx.send(Update::AiToneUpdated(result));
                            let _ = back.send(Command::AiTones);
                        });
                    }
                    Command::AiResolveTone(slug) => {
                        let (client, tx) = (client.clone(), tx.clone());
                        tokio::spawn(async move {
                            let result = tdr_data::ai_compose::resolve(&client, &slug)
                                .await
                                .map_err(rpc_error_type);
                            let _ = tx.send(Update::AiToneResolved { slug, result });
                        });
                    }
                    Command::AiToneExample { serial, tone, num } => {
                        let (client, tx) = (client.clone(), tx.clone());
                        tokio::spawn(async move {
                            let result = tdr_data::ai_compose::example(&client, &tone, num)
                                .await
                                .map_err(rpc_error_type);
                            let _ = tx.send(Update::AiToneExample { serial, result });
                        });
                    }
                    Command::AiSaveTone(tone) => {
                        let (client, tx, back) = (client.clone(), tx.clone(), self_tx.clone());
                        tokio::spawn(async move {
                            let result = tdr_data::ai_compose::save_tone(&client, &tone)
                                .await
                                .map(|()| tone)
                                .map_err(rpc_error_type);
                            let _ = tx.send(Update::AiToneSaved(result));
                            let _ = back.send(Command::AiTones);
                        });
                    }
                }
                if let Some((name, at)) = timing
                    && at.elapsed() > Duration::from_millis(300)
                {
                    eprintln!("[thread] slow command {name}: {} ms", at.elapsed().as_millis());
                }
            }
            Some((peer, photo_id, bytes)) = pics_rx.recv() => {
                loading.remove(&photo_id);
                if let Some(bytes) = bytes {
                    let _ = pics.send(PicJob::Downloaded { peer, photo_id, bytes });
                }
            }
            _ = tokio::time::sleep_until(online.check_at) => {
                online.update(&mut sync, false).await;
            }
            _ = async {
                match poll_at {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            } => {
                let Some(peer) = open else { continue };
                match sync.poll_channel(peer).await {
                    Ok((applied, wait)) => {
                        poll_at = Some(tokio::time::Instant::now() + wait);
                        after_applied(&mut sync, &applied, open, &mut shown, shown_dialogs, &mut folders, &tx).await?;
                    }
                    Err(e) => {
                        debug!("channel poll: {e}");
                        poll_at = Some(tokio::time::Instant::now() + Duration::from_secs(5));
                    }
                }
            }
            _ = async {
                match cloud_save_at {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            } => {
                cloud_save_at = None;
                if let Err(e) = sync.save_drafts_to_cloud().await {
                    error!("drafts: {e}");
                }
            }
            event = sync.wait_event(Duration::from_secs(5)) => {
                let at = std::time::Instant::now();
                let applied = sync.process(event).await?;
                if crate::profile::thread_log() && at.elapsed() > Duration::from_millis(300) {
                    eprintln!("[thread] slow update processing: {} ms", at.elapsed().as_millis());
                }
                sync_clock(&client);
                if applied.filters_changed {
                    match sync.dialog_filters().await {
                        Ok(list) => folders.set(list),
                        Err(e) => error!("folders: {e}"),
                    }
                }
                if applied.other_offline {
                    online.update(&mut sync, true).await;
                }
                send_user_actions(&sync, &applied, &tx);
                for (changed, gifs) in
                    [(applied.stickers_changed, false), (applied.gifs_changed, true)]
                {
                    if changed {
                        let _ = tx.send(Update::Stickers(stickers::Answer::Changed { gifs }));
                    }
                }
                if changed(&applied) || applied.filters_changed || !applied.polls.is_empty() {
                    after_applied(&mut sync, &applied, open, &mut shown, shown_dialogs, &mut folders, &tx).await?;
                    save(&client);
                }
            }
        }
    }
    if logging_out {
        // The cache closes before its files go.
        drop(sync);
        drop(client);
        remove_account_files(&paths);
        let _ = tx.send(Update::LoggedOut);
        return Ok(());
    }
    save(&client);
    Ok(())
}

/// How long "Log out" waits for the server.
pub(super) const LOG_OUT_TIMEOUT: Duration = Duration::from_secs(5);

/// The demo's "Enhance": sentences capitalized and ended, fillers gone.
/// An API error's type (`MTP::Error::type`); other failures give none.
pub(super) fn rpc_error_type(e: tdr_data::Error) -> String {
    match e {
        tdr_data::Error::Api(tdr_api::Error::Rpc(rpc)) => rpc.message,
        other => {
            debug!("AI compose: {other}");
            String::new()
        }
    }
}
