# Chat list, folders, archive, communities, forums

`ui/chat_row.rs`, `ui/chat_rows.rs`, `ui/archive.rs`, `ui/community.rs`, `ui/threads.rs`, `bridge/dialogs.rs`, `bridge/folders.rs`.

- Archive: `ui/archive.rs` (its row over "All chats", its menu, its list with the slide);
  the bridge sends `Update::Archive` and the archive's list as `Update::Dialogs` of
  `ARCHIVE_LIST` (-1) while it is open. The per-account "in main menu" setting lives in
  the cache's `meta` (`tdr_data::ARCHIVE_IN_MENU_KEY`). `one_line(..).marked(ranges,
  color)` draws ranges semibold in a color.
- Chat list previews: `bridge::last_line_of` (`toPreview`), `PreviewImage` minis
  drawn by `MainView::preview_mini`; `render_last_line` draws every row's line.
- Unread counters: `AccountState::menu_count` (accounts), forums by their topics
  (`forum_unread`). `tdr probe folders` compares them (counts only).
- A chat's userpic is `MainView::chat_userpic` (forums are rounded squares), not `userpic`.
  A new `Area` with a scrollbar must be added to `MainView::dragging`, or it can't be dragged.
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
- `MainView::rows_view` (`chat_rows::RowsView`) overrides how list rows are drawn (narrow, height
  ratio) for a copy of the list: the strip beside sliding topics, the archive's snapshot. Set it
  only around such a call and reset it; `narrow()` and `list_bg()` read it.
- The archive or a community over the list is `MainView::sub_list`; its bar's arrow is `bar_back`.
  A search in a bar (forum, topic, community) is `bar_searched`, the field slides by
  `topic_search_shown`. The demo's archive has "Archived Forum".
- A bar's back arrow is `bar_back` (hover color, ripple, counter): use it for every bar.
  Single-line fields (`set_single_line`) never wrap: they scroll sideways (`scroll_x`).
