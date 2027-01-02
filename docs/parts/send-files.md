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

## Решения

- 02.01.2027. Подготовка файлов вынесена в отдельный крейт `tdr-attach`: её тесты не требуют
  сборки GPUI.
- 02.01.2027. Из фото вырезаются метаданные (место съёмки, камера). Оригинал оставляет их в
  прогрессивных JPEG.
- 02.01.2027. Анимированная картинка в чат, где запрещены GIF, не отправляется сразу. Оригинал
  проверку пропускает, и отказывает уже сервер после загрузки.
