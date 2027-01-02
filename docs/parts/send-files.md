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
  `Uploader::Entry::setDocSize`; dropping its future cancels it. `Window` is how much is in flight:
  from 1 MB, up to 4 while parts are answered within a second, less when they take over three,
  because files share the connection with everything else. A part is repeated after the server's
  own errors and a lost connection (`send_part`).
- Files of an album go one after another by a `Turn`: the next one starts once all parts of the one
  before are on their way (`chooseEntryForNextRequest`), so small ones don't wait for answers.
- Songs (`song.rs`, symphonia: tags, length, cover) and videos (`video.rs`) are read as
  `ReadMediaInformation` does, songs first. A video's first frame comes from `tdr-webm`, Windows
  only: elsewhere videos go as files. Whether it has sound and can be streamed is read from the
  MP4's own boxes. What can't be read goes as a plain file. Media Foundation turns the pictures of
  a phone's video itself but leaves them between black stripes, in the sides of the stored ones
  (`without_stripes`): never turn them again.
- A GIF is a silent MP4 of up to 10 MB that isn't in an album (`PreparedFile::goes_as_gif`): it plays
  in the box and in its copy from a `StreamFile` of its own (`give_stream`).
- The sent document is told where its file is (`PicJob::SentFile`, tdesktop's `setLocation`): it opens
  from there and isn't downloaded. The demo plays what was sent in it (`demo_file`).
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
- Dragged files (`send_files/drop.rs`): GPUI shows them as an active drag of `ExternalPaths`
  (`CF_HDROP` only). `follow_files` hangs on the chat's column and on the box, `render_drop_areas`
  draws over them. GPUI paints nothing when the files leave the window: a canvas listens to
  `FileDropEvent`.
- Pasting: `TextInput::take_files` and `PasteFiles`; `clipboard::read_files` reads `CF_HDROP`, "PNG"
  and `CF_DIB` itself, GPUI joins the files' names without separators and knows no bitmaps.
- The album (`send_files/album.rs`): files change places in `drop_dragged`; whatever changes the files
  or the way must call `SendBox::cancel_drag`, the places are kept by index.
- A spoiler's picture is made of 32 px of the preview (`album::blurred`). For the local copy it
  lies in `MediaUi::blurred` under the key of an inline thumbnail (`blur_ours`).
  A video under one is `hidden_video`: it neither plays nor loads its thumbnail.
- A copy that was not sent stays (`Echo::failed`) with the clock, as in tdesktop, and keeps its place
  by its date; "Delete" drops it here only (ids below zero never go to the server).
- Another account shown: the view is made anew, so `keep_uploads` gives the copies to `Accounts`,
  which applies the updates to them (`KeptUploads::apply`) until `restore_uploads`. New state of an
  upload belongs into `UploadState` and there.
- `Answer::Active` tells `Accounts` that something is uploaded: quitting and logging out ask
  (`ask_stop_uploads`). The tray's "Quit" comes back through `Accounts::quit`.
- In the demo a file called `fail...` isn't sent. Dropping is checked with a small window of another
  process that never takes the focus and starts `DoDragDrop` when it is pressed.
- A message being edited (`send_files/edit.rs`): the same box with `SendBox::edit`, one file and "Save".
  The file goes through the same queue (`Sending::edit`), then `edit_message` with a `MediaChange`.
- While it is uploaded the message itself shows the new media: `show_media_edits` lays it over every
  history that comes and keeps what the server has in `MediaEdit::before`; a cancelled or refused
  edit puts that back. `Answer::Edited` comes before the history with the real media, so the
  edit is only marked `done` and goes with that history. Such a message can't be edited meanwhile.
- `Command::Edit` with `MediaChange::spoiler` sends the message's own media again (`known_media`);
  an old file reference is refreshed once.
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
- 02.01.2027. Неотправленный файл остаётся в ленте с часами и удаляется из меню, как в оригинале;
  подпись остаётся при нём и в поле не возвращается.
- 02.01.2027. Папка, перетащенная в чат, отправляется файлами: области «архивом» нет, пока нет архивов.
- 02.01.2027. Видео не перекодируется: `.mov`, `.webm` и немые не-MP4 уходят как есть. Оригинал
  переделывает их в MP4; это задача 5 из `ROADMAP.md`.
- 02.01.2027. Часть файла при ошибке сервера или обрыве связи отправляется заново до шести раз,
  прежде чем отправка считается неудачной.
- 02.01.2027. Спойлер и место подписи у медиа правимого сообщения меняются правым щелчком по синей
  кнопке. В оригинале это же меню открывается при наведении на неё.
