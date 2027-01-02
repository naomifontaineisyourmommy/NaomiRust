# Voice messages: recording, recognition, the AI Editor

`record.rs`, `speech.rs`, `ui/record_bar.rs`, `ui/dictation.rs`, `ui/ai_compose.rs`.

- Voice transcription: `tdr-speech` (tinyasr, the recognizer of Telegram's
  mobile apps, pinned by commit; `rules`/`routing` port tdesktop 7.5.1's
  `speech/`; Ogg/Opus through `opus-rs`), `speech.rs` (tdesktop's catalog,
  store and prefs: models listed by `messages.getTranscriptionModels`
  through `tdr_data::speech_models`, downloaded to `data/speech`; the box's
  state `speech::box_state`; `voice_on_device` decides local or cloud),
  `transcribe.rs` (one worker), the bridge's `Command::Transcribe` (local, or
  `messages.transcribeAudio`) and `Update::Transcript`; the UI is
  `ui/transcripts.rs` (the text stands in the item's text before its caption,
  the bubble glow, the button outline in `media.rs`). Settings: "Speakers and
  Camera" (`ui/calls_settings.rs`, only Transcription works) opens the
  Transcription box (`ui/dictation.rs`: `DictationBox`, its info box with the
  animated header, the delete confirmation; `LayerBox::Transcription`). Ours:
  "On device" is the default even with Premium, round videos are transcribed
  locally too, the glow. Demo: `--transcription`. Research:
  `docs/research/`. `tdr probe transcribe [round]` times a real voice message
  (or round videos; counts only). Round videos: the sound is
  `tdr_webm::audio` + `tdr_speech::resample_16k`, the button
  `render_round_transcribe` (placed in `render_message`), the glow on the
  circle in `render_round`; with text a round is `Plan::File` drawn like a
  voice message (`round_waveform`). The glow's rim is `transcripts::glow_rim`
  (fades out towards the tail's corner).
- Media devices: `tdr-devices` (lists, `LevelTester`, `Camera`; slow COM calls,
  never on the UI thread), the choices `device_settings` (`data/devices.txt`),
  the UI `ui/devices.rs` (enumerated every 2 s while "Speakers and Camera" is
  drawn, stopped when it isn't; `LayerBox::ChooseDevice`). The demo's devices,
  level and picture are made up: never film or hear the user in demo checks.
  `tdr probe devices` lists devices and times the mic level and camera
  (names, counts and sizes only).
- Recording voice messages and round videos (`VoiceRecordBar`): `tdr-voice`
  (Opus/Ogg `Recording` with pause, waveform, `mux`), `record.rs` (`Capture`:
  the chosen microphone or the demo's made-up voice, a `Tap` for listeners;
  `Listen` plays a paused recording), `ui/record_bar.rs` (press 200 ms, hold,
  slide up to lock, pause/listen/resume, Play Once for private chats, Esc asks
  `LayerBox::DiscardRecording`; tiny-skia images per frame, 30 fps), devices
  `tdr_devices::Recorder`/`Player`, `device_settings` keeps
  `record_video_messages` and `ttl_voice_tip_hidden`. Round videos:
  `round.rs` (camera square 400 px, mirrored, the sound's clock, demo picture)
  encoded by `tdr_webm::Mp4Writer` (Media Foundation sink writer, H.264 + AAC),
  the preview `render_round_preview`. Sent by `Command::SendRecorded`
  (`Sync::send_recorded`). `tdr probe record` checks the microphone pipeline.
- Live text while recording (`VoiceLiveText`): `live.rs` (`Live`: 16 kHz
  samples kept from the start, tinyasr's streaming `tdr_speech::LiveSession`
  on a worker once locked, units committed/partial; the demo makes words up),
  routes from `speech::live_route` (keyboard layouts, chosen languages);
  the panel `ui/live_text.rs` (gear, language menu, Send as text, Enhance via
  `Command::ComposeAi` -> `messages.composeMessageWithAI` tone `voice`,
  Restore Original, the glow of tdesktop inside its edge). On pause a click
  opens the text in a `TextInput` (`live_start_editing`); appearing words and
  the Enhance/Restore rebuild are `ui/live_effects.rs` (`Effects`, `Rebuild`,
  painted as `rich_text::Tints` plus an overlay canvas).
- Recorded messages show at once: `echo_recorded` (`send_flight.rs`) puts a
  local copy with a negative document id whose key is in
  `MediaUi.uploading` (radial from `Update::MediaProgress`, never asked
  for); the bridge uploads in a task (`tdr_data::upload_file`, parts in
  parallel) and sends `Command::SendUploaded`; `merge_pending` matches the
  server's message by text and document kind.
- AI writing (`ComposeAiBox`): `tdr_data::ai_compose` (tones, compose, diff),
  `ui/ai_compose.rs` (`AiUi`: the field's AI button `render_ai_button`, the editor
  and its sub-boxes `LayerBox::AiCompose/AiLanguage/AiNewStyle/AiToneIcon/Cocoon`,
  which go back to the editor in `hide_layer`; `ai_layers_settled` drops their
  state). Requests share `live_text::SERIAL` with the live text, whose Enhance menu
  (`open_live_styles_menu`: All Styles, tones, Enhance) uses the same box with
  `Target::Live`. Menu items can carry a custom emoji (`Entry::with_emoji`).
  The round's local copy plays the recorded file (`MediaUi.uploading` poster) and
  its upload radial's cross cancels the send (`cancel_upload`).
- Style menus and boxes of the AI Editor: `ui/ai_compose/tones.rs` (right click on a
  custom style, `LayerBox::AiDeleteTone/AiHotkey/AiPreviewTone`, edit = New Style with
  `editing`, `t.me/addstyle/<slug>` previews, the apply hotkey through the root's
  `capture_key_down`). Tooltips are `ui/important_tooltip.rs` (`ImportantTooltip`).
  Small prefs without their own setting live in `device_settings::pref/set_pref`.
  Demo: `--addstyle=pirate` opens a preview; the demo has Alice's "Pirate" style.
- Round videos get tdesktop's frame overlay plus our NAOMIRUST arc when encoded
  (`round_overlay.rs`, logo frames `round_logo.rs`); check with the ignored test
  `round_overlay::tests::sample_png` (`ROUND_OVERLAY_PNG`).
