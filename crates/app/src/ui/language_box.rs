//! "Local transcription languages": the languages the local recognizer may
//! hear (`app_settings::transcription_langs`), checked in a list with a search
//! field (the box of `country_box`, rows with `settingsCheckbox`'s square).

use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};

use super::{MainView, TITLE_HEIGHT, c};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::scale::{self, lg, px};
use crate::text_input::TextInput;

const BOX_WIDTH: f32 = 320.;
const MAX_LIST_HEIGHT: f32 = 492.;
const TITLE_POSITION: (f32, f32) = (24., 13.);
const TITLE_HEIGHT_BOX: f32 = 48.;
const BUTTONS_HEIGHT: f32 = 54.;
const SELECT_HEIGHT: f32 = 44.;
const SELECT_ICON: (f32, f32) = (18., 15.);
const SELECT_FIELD: (f32, f32) = (46., 13.);
const ROW_HEIGHT: f32 = 44.;
const ROW_LEFT: f32 = 22.;
const CHECK: f32 = 20.;
const TEXT_LEFT: f32 = 56.;
const LIST_SKIP: f32 = 8.;
const EMPTY_HEIGHT: f32 = 100.;
const FONT: f32 = 13.;

use crate::transcribe::LANGUAGES;

/// "Russian, English": the checked languages' names.
pub(super) fn chosen_names() -> String {
    let chosen = crate::app_settings::transcription_langs();
    LANGUAGES
        .iter()
        .filter(|(code, ..)| chosen.iter().any(|c| c == code))
        .map(|(_, name, _)| *name)
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) struct LanguageBox {
    search: Entity<TextInput>,
    /// The rows shown (places in `LANGUAGES`).
    filtered: Vec<usize>,
    query: String,
    hovered: Option<usize>,
    scroll: gpui::ScrollHandle,
    focus_pending: bool,
}

impl MainView {
    pub(super) fn open_language_box(&mut self, cx: &mut Context<Self>) {
        let palette = self.palette();
        let search = cx.new(|cx| {
            let mut field = TextInput::new("Search", palette, cx);
            field.set_single_line(true);
            field
        });
        cx.observe(&search, |this: &mut Self, _, cx| {
            this.language_query_changed(cx)
        })
        .detach();
        self.language_box = Some(LanguageBox {
            search,
            filtered: (0..LANGUAGES.len()).collect(),
            query: String::new(),
            hovered: None,
            scroll: gpui::ScrollHandle::new(),
            focus_pending: true,
        });
        self.layers
            .show_layer(super::layers::LayerBox::TranscriptionLanguages);
        cx.notify();
    }

    /// The rows whose English or own name (or code) starts with the words.
    fn language_query_changed(&mut self, cx: &mut Context<Self>) {
        let Some(b) = &mut self.language_box else {
            return;
        };
        let query = b.search.read(cx).text().trim().to_lowercase();
        if query == b.query {
            return;
        }
        b.query = query.clone();
        b.filtered = (0..LANGUAGES.len())
            .filter(|&i| {
                let (code, name, own) = LANGUAGES[i];
                query.is_empty()
                    || [code, name, own].iter().any(|s| {
                        s.to_lowercase()
                            .split_whitespace()
                            .any(|w| w.starts_with(&query))
                    })
            })
            .collect();
        b.scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
        cx.notify();
    }

    fn toggle_language(&mut self, code: &str) {
        let mut chosen = crate::app_settings::transcription_langs();
        if let Some(at) = chosen.iter().position(|c| c == code) {
            // One stays: the recognizer needs a language.
            if chosen.len() > 1 {
                chosen.remove(at);
            }
        } else {
            chosen.push(code.to_string());
        }
        crate::app_settings::set_transcription_langs(chosen);
        // Texts made in the old languages are made again when asked.
        // (hidden first, so the bubbles get their own text back).
        for t in self.transcripts.values_mut() {
            if t.local && !t.running() {
                t.shown = false;
            }
        }
        self.refresh_transcripts();
        self.transcripts.retain(|_, t| !t.local || t.running());
        // The model for them, if it is another one.
        crate::transcribe::prefetch();
    }

