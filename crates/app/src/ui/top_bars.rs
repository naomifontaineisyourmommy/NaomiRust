//! The window's title bar and the open chat's header.

use super::*;

impl MainView {
    /// The custom title bar of tdesktop on Windows: no text, caption buttons on the right.
    pub(super) fn render_title_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let active = window.is_window_active();
        let bg = if active {
            p.title_bg_active
        } else {
            p.title_bg
        };
        let button =
            |id: &'static str, glyph: &'static str, area: WindowControlArea, close: bool| {
                let (fg, bg_over, fg_over) = match (close, active) {
                    (true, true) => (
                        p.title_button_close_fg_active,
                        p.title_button_close_bg_active_over,
                        p.title_button_close_fg_active_over,
                    ),
                    (true, false) => (
                        p.title_button_close_fg,
                        p.title_button_close_bg_over,
                        p.title_button_close_fg_over,
                    ),
                    (false, true) => (
                        p.title_button_fg_active,
                        p.title_button_bg_active_over,
                        p.title_button_fg_active_over,
                    ),
                    (false, false) => (
                        p.title_button_fg,
                        p.title_button_bg_over,
                        p.title_button_fg_over,
                    ),
                };
                // GPUI 0.2.2 applies `hover` styles at paint time, after text was shaped with
                // its color, so a hover text color never shows: track the hover ourselves.
                let hovered = self.title_hovered == Some(id);
                div()
                    .id(id)
                    .w(px(TITLE_BUTTON_WIDTH))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(self.icon_font.clone())
                    .text_size(px(10.))
                    .text_color(c(if hovered { fg_over } else { fg }))
                    .when(hovered, |d| d.bg(c(bg_over)))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.title_hovered = Some(id);
                        } else if this.title_hovered == Some(id) {
                            this.title_hovered = None;
                        }
                        cx.notify();
                    }))
                    .window_control_area(area)
                    .child(glyph)
            };
        let max_glyph = if window.is_maximized() {
            "\u{E923}"
        } else {
            "\u{E922}"
        };
        div()
            .h(px(TITLE_HEIGHT))
            .w_full()
            .flex_none()
            .flex()
            .bg(c(bg))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(button(
                "title-min",
                "\u{E921}",
                WindowControlArea::Min,
                false,
            ))
            .child(button(
                "title-max",
                max_glyph,
                WindowControlArea::Max,
                false,
            ))
            .child(button(
                "title-close",
                "\u{E8BB}",
                WindowControlArea::Close,
                true,
            ))
    }

    pub(super) fn render_header(
        &self,
        chat: &DialogItem,
        border: Rgba,
        back: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette();
        let thread_header = self.thread_header();
        // Saved Messages from a chat stand under its name.
        let saved = self.saved_from();
        let info_peer = saved.unwrap_or(chat.peer);
        let named =
            (saved.filter(|_| self.saved_title().is_none())).and_then(|p| self.chat_item(p));
        let status = match (&thread_header, chat.lastseen) {
            (Some((_, status)), _) => status.clone(),
            (None, Some(lastseen)) => present::lastseen_text(lastseen, chrono::Local::now()),
            (None, None) => self
                .members
                .get(&chat.peer)
                .cloned()
                .unwrap_or_else(|| chat.status.clone()),
        };
        let action = {
            let root = self.thread.as_ref().map_or(0, |t| t.root.unwrap_or(-1));
            let person = chat.peer.kind == tdr_data::tdr_storage::PeerKind::User;
            self.render_send_action(chat.peer, root, !person, p.window_active_text_fg, window)
        };
        let status_fg = if status == "online" {
            p.window_active_text_fg
        } else {
            p.window_sub_text_fg
        };
        // The back arrow (`TopBarWidget::_back`) when there is a chat to go back to,
        // and always in one column, with the other chats' unread count over it.
        let back = back || self.one_column();
        let unread = self
            .one_column()
            .then(|| self.others_unread_badge(chat, cx))
            .flatten();
        let back_button = back.then(|| {
            self.bar_back("chat-back", unread, window, cx, |this, window, cx| {
                this.header_back(window, cx);
            })
        });
        // The selection's buttons come from above and push the rest down
        // (`TopBarWidget::toggleSelectedControls`).
        let shown = self.selection_bar_shown();
        let selection = self.render_selection_bar(self.chat_width(window), window, cx);
        let contents = div()
            .relative()
            .top(gpui::px(shown * lg(TOP_BAR_HEIGHT)))
            .size_full()
            .flex()
            .children(back_button)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .pl(px(if back { 0. } else { 16. }))
                    .pr(px(16.))
                    // `TopBarWidget::mousePressEvent`: the chat's info.
                    .id("chat-header-info")
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.header_clicked(info_peer, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.window_bold_fg))
                            .child(match &thread_header {
                                Some((title, _)) if named.is_none() => {
                                    one_line(title.clone()).into_any_element()
                                }
                                _ => self.name_with_verification(
                                    {
                                        let chat = named.unwrap_or(chat);
                                        (&chat.name, chat.badge, chat.verification)
                                    },
                                    false,
                                    CHAT_TYPE_SKIP,
                                    window,
                                ),
                            }),
                    )
                    .map(|d| match action {
                        Some(action) => d.child(action),
                        None if status.is_empty() => d,
                        None => d.child(div().text_color(c(status_fg)).child(one_line(status))),
                    }),
            )
            .child(self.render_top_bar_buttons(chat, window, cx));
        div()
            .relative()
            .h(px(TOP_BAR_HEIGHT))
            .flex_none()
            .overflow_hidden()
            .bg(c(p.window_bg))
            .border_b_1()
            .border_color(border)
            .when(shown < 1., |d| d.child(contents))
            .children(selection)
    }
}
