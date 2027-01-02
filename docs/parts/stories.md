# Stories

`ui/stories.rs`, `bridge/stories.rs`.

- Stories: `tdr_data::stories` (pure state), `bridge/stories.rs` (`Update::Stories`),
  `ui/stories.rs` (the strip in the search field and open under it, `with_story_ring` for chat
  rows; the archive's strip stands in its header, `StoriesView.hidden`), rings
  `vector::paint_ring`. Nothing opens stories yet. The demo has several;
  `tdr probe stories` loads the real ones, `tdr probe gifts` gifts and posted stories (counts only).
