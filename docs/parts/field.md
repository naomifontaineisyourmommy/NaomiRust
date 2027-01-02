# The message field and sending

`text_input.rs`, `ui/drafts.rs`, `ui/reply.rs`, `ui/send_flight.rs`, `bridge/echo.rs`, `tdr-data/src/send.rs`.

- Drafts: `tdr_data::drafts` is a pure state machine ported from tdesktop, with one
  intended difference (an empty cloud draft never wipes the local one), see
  `docs/ARCHITECTURE.md`.
- The message field (`text_input`) keeps tags (tdesktop's `**`, `__`, ``` etc.) and
  paints through `rich_text::RichText::paint_at`; its menu is `open_field_menu`
  (`ui/menus.rs`). Synthetic Ctrl chords for demo checks need the modifier held
  (`keybd_event` with pauses): `SendKeys "^b"` reaches GPUI as a plain "b". Bindings
  of punctuation depend on the layout; Ctrl+Shift+. is also matched by its physical
  key (`on_key_down`).
- Markdown typed by hand is applied on send by `markdown.rs` (tdesktop's
  `getTextWithAppliedMarkdown`), called from `text_input`'s `enter`; the field keeps
  the raw text. Animated switches: forum open/close (`MainView::forum_hiding`,
  `forum_shown`), folder tabs (`FolderSlide`, `folder_slide_view`), main menu
  accounts (`menu_accounts_toggled`).
- Emoji while typing: instant replaces and short codes are `tdr_emoji::suggestions`
  (lib_ui's `emoji_suggestions` + codegen's replaces), language keywords
  `tdr_emoji::keywords` (fetched by `tdr_data::emoji_keywords`, kept in
  `data/emoji-keywords/`). The field (`text_input`) finds the query and forwards
  Enter/Tab/arrows/Esc to the shared `emoji_suggest::Suggest`; `MainView` fills its
  rows and draws them (`ui/emoji_suggest_box.rs`).
- Clipboard: `clipboard.rs` writes and reads tdesktop's `application/x-td-field-text` /
  `-tags` formats (copy from messages and the field keeps formatting and custom emoji).
  Demo paste checks overwrite the user's clipboard: save and restore it, skip if it holds
  anything but text.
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
- A text that was not sent comes back to the field (`MainView::send_failed` in
  `ui/send_flight.rs`, `Command::Send.typed`); `TDR_DEMO_SEND_FAIL=1` makes the demo
  fail every text.
- Spelling: `spelling.rs` (Windows' `ISpellChecker` on its own COM thread), the field's side is
  `text_input::Spelling` (`enable_spelling`), the menu `ui/menus.rs` (`spelling_entries`).
  "Add to Dictionary" changes the user's Windows dictionary: never press it in demo checks.
- Up in the empty message field edits the last message (`EmptyArrow`, `empty_field_arrow`).
- Bot commands ("Menu" without an app, a typed "/"): `ui/bot_commands.rs`; the field hands
  its keys over through `Suggest::list_keys` while `list_open`.
