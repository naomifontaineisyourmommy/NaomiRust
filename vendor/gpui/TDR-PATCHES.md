# GPUI 0.2.2 with our patches

A copy of `gpui` 0.2.2 from crates.io (Apache-2.0, see `LICENSE-APACHE`), used
through `[patch.crates-io]` in the workspace's `Cargo.toml`. The examples and
`Cargo.lock` are left out (their `[[example]]` tables removed from `Cargo.toml`);
`rustfmt.toml` keeps `cargo fmt --all` away from it. Every change is marked with
a `tdr patch` comment.

## Patches

1. `src/platform/windows/directx_atlas.rs`, `DirectXAtlas::remove`: the tile is
   given back to the texture's allocator. In 0.2.2 tiles were never
   deallocated: a texture (4 MB at 1024 x 1024 BGRA) was freed only when every
   image in it had been removed, so each frame of an animated emoji took a new
   place, textures piled up, and any long-lived image (an icon, an emoji, a
   userpic) among the frames kept its whole texture alive.

2. `resources/windows/gpui.manifest.xml` (GPUI embeds the app's manifest): the
   segment heap (`heapType`). The default NT heap keeps freed blocks committed;
   the segment heap has less overhead per block and decommits what is freed.

3. `src/taffy.rs`: `0.0_f32` / `1.0_f32` literals (a future-incompatibility
   warning of newer compilers).

4. `src/window.rs`: `Window::with_element_opacity` is public (a canvas paints
   fading parts, as reactions flying to their place).

5. `src/window.rs`: `Window::paint_image_cropped` paints a part of an image
   (a sub-rectangle of its atlas tile) with rounded corners: photos cropped to
   their place in the chat (`Images::Prepare`'s cover crop with rounding).

6. `src/text_system/line.rs`, `paint_line`: the underline sits at Qt's
   underline position for Open Sans (0.075 em under the baseline) instead of
   `descent * 0.618`, as tdesktop's links and underlined text.

7. `src/elements/list.rs`, `ListState::bounds_for_item`: an item above the
   scroll top has bounds too (a negative top) once it was measured, so an
   animated scroll up to a message (the pinned bar's click) starts from where
   that message really is.

8. `src/platform/windows/events.rs`, `handle_hit_test_msg`: the window's top
   edge (a native frame's height) resizes the window before the title bar's
   drag area and buttons are asked: over a drag area the window could only be
   moved.

9. `src/platform/windows/events.rs`, `override_cursor` (exported): the app's own
   `HCURSOR` instead of the elements' cursor styles (the autoscroll's arrows).

10. Text read from right to left (`src/text_system/line_layout.rs`, `line.rs`,
   `src/platform/windows/direct_write.rs`): DirectWrite hands over such runs in
   the order of the text and GPUI put their glyphs from left to right, so words
   were mirrored. Glyphs know their `advance` and bidirectional `level`,
   `LineLayout::place_bidi` puts them to their places, positions and hit tests
   follow (`parts`, `width_before`, `is_bidi`). A text that starts with U+200F
   is laid out as a right to left paragraph. `set_advances` makes room for
   what is drawn in a character's place (formulas). Wrapped lines of GPUI's own text
   elements keep the old order.

11. `Window::paint_position` and `Window::capture_rendered` (`src/window.rs`,
   `src/platform.rs`, `src/platform/windows/window.rs`, `directx_renderer.rs`):
   what an element painted in the shown frame, drawn alone into a texture and
   read back: the picture of a deleted message that falls apart.

12. `set_interface_scale` (`src/platform.rs`), `Window::update_scale_factor`,
   `Window::system_scale_factor` (`src/window.rs`), `src/platform/windows/window.rs`,
   `events.rs`, `display.rs`: the app's own scale factor instead of the display's
   ("Default interface scale" of the settings), taken by open windows at once. The
   smallest size of a window never exceeds the display's work area.

13. `Window::paint_image_turned` (`src/window.rs`,
   `src/platform/windows/shaders.hlsl`): an image turned about its center by any
   angle, kept in the unused `PolychromeSprite::pad` (the media viewer's rotation).
   On Linux and macOS it is painted straight.

To update GPUI: copy the new release here, drop its examples the same way and
apply the patches again.
