# The media viewer

`ui/media_view.rs` (state, mouse, keys, actions), `ui/media_view/view.rs` (drawing),
`geometry.rs` (fitting, zoom, drag, turning), `thumbs.rs` (the album's row), `items.rs`
(what is paged through), `clipboard.rs`; `bridge/media_view.rs`, `tdr_data::media_view`.
Ported from `media/view/media_view_overlay_widget.cpp` and `media_view.style`.

- It is a GPUI window of its own (the class `Viewer`), full screen at first, made anew each
  time it opens; the mode and the place of the small window are in `data/media-view.txt`
  (`media-view-demo.txt` for the demo).
- `Viewer` holds `MainView` weakly. What the main view does with it (`in_media_view`) runs while
  the main view is updated: the viewer only stores and asks for a repaint there, it never reads
  the main view. What it asks of the main view goes through `leave` (deferred). A new window is
  drawn at once, so it is opened in `cx.defer` too. Reading the main view in `render` is fine.
- `repaint::*`, `vector::begin_frame` and the atlas clean-ups (`custom_emoji`, `spoiler`) serve
  the main window. Here animations ask `window.request_animation_frame()` or `tick_in`, and a
  replaced image goes to `dropped`, which the next frame takes out of this window's atlas.
- Opening: `media_clicked` -> `open_media_view`. The loaded photos of the chat are shown at once
  (`Feed`); `Request::Around` brings pages of 48 around a message with their number among all
  (`messages.search`, `offset_id_offset`), joined by `items::merge` only when they touch what is
  known. Photos of one message (paid media) have no feed.
- Pictures: the chat's decoded one (1024 px at most), or the blurred inline thumbnail, until
  `Request::Picture` brings the full one (`PhotoRef::large`, as tdesktop shows, not the 2560 px
  size). Three neighbours on each side are kept, others are dropped.
- Geometry is in logical pixels; a picture's pixel is a style pixel (`lg`), as in tdesktop. At
  rest a turned or mirrored picture is an image made so on the CPU; while it turns it is painted
  with `Window::paint_image_turned` (our GPUI patch 13, Windows only: elsewhere it jumps).
  GPUI orders primitives by their straight bounds, so the picture is painted in a layer.
- The mouse is handled at the root by `Places::over`, as `updateOver`; the caption, the row of
  small pictures, the note and the menu are elements that stop the event.
- Demo: Daniel's chat (`--open=7`); 60 older photos exist for the viewer only
  (`bridge::media_view::demo_older`: an album, long captions, small ones), photo 502 (the
  second) loads for 2 seconds. In `scripts/demo.ps1` the step `screen` makes coordinates and
  shots those of the whole screen.

## Решения

- 2027-01-02. Просмотрщик — отдельное окно, как в оригинале, а не слой главного: его можно
  свернуть, развернуть и оставить рядом с чатом.
- 2027-01-02. Длинная подпись прокручивается колесом: в оригинале она обрезается на четверти
  высоты окна, дальше текст не прочитать.
- 2027-01-02. «Save As...» сохраняет то же фото, что и кнопка загрузки; рисование поверх фото,
  распознавание текста и «Create Sticker» отложены (`BACKLOG.md`).
