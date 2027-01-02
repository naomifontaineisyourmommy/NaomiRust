# Sending files and media

`crates/attach` (`tdr-attach`), `tdr_data::send_files`. A port of `ui/chat/attach`,
`storage/storage_media_prepare`, `storage/localimageloader`, `storage/file_upload`.

- `tdr-attach` is everything that neither draws nor talks to the server, so it is checked
  without building GPUI (`cargo test -p tdr-attach`): `list` (`PreparedFile`, `SendFilesWay`,
  `groups` = `GroupRanges`, which options the box has), `restrict` (what a chat doesn't take,
  from `describe::SendBans`), `mime`, `photo` (reading, scaling, JPEG, thumbnails), `prepare`
  (`prepare_file` / `prepare_content` when a file is chosen, `outgoing` when it is sent).
- A chosen picture is not kept in memory, unlike in tdesktop (ten phone photos take half a
  gigabyte there): only its preview is, `outgoing` reads the file again. A file may be gone or
  changed by then: `outgoing` returns an error, `upload` notices a file that became shorter.
- `prepare_file`, `prepare_content` and `outgoing` decode and encode: never on the window's thread.
- Photos: at most 1280 px (2560 "in high quality"), JPEG of quality 87. A small enough JPEG
  that needs no turning goes as it is, but without EXIF, XMP, comments and what follows its end
  (`without_metadata`): where it was taken never leaves with a photo. Sent as a file it is untouched.
- A document's thumbnail is uploaded only when the server can't make it
  (`FileThumbnailUploadRequired`: over 5 MB or a type it doesn't know).
- Uploading (`send_files::upload`) reads the disk part by part, parts as in
  `Uploader::Entry::setDocSize`, about 512 KB in flight; dropping its future cancels it.
  `upload_file` (voice messages, the QR code) goes through it.
- Albums: every file is uploaded, then given to `upload_album_media` (`messages.uploadMedia`), then
  all go in one `Sync::send_files` (`messages.sendMultiMedia`). One file is `messages.sendMedia`.
  `Sent.ids` ties messages to their local copies by `random_id`.
- `nosound_video` is set for every video of an album: without it the server makes a GIF of a
  silent one and the album falls apart.
- `bridge/send_files.rs` is the uploader: a queue of messages and albums, one uploaded at a time
  by a task beside the data loop, which then gives `Request::Uploaded` back to the loop, and the
  loop sends it: what was chosen first is sent first. The demo goes through the same queue and
  really encodes the files, only its uploading is made up.
- A part is known by its `key` (the local copy's file: progress, cancel) and its `random_id`
  (its message). `Answer::Sent` comes before the history with the messages, `merge_pending`
  then puts each in the place of its copy (`SendFilesUi::echo`), never by comparing texts.
- A local copy's picture is the box's preview, put straight into `MediaUi::pictures` (`upload_started`);
  the server's message takes it over (`take_picture`), so nothing blinks or is downloaded.
  It can't be loaded again, so `flush_media` keeps it while the file is uploaded.
- The box (`ui/send_files.rs`) is taken out of `MainView` while it is drawn
  (`render_send_files_layer`): helpers called from there don't see `send_files.open`.
- The message field keeps its text under the open box: a crash or a closed box loses nothing.
- The caption field with its emoji button is `render_caption_field`, shared with the GIF box.
- A check in the demo: click the attach button and type into the system's dialog (it belongs to
  the demo's process, so the guard lets it): first `text` the folder and Enter, then the names,
  `"a.jpg" "b.jpg"`, and Enter. The dialog's line takes 260 characters and starts in Documents
  every time. A file over 2 GB is made sparse (`fsutil sparse setflag`, then truncated).
- The box moves when its content changes: take the next click's place from a fresh shot.

## Решения

- 02.01.2027. Подготовка файлов вынесена в отдельный крейт `tdr-attach`: её тесты не требуют
  сборки GPUI.
- 02.01.2027. Из фото вырезаются метаданные (место съёмки, камера). Оригинал оставляет их в
  прогрессивных JPEG.
- 02.01.2027. Анимированная картинка в чат, где запрещены GIF, не отправляется сразу. Оригинал
  проверку пропускает, и отказывает уже сервер после загрузки.
- 02.01.2027. Поле сообщения под открытым окном отправки не очищается: текст уходит подписью только
  вместе с файлами, а закрытое окно или сбой ничего не теряют (tdesktop забирает текст сразу).
- 02.01.2027. Копии файлов в ленте узнают свои сообщения по `random_id` из ответа сервера, а не по
  тексту, как у обычных сообщений: одинаковых файлов без подписи может быть много.
