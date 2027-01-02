# Messages and the history

`ui/message.rs`, `ui/history_list.rs`, `bridge/messages.rs`, `bridge/history.rs`.

- Message/peer details for the UI (media kind, service action, edited, peer kind, color,
  members, status, userpic) are parsed from the cached TL blobs by `tdr_data::describe`;
  the English strings with tdesktop's rules live in `crates/app/src/present.rs`.
- Message text is our own element (`rich_text`: entities -> spans and quote
  paragraphs, wrapping, painting, hit tests); `ui/message_text.rs` keeps the layout
  cache, selection, link clicks and toasts. Spoiler particles (`spoiler`) and toast
  icons (`lottie`, a tiny Lottie player) are generated once per scale/color.
- Code blocks are highlighted by `tdr-prism` (libprisma ported: Prism grammars from
  `assets/libprisma/grammars.dat`, JS regexes translated for `fancy-regex`) on the
  data thread (`bridge::add_syntax`, cached); colors are `Kind::Syntax(1..=8)`.
- Channels: posts (`MessageItem.post`: views, signature, comments) are parsed in
  `describe::message_info`; the bottom of a chat that can't be written to is
  `DialogItem.compose` (`Compose::of`, drawn by `render_compose_bar` in `ui/chrome.rs`).
  `--demo --open=4` opens the demo channel.
- Full info of supergroups/channels (`channelFull`) is stored as a blob in `peer_full`
  (`Storage::peer_full`, `describe::full_info`), loaded by `Sync::load_full` on open.
  A chat's loaded history hangs on its `dialogs` row: a chat without one gets it before
  (or, failing that, from) its first history page.
- The chat's "⋮" menu is `open_chat_menu` (`ui/menus.rs`, `fillHistoryActions`'s
  rules) from `DialogItem.rights`; `popup_menu` actions can have a submenu and a grey
  text at the right. The login screens and the account slide over each other through
  `MainView::intro_slide` (`Root::rebuild` hands over the leaving login view).
- Replies: `MessageItem.reply` (`bridge::reply_line`; missing replied messages are
  asked for by `resolve_replies` at the top of the data loop), drawn by
  `render_reply_box`; the field's reply bar is `render_reply_bar` (`MainView::reply_to`).
- Threads (comments, forum topics) are `Shown::Thread` in the bridge and
  `MainView::thread` in the UI (`ui/threads.rs`); `Update::History.thread` says
  whose history it is. Forums open their topics list (`MainView::forum`) beside the
  chat list narrowed to userpics. Demo: Telegram Tips has comments, Design Team is a
  forum. A thread's rows outlive the cache (a busy group's cache is reset by
  `channelDifferenceTooLong`); deletions leave via `forget_in_thread`.
  `TDR_THREAD_LOG=1` logs thread history updates and data-loop commands slower
  than 300 ms (ids, counts, times); `tdr probe post <channel> <from> <to>` prints
  posts' album/comments fields.
- The data loop runs commands one by one: a request nothing waits for (views)
  goes to a `tokio::spawn` task that sends its answer back as a command, and a
  network error must never leave the loop through `?` (it ends the data thread;
  `Sync::run` retries differences, only 401 goes up).
- The day background is drawn once for the display's size and pinned to the
  window's top left (`MainView::day_background`): resizing never stretches it.
- The message list keeps its top message by id across updates (`update_list`);
  an album is drawn at its last message with its first message's info.
- Bubble widths follow `performCountOptimalSize`: with media in a bubble only the
  text, reactions, comments and the media count; photos, videos and albums set
  it (`MainView::media_bubble_width`). Reactions of media with the time over it
  go under the bubble (`reactions_outside`); unwrapped posts with comments get
  the round button (`right_comments`). `invert_media` puts captions above.
- Rich messages (`rich_message`, articles): `tdr_data::rich::flatten` is the plain
  text for previews (`MessageInfo.rich_text`, the first photo in `media::of_message`),
  `rich::article` the bubble's text: every paragraph has an `EntityKind::Block` (style,
  gap, list depth, marker), pictures and buttons stand for an `OBJECT` character.
  `rich_text` lays the blocks out (a line has its own height), `ui/article.rs` draws the
  objects over it. One-line previews of an item's text go through
  `bridge::without_objects`. Demo: the last post of `--open=4`.
- Links that ask first ("Open this link?"): rules in `links.rs`, `Link::HiddenUrl`,
  `open_hidden_url` (`ui/message_text.rs`), the box `LayerBox::OpenLink`.
- Floating dates are drawn over the list by `ui/dates.rs`, like the userpics.
- Link previews open their URL on click (`MainView::me` gives media handlers
  the view). New tdesktop icons: add them to `upstream/upstream.lock.toml`
  (path, upstream path, sha256) and `assets/tdesktop-icons`.
- Unwrapped media (stickers, round videos) draw no name; their forward and reply
  sit in a service panel beside them (`side_panel`), the right action after the
  time (`action_left`). Replies carry a 32 px picture (`ReplyLine.image`).
  Group badges: `MessageItem.badge` (admins from `bridge::load_admins`).
- Calls are `media::Plan::Call` (`MessageItem.call`, `bridge::call_line`), no
  bottom info. Pinned: `ui/pinned_bar.rs` (`Update::Pinned`, `Command::Pin`,
  `LayerBox::Pin`). Send as: `ui/send_as_box.rs` (`Update::SendAs`,
  `Sync::send_as` used by `send_text`). Bot buttons: `describe::Markup`,
  `ui/bot_keyboard.rs` (inline under the bubble, reply keyboard under the field).
  Chat wallpapers: `Sync::chat_wallpaper` -> `Update::Wallpaper` ->
  `wallpaper::render_chat` (`MainView::chat_background`). Replies chat:
  `bridge::REPLIES_ID`, `DialogItem.is_replies`. Forum badges count unread
  topics (`bridge::FORUM_UNREAD`, `preload_forums`). New messages slide in
  (`MainView::item_reveal`). Demo: Daniel (`--open=7`) has calls, bot buttons
  and a wallpaper; Alice (`--open=1`) has pinned messages.
