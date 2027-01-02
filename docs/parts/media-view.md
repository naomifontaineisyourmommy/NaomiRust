# The media viewer

`ui/media_view.rs` (state, mouse, keys, actions), `ui/media_view/view.rs` (drawing),
`geometry.rs` (fitting, zoom, drag, turning), `thumbs.rs` (the album's row), `items.rs`
(what is paged through), `controls.rs` (the bar under a video), `movie.rs` (the video
itself), `film.rs` (the file that plays and its `Movie`, common to the viewer and picture in picture),
`speed.rs` (speed, quality menu, the held boost), `pip.rs` and `pip_place.rs` (picture in picture), `quality.rs` (which file plays),
`clipboard.rs`; `bridge/media_view.rs`, `tdr_data::media_view`.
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
  known. Photos of one message (paid media, an invoice's, a preview's) have no feed.
- Lists (a profile's media, what was found) open through `media_row_act` -> `open_found_media`:
  one item, its neighbours come from the server. Photos with videos and GIFs are separate feeds
  (`media_view::Kind`, as `sharedMediaType`).
- Profile photos (`Feed::Portraits`, from the cover's userpic): a user's from
  `photos.getUserPhotos`, the newest first, all in the row under the shown one; a group's or a
  channel's from the messages about them (`ChatPhotos`), the oldest first. Such an `Item` has no
  `message`; a user's has the id 0 and they differ by `part`. `part == usize::MAX`: the shown
  photo is not in the server's list (set by us, or public only).
- A link's preview: its photo opens the link (`WebPage::replaceAttachLink`), unless the preview
  has no texts; its GIF opens the viewer. The picture's click and the preview's both fire:
  `MediaUi::page_taken` tells the second one that the first did its work.
- A GIF plays through `video::Player::advance`, which neither asks the main window to repaint
  nor drops frames from its atlas (`frame` does both). Its file is the chat's stream if it plays
  there (`playing_file`), else `Command::StreamVideo`, whose answer goes to both.
- A video (`Movie`): the pictures are decoded on a thread of its own and shown by the clock of
  its sound, `tdr_audio::Player`; a file without a sound track gets a silent clock once the sound
  failed to open. `playing` is what the user wants, `held` is the clock waiting for pictures
  (a seek, the download). A seek clears the queue and sets `State::seek`; the decoder starts at
  the keyframe before it and passes over pictures up to the last one not later than asked for.
  A read given up for a seek spoils the Media Foundation reader: it is opened anew.
- The bar (`Places`) is hit-tested with the rest in `view::Places`. It always shows, but over a
  full screen video (`full_video`, `Geometry::whole`) it hides with the mouse. A video's frames
  are turned as they are painted (`paint_image_turned`), not on the CPU.
- A video made by the server in other qualities has them in `DocRef::qualities`. `Film::chosen`
  is the file that plays, `Film::sent` the item's own key. `set_quality` starts another `Movie`
  from the same place, the last frame (`Film::before`) stays until its first one. "Auto" starts
  in 480p and is switched by `quality::switch` from the speed of the download
  (`follow_speed`); a video that is here already plays as it was sent.
- The speed menu is not a `PopupMenu`: it opens by hovering its button, has a line to drag and
  is hit-tested as `Over::SpeedMenu`. It goes 300 ms after the mouse left it. Space or the mouse
  held for 200 ms on the video plays it twice as fast (`Boost`); a short space pauses when it
  goes up, not down.
- Picture in picture (`Pip`) is one more window, `MediaViewUi::pip`; `in_pip` is its
  `in_media_view`. The `Film` with its `Movie` goes there and back whole (`Opening::going`), so
  nothing is opened anew; its clock stops being exclusive there and is again in the viewer
  (`Movie::set_exclusive`, asked for with every frame). The viewer's video and the music
  pause each other, picture in picture plays beside them, as in the original.
  `pip::instead()` (`_showAsPip`) stays after the window is closed: every next video opens so
  until one is enlarged. The window goes with its message, with the account and when the file
  can't be played.
- Its place is counted in device pixels of the screen (`pip_place::Frame`, no I/O, tested) and
  kept in `data/media-pip.txt` (`media-pip-demo.txt`). The window is the video with the shadow's
  padding; sides at the screen's edge have neither padding nor round corners.
- `SetWindowPos` of a GPUI window must run outside of the app's update (`cx.spawn`), or the
  messages it sends back are lost and the window keeps drawing in its old size. Without a
  `titlebar` GPUI keeps a strip of the window's sides for itself: the window has one and then
  drops the style `WS_CAPTION`. It is shown by `SetWindowPos` without activation.
- A streamed file keeps its parts in the file cache by itself (`PicJob::StreamPart`).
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
  second) loads for 2 seconds. A person has eight profile photos, coming by five, a chat three
  (`demo_portraits`); every GIF and video is the
  test pattern (the chat's video 520, or its 480p one 5202, comes after 7 seconds; 5204 has no other qualities, so
  its menu offers speeds; it is `phone.mp4`, `sound.mp4` marked as turned, and plays from the disk
  (`data/demo-phone.mp4`): `sound.mp4`, twenty seconds with a
  clock in the picture and a tone, silent in the demo). In `scripts/demo.ps1` the step `screen` makes coordinates and
  shots those of the whole screen.

## Решения

- 2027-01-02. Просмотрщик — отдельное окно, как в оригинале, а не слой главного: его можно
  свернуть, развернуть и оставить рядом с чатом.
- 2027-01-02. Длинная подпись прокручивается колесом: в оригинале она обрезается на четверти
  высоты окна, дальше текст не прочитать.
- 2027-01-02. «Save As...» сохраняет то же фото, что и кнопка загрузки; рисование поверх фото,
  распознавание текста и «Create Sticker» отложены (`BACKLOG.md`).
- 2027-01-02. «Картинка в картинке» звучит вместе с музыкой и голосовыми, как в оригинале; видео в
  самом просмотрщике и проигрыватель останавливают друг друга (в оригинале музыка не
  останавливает видео, но звучать вместе им незачем).
