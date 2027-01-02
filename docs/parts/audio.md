# Sound: playing voice messages, music and videos

`crates/audio` (`tdr-audio`): `decoder.rs`, `player.rs`, `stretch.rs`, `wasapi.rs`.

## The interface

```rust
let player = tdr_audio::Player::file(source, tdr_audio::Options {
    from, paused, volume, speed,      // volume 0..1 as the user sees it, its cube is heard
    at_least: Some(video_length),     // the clock runs on in silence when the sound is shorter
    exclusive: true,                  // starting it pauses the other exclusive player (`set_exclusive` changes it)
    on_change: Some(Box::new(..)),    // wakes the UI; any thread, don't call the player from it
    ..Default::default()
});
player.play(); player.pause(); player.seek(to); player.set_volume(v); player.set_speed(s);
player.position();                    // heard now, smooth: show the frame of this moment
player.duration(); player.paused(); player.interrupted(); player.buffering();
player.ended(); player.error();       // dropping the player stops it
```

- No call blocks: reading and decoding have a thread of their own, the device another.
- `source: Arc<dyn tdr_audio::Source>`: `size`, `read_at(offset, buf, cancel)` and
  `is_complete`. `Vec<u8>` is one. For a download implement it for `stream::StreamFile`
  (in the app, not in `tdr-audio`) over `StreamFile::read`, passing `cancel` on: a seek and
  a drop give up a waiting read by it.
- Decoded samples of one's own: `Player::sound(impl Sound)` (`rate`, `duration`, `read` with the
  moment of its first frame, `seek`). A video without a sound track: `Silence::new(length)`, so
  the pictures always go by the same clock. `Player::file` fails with "no sound" for such a file.

### A video by this clock

- Show the picture with the latest time `<= position()`. Don't count time yourself: `position`
  stands while paused or `buffering()`, moves by the speed, jumps at once on `seek`.
- Pictures late (decoding, download): `pause()` and `play()` again when they are there.
- `seek` both: the player to the moment wanted, the picture reader to the keyframe before it,
  dropping pictures earlier than `position()`.
- `ended()` comes at `at_least` when the sound is shorter. `play()` after the end starts anew.
- The sound's demuxer reads the same MP4 on its own and, as packets lie in the file, its
  pictures' bytes too: two readers of one `StreamFile`, about 1.5 s apart.

## What to know

- `tdr_audio::set_output(Output::Device(id))`: the choice of `device_settings`, for everybody and at
  once for what plays. `DEFAULT_ID` follows the system's default device (looked at once a second).
  A lost device goes on from the last heard moment on another one, or silently until there is one.
- `Output::Silent` plays nowhere at the right pace: the demo (`device_settings` chooses it) and tests
  (`Options::output`). Other systems than Windows have only it.
- The stream is opened at the sound's own rate (`AUTOCONVERTPCM`): Windows resamples. Volume is the
  stream's (`IAudioStreamVolume`), heard within 10 ms; speed within the device's 150 ms.
- The position comes from `IAudioClock` with its `QueryPerformanceCounter` moment, mapped back
  through the runs of frames given at each speed. Frames stay in the buffer until heard.
- Formats: Ogg (Opus, Vorbis), MP3, MP4 (AAC, ALAC), ADTS, FLAC, WAV through symphonia; Opus
  by `opus-rs`; AAC symphonia refuses (HE-AAC, over two channels) by Media Foundation (`aac.rs`).
- symphonia doesn't apply MP4 edit lists (an AAC encoder's 20-50 ms of delay): `edits.rs` does.
- An MP3 is sought exactly once it is whole, before that by its average bitrate.
- A seek starts 0.2 s earlier (`WARM_UP`) and the player drops it: the first packets after a jump
  decode wrongly in MP3, Opus and AAC.
- Speed is WSOLA (`stretch.rs`), as FFmpeg's `atempo`; 0.5 to 2.5 as `Media::kSpeedMin/Max`.
- Tests have made-up tones in `crates/audio/tests/data` (440 Hz, from the first second 880 Hz).
  `cargo test -p tdr-audio -- --ignored speakers` measures the clock on the real speakers,
  practically mute.
- `tdr_devices::Player` remains for listening to a paused recording (`record.rs`).

## Voice messages in the window

- `stream::StreamFile` is a `tdr_audio::Source`. `player.rs`: `Queue`, the pure part (what comes before
  and after a track, which pages to ask for), `player/settings.rs`: volume, speeds, repeat and order
  in `devices.txt`. `ui/player.rs`: `PlayerUi` with a `Playing` for the voice and one for the song,
  `ui/player/once.rs`: a message to be played once. `bridge/player.rs`: pages of voice messages or
  music around a message (`Request::More`), the demo's sounds.
- A file comes by `Command::StreamVideo` (`player_file_came`): any file, not only videos. After an
  expired file reference it comes whole (`DocumentState`) and is asked for again; `MediaFailed` stops.
- `heard((peer, id), document)` says how the bubble looks and asks for the next frame itself
  (`repaint::always_after_ms`: an inactive window goes on, slower, the blobs stand still).
- A release of the mouse after seeking always plays, even if the message was paused, as the original.
  A bubble that goes out of sight while its waveform is held plays on from where it was.
- The mouse handlers of the waveform are the window's (`voice_seek_zone`): a drag may leave the bubble.
- `DocRef::once` is the media's `ttl_seconds`. The layer keeps the message itself (`PlayerUi::once`):
  the server removes it from the chat once it was played.
- The demo: `--open=7`, the last messages; the long one's file comes after 2.5 seconds.

## The bar and the music

- A voice message and a song are two players (`Options::group`: they don't pause each other, a video
  pauses both). Who sounds and which bars there are is decided by `player/both.rs`, pure and tested;
  `MainView::turn` is the only way to start, pause or end one of them: it applies the difference.
