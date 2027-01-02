# Notes for AI assistants

- Rust port of Telegram Desktop (tdesktop). Plan and decisions: `docs/ARCHITECTURE.md`;
  upstream tracking: `docs/UPSTREAM.md`. Docs are in Russian, code and comments in English.
- Workspace members in `Cargo.toml` are listed explicitly: cargo glob patterns fail when
  the checkout path contains `[` / `]` (the author's local folder does). Add new crates there.
- Crate names use the `tdr-` prefix, directories under `crates/` drop it.
- `schema/*.tl` are byte-exact copies from tdesktop; never edit them. Use
  `cargo xtask upstream sync`; `cargo xtask upstream verify` runs in CI.
- Before finishing: `cargo fmt --all`, `cargo clippy --workspace --all-targets`
  (CI uses `-D warnings`), `cargo test --workspace`.
- License is GPL-3.0-or-later; porting tdesktop code is allowed and expected.
- Never commit `api_id`/`api_hash`; they come from environment variables at build time.
- Profiles: `release` is the fast everyday optimized build (incremental, no LTO);
  `dist` (`--profile dist`) is the shipping build with fat LTO. Keep generic code thin:
  e.g. `tdr_api::Client::invoke<R>` only (de)serializes and calls the non-generic
  `invoke_raw`, so per-request-type monomorphization stays small.
- `tdr-updates` is a pure state machine (no I/O): keep it that way and test it there;
  network and storage glue lives in `tdr-data`. Its test checks that every sequenced
  `Update` in the schema is classified — extend `classify` when a new layer adds one.
- Cache rows store our own columns plus the TL blob tagged with its layer, so schema
  updates never break the cache. Read blobs only through `tdr_tl::from_stored`
  (older layers are read with the current schema when every byte is understood):
  never compare the tag with `tdr_tl::LAYER`, or a layer update hides every cached
  message's media. Changed constructors are kept in `schema/older.tl` (`xtask upstream sync`
  adds them) and read by their old ids when only optional fields were added. `tdr probe cache-layers` counts blobs per layer and how many read. Don't print cached message texts or chat names in
  tool output: they are the user's private data.
- Run clippy as `cargo clippy --workspace --all-targets -- -D warnings`: setting
  `RUSTFLAGS=-D warnings` locally changes every dependency's fingerprint and rebuilds
  GPUI (tens of minutes).
