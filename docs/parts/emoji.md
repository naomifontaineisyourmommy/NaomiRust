# Emoji, stickers, GIFs, reactions, effects

`ui/emoji_panel.rs`, `ui/stickers_panel.rs`, `ui/reactions.rs`, `custom_emoji.rs`.

- Emoji are tdesktop's sprite images (`assets/emoji`), never the system font: the list
  and text search are `tdr-emoji` (lib_ui's `emoji.txt` prepared like codegen's
  `emoji/data.cpp`; the index is the sprite position), images `emoji.rs`. In shaped
  text an emoji becomes a space of the in-memory font `emoji_font` (same byte
  length, fillers): use `emoji::shape_text` for any text you shape and paint the
  images with `emoji::paint`; snap hit-test indices with `emoji::snap`. The panel is
  `ui/emoji_panel.rs` (`Area::Emoji` scroll), recent emoji and skin tones
  `tdr_emoji::recent` (`data/emoji.txt`).
- Memory: `mapped_store` keeps rendered custom emoji frames and cut emoji images in
  memory-mapped files under `data/cache` (`cache-demo` for the demo), outside the
  process's private memory. `TDR_MEMORY=1` prints heap and holders every 5 s
  (`memory.rs`, a counting global allocator), `TDR_MEMORY=big` the stacks of blocks
  of 4 MB and more. Demo load: `TDR_DEMO_EMOJI=N` (copies of the demo animations) or
  `real` (custom emoji from the file cache, read only). Measure the private working set
  (Task Manager's "Memory") with `Win32_PerfFormattedData_PerfProc_Process`.
- Custom emoji show only once every frame is rendered (silhouette until then; asked by
  the user), workers render one emoji to its end in on-screen reading order, and the
  long press preview (`custom_emoji::focus`) goes first, on all cores. `tdr-lottie`
  keeps numbers in `f32` (as rlottie); check renderer changes against reference frames
  with the ignored test `memory::tests::lottie_reference` (`LOTTIE_REF`, `LOTTIE_MODE`).
- Reactions: `describe::Reactions` (parsed, `updateMessageReactions` patches the cached
  message), `tdr_data::reactions` (available/top/send), `Sync::toggle_reaction` (local
  echo, then `messages.sendReaction`), `bridge::MessageReactions` on `MessageItem`; the UI
  is `ui/reactions.rs` (pills under the text, the strip over a message's menu). Reaction
  icons are documents downloaded like custom emoji (`known_docs` in the bridge) and drawn
  with `custom_emoji::paint_still` (first frame). Demo: Alice and the groups have reactions.
- Reaction animations: `ReactionFx` in `ui/reactions.rs` (`diff_reactions` from
  `update_list`: pills grow, go away keeping their place until gone, counts slide; `Fly`
  is `ReactionFlyAnimation`, painted by a `deferred` canvas). One-shot document
  animations are `Clip` (`custom_emoji::paint_frame`/`timeline` at a fixed side, drawn
  scaled: never re-render per hover size). The strip grows with the menu
  (`PopupMenu::appear_state`) and unrolls into the full panel (`expand_strip`,
  `render_strip_panel`); the corner button is `ui/corner_reaction.rs` (`Manager`/`Button`
  states, shown 300 ms after the mouse rests on a bubble). `TDR_DEMO_REACTIONS=anim`
  gives the demo's first reactions the demo animations (strip/fly checks).
- What a message may get is `MainView::possible_reactions` (`LookupPossibleReactions`:
  Saved Messages tags, the limited case, the chat's `DialogItem.reactions` from its full
  info, `describe::AllowedReactions`; basic groups load `messages.getFullChat` on open).
  The full panel is `ui/reactions_panel.rs` (`RecentReactions` grid, or with
  `custom_allowed` the categories row, search and sets; reactions loop as custom emoji of
  their select animation). Tags: `ReactionsUi.tags/my_tags`, tag pills drawn from
  `icons::tag_shape_images`, the about text over the strip (`strip_about`). Demo: the
  channel allows five reactions, Saved Messages (`--open=3`) has tags.
- Unread reactions: `dialogs.unread_reactions` (schema 10), patched by
  `updateMessageReactions` (`describe::reactions_unread`), read by
  `Sync::read_message_contents` (`Command::ReadContents` from `scan_visible`);
  the list comes from `Sync::unread_reactions` (`Update::UnreadReactions`), the
  corner button is `render_unread_reactions_button`. A deleted top message
  falls back to the previous cached one (`Writer::fix_deleted_top`) or
  `Applied::lost_tops` reloads the entry.
- Emoji statuses: `ui/status_panel.rs` (`status_spot` over our own status, the panel, the box about
  another's). Never change the status on the real account in checks. Demo: `--accounts` (the second has
  Premium).
- Stickers and GIFs: `tdr_data::stickers` (lists kept in files and compared by `hash`, requests,
  sending), `bridge/stickers.rs`, the panel's tabs `ui/stickers_panel.rs` and `ui/gifs_panel.rs`, the
  search with groups of both `ui/panel_search.rs`, sending and menus `ui/panel_send.rs`
  (`PanelAct`, `MainView::panel_menu` is what the open menu is for; messages' stickers use it too).
  The emoji panel over a box is `EmojiPanel::boxed`. Sticker sets are shown by `ui/emoji_set_box.rs`.
- Message effects: the strip over the panel's menu is a `StripState` with `effects`, the preview
  `ui/send_effects.rs`. `ui/gif_caption_box.rs` is "Send GIF with caption".
- `tdr probe stickers <set's short name>` loads and searches everything the two tabs show (counts and
  times only). Never send stickers or GIFs, or change favorites, recent ones, sets or saved GIFs on the
  real account in checks.
- A sticker or GIF flies from the panel: `ui/media_flight.rs` (`TDR_SLOW_FLIGHT=ms` slows it down to look at). "Share" of links and pictures:
  `share_box.rs` (`What`), the box under it comes back.