- Without our setting, as the original: one bar, the voice's while there is one. Starting a voice
  pauses the song (`resume`), resuming it doesn't; a song started over a voice sounds with it at
  0.05 of its volume (`_suppressVolumeSong`, before the cube, 500 ms). Voice messages go by the same
  volume as the music (`ComputeVolume`).
- With "Separate bars for music and voice messages" (`app_settings::separate_players`) the music's bar
  is the first of `Bar::lines`, the voice's the second. Without it the first is for whatever plays.
- `ui/player/bar.rs` is the bar, `drops.rs` what opens under its buttons by the mouse, `panel.rs` the
  songs' list (`ListId::Player` of `media_list.rs`, so its rows, menus and downloads are shared).
- `drops_tick` runs before every frame and decides by `over_button` / `over_drop` and the time what
  opens or closes: no timers of its own, only `wake_after`.
- `drag_zone(Held::..)` is any slider of the bar: window mouse listeners, a drag may leave it.
- The bar takes its height from the chat column (in one column from everything under the title):
  whatever counts from the top of the window adds `player_bar_height()`.
- A song plays from wherever it was clicked: a chat (`List::Chat`, the queue loads both ways), or a
  profile (`List::Profile`: the list of `info/music.rs`, newer pages by `player_profile_came`).
- Accounts: the `MainView` is made anew when the account changes; `Root::rebuild` takes `PlayerUi`
  from the old one (`player_take`) and gives it to the new (`player_adopt`). `Origin` remembers the
  account and a weak sender of its commands; `Accounts::route` passes the answers of accounts that
  aren't shown to `player_account_update`. Once the account is gone, its sound stops.
- The demo's songs are in `--open=7` above the voice messages (`demo_songs`).

## Round videos with sound

- A round video is a voice message for the player (`Kind::Voice`): the same queue, bar, speed, "listened".
  Its sound is the clock: `ui/player/pictures.rs` decodes the pictures in its own thread and is asked for
  the one of a moment (`Playing::picture`); it sees jumps of the sound itself. Without a sound track
  (`"no sound"`) the clock is `tdr_audio::Silence`.
- `ui/player/round.rs`: while it is the one played the message is 320 wide and not 240 (`round_side`), its
  height is measured again in every frame of the 220 ms (`rounds_tick`, `measure_again` keeps the top
  in place), then it is scrolled to if it doesn't fit. `Ring` draws the line, and the wide one with a dot
  while it is paused or held; `round_zone` is the mouse: a click pauses, the edge (40) seeks.
- The one playing by itself (muted, `video_frame`) is another stream: it goes on until the first picture with
  the sound is there. It has the crossed speaker at its top.
- `ui/player/float.rs`: the same in a corner of the chat when the message isn't on the screen
  (`round_in_sight`). The corner is kept in `devices.txt` (`float_player_corner`).

## The system's player and the places in long tracks

- `system_media.rs`: Windows' media overlay (`SystemMediaTransportControls` of the window). It is told of
  changes in its own thread, its buttons and the media keys come back through the player's `wake`, so they
  work in a window that isn't drawn: whatever they need must not wait for a frame (`system_pressed`,
  `system_sync` in `player_changed`).
- `ui/player/system.rs` says what is shown and which of the two the keys act on: the voice first, as the
  original; with our two bars the one that sounded last. The demo isn't in the overlay without
  `--media-keys`: it would take the keys from the user's own player.
  Check it without pressing the keys, which go to whatever player is the current one: PowerShell finds the
  demo's own session by `SourceAppUserModelId` in `GlobalSystemMediaTransportControlsSessionManager` and
  calls `TryPauseAsync`, `TrySkipNextAsync` and the others of it.
- `player/positions.rs`: tracks from 20 minutes on go on from where they were left
  (`data/positions.txt`: account, document, seconds). Kept at every pause, change and close, and every
  10 seconds while it plays.

## A video of the viewer and the player

- The viewer's film is an exclusive player without a group: its start pauses both the song and the voice
  message, in both modes (`OverlayWidget::playbackPauseMusic`). Like the original's `Instance::pause`, this
  leaves `resume_song` as it was: a voice message resumed and ended afterwards still brings its song back.
  Nothing resumes by itself when the viewer is closed.
- A track whose file is still awaited must not start over a video begun meanwhile: `tdr_audio::lone_starts`.

## Решения

- 02.01.2027. Отдельный крейт, а не `tdr-devices`: ему нужны декодеры, и он собирается без GPUI.
- 02.01.2027. Затухание у паузы 12 мс, нарастание после неё и после перемотки 40 мс. В оригинале по
  500 мс: с ними звук видео отставал бы от остановленной картинки.
- 02.01.2027. Следующее голосовое ищется в открытом чате, а если он закрыт или не догружен, у
  сервера (`messages.search` с фильтром голосовых и кружков): оригинал держит для этого весь
  общий список.
- 02.01.2027. Громкость, скорости, повтор и порядок песен хранятся в `devices.txt`, общие для всех
  аккаунтов, как в оригинале.
- 02.01.2027. Настройка «Separate bars for music and voice messages» (просьба пользователя, по
  умолчанию выключена). В оригинале панель одна: голосовое закрывает музыку, и до неё не добраться,
  пока его не закрыть, а песня, включённая поверх голосового, звучит вместе с ним почти неслышно.
  Правила с настройкой: музыка сверху, голосовое под ней; звучит что-то одно; включённое ставит
  другое на паузу, и его панель остаётся на своём месте. Закрытое или дослушанное голосовое
  возвращает музыку, только если само её остановило; закрытая музыка голосовое не возобновляет.
  Переключение настройки ничего не включает: если звучали оба, песня встаёт на паузу.