- Updates the cache patches in place (`patch_message` in `tdr-data`): read
  contents, views/forwards/comments, pins, reactions. Online status is
  `bridge::Online` (`Command::WindowActive` from `MainView::render`); an open
  channel is polled by `Sync::poll_channel`; shown posts go to
  `Command::ViewMessages`; threads are read with `Command::ReadThread`.
- Opening a chat shows the cache first through the `cache reader` thread
  (`Storage::open_reader`, `spawn_cache_reader`): history, pinned
  (`tdr_data::cached_pinned`) and background (`cached_wallpaper`).
- `peers.members` (schema 11) keeps a channel's member count: most channel objects come
  without it (`COALESCE` in `put_peer`), so never read the count from the blob alone.
- The pinned bar follows the message at the list's bottom edge
  (`MainView::scan_visible` -> `track_pinned`); `show_message` scrolls to a
  message with the animation (GPUI patch 7 gives bounds above the top).
- Selecting messages: `ui/selection.rs` (`HistoryInner`'s mouse rules; the pure
  `drag_range`/`apply` are tested). Every drawn row reports its bounds with
  `Selection::track(id, Part::..)` (an album's key is its last message); a selected
  bubble is drawn inside `with_selected_colors`, so `palette()` gives the `...Selected`
  colors (`tdr_theme::palette_selected`). The delete and "Forward to..." boxes, editing,
  the forward bar and quotes are `ui/message_actions.rs` over
  `tdr_data::message_actions`. While a message is edited the field's own text lives in
  `Editing.draft`: change it through `set_draft_text`.
- Forward options: `ui/forward_options.rs` (`Forwarding`: the draft over the field, its
  rules and tests; the "Forward Messages" box draws its preview with `render_bubble` on a
  `PaneRef` that is not `live`, ids from `PREVIEW_IDS`). What a chat doesn't take is
  `ChatRights.send` (`describe::SendBans`). The demo's first group takes no voice messages.
- Third-party verification icons: `MainView::verification`, `author_verification`; hidden by
  "Hide Third-Party Verification" in NaomiRust Settings.
- "typing..." and the like: `tdr_data::UserAction` -> `Update::SendAction` ->
  `ui/send_action.rs` (texts and animations, in the chat list and the header). Demo: `--typing`.
- Userpics beside messages float (`ui/userpics.rs`, `enumerateUserpics`): rows only say where
  they stand (`userpic_slots`), a canvas over the list draws them. A copy of a row outside the
  open list (slides, previews) draws its own.
- A reply's box is `ui/reply_box.rs` (`layout` for a width, then `render_reply_box` with a
  `ReplyLook`); media without a bubble has its forward and reply in `Surrounding`, beside it or
  over it. A userpic takes nothing from the bubble's width (`countGeometry`). Reactions outside
  of a bubble have service colors (`in_bubble`). Demo: `--replies --open=7` (the Replies chat).
- "Share to" (`ui/share_box.rs`) opens only from the round button beside a channel post.
- Right to left text: GPUI patch 10 places such glyphs (`LineLayout::parts`, `width_before`);
  a paragraph's direction is `ShapedParagraph::rtl` (its first letter, or the article's `rtl`),
  positions on its lines come from `rich_text/bidi.rs` (`spans`, `caret`): never subtract two
  `x_for_index` of a line that may be bidirectional. Demo: `--open=4 --article=rtl`.
- Formulas: `tdr-math` (tdesktop's `tmath`, TeX fonts in `assets/math`), `formula.rs` (laid out
  once per size, a number per TeX source). In a line it is an `OBJECT` with
  `EntityKind::Math`, widened by `set_advances`, on its own `Object::Formula`. Demo:
  `--open=4 --article=math`; pictures: the ignored test `sample_png` (`FORMULA_PNG=<dir>`).
- Deleted messages fall apart (`ui/dissolve.rs`): `Update::Deleted` names them before the list
  without them comes; rows are captured with GPUI patch 11, so what a row paints must stay inside
  `note_painted`. Texts sent by bot keyboards get a local echo like typed ones.
- A server date on screen goes through `present::local` (the server clock's offset), never
  `Local.timestamp_opt`.
- `render_service_reactions` draws reactions under service messages; whether one takes them is
  `MessagePerms.no_reactions`. Text beside a gift link's picture is narrowed by `narrow_width`.
- Service messages are `MainView::service_text` (over `ui/info/words.rs`, whose links are underlined
  while the mouse is over any of their words): don't put a service text into a plain `div`.
- Cards put together of parts (giveaways, service messages, greetings): `bridge/card.rs` (data, tested),
  `ui/cards.rs` (drawing, dice, the giveaway's box); `MessageItem.card`. Service actions are
  `tdr_data::service_action` and `bridge/service_message.rs`. Our own stickers (`assets/tdesktop-animations`)
  by name: `local_stickers`. Checklists: `ui/todo.rs`. Demo: `--cards --open=1`.
- What stands over an empty chat (`AboutView`): `bridge/about.rs`, ids `about::is_about`. Demo:
  `--greeting=0|1|2|bot --open=1`.
- Link previews made by the server after sending come by `updateWebPage` (`tdr_data::web_pages`); dice are
  `Outgoing::Dice` (a lone emoji of the config's list), their toast is `render_dice_toast`.
