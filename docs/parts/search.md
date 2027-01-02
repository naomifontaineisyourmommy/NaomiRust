# Search and the calendar

`ui/search.rs`, `ui/search_in.rs`, `bridge/search.rs`.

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