- UI checks: run the app with `--demo [--light|--dark] [--open=N]` (fake chats) and
  capture only its window (bring it to front, copy its rect; `PrintWindow` renders the
  custom-frame window wrongly); never screenshot the real mode (the user's chats).
  Synthetic mouse/keyboard input (SendKeys, mouse_event) is allowed for demo checks,
  but before every input action verify that the foreground window belongs to the demo
  process (`GetForegroundWindow` + `GetWindowThreadProcessId`) and abort otherwise:
  `SetForegroundWindow` can silently fail, and the input then lands in the user's own
  window (once it typed into the user's real Telegram client). Maximize the window for
  tests.
- GPUI 0.2.2 applies `hover(...)` styles at paint time, after text is shaped, so a
  hover `text_color` never shows; track the hover with `on_hover` instead.
- GPUI dispatches keys along the focused element's path, or to the view root only when
  nothing is focused: the main view focuses itself on start; window-wide actions (Esc)
  sit on the root element.
- Panics are appended to `data/crash.log` (the release build has no console). It may
  contain the user's text: read only the location lines.
- Demo runs keep their window placement in `data/window-demo.txt`, the real app in
  `data/window.txt`. Files that must survive a crash are written with
  `tdr_api::write_atomic`.
- Message/peer details for the UI (media kind, service action, edited, peer kind, color,
  members, status, userpic) are parsed from the cached TL blobs by `tdr_data::describe`;
  the English strings with tdesktop's rules live in `crates/app/src/present.rs`.
- Proven improvements over tdesktop go to `docs/IMPROVEMENTS.md`.
- Drafts: `tdr_data::drafts` is a pure state machine ported from tdesktop, with one
  intended difference (an empty cloud draft never wipes the local one), see
  `docs/ARCHITECTURE.md`.
- Give the user the path of the built exe (`target/release/naomirust-desktop.exe`)
  after each build: they test it directly instead of rebuilding.
- Never put `track_focus` on an ancestor of the title bar: focusable elements
  prevent_default mouse downs and GPUI then skips the native caption buttons.
- GPUI 0.2.2 measures wrapped text at a different width than it paints it: message
  bubbles get an explicit width from `text_width` (see `render_message`).
- GPUI 0.2.2 never truncates `nowrap` text (stale measure cache), and its
  `text_ellipsis()` panics on multi-byte text (it shortens runs in place across measure
  passes): never use either; use `one_line::one_line` for cut single lines.
- GPUI 0.2.2's `layout_line` keeps the previous run's font while color, underline
  and strikethrough stay the same: give runs of another font a different color
  (`rich_text::separate_fonts`, alpha off by 1/512) or bold after regular shapes regular.
- The message field (`text_input`) keeps tags (tdesktop's `**`, `__`, ``` etc.) and
  paints through `rich_text::RichText::paint_at`; its menu is `open_field_menu`
  (`ui/menus.rs`). Synthetic Ctrl chords for demo checks need the modifier held
  (`keybd_event` with pauses): `SendKeys "^b"` reaches GPUI as a plain "b". Bindings
  of punctuation depend on the layout; Ctrl+Shift+. is also matched by its physical
  key (`on_key_down`).
- Window controls (folder column, chat search field, "Connecting..." box, chat header
  and message field buttons) live in `ui/chrome.rs`; folders come from
  `tdr_data::filters` (rules and icons ported) through `bridge` (`Update::Folders`,
  `Command::SelectFolder`). Demo flags: `--folders`, `--connecting`.
  `tdr probe folders` prints folder rule sizes and counts (no titles).
- Accounts: `accounts.rs` (registry `data/accounts.txt`, account 1 in `data/`, others in
  `data/accounts/<id>/`; `Accounts` runs a bridge per account and routes updates),
  `root.rs` (the window root, rebuilds `MainView` on switch), `intro.rs` (login screens,
  driven by `tdr_data::login::run`), `ui/main_menu.rs`. Demo: `--accounts` (three fake
  accounts), `--intro` (the login screens; the demo walks through code and password).
  `tdr probe login` checks the login flow (event kinds only).
- Layers (`ui/layers.rs`, tdesktop's `LayerStackWidget`): the main menu, Settings
  (`ui/settings.rs`, the special layer) and boxes (About, the logout confirmation)
  with the stack's animations; they are drawn at the view's root, below the title
  bar. Animation helpers: `anim.rs` (`Simple`, easings). Demo: `--start` (the first
  launch's start screen), `--intro` (the login of "Add Account").
- Countries and phone numbers: `tdr_data::countries` (tdesktop's built-in list in
  `countries_fallback.rs`, generated from `countries_instance.cpp`; `by_code` keeps
  the last country of a shared code like `QHash`). The login's country list and
  settings are layers of `MainView` (`ui/country_box.rs`, `render_intro_settings`),
  asked for through `IntroEvent`.
- Adaptive layout (`Window::Adaptive`): `MainView::one_column` (body under 640 px
  without the folder column), `filters_vertical` (window from 452 px, else folder
  tabs `render_folder_tabs`), `column_slide` (list <-> chat in one column);
  Settings is a section in one column (`render_settings_section`). The window's
  width at the last frame is `window_w`. Demo checks resize the window with
  `MoveWindow` (see the scratchpad's `ad1.ps1`).
- Links to the repository come only from `REPO_URL` (`main.rs`, from Cargo.toml's
  `repository`) through `ui::layers::repo_url`.
- Demo click coordinates are logical: screenshots are device pixels (divide by the
  scale, 1.25 here).
- Demo checks must not run while the user's own window is in front: `uilib.ps1`'s
  `Shot` guards too, a screenshot never captures anything but the demo window.
- GPUI text input: typed characters reach an element through its input handler
  (`window.handle_input` + `EntityInputHandler`), not `KeyDownEvent::key_char` alone
  (IME, unicode SendInput); key listeners handle only the command keys.
- GPUI 0.2.2 samples atlas images with linear filtering: at a fractional scale an image
  touching its edge bleeds its atlas neighbour (a stripe). `icons` pads every mask.
- Drags (scrollbars, the column edge) follow the mouse through window-level listeners
  and a full-window capture layer (`render_drag_capture`), not the element's own
  `on_mouse_move`, which stops when the mouse leaves the element.
- Sizes in `ui` go through `scale::px` (tdesktop's `ConvertScale`: every style size
  becomes whole device pixels on its own) and fonts through `scale::font` (Qt's
  rounded ascent + descent as the line height). Use `gpui::px` only for values
  already in logical pixels. Times on screen are shifted by the server clock offset
  (`present::set_server_time_offset`), dates use the system's short formats.
- Message text is our own element (`rich_text`: entities -> spans and quote
  paragraphs, wrapping, painting, hit tests); `ui/message_text.rs` keeps the layout
  cache, selection, link clicks and toasts. Spoiler particles (`spoiler`) and toast
  icons (`lottie`, a tiny Lottie player) are generated once per scale/color.
- One running copy per data folder (`instance`, a named pipe); `--demo` is exempt.
- Menus: `popup_menu` draws `Ui::PopupMenu` (geometry, unroll animation, ripple)
  for any area; `ui/menus.rs` builds the chat's menus, `tray_menu` shows the same
  menu in a frameless transparent popup window. Its colors are `defaultMenu`'s
  window colors, not `menuBg*` (the night theme's `menuBgOver` is white).
  `--demo --tray-menu` opens the tray menu for screenshots. The popup window is
  `Opaque`: GPUI's `Transparent` adds a tinted Windows backdrop (the frame is cleared
  to transparent either way).
- Code blocks are highlighted by `tdr-prism` (libprisma ported: Prism grammars from
  `assets/libprisma/grammars.dat`, JS regexes translated for `fancy-regex`) on the
  data thread (`bridge::add_syntax`, cached); colors are `Kind::Syntax(1..=8)`.
- `uniform_list` lays out each item as its own root, where a `top` offset is
  ignored: animate an item inside a fixed-size wrapper.
- Live checks against Telegram use the user's session in `data/` (git-ignored):
  `tdr me`, `tdr selftest reconnect|unknown-key|dc N`. Run cargo with
  `--manifest-path` if the shell cannot `cd` into the bracketed folder.
- Channels: posts (`MessageItem.post`: views, signature, comments) are parsed in
  `describe::message_info`; the bottom of a chat that can't be written to is
  `DialogItem.compose` (`Compose::of`, drawn by `render_compose_bar` in `ui/chrome.rs`).
  `--demo --open=4` opens the demo channel.
- Archive: `ui/archive.rs` (its row over "All chats", its menu, its list with the slide);
  the bridge sends `Update::Archive` and the archive's list as `Update::Dialogs` of
  `ARCHIVE_LIST` (-1) while it is open. The per-account "in main menu" setting lives in
  the cache's `meta` (`tdr_data::ARCHIVE_IN_MENU_KEY`). `one_line(..).marked(ranges,
  color)` draws ranges semibold in a color.
- Focus: `root.rs` gives the focus back to `MainView` when the focused element goes
  away (`on_focus_lost`), so window-wide actions (Esc) always reach the view.
- Full info of supergroups/channels (`channelFull`) is stored as a blob in `peer_full`
  (`Storage::peer_full`, `describe::full_info`), loaded by `Sync::load_full` on open.
  A chat's loaded history hangs on its `dialogs` row: a chat without one gets it before
  (or, failing that, from) its first history page.
- The chat's "⋮" menu is `open_chat_menu` (`ui/menus.rs`, `fillHistoryActions`'s
  rules) from `DialogItem.rights`; `popup_menu` actions can have a submenu and a grey
  text at the right. The login screens and the account slide over each other through
  `MainView::intro_slide` (`Root::rebuild` hands over the leaving login view).
- Demo test scripts: `uilib.ps1`'s `Click` waits 350 ms after the press; to catch an
  animation mid-way, press without the wait and shoot at once.
- Replies: `MessageItem.reply` (`bridge::reply_line`; missing replied messages are
  asked for by `resolve_replies` at the top of the data loop), drawn by
  `render_reply_box`; the field's reply bar is `render_reply_bar` (`MainView::reply_to`).
- Threads (comments, forum topics) are `Shown::Thread` in the bridge and
  `MainView::thread` in the UI (`ui/threads.rs`); `Update::History.thread` says
  whose history it is. Forums open their topics list (`MainView::forum`) beside the
  chat list narrowed to userpics. Demo: Telegram Tips has comments, Design Team is a
  forum. A thread's rows outlive the cache (a busy group's cache is reset by
  `channelDifferenceTooLong`); deletions leave via `forget_in_thread`.
  `TDR_THREAD_LOG=1` logs thread history updates and data-loop commands slower
  than 300 ms (ids, counts, times); `tdr probe post <channel> <from> <to>` prints
  posts' album/comments fields.
- The data loop runs commands one by one: a request nothing waits for (views)
  goes to a `tokio::spawn` task that sends its answer back as a command, and a
  network error must never leave the loop through `?` (it ends the data thread;
  `Sync::run` retries differences, only 401 goes up).
- Markdown typed by hand is applied on send by `markdown.rs` (tdesktop's
  `getTextWithAppliedMarkdown`), called from `text_input`'s `enter`; the field keeps
  the raw text. Animated switches: forum open/close (`MainView::forum_hiding`,
  `forum_shown`), folder tabs (`FolderSlide`, `folder_slide_view`), main menu
  accounts (`menu_accounts_toggled`).
- Emoji are tdesktop's sprite images (`assets/emoji`), never the system font: the list
  and text search are `tdr-emoji` (lib_ui's `emoji.txt` prepared like codegen's
  `emoji/data.cpp`; the index is the sprite position), images `emoji.rs`. In shaped
  text an emoji becomes a space of the in-memory font `emoji_font` (same byte
  length, fillers): use `emoji::shape_text` for any text you shape and paint the
  images with `emoji::paint`; snap hit-test indices with `emoji::snap`. The panel is
  `ui/emoji_panel.rs` (`Area::Emoji` scroll), recent emoji and skin tones
  `tdr_emoji::recent` (`data/emoji.txt`).
- GPUI repaints the whole window every frame, and on the author's laptop (AMD Radeon
  Vega 3) even an empty frame at 60 fps fills the GPU: continuous animations must not
  call `request_animation_frame` every vsync. Spoilers and custom emoji ask
  `repaint::at` for their next frame (a ticker in `MainView::new` notifies then),
  animations pause while the window is inactive, and custom emoji keep only the frame
  on screen as a GPU image (`custom_emoji`: an instance per emoji and size, frames
  packed in memory, rendered ahead by workers that serve the last painted first,
  old images dropped from the atlas each frame). `tdr probe emoji-speed` times
  downloads, decoding and rendering on real sets (counts and timings only). Performance switches: `TDR_PROFILE=1` prints timings to stderr,
  `TDR_OFF=tails,spoilers,emoji,shadows,text,view` turns parts off (`profile.rs`).
- Never call `window.paint_path`: GPUI 0.2.2 draws every batch of paths through a
  window-sized 4x MSAA texture (cleared and resolved per batch), and paths between
  other primitives are a batch each, so a tail per message made every frame cost
  tens of milliseconds on the Vega 3. Strokes go through `vector::paint_strokes`
  (tiny-skia, cached images dropped from the atlas when unused), filled shapes are
  cached images (`icons::bubble_tail_image`).
- Emoji while typing: instant replaces and short codes are `tdr_emoji::suggestions`
  (lib_ui's `emoji_suggestions` + codegen's replaces), language keywords
  `tdr_emoji::keywords` (fetched by `tdr_data::emoji_keywords`, kept in
  `data/emoji-keywords/`). The field (`text_input`) finds the query and forwards
  Enter/Tab/arrows/Esc to the shared `emoji_suggest::Suggest`; `MainView` fills its
  rows and draws them (`ui/emoji_suggest_box.rs`).
- GPUI is vendored in `vendor/gpui` (0.2.2 plus `tdr patch` changes listed in
  `vendor/gpui/TDR-PATCHES.md`: atlas tiles deallocated, Segment Heap in its manifest).
  It is excluded from the workspace and from rustfmt; change it only with a marked patch.
- Memory: `mapped_store` keeps rendered custom emoji frames and cut emoji images in
  memory-mapped files under `data/cache` (`cache-demo` for the demo), outside the
  process's private memory. `TDR_MEMORY=1` prints heap and holders every 5 s
  (`memory.rs`, a counting global allocator), `TDR_MEMORY=big` the stacks of blocks
  of 4 MB and more. Demo load: `TDR_DEMO_EMOJI=N` (copies of the demo animations) or
  `real` (custom emoji from the file cache, read only). Measure the private working set
  (Task Manager's "Memory") with `Win32_PerfFormattedData_PerfProc_Process`.
- Clipboard: `clipboard.rs` writes and reads tdesktop's `application/x-td-field-text` /
  `-tags` formats (copy from messages and the field keeps formatting and custom emoji).
  Demo paste checks overwrite the user's clipboard: save and restore it, skip if it holds
  anything but text.
- PowerShell paths with `[` `]` (this folder) need `-LiteralPath`; copy files with bash.
- Custom emoji show only once every frame is rendered (silhouette until then; asked by
  the user), workers render one emoji to its end in on-screen reading order, and the
  long press preview (`custom_emoji::focus`) goes first, on all cores. `tdr-lottie`
  keeps numbers in `f32` (as rlottie); check renderer changes against reference frames
  with the ignored test `memory::tests::lottie_reference` (`LOTTIE_REF`, `LOTTIE_MODE`).
- Reactions: `describe::Reactions` (parsed, `updateMessageReactions` patches the cached
  message), `tdr_data::reactions` (available/top/send), `Sync::toggle_reaction` (local
  echo, then `messages.sendReaction`), `bridge::MessageReactions` on `MessageItem`; the UI
  is `ui/reactions.rs` (pills under the text, the strip over a message's menu). Reaction
  icons are documents downloaded like custom emoji (`known_docs` in the bridge) and drawn
  with `custom_emoji::paint_still` (first frame). Demo: Alice and the groups have reactions.
- Reaction animations: `ReactionFx` in `ui/reactions.rs` (`diff_reactions` from
  `update_list`: pills grow, go away keeping their place until gone, counts slide; `Fly`
  is `ReactionFlyAnimation`, painted by a `deferred` canvas). One-shot document
  animations are `Clip` (`custom_emoji::paint_frame`/`timeline` at a fixed side, drawn
  scaled: never re-render per hover size). The strip grows with the menu
  (`PopupMenu::appear_state`) and unrolls into the full panel (`expand_strip`,
  `render_strip_panel`); the corner button is `ui/corner_reaction.rs` (`Manager`/`Button`
  states, shown 300 ms after the mouse rests on a bubble). `TDR_DEMO_REACTIONS=anim`
  gives the demo's first reactions the demo animations (strip/fly checks).
- What a message may get is `MainView::possible_reactions` (`LookupPossibleReactions`:
  Saved Messages tags, the limited case, the chat's `DialogItem.reactions` from its full
  info, `describe::AllowedReactions`; basic groups load `messages.getFullChat` on open).
  The full panel is `ui/reactions_panel.rs` (`RecentReactions` grid, or with
  `custom_allowed` the categories row, search and sets; reactions loop as custom emoji of
  their select animation). Tags: `ReactionsUi.tags/my_tags`, tag pills drawn from
  `icons::tag_shape_images`, the about text over the strip (`strip_about`). Demo: the
  channel allows five reactions, Saved Messages (`--open=3`) has tags.
- Media in messages: `tdr_data::media` parses `MediaView` (photos with sizes, documents
  with kinds, link previews, polls, places, contacts, ...) and downloads `FileLoc`s
  (photo sizes, thumbnails, maps via `upload.getWebFile`); the bridge sets
  `MessageItem.media_view`/`grouped_id`, pictures go through the file thread
  (`Command::LoadMedia` -> `Update::MediaImage`, decoded to at most 1024 px). The UI is
  `ui/media.rs` (`Plan` per tdesktop view, `album_of` + `layout_media_group` for albums,
  `isolated_emoji` for large emoji, the animated emoji set `LoadAnimatedEmoji`);
  `render_bubble` places it (bubble-less media, `info_over` pills). Stickers are custom
  emoji (documents registered in the bridge's `KNOWN_DOCS`). Pictures are cropped with
  GPUI patch 5 `paint_image_cropped`. Never use negative margins inside list rows: GPUI
  mismeasures the row (shift with `relative().top/left` instead). Demo: Daniel's chat
  (`--open=7`) has every kind.
- Downloads: `tdr_data::auto_download` holds tdesktop's default `AutoDownload` rules
  (what loads by itself, autoplay limits). Documents are asked about with
  `Command::LoadDocument` (answer `Update::DocumentState`; bytes come as
  `Update::MediaProgress`). A `FILE_REFERENCE_*` error refetches the message
  (`Command::RefreshFileReference`, `Sync::fetch_messages`) and retries once.
  `tdr probe media` downloads Saved Messages' pictures (kinds, sizes, errors only).
- Video playback: `video.rs` (`Player`: a decoding thread a few frames ahead, the
  window repaints when the next frame is due, replaced frames leave the atlas in
  `drop_replaced`), `tdr_webm::Reader` (MP4/H.264 via Media Foundation's source
  reader, `open_source` reads a `tdr_webm::Source` through our own `IStream`;
  test clip `crates/webm/tests/data/test.mp4`, also played by every demo video).
  Videos and round videos stream (`stream::StreamFile`: 512 KB parts, the part a
  read waits for first; `Command::StreamVideo` -> `Update::VideoStream`, the
  download is `bridge::spawn_stream_download`); GIFs download whole first.
  `MediaUi::video_frame` starts players for what autoplays. Demo: Daniel's video
  streams for 7 s, its GIF downloads for 7 s.
- Media time pills follow `needInfoDisplay` (hover via `MediaUi.hovered`, set by
  the message row's `on_hover`). Custom-emoji-only texts are `Plan::CustomEmoji`.
  Text bubbles shrink to `rich_text::Layout::real_width` (`narrowed`).
- Chat list previews: `bridge::last_line_of` (`toPreview`), `PreviewImage` minis
  drawn by `MainView::preview_mini`; `render_last_line` draws every row's line.
- About box: `ui/kira.rs` (picture and draggable apple); demo `--about` opens it.
- The product is "NaomiRust Desktop" (`APP_NAME`, exe `naomirust-desktop`); icons in
  `assets/icons` are made from `app-icon.png` (the author's logo), the tray icon is
  the tdesktop plane in the apple's red (`tray.rs`).
- The day background is drawn once for the display's size and pinned to the
  window's top left (`MainView::day_background`): resizing never stretches it.
- The message list keeps its top message by id across updates (`update_list`);
  an album is drawn at its last message with its first message's info.
- About's apple (`ui/kira.rs`): cut by an alpha flood fill, held by its stem's tip
  (`STEM_TIP`), a pendulum while held; turned images cached per degree.
- Bubble widths follow `performCountOptimalSize`: with media in a bubble only the
  text, reactions, comments and the media count; photos, videos and albums set
  it (`MainView::media_bubble_width`). Reactions of media with the time over it
  go under the bubble (`reactions_outside`); unwrapped posts with comments get
  the round button (`right_comments`). `invert_media` puts captions above.
- Rich messages (`rich_message`, articles): `tdr_data::rich::flatten` is the plain
  text for previews (`MessageInfo.rich_text`, the first photo in `media::of_message`),
  `rich::article` the bubble's text: every paragraph has an `EntityKind::Block` (style,
  gap, list depth, marker), pictures and buttons stand for an `OBJECT` character.
  `rich_text` lays the blocks out (a line has its own height), `ui/article.rs` draws the
  objects over it. One-line previews of an item's text go through
  `bridge::without_objects`. Demo: the last post of `--open=4`.
- Links that ask first ("Open this link?"): rules in `links.rs`, `Link::HiddenUrl`,
  `open_hidden_url` (`ui/message_text.rs`), the box `LayerBox::OpenLink`.
- Unread counters: `AccountState::menu_count` (accounts), forums by their topics
  (`forum_unread`). `tdr probe folders` compares them (counts only).
- Floating dates are drawn over the list by `ui/dates.rs`, like the userpics.
- The three switches of 12-29 in `app_settings`: `menu_skips_muted`,
  `open_links_silently` (both off), `show_download_sizes` (on; off is tdesktop's look).
- Link previews open their URL on click (`MainView::me` gives media handlers
  the view). New tdesktop icons: add them to `upstream/upstream.lock.toml`
  (path, upstream path, sha256) and `assets/tdesktop-icons`.
- Our own settings: `app_settings.rs` (`data/naomirust.txt`, demo `naomirust-demo.txt`),
  shown under "NaomiRust Settings" (`Page::Naomi`, `naomi_content`, each row
  with a tooltip `SettingTip`). Settings pages are a stack (`Layers::pages`,
  `layers::Page`: Main, Naomi, Calls, Premium), opened by `open_settings_page`
  and sliding in `settings_pages`. Demo: `--settings` /
  `--settings=naomi|calls|premium` open Settings / that page. The drafts fix is
  switched through `tdr_data::KEEP_LOCAL_DRAFTS` (off by default).
- `one_line` takes its parent's width: inside a flex row give it a width.
- Unwrapped media (stickers, round videos) draw no name; their forward and reply
  sit in a service panel beside them (`side_panel`), the right action after the
  time (`action_left`). Replies carry a 32 px picture (`ReplyLine.image`).
  Group badges: `MessageItem.badge` (admins from `bridge::load_admins`).
- `MediaUi::stream_frame` plays any streamed video file (also our profile
  photo's video in Settings, `Command::LoadVideoUserpic`).
- Calls are `media::Plan::Call` (`MessageItem.call`, `bridge::call_line`), no
  bottom info. Pinned: `ui/pinned_bar.rs` (`Update::Pinned`, `Command::Pin`,
  `LayerBox::Pin`). Send as: `ui/send_as_box.rs` (`Update::SendAs`,
  `Sync::send_as` used by `send_text`). Bot buttons: `describe::Markup`,
  `ui/bot_keyboard.rs` (inline under the bubble, reply keyboard under the field).
  Chat wallpapers: `Sync::chat_wallpaper` -> `Update::Wallpaper` ->
  `wallpaper::render_chat` (`MainView::chat_background`). Replies chat:
  `bridge::REPLIES_ID`, `DialogItem.is_replies`. Forum badges count unread
  topics (`bridge::FORUM_UNREAD`, `preload_forums`). New messages slide in
  (`MainView::item_reveal`). Demo: Daniel (`--open=7`) has calls, bot buttons
  and a wallpaper; Alice (`--open=1`) has pinned messages.
- Updates the cache patches in place (`patch_message` in `tdr-data`): read
  contents, views/forwards/comments, pins, reactions. Online status is
  `bridge::Online` (`Command::WindowActive` from `MainView::render`); an open
  channel is polled by `Sync::poll_channel`; shown posts go to
  `Command::ViewMessages`; threads are read with `Command::ReadThread`.
- Opening a chat shows the cache first through the `cache reader` thread
  (`Storage::open_reader`, `spawn_cache_reader`): history, pinned
  (`tdr_data::cached_pinned`) and background (`cached_wallpaper`).
- `peers.members` (schema 11) keeps a channel's member count: most channel objects come
  without it (`COALESCE` in `put_peer`), so never read the count from the blob alone.
- Unread reactions: `dialogs.unread_reactions` (schema 10), patched by
  `updateMessageReactions` (`describe::reactions_unread`), read by
  `Sync::read_message_contents` (`Command::ReadContents` from `scan_visible`);
  the list comes from `Sync::unread_reactions` (`Update::UnreadReactions`), the
  corner button is `render_unread_reactions_button`. A deleted top message
  falls back to the previous cached one (`Writer::fix_deleted_top`) or
  `Applied::lost_tops` reloads the entry.
- Sending: `ui/send_flight.rs` (the text flies from the field,
  `MessageSendingTextFlight`), drawn at the window root. Sent text shows at
  once as a local echo (negative id, `MessageItem.sending` clock,
  `echo_sent`/`merge_pending`). Reveals keep the list at its end and grow the
  new messages' slots (`reveal_clip`, `reveal_heights`): never scroll from an
  absolute offset, and never trust `bounds_for_item` while the list is stuck
  past its end (it reports items above the top). List placeholders:
  `ui/skeleton.rs` (`list_loading`, `list_appear`). Forum topics are cached in
  `meta` (`tdr_data::cached_topics`, shown by the cache reader's
  `CacheJob::Forum`).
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
- Telegram Premium (`ui/premium.rs`): the collapsing top bar `premium_cover`, the options
  with prices (`tdr_data::premium`, amounts by `currency.rs`), feature rows that are not
  buttons (the author's decision), the button opens and starts the Premium bot
  (`Command::OpenPremiumBot`; never press it on the real account in checks).
  `tdr probe premium` prints the prices.
  Every offer of Premium calls `MainView::show_premium` (never tdesktop's
  `ShowPremiumPreviewBox`); toasts with a "Telegram Premium" link are
  `show_premium_toast` (`toast::Toast::rich`).
- Bot buttons: `BotButton.color`/`icon` (`keyboardButtonStyle`),
  `bot_keyboard::button_label`. Invoices are `Plan::Card` with `boxed: false`.
- The pinned bar follows the message at the list's bottom edge
  (`MainView::scan_visible` -> `track_pinned`); `show_message` scrolls to a
  message with the animation (GPUI patch 7 gives bounds above the top).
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
- GPUI: an `absolute()` child without `top`/`left` stays at its place in the flow
  (after its siblings), not at the parent's corner: always give it `top_0().left_0()`
  (the upload cross was unclickable because of this).
- Style menus and boxes of the AI Editor: `ui/ai_compose/tones.rs` (right click on a
  custom style, `LayerBox::AiDeleteTone/AiHotkey/AiPreviewTone`, edit = New Style with
  `editing`, `t.me/addstyle/<slug>` previews, the apply hotkey through the root's
  `capture_key_down`). Tooltips are `ui/important_tooltip.rs` (`ImportantTooltip`).
  Small prefs without their own setting live in `device_settings::pref/set_pref`.
  Demo: `--addstyle=pirate` opens a preview; the demo has Alice's "Pirate" style.
- Round videos get tdesktop's frame overlay plus our NAOMIRUST arc when encoded
  (`round_overlay.rs`, logo frames `round_logo.rs`); check with the ignored test
  `round_overlay::tests::sample_png` (`ROUND_OVERLAY_PNG`).
- A text that was not sent comes back to the field (`MainView::send_failed` in
  `ui/send_flight.rs`, `Command::Send.typed`); `TDR_DEMO_SEND_FAIL=1` makes the demo
  fail every text.
- CI also runs clippy on Linux and macOS: code only Windows uses (Media Foundation,
  WASAPI) needs `#[cfg(windows)]`, callers in `tdr-cli` included.
- Selecting messages: `ui/selection.rs` (`HistoryInner`'s mouse rules; the pure
  `drag_range`/`apply` are tested). Every drawn row reports its bounds with
  `Selection::track(id, Part::..)` (an album's key is its last message); a selected
  bubble is drawn inside `with_selected_colors`, so `palette()` gives the `...Selected`
  colors (`tdr_theme::palette_selected`). The delete and "Forward to..." boxes, editing,
  the forward bar and quotes are `ui/message_actions.rs` over
  `tdr_data::message_actions`. While a message is edited the field's own text lives in
  `Editing.draft`: change it through `set_draft_text`.
- Forward options: `ui/forward_options.rs` (`Forwarding`: the draft over the field, its
  rules and tests; the "Forward Messages" box draws its preview with `render_bubble` on a
  `PaneRef` that is not `live`, ids from `PREVIEW_IDS`). What a chat doesn't take is
  `ChatRights.send` (`describe::SendBans`). The demo's first group takes no voice messages.
- The glow around voice messages being transcribed is off by default
  (`app_settings::transcript_glow`, "Glow while transcribing" in NaomiRust Settings).
- Downloads: `downloads.rs` (the folder `Downloads/NaomiRust Desktop`, names, the store),
  `ui/downloads.rs` (the bar under the chat list, the Downloads window), rows of files, links,
  music and grids are `ui/media_list.rs` (`ListId`), shared with the search's tabs. Demo files go
  to `%TEMP%/naomirust-demo-downloads`.
- Search: `tdr_data::search` (words, highlights, requests), `bridge/search.rs` (state, answers;
  requests are tasks that come back as `Request::Got`), `ui/search.rs` (tabs, rows, menus).
  `render_dialog_row` draws found chats and messages (`RowUse`). A click inside the panel must
  `prevent_default` so that the field keeps the focus: losing it closes the panel unless
  `stays()`. `TDR_SEARCH_CHECK=<file>` runs queries on the real account and prints only counts,
  first letters and times. A chat's server actions: `tdr_data::chat_actions`.
- Search animations: `SearchUi.shown` (the panel comes from above, `search_list_shift` moves
  the chat list down), `SearchUi.slide` (a tab's content leaving; `swap_leaving` puts it in the
  state's place while it is drawn). Lists' thumbnails are `cover_canvas` (cropped, an overlay in
  the same device pixels), messages' pictures `picture_canvas`.
- Stories: `tdr_data::stories` (pure state), `bridge/stories.rs` (`Update::Stories`),
  `ui/stories.rs` (the strip in the search field and open under it, `with_story_ring` for chat
  rows; the archive's strip stands in its header, `StoriesView.hidden`), rings
  `vector::paint_ring`. Nothing opens stories yet. The demo has several;
  `tdr probe stories` loads the real ones, `tdr probe gifts` gifts and posted stories (counts only).
- A chat's userpic is `MainView::chat_userpic` (forums are rounded squares), not `userpic`.
  A new `Area` with a scrollbar must be added to `MainView::dragging`, or it can't be dragged.
- Third-party verification icons: `MainView::verification`, `author_verification`; hidden by
  "Hide Third-Party Verification" in NaomiRust Settings.
- Search in a chat: `ui/search_in.rs` (`SearchUi.in_chat`: place, sender; the From box, the
  calendar), `Scope::InChat`, rows drawn from `FoundItem.sender` while `chat` stays the chat.
  A result or a day opens through `MainView::open_place` (`ui/threads.rs`: a chat or its topic
  around a message). `assets/animations/search.tgs` is our edited lens, not tdesktop's copy.
- Search places are `search_in::Place` (a topic, one post's comments, the chat, "My Messages",
  the archive) plus the tags of Saved Messages; the bridge's `Scope` follows them. Posts search
  (`Scope::Posts`, Premium) never pays Stars and has about ten free searches a day: don't spend
  them in checks. A found message's word is highlighted by `found_part` (`highlight_query`).
- The chat's calendar (`CalendarBox` in `ui/search_in.rs`): day pictures come by month
  (`Request::Days`), the month and year picker is `LayerBox::CalendarMonth` (`Drum`).
- Spelling: `spelling.rs` (Windows' `ISpellChecker` on its own COM thread), the field's side is
  `text_input::Spelling` (`enable_spelling`), the menu `ui/menus.rs` (`spelling_entries`).
  "Add to Dictionary" changes the user's Windows dictionary: never press it in demo checks.
- Up in the empty message field edits the last message (`EmptyArrow`, `empty_field_arrow`).
- "News" in the main menu is a stub for Premium accounts (`RowAction::News`), hidden by
  `app_settings::hide_news`. The second demo account (`--accounts`) has Premium.
- Focus as in tdesktop: `ui/focus.rs` (`setInnerFocus`: the field has the caret whenever
  nothing else needs it; `keep_focus_layer` keeps it on clicks; `StrayInput` gives typed
  text to the field, `stray_key` Up / PageUp / arrows to the chat). Carets are hidden under menus and in an
  inactive window (`text_input::hide_carets`).
- "typing..." and the like: `tdr_data::UserAction` -> `Update::SendAction` ->
  `ui/send_action.rs` (texts and animations, in the chat list and the header). Demo: `--typing`.
- Userpics beside messages float (`ui/userpics.rs`, `enumerateUserpics`): rows only say where
  they stand (`userpic_slots`), a canvas over the list draws them. A copy of a row outside the
  open list (slides, previews) draws its own.
- A reply's box is `ui/reply_box.rs` (`layout` for a width, then `render_reply_box` with a
  `ReplyLook`); media without a bubble has its forward and reply in `Surrounding`, beside it or
  over it. A userpic takes nothing from the bubble's width (`countGeometry`). Reactions outside
  of a bubble have service colors (`in_bubble`). Demo: `--replies --open=7` (the Replies chat).
- Bot keyboards (`ui/bot_keyboard.rs`) follow `ReplyKeyboard`'s geometry; messages with inline
  buttons have no tail and small bottom corners.
- Animated images drawn by the CPU: `ui/premium_fx.rs` (the 3D star, particles of the
  Premium cover, the settings rows, Cocoon) and `ui/dictation_header.rs`; a frame goes
  through `vector::paint_animated(key, ..)`, which replaces the key's last image.
- A click on a date opens the calendar (`ui/dates.rs`), the middle button autoscrolls
  (`ui/autoscroll.rs`), Ctrl+Tab is `ui/chat_switch.rs` (needs two chats opened in the
  session; Ctrl going up reaches it through the root's `on_modifiers_changed`), a right
  click beside a bubble goes to its row (`selection.rs`, `row_at`).
- "Share to" (`ui/share_box.rs`) opens only from the round button beside a channel post.
- Downloaded files are shared by the accounts (`file_cache.rs`, `app_settings::share_files`,
  on by default).
- Right to left text: GPUI patch 10 places such glyphs (`LineLayout::parts`, `width_before`);
  a paragraph's direction is `ShapedParagraph::rtl` (its first letter, or the article's `rtl`),
  positions on its lines come from `rich_text/bidi.rs` (`spans`, `caret`): never subtract two
  `x_for_index` of a line that may be bidirectional. Demo: `--open=4 --article=rtl`.
- Formulas: `tdr-math` (tdesktop's `tmath`, TeX fonts in `assets/math`), `formula.rs` (laid out
  once per size, a number per TeX source). In a line it is an `OBJECT` with
  `EntityKind::Math`, widened by `set_advances`, on its own `Object::Formula`. Demo:
  `--open=4 --article=math`; pictures: the ignored test `sample_png` (`FORMULA_PNG=<dir>`).
- Invoices: `Plan::Card.status` (a pill over the picture); pictures of bots' servers are
  `FileLoc::Web`. `tdr probe invoices` loads the cached ones (sizes only).
- An image drawn larger than its size shows an edge (GPUI samples its atlas neighbours): put
  it into a pixmap first (`icons::tinted_pixmap`).
- The chat list is our own virtual list with rows of several heights (`ui/chat_rows.rs`:
  `ListRow`, `list_rows`, `chat_row_place`): never multiply by one row height. A forum's row has
  the recent topics and a "jump" panel (`DialogItem.extra`: `RowExtra`), a bot's with a mini app
  the "Open" button (`open_mini_app` is a stub).
- Communities: `tdr_data::community`, `bridge/community.rs` (`grouped` makes one row of a
  collapsed one, `CommunityView`), `ui/community.rs` (its list in place of the chats, its box, the
  service card). Demo: `--community` (one row), "Telegram Tips" belongs to it.
  Grouping is only a view (`community::Groups`): the server keeps the flag and each chat's
  archive state. Row flags for menus are in `RowExtra` (`grouped`, `archived`, ...), the
  menu of the list's rows is `open_row_menu`. Don't toggle "Show as One Chat" on the real
  account in checks: it changes the server's state.
- Search in a forum or a topic is a field sliding into the topics column's bar
  (`topic_search_shown`, `slide_topic_search`); a whole forum shows its topics until
  something is typed. The narrow list's background and the bar at the forum's row follow
  `forum_shown_now` (`list_bg`, `render_topics_bar`).
- Bot commands ("Menu" without an app, a typed "/"): `ui/bot_commands.rs`; the field hands
  its keys over through `Suggest::list_keys` while `list_open`.
- Deleted messages fall apart (`ui/dissolve.rs`): `Update::Deleted` names them before the list
  without them comes; rows are captured with GPUI patch 11, so what a row paints must stay inside
  `note_painted`. Texts sent by bot keyboards get a local echo like typed ones.
- `MainView::rows_view` (`chat_rows::RowsView`) overrides how list rows are drawn (narrow, height
  ratio) for a copy of the list: the strip beside sliding topics, the archive's snapshot. Set it
  only around such a call and reset it; `narrow()` and `list_bg()` read it.
- The archive or a community over the list is `MainView::sub_list`; its bar's arrow is `bar_back`.
  A search in a bar (forum, topic, community) is `bar_searched`, the field slides by
  `topic_search_shown`. The demo's archive has "Archived Forum".
- A bar's back arrow is `bar_back` (hover color, ripple, counter): use it for every bar.
  Single-line fields (`set_single_line`) never wrap: they scroll sideways (`scroll_x`).
- Interface scale (`ui/interface_scale.rs`, `app_settings::interface_scale`, 0 is the display's):
  it is the window's scale factor (GPUI patch 12, `gpui::set_interface_scale`), so nothing in the
  UI may assume 1.25 or ask the display for its scale. A new scale is taken without a restart:
  cache measured sizes with the scale in their key, or reset them in `MainView::scale_changed`.
  Demo: `--scale=N` (percent). Chats without bubbles ("Plain") will not be ported.
- Profiles: `tdr_data::profile` (parsing, counts, members), `bridge/profile.rs` (`Command::Profile`,
  `Update::Profile`), `ui/info.rs` (`InfoUi`: a stack of `InfoPage` in the layer and in the third
  column, `Place`), `ui/info/header.rs` (the folding cover), `body.rs` (details, media, actions),
  `people.rs` (members, chats). A click on a name goes through `MainView::show_peer`
  (`PeerClickHandler`'s rules), "View profile" through `show_peer_info`. Tell people from chats by
  `item.kind`, not by the key: the demo's groups have user keys.
- `demo.ps1` needs `--demo` in its arguments: without it the exe opens the user's real account
  (it happened once). The script refuses to start then; keep that check in new scripts.
- Media lists of a profile: sections and grids are pure functions in `ui/media_list/sections.rs`;
  the polls page is real bubbles (`ui/info/polls.rs`, `render_message_wide`), the "⋮" menus of pages
  are `ListAct`, a list opened at a day loads both ways (`MediaPage`).
- Gifts: `tdr_data::gifts` (also the posted stories, and the rules of the filter), the page and the
  pinned ones round the userpic `ui/info/gifts.rs`, the boxes `ui/info/gift_box.rs` (`GiftBox`:
  the gift, its value, traits, the short profile of its owner; the last three go back to the gift).
  A gift's pictures are documents given to `know_document`. Nothing is ever bought.
  Demo: Alice (`--open=1`) has gifts and posts, the channel (`--open=4`) one gift.
- Profiles are read and asked for by their own thread (`bridge/profile/reader.rs`, `takes` says which
  requests), beside the data loop; the server's shared-media counters are wrong for polls, their
  count comes from a search. Placeholders: `ui/info/skeleton.rs`. Bought numbers and usernames,
  the wallet and the rating: `ui/info/nft.rs`, `wallet.rs`, `rating.rs`, `pills.rs`; QR code: `qr.rs`; songs: `music.rs`.
- Polls: `tdr_data::polls`, `bridge/polls.rs` (a poll by its id with all its messages), `ui/polls.rs`
  (`PollPlan`: what is shown and allowed, its layout is shared by the height and the drawing;
  `PollsUi.now` is newer than the messages), the results page `ui/info/poll_results.rs`. Messages of a
  profile's lists (polls, "Saved messages") are `ui/info/polls.rs`. Never vote in real polls in
  checks. Demo: Daniel (`--open=7`) has four polls, a quiz among them.
- Don't send a file of tens of kilobytes through a shell heredoc: it hangs. Use the Write tool.
- QR code box: `ui/info/qr.rs` (layers drawn by the CPU, everything in device pixels: the scale is
  `scale::get()`, never `lg(1.)`, which is rounded to a whole pixel), `qr/colors.rs`, `qr/field.rs`; the
  theme is `Profile.share_theme`. Demo: Alice has a gift theme, Daniel an emoji one.
- GRAM card: `ui/info/wallet.rs` (`WalletFx`: the blurred window behind, the clock), `wallet/card.rs`
  (the card as one picture), `wallet/motion.rs` (out of the balance's pill and back). It is a layer that
  dims by itself (`Layers::wallet_drawn`). Its pictures: the test `a_card_is_drawn` (`WALLET_PNG=<dir>`).
- "Saved messages" of a profile open as a thread of Saved Messages (`ThreadKind::Saved`,
  `open_saved_from`). "My Account" in Settings is `InfoPage::Mine`. Texts with links in profile boxes are
  `ui/info/words.rs`.
- The server's English texts differ from tdesktop's `lang.strings` here and there and the original shows
  the server's: `tdr probe strings` lists them, use the server's in the code.
- A page of the info box with real bubbles draws them on a `PaneRef` with `page`; info toasts with an icon
  are `Toast::info`.
- A server date on screen goes through `present::local` (the server clock's offset), never
  `Local.timestamp_opt`.
- Saved Messages by chats: `tdr_data::saved::sublists`, the window `InfoPage::Saved` (`saved_body`,
  rows are `RowUse::Sublist`), "My Notes" is our own key, "Author Hidden" is `HIDDEN_AUTHOR_ID` (nobody's
  profile: its title shows a toast). `is_saved_root` tells such a thread from real ones: its messages keep
  "Go to original". `tdr probe saved-chats` counts them.
- Replies have no profile: their info is "Shared media" (`shared_media_page`), whose list begins
  `above_media` under the page's top; subtract it wherever a media list meets the page's scroll.
- A layer's round corners clip nothing in GPUI: whatever has a background at its edge is rounded by itself.
- `PollPlan.info` is the room of the time at the bubble's corner, set by `render_message` once it is known.
- Gifts for sale: `gifts::Resale`, prices are `gifts.rs`'s `price_text`; a gift is opened by its slug with
  `ask_gift`. `box_divider_bg` is the gifts page's background, `box_bg` its text at the bottom.
- Messages about gifts: `tdr_data::gift_message` (parsing), `bridge/gift_message.rs` (texts with marked
  names, `GiftCard`), `ui/gift_card.rs` (cards, the box of Stars). Demo: `--gifts --open=1`.
- Emoji statuses: `ui/status_panel.rs` (`status_spot` over our own status, the panel, the box about
  another's). Never change the status on the real account in checks. Demo: `--accounts` (the second has
  Premium).
- The color given to `custom_emoji::paint_still_in` loses its alpha: use `with_element_opacity`.
- `render_service_reactions` draws reactions under service messages; whether one takes them is
  `MessagePerms.no_reactions`. Text beside a gift link's picture is narrowed by `narrow_width`.
- Service messages are `MainView::service_text` (over `ui/info/words.rs`, whose links are underlined
  while the mouse is over any of their words): don't put a service text into a plain `div`.
- Stickers and GIFs: `tdr_data::stickers` (lists kept in files and compared by `hash`, requests,
  sending), `bridge/stickers.rs`, the panel's tabs `ui/stickers_panel.rs` and `ui/gifs_panel.rs`, the
  search with groups of both `ui/panel_search.rs`, sending and menus `ui/panel_send.rs`
  (`PanelAct`, `MainView::panel_menu` is what the open menu is for; messages' stickers use it too).
  The emoji panel over a box is `EmojiPanel::boxed`. Sticker sets are shown by `ui/emoji_set_box.rs`.
- Message effects: the strip over the panel's menu is a `StripState` with `effects`, the preview
  `ui/send_effects.rs`. `ui/gif_caption_box.rs` is "Send GIF with caption".
- `tdr probe stickers <set's short name>` loads and searches everything the two tabs show (counts and
  times only). Never send stickers or GIFs, or change favorites, recent ones, sets or saved GIFs on the
  real account in checks.
- Cards put together of parts (giveaways, service messages, greetings): `bridge/card.rs` (data, tested),
  `ui/cards.rs` (drawing, dice, the giveaway's box); `MessageItem.card`. Service actions are
  `tdr_data::service_action` and `bridge/service_message.rs`. Our own stickers (`assets/tdesktop-animations`)
  by name: `local_stickers`. Checklists: `ui/todo.rs`. Demo: `--cards --open=1`.
- `.occlude()` takes the mouse wheel too: what lies over a message uses `block_mouse_except_scroll()`, or the
  history stops scrolling under the mouse.
- What stands over an empty chat (`AboutView`): `bridge/about.rs`, ids `about::is_about`. Demo:
  `--greeting=0|1|2|bot --open=1`.
- A sticker or GIF flies from the panel: `ui/media_flight.rs` (`TDR_SLOW_FLIGHT=ms` slows it down to look at). "Share" of links and pictures:
  `share_box.rs` (`What`), the box under it comes back.
- `tdr probe message-types [seconds]` counts kinds of messages in all chats and which are not drawn
  (names of kinds and counts only). Never send greetings, start bots, toggle checklists or share
  anything on the real account in checks.
- Large missing parts and the order of work on them (for several agents at once): `docs/ROADMAP.md`.
- Link previews made by the server after sending come by `updateWebPage` (`tdr_data::web_pages`); dice are
  `Outgoing::Dice` (a lone emoji of the config's list), their toast is `render_dice_toast`.
- Telegram Stars: `tdr_data::stars` (`Entry`: every kind of transaction, its title and about),
  `bridge/stars.rs`, `ui/stars.rs` (the page, packages, friends, boxes of transactions), `ui/star_chart.rs`
  (the statistics). Affiliate programs: `tdr_data::star_ref`, `ui/star_ref.rs`, hidden by
  `app_settings::hide_affiliate`. Demo: `--settings=stars`. `tdr probe stars` prints counts only. Never buy
  Stars, join or leave programs, or change subscriptions on the real account in checks.
- Updates of the bridge reach `MainView` while `Accounts` is being updated: a handler of an answer
  (`profile_answered` and what it calls) must never read `self.accounts`, it panics.
- A `deferred` element loses the list's mask: `InList` in `ui/corner_reaction.rs` gives it back.
