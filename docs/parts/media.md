# Media, files, downloads

`ui/media.rs`, `bridge/files.rs`, `tdr_data::media`, `video.rs`, `stream.rs`.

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
  A file saved on the disk (`StreamFile::open`) is never read whole: each read goes to the
  disk. It may be renamed or deleted while it is open. One cut short fails (`lost()`), which
  the viewer, picture in picture and the player tell (`stream::LOST`); that version of it isn't
  opened again (`BROKEN`), the next play downloads the file.
  `tdr_webm::Reader` gives a phone's video upright: Media Foundation turns it by
  `MF_MT_VIDEO_ROTATION` itself, but the output must be asked for with the sides changed,
  else it is fitted between black stripes.
  `MediaUi::video_frame` starts players for what autoplays. Demo: Daniel's video
  streams for 7 s, its GIF downloads for 7 s.
- Media time pills follow `needInfoDisplay` (hover via `MediaUi.hovered`, set by
  the message row's `on_hover`). Custom-emoji-only texts are `Plan::CustomEmoji`.
  Text bubbles shrink to `rich_text::Layout::real_width` (`narrowed`).
- `MediaUi::stream_frame` plays any streamed video file (also our profile
  photo's video in Settings, `Command::LoadVideoUserpic`).
- Downloads: `downloads.rs` (the folder `Downloads/NaomiRust Desktop`, names, the store),
  `ui/downloads.rs` (the bar under the chat list, the Downloads window), rows of files, links,
  music and grids are `ui/media_list.rs` (`ListId`), shared with the search's tabs. Demo files go
  to `%TEMP%/naomirust-demo-downloads`.
- Downloaded files are shared by the accounts (`file_cache.rs`, `app_settings::share_files`,
  on by default).
