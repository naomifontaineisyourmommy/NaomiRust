//! The columns: how wide they are and which of them are shown.

use super::*;

impl MainView {
    /// Where the chat list widths are kept; loads them.
    pub fn set_columns_path(&mut self, path: PathBuf) {
        self.columns = Columns::load(&path);
        self.columns_path = Some(path);
    }

    /// The chat list's width in this window.
    /// The folder column's width (0 without folders).
    /// The folder column fits (`enoughSpaceForFilters`); else the folders are tabs.
    pub(super) fn filters_vertical(&self) -> bool {
        !self.folders.is_empty() && self.window_w >= lg(WINDOW_MIN_WIDTH + chrome::FILTERS_WIDTH)
    }

    pub(super) fn filters_width(&self) -> f32 {
        if self.filters_vertical() {
            lg(chrome::FILTERS_WIDTH)
        } else {
            0.
        }
    }

    /// `computeColumnLayout`: narrower than the two columns' minimums, the window
    /// shows the chat list or a chat (`Adaptive::WindowLayout::OneColumn`).
    pub(super) fn one_column(&self) -> bool {
        self.window_w - self.filters_width() < lg(COLUMN_MIN_LEFT) + lg(COLUMN_MIN_MAIN)
    }

    pub(super) fn dialogs_width(&self, window: &Window) -> f32 {
        let body = f32::from(window.viewport_size().width) - self.filters_width();
        if self.one_column() {
            return body;
        }
        self.columns.width(self.selected.is_none(), body)
    }

    /// The chat list shows userpics only (tdesktop's `narrow` row context; never in
    /// one column).
    pub(super) fn narrow(&self, window: &Window) -> bool {
        if let Some(view) = self.rows_view.get() {
            return view.narrow;
        }
        // An open forum narrows the chat list to userpics beside its topics (once
        // they slid in: until then they cover the wide list).
        self.forum
            .as_ref()
            .is_some_and(|f| f.start.elapsed() >= SLIDE_DURATION)
            || (!self.one_column() && self.dialogs_width(window) < COLUMN_MIN_LEFT / 2.)
    }

    /// The open chat's width.
    pub(super) fn chat_width(&self, window: &Window) -> f32 {
        let body = f32::from(window.viewport_size().width) - self.filters_width();
        if self.one_column() {
            return body;
        }
        body - self.dialogs_width(window)
            - self.emoji_section_width(window)
            - self.info_column_width(window)
    }
}
