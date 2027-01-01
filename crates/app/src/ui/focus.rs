//! Where the keys go, as Qt and tdesktop have it: clicks never move the focus
//! (only fields take it), it comes back to the field when layers close, chats
//! open and selections end (`MainWidget::setInnerFocus`,
//! `HistoryWidget::setInnerFocus`), and keys that reach no field go to the one
//! they are meant for (`HistoryWidget::tryProcessKeyInput`,
//! `Dialogs::Widget::redirectKeyToSearch`).

use std::ops::Range;

use gpui::{
    AnyElement, App, Bounds, Context, Entity, EntityInputHandler, Focusable, InputHandler,
    IntoElement, KeyDownEvent, MouseDownEvent, Pixels, Point, Styled, UTF16Selection, Window,
    canvas,
};

use super::{Area, MainView};
use crate::bridge::Compose;
use crate::text_input::TextInput;

/// What the focus depended on in the last frame.
#[derive(Default)]
pub(super) struct FocusUi {
    layers: bool,
    text_selected: bool,
}

/// Takes the text typed while no field has the focus. The system sends it apart
/// from the keys (dead keys, IME, Caps Lock), so key events don't do.
struct StrayInput(Entity<MainView>);

impl InputHandler for StrayInput {
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut App,
    ) -> Option<UTF16Selection> {
        None
    }

    fn marked_text_range(&mut self, _: &mut Window, _: &mut App) -> Option<Range<usize>> {
        None
    }

    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<String> {
        None
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.update(cx, |this, cx| {
            if let Some(field) = this.stray_field(text, window, cx) {
                field.update(cx, |f, cx| {
                    f.replace_text_in_range(None, text, window, cx);
                });
            }
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.update(cx, |this, cx| {
            if let Some(field) = this.stray_field(text, window, cx) {
                field.update(cx, |f, cx| {
                    f.replace_and_mark_text_in_range(None, text, selected, window, cx);
                });
            }
        });
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut App) {}

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<Bounds<Pixels>> {
        None
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<usize> {
        None
    }
}

impl MainView {
    /// The message field is there to be written in.
    pub(super) fn field_shown(&self) -> bool {
        self.editing.is_some()
            || self.saved_from().is_none()
                && self
                    .selected
                    .and_then(|p| self.chat_item(p))
                    .is_some_and(|d| d.compose == Compose::Field)
    }

    /// `HistoryWidget::setInnerFocus`: the field, or the messages while some of
    /// them (or their text) are selected or there is nothing to write in.
    pub(super) fn focus_chat(&self, window: &mut Window, cx: &mut Context<Self>) {
        let messages = self.select.any()
            || self.text_ui_selection_key().is_some()
            || self.record.active()
            || !self.field_shown();
        if messages {
            window.focus(&self.focus);
        } else {
            window.focus(&self.input.focus_handle(cx));
        }
    }

    /// `MainWidget::setInnerFocus`: the search while it is used, else the chat.
    pub(super) fn restore_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_wants_focus() {
            window.focus(&self.search.focus_handle(cx));
        } else if self.selected.is_some() {
            self.focus_chat(window, cx);
        } else if !self.search.read(cx).is_empty() || self.search_ui.in_chat.is_some() {
            // `Dialogs::Widget::setInnerFocus`.
            window.focus(&self.search.focus_handle(cx));
        } else {
            window.focus(&self.focus);
        }
    }

    /// Layers and selected text take the keys from the field, and give them back.
    pub(super) fn step_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A focused field has no caret under a menu (Qt's popup focus) and in an
        // inactive window.
        crate::text_input::hide_carets(self.text_ui.menu.is_some() || !window.is_window_active());
        let field = self.input.focus_handle(cx).is_focused(window);
        let layers = self.layers.any();
        let text_selected = self.text_ui_selection_key().is_some();
        let was = std::mem::replace(
            &mut self.focus_ui,
            FocusUi {
                layers,
                text_selected,
            },
        );
        if layers && !was.layers {
            // A box with a field has given it the focus already.
            if field || self.search.focus_handle(cx).is_focused(window) {
                window.focus(&self.focus);
            }
        } else if was.layers && !layers {
            self.restore_focus(window, cx);
        } else if text_selected && !was.text_selected && field {
            // `HistoryInner::setTextSelection`.
            window.focus(&self.focus);
        }
    }

    /// The first thing in the window's body: a press that no field took leaves
    /// the focus where it is. It must run after the other handlers and before the
    /// body's own focus tracking, so it is painted before them.
    pub(super) fn keep_focus_layer(&self, list_right: f32, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        let focus = self.focus.clone();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                window.handle_input(&focus, StrayInput(view.clone()), cx);
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if !phase.bubble() || !bounds.contains(&e.position) {
                        return;
                    }
                    if !window.default_prevented() {
                        window.prevent_default();
                    }
                    // `HistoryWidget::mousePressEvent` with no chat open: the
                    // search loses the focus.
                    let past = f32::from(e.position.x - bounds.left()) > list_right;
                    view.update(cx, |this, cx| {
                        if past && this.selected.is_none() && !this.layers.any() {
                            window.focus(&this.focus);
                            if !this.search.read(cx).is_empty() {
                                window.focus(&this.search.focus_handle(cx));
                            }
                            cx.notify();
                        }
                    });
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }

    /// No field has the focus and nothing else takes the keys.
    fn keys_are_stray(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
            && !self.layers.any()
            && self.text_ui.menu.is_none()
            && self.intro.is_none()
            && !self.record.active()
    }

    /// The field that takes a text typed past the fields, focused now.
    fn stray_field(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TextInput>> {
        // More came before the frame that gives the keys to the field.
        for field in [&self.input, &self.search] {
            if field.focus_handle(cx).is_focused(window) {
                return Some(field.clone());
            }
        }
        if text.is_empty() || !self.keys_are_stray(window) {
            return None;
        }
        cx.notify();
        if self.selected.is_none() {
            // Typing filters the chats; a space only opens the search.
            if text == "?" {
                return None;
            }
            window.focus(&self.search.focus_handle(cx));
            return (text != " ").then(|| self.search.clone());
        }
        if !self.field_shown() {
            return None;
        }
        window.focus(&self.input.focus_handle(cx));
        Some(self.input.clone())
    }

    /// A key no field took (typed text goes to [`StrayInput`]).
    pub(super) fn stray_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.selected.is_none() || !self.keys_are_stray(window) {
            return false;
        }
        let m = &e.keystroke.modifiers;
        let plain = !(m.control || m.alt || m.shift || m.platform);
        let page = f32::from(self.messages_state.viewport_bounds().size.height);
        match e.keystroke.key.as_str() {
            "up" if plain && !self.input.read(cx).has_text() && self.field_shown() => {
                self.empty_field_arrow(-1, cx);
                if self.editing.is_some() {
                    self.focus_chat(window, cx);
                }
                return true;
            }
            "up" if plain => self.scroll_messages(-super::message_actions::KEY_STEP, cx),
            "down" if plain => self.scroll_messages(super::message_actions::KEY_STEP, cx),
            "pageup" if plain => self.scroll_messages(-page, cx),
            "pagedown" if plain => self.scroll_messages(page, cx),
            _ => return false,
        }
        true
    }

    /// `ScrollArea::keyPressEvent`.
    pub(super) fn scroll_messages(&mut self, by: f32, cx: &mut Context<Self>) {
        let (_, max, offset) = self.scroll_metrics(Area::History);
        self.stop_scroll_anim(Area::History);
        let to = offset + super::lg(by);
        self.set_scroll(Area::History, to.clamp(0., max));
        self.stick_to_bottom = by > 0. && to >= max && !self.newer_available;
        self.scrolled(Area::History, cx);
        if by < 0. {
            self.load_older();
        }
        cx.notify();
    }
}
