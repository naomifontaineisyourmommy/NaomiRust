# GPUI: what to avoid and how to draw

Read before any UI work.

- GPUI 0.2.2 applies `hover(...)` styles at paint time, after text is shaped, so a
  hover `text_color` never shows; track the hover with `on_hover` instead.
- GPUI dispatches keys along the focused element's path, or to the view root only when
  nothing is focused: the main view focuses itself on start; window-wide actions (Esc)
  sit on the root element.
- Never put `track_focus` on an ancestor of the title bar: focusable elements
  prevent_default mouse downs and GPUI then skips the native caption buttons.
- GPUI 0.2.2 measures wrapped text at a different width than it paints it: message
  bubbles get an explicit width from `text_width` (see `render_message`).
- GPUI 0.2.2 never truncates `nowrap` text (stale measure cache), and its
  `text_ellipsis()` panics on multi-byte text (it shortens runs in place across measure
  passes): never use either; use `one_line::one_line` for cut single lines.
- GPUI 0.2.2's `layout_line` keeps the previous run's font while color, underline
  and strikethrough stay the same: give runs of another font a different color
  (`rich_text::separate_fonts`, alpha off by 1/512) or bold after regular shapes regular.
- GPUI text input: typed characters reach an element through its input handler
  (`window.handle_input` + `EntityInputHandler`), not `KeyDownEvent::key_char` alone
  (IME, unicode SendInput); key listeners handle only the command keys.
- GPUI 0.2.2 samples atlas images with linear filtering: at a fractional scale an image
  touching its edge bleeds its atlas neighbour (a stripe). `icons` pads every mask.
- Drags (scrollbars, the column edge) follow the mouse through window-level listeners
  and a full-window capture layer (`render_drag_capture`), not the element's own
  `on_mouse_move`, which stops when the mouse leaves the element.
- Sizes in `ui` go through `scale::px` (tdesktop's `ConvertScale`: every style size
  becomes whole device pixels on its own) and fonts through `scale::font` (Qt's
  rounded ascent + descent as the line height). Use `gpui::px` only for values
  already in logical pixels. Times on screen are shifted by the server clock offset
  (`present::set_server_time_offset`), dates use the system's short formats.
- `uniform_list` lays out each item as its own root, where a `top` offset is
  ignored: animate an item inside a fixed-size wrapper.
- GPUI repaints the whole window every frame, and on the author's laptop (AMD Radeon
  Vega 3) even an empty frame at 60 fps fills the GPU: continuous animations must not
  call `request_animation_frame` every vsync. Spoilers and custom emoji ask
  `repaint::at` for their next frame (a ticker in `MainView::new` notifies then),
  animations pause while the window is inactive, and custom emoji keep only the frame
  on screen as a GPU image (`custom_emoji`: an instance per emoji and size, frames
  packed in memory, rendered ahead by workers that serve the last painted first,
  old images dropped from the atlas each frame). `tdr probe emoji-speed` times
  downloads, decoding and rendering on real sets (counts and timings only). Performance switches: `TDR_PROFILE=1` prints timings to stderr,
  `TDR_OFF=tails,spoilers,emoji,shadows,text,view` turns parts off (`profile.rs`).
- Never call `window.paint_path`: GPUI 0.2.2 draws every batch of paths through a
  window-sized 4x MSAA texture (cleared and resolved per batch), and paths between
  other primitives are a batch each, so a tail per message made every frame cost
  tens of milliseconds on the Vega 3. Strokes go through `vector::paint_strokes`
  (tiny-skia, cached images dropped from the atlas when unused), filled shapes are
  cached images (`icons::bubble_tail_image`).
- GPUI is vendored in `vendor/gpui` (0.2.2 plus `tdr patch` changes listed in
  `vendor/gpui/TDR-PATCHES.md`: atlas tiles deallocated, Segment Heap in its manifest).
  It is excluded from the workspace and from rustfmt; change it only with a marked patch.
- `one_line` takes its parent's width: inside a flex row give it a width.
- GPUI: an `absolute()` child without `top`/`left` stays at its place in the flow
  (after its siblings), not at the parent's corner: always give it `top_0().left_0()`
  (the upload cross was unclickable because of this).
- While a `list` lays out or paints its items its state is borrowed: what draws a message must not call
  any method of `messages_state` (`viewport_bounds`, `bounds_for_item`, `logical_scroll_top`, `splice`,
  `scroll_to`), it panics. What a message needs of it is counted before the frame and kept
  (`Rounds::limit` by `rounds_tick`).
- Animated images drawn by the CPU: `ui/premium_fx.rs` (the 3D star, particles of the
  Premium cover, the settings rows, Cocoon) and `ui/dictation_header.rs`; a frame goes
  through `vector::paint_animated(key, ..)`, which replaces the key's last image.
- An image drawn larger than its size shows an edge (GPUI samples its atlas neighbours): put
  it into a pixmap first (`icons::tinted_pixmap`).
- A layer's round corners clip nothing in GPUI: whatever has a background at its edge is rounded by itself.
- The color given to `custom_emoji::paint_still_in` loses its alpha: use `with_element_opacity`.
- `.occlude()` takes the mouse wheel too: what lies over a message uses `block_mouse_except_scroll()`, or the
  history stops scrolling under the mouse.
- A `deferred` element loses the list's mask: `InList` in `ui/corner_reaction.rs` gives it back.
  It is also drawn over the layers: what the chat defers must not be there while `layers.any()` (`tick_corner`).