    pub(super) fn render_language_box(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let Some(b) = &mut self.language_box else {
            return div().into_any_element();
        };
        if std::mem::take(&mut b.focus_pending) {
            window.focus(&b.search.focus_handle(cx));
        }
        let chosen = crate::app_settings::transcription_langs();
        let font = scale::font(FONT);
        let title_font = scale::font(16.);
        let window_h = f32::from(window.viewport_size().height) - lg(TITLE_HEIGHT);
        let rows_h = if b.filtered.is_empty() {
            lg(EMPTY_HEIGHT)
        } else {
            lg(LIST_SKIP) * 2. + b.filtered.len() as f32 * lg(ROW_HEIGHT)
        };
        let room =
            window_h - lg(TITLE_HEIGHT_BOX) - lg(SELECT_HEIGHT) - lg(BUTTONS_HEIGHT) - 2. * lg(20.);
        let list_h = rows_h
            .min(lg(MAX_LIST_HEIGHT) - lg(SELECT_HEIGHT))
            .min(room.max(lg(ROW_HEIGHT)));
        let mut rows = div()
            .id("language-rows")
            .h(gpui::px(list_h))
            .overflow_y_scroll()
            .track_scroll(&b.scroll)
            .flex()
            .flex_col();
        if b.filtered.is_empty() {
            rows = rows.child(
                div()
                    .h(px(EMPTY_HEIGHT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(font.size)
                    .text_color(c(p.window_sub_text_fg))
                    .child("Language not found"),
            );
        } else {
            rows = rows.child(div().flex_none().h(px(LIST_SKIP)));
            let text_w = lg(BOX_WIDTH) - lg(TEXT_LEFT) - lg(ROW_LEFT);
            for (row, &i) in b.filtered.iter().enumerate() {
                let (code, name, own) = LANGUAGES[i];
                let checked = chosen.iter().any(|c| c == code);
                let hovered = b.hovered == Some(row);
                let check = div()
                    .absolute()
                    .left(px(ROW_LEFT))
                    .top(px((ROW_HEIGHT - CHECK) / 2.))
                    .size(px(CHECK))
                    .rounded(px(3.))
                    .border(px(2.))
                    .border_color(c(if checked {
                        p.window_bg_active
                    } else {
                        p.checkbox_fg
                    }))
                    .when(checked, |d| {
                        d.bg(c(p.window_bg_active))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(
                                Icon::CheckboxCheck,
                                p.overview_check_fg_active,
                                window,
                            ))
                    });
                rows = rows.child(
                    div()
                        .id(("language-row", row))
                        .relative()
                        .flex_none()
                        .h(px(ROW_HEIGHT))
                        .bg(c(if hovered {
                            p.window_bg_over
                        } else {
                            p.window_bg
                        }))
                        .cursor_pointer()
                        .child(check)
                        .child(
                            div()
                                .absolute()
                                .left(px(TEXT_LEFT))
                                .top(px(5.))
                                .w(gpui::px(text_w))
                                .text_size(font.size)
                                .line_height(font.line_height())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c(p.box_text_fg))
                                .child(one_line(name.to_string())),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(TEXT_LEFT))
                                .top(px(23.))
                                .w(gpui::px(text_w))
                                .text_size(font.size)
                                .line_height(font.line_height())
                                .text_color(c(p.window_sub_text_fg))
                                .child(one_line(own.to_string())),
                        )
                        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                            if let Some(b) = &mut this.language_box {
                                if *over {
                                    b.hovered = Some(row);
                                } else if b.hovered == Some(row) {
                                    b.hovered = None;
                                }
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_language(code);
                            cx.notify();
                        })),
                );
            }
            rows = rows.child(div().flex_none().h(px(LIST_SKIP)));
        }
        let search = b.search.clone();
        let select = div()
            .flex_none()
            .relative()
            .h(px(SELECT_HEIGHT))
            .bg(c(p.box_search_bg))
            .cursor(gpui::CursorStyle::IBeam)
            .child(
                div()
                    .absolute()
                    .left(px(SELECT_ICON.0))
                    .top(px(SELECT_ICON.1))
                    .child(icon(Icon::BoxSearch, p.menu_icon_fg, window)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(SELECT_FIELD.0))
                    .top(px(SELECT_FIELD.1))
                    .right(px(10.))
                    .child(search.clone()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, window, cx| {
                    window.focus(&search.focus_handle(cx));
                }),
            );
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(TITLE_HEIGHT_BOX))
                    .pl(px(TITLE_POSITION.0))
                    .pt(px(TITLE_POSITION.1))
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.box_title_fg))
                    .child("Transcription languages"),
            )
            .child(select)
            .child(rows);
        let done = self.box_button("languages-done", "Done", false, window, cx, |this, _, _| {
            this.layers.hide_layer();
        });
        self.box_frame(BOX_WIDTH, body, vec![done])
            .into_any_element()
    }
}
