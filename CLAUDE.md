# Notes for AI assistants

- Rust port of Telegram Desktop (tdesktop). Plan and decisions: `docs/ARCHITECTURE.md`;
  upstream tracking: `docs/UPSTREAM.md`. Docs are in Russian, code and comments in English.
- Workspace members in `Cargo.toml` are listed explicitly: cargo glob patterns fail when
  the checkout path contains `[` / `]` (the author's local folder does). Add new crates there.
- Crate names use the `tdr-` prefix, directories under `crates/` drop it.
- `schema/*.tl` are byte-exact copies from tdesktop; never edit them. Use
  `cargo xtask upstream sync`; `cargo xtask upstream verify` runs in CI.
- Before finishing: `cargo fmt --all`, then clippy (`-D warnings`) and all tests green on GitHub.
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
- Panics are appended to `data/crash.log` (the release build has no console). It may
  contain the user's text: read only the location lines.
- Demo runs keep their window placement in `data/window-demo.txt`, the real app in
  `data/window.txt`. Files that must survive a crash are written with
  `tdr_api::write_atomic`.
- Proven improvements over tdesktop go to `docs/IMPROVEMENTS.md`.
- Builds and full checks run on GitHub, not on this computer: commit, push (`main`, or your
  `claude/**` branch), then in the background `python scripts/ci.py exe` (waits for the client
  and puts it in `target/release`) and `python scripts/ci.py wait` (all checks, prints the
  errors). For compile errors while writing: push and `python scripts/ci.py check` (clippy
  alone, the quickest). Nothing is compiled here, `cargo check` included, only `cargo fmt`;
  if GitHub is down, one at a time: `python scripts/turn.py build <command>`. Demo runs go
  through `python scripts/turn.py demo`.
- The artifacts of the public repository carry the API credentials and are encrypted with
  `TDR_ARTIFACT_KEY` (`.env` and the repository's secrets): never upload the client otherwise,
  and never let the credentials into the cache or a log.
- Give the user the path of the built exe (`target/release/naomirust-desktop.exe`)
  after each build: they test it directly instead of rebuilding.
- PowerShell paths with `[` `]` (this folder) need `-LiteralPath`; copy files with bash.
- CI also runs clippy on Linux and macOS: code only Windows uses (Media Foundation,
  WASAPI) needs `#[cfg(windows)]`, callers in `tdr-cli` included.
- Don't send a file of tens of kilobytes through a shell heredoc: it hangs. Use the Write tool.
- The server's English texts differ from tdesktop's `lang.strings` here and there and the original shows
  the server's: `tdr probe strings` lists them, use the server's in the code.
- Updates of the bridge reach `MainView` while `Accounts` is being updated: a handler of an answer
  (`profile_answered` and what it calls) must never read `self.accounts`, it panics.

## Never on the user's real account

The checks are made in the demo, or by reading and counting. Without the user's word, on the
real account nothing is sent, started, bought, joined, left, voted for, reacted to, pinned,
muted, shared or changed (statuses, favorites, sets, programs, subscriptions, "Show as One
Chat"); posts search has about ten free searches a day: don't spend them. Nothing private (names,
texts) goes into output, docs, tests or commits.

## Parts

What is known about a part stands in its own file. Read the files of the parts you touch (and
`gpui` and `demo` for any UI work) before changing them; write what you learn there, not here.
Decisions of a part go to the end of its file as well ("## Решения", in Russian, with the date).

| File | About |
|---|---|
| [gpui](docs/parts/gpui.md) | GPUI: what to avoid and how to draw |
| [demo](docs/parts/demo.md) | Demo, checks and probes |
| [window](docs/parts/window.md) | Window, layers, menus, settings |
| [chat-list](docs/parts/chat-list.md) | Chat list, folders, archive, communities, forums |
| [messages](docs/parts/messages.md) | Messages and the history |
| [field](docs/parts/field.md) | The message field and sending |
| [media](docs/parts/media.md) | Media, files, downloads |
| [media-view](docs/parts/media-view.md) | The photo and video viewer |
| [send-files](docs/parts/send-files.md) | Sending files and media |
| [emoji](docs/parts/emoji.md) | Emoji, stickers, GIFs, reactions, effects |
| [voice](docs/parts/voice.md) | Voice messages: recording, recognition, the AI Editor |
| [audio](docs/parts/audio.md) | Sound: playing voice messages, music and videos |
| [search](docs/parts/search.md) | Search and the calendar |
| [profiles](docs/parts/profiles.md) | Profiles and Saved Messages |
| [gifts-stars](docs/parts/gifts-stars.md) | Gifts, Stars, Premium, invoices |
| [bots-polls](docs/parts/bots-polls.md) | Bots and polls |
| [stories](docs/parts/stories.md) | Stories |

## Adding a part

Several agents work at once: what is yours lives in your own files, and a shared file gets a line.
Put the line beside its neighbours of the same kind, not at the end of the list.

| What | Your file | The shared line |
|---|---|---|
| Requests and answers | `crates/app/src/bridge/<part>.rs`: `Request`, `Answer`, the handler, the demo's data | one variant in `bridge/command.rs` and `bridge/update.rs`, one arm in `bridge/data_loop.rs`, `bridge/demo.rs` and `ui/updates.rs` (`bridge/stars.rs` is the example) |
| State | `crates/app/src/ui/<part>.rs`: a struct with `Default` | one field in `MainView` (`ui.rs`) and its `Default::default()` |
| Boxes | an enum `<Part>Layer` with its `render_<part>_layer` (and `under`: what it goes back to) | one variant and one arm in `ui/layers.rs` |
| Menu items | an enum `<Part>Act` with its handler | one variant in `popup_menu.rs`, one arm in `ui/menus.rs` |
| A page of Settings | its content | a variant of `Page` and its arms in `ui/settings.rs` |
| Icons | | one line in `icons/table.rs`; files come with `python scripts/icons.py <name>...` |
| Requests to the server | `crates/data/src/<part>.rs` | one `pub mod` |
| Updates in the cache | | an arm of `apply_update` (`crates/data/src/apply.rs`) |
| Probes | `crates/cli/src/probe_<part>.rs` | one `mod`, one arm and a line of `USAGE` |

`ui.rs`, `bridge.rs`, `tdr-data/src/lib.rs` and `tdr-cli/src/main.rs` hold only what everything
needs: don't add code of a part there. Large files are cut by the same rule: a module beside them.
