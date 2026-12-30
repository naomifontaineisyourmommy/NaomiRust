//! A bot's commands over the message field (`FieldAutocomplete` with bot commands):
//! all of them by the "Menu" button, those that begin as the typed "/text" while it
//! is written. A click or Enter sends the command, Tab writes it into the field.

use std::time::Duration;

use gpui::{
    AnyElement, Context, Focusable, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, ScrollHandle, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use tdr_data::describe::BotCommand;
use tdr_data::tdr_storage::PeerKey;

use super::{FONT_SIZE, Fade, MainView, c, text_width};
use crate::emoji_suggest::Key;
use crate::one_line::one_line;
use crate::scale::{self, lg, px};

/// `mentionHeight`, `mentionPadding`, `mentionTop`, `mentionPhotoSize`.
const ROW: f32 = 40.;
const PADDING: (f32, f32) = (8., 5.);
const TEXT_TOP: f32 = 11.;
const PHOTO: f32 = 33.;
/// The rows in view at most (`FieldAutocomplete::recount`).
const MAX_ROWS: f32 = 4.5;
/// `emojiPanDuration`.
const FADE: Duration = Duration::from_millis(200);

pub(super) struct BotCommands {
    peer: Option<PeerKey>,
    /// Opened by the button: every command, whatever the field has.
    all: bool,
    /// The field's text at the last frame, and the one Esc closed the list at.
    text: String,
    closed_at: Option<String>,
    rows: Vec<BotCommand>,
    selected: usize,
    shown: Fade,
    scroll: ScrollHandle,
}

impl Default for BotCommands {
    fn default() -> Self {
        Self {
            peer: None,
            all: false,
            text: String::new(),
            closed_at: None,
            rows: Vec::new(),
            selected: 0,
            shown: Fade::new(0., FADE),
            scroll: ScrollHandle::new(),
        }
    }
}

/// The commands a typed "/text" may mean; none once a space follows.
fn matching(commands: &[BotCommand], text: &str) -> Vec<BotCommand> {
    let Some(typed) = text.strip_prefix('/') else {
        return Vec::new();
    };
    if typed.contains(char::is_whitespace) {
        return Vec::new();
    }
    let typed = typed.to_lowercase();
    commands
        .iter()
        .filter(|c| c.command.to_lowercase().starts_with(&typed))
        .cloned()
        .collect()
}

/// The row after a key: around the ends (`moveSel`).
fn step(selected: usize, delta: i32, count: usize) -> usize {
    let count = count.max(1) as i32;
    (selected as i32 + delta).rem_euclid(count) as usize
}

impl MainView {
    pub(super) fn toggle_bot_commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ui = &mut self.bot_commands;
        ui.all = ui.shown.to <= 0.;
        ui.closed_at = (!ui.all).then(|| ui.text.clone());
        window.focus(&self.input.focus_handle(cx));
        cx.notify();
    }

    /// Esc.
    pub(super) fn hide_bot_commands(&mut self, cx: &Context<Self>) -> bool {
        let ui = &mut self.bot_commands;
        if ui.shown.to <= 0. {
            return false;
        }
        ui.all = false;
        ui.closed_at = Some(self.input.read(cx).text().to_string());
        true
    }

    /// Each frame: the rows for the field's text, and the keys the field gave.
    pub(super) fn update_bot_commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let peer = self.selected.filter(|_| self.thread.is_none());
        let commands = peer
            .and_then(|p| self.chat_item(p))
            .and_then(|d| d.extra.bot_menu.as_ref())
            .map(|m| m.commands.clone())
            .unwrap_or_default();
        let text = self.input.read(cx).text().to_string();
        let editing = self.editing.is_some();
        let ui = &mut self.bot_commands;
        if ui.peer != peer {
            *ui = BotCommands {
                peer,
                ..Default::default()
            };
        } else if ui.text != text {
            ui.all = false;
            ui.closed_at = None;
        }
        ui.text = text;
        let rows = if commands.is_empty() || editing {
            Vec::new()
        } else if ui.all {
            commands
        } else if ui.closed_at.as_ref() == Some(&ui.text) {
            Vec::new()
        } else {
            matching(&commands, &ui.text)
        };
        let open = !rows.is_empty();
        // The last rows stay while the list fades out.
        if open && (rows != ui.rows || ui.shown.to <= 0.) {
            ui.rows = rows;
            ui.selected = 0;
            ui.scroll.set_offset(Default::default());
        }
        ui.shown.set(f32::from(open));
        if ui.shown.animating() {
            window.request_animation_frame();
        }
        let keys = {
            let mut suggest = self.emoji_suggest.borrow_mut();
            suggest.list_open = open;
            std::mem::take(&mut suggest.list_keys)
        };
        if !open {
            return;
        }
        for key in keys {
            match key {
                Key::Line(delta) => {
                    let ui = &mut self.bot_commands;
                    ui.selected = step(ui.selected, delta, ui.rows.len());
                    ui.scroll.scroll_to_item(ui.selected);
                    cx.notify();
                }
                Key::Enter => self.choose_bot_command(self.bot_commands.selected, false, cx),
                Key::Tab => self.choose_bot_command(self.bot_commands.selected, true, cx),
                Key::Arrow(_) => {}
            }
        }
    }

    /// `_botCommandChosen`: sent, or written into the field.
    fn choose_bot_command(&mut self, index: usize, write: bool, cx: &mut Context<Self>) {
        let ui = &mut self.bot_commands;
        let (Some(peer), Some(row)) = (ui.peer, ui.rows.get(index)) else {
            return;
        };
        let command = format!("/{}", row.command);
        let typed = !ui.all;
        ui.all = false;
        if write {
            self.input
                .update(cx, |i, cx| i.set_text(format!("{command} "), cx));
        } else {
            if typed {
                self.input.update(cx, |i, cx| i.set_text(String::new(), cx));
            }
            self.send_command_text(peer, command, None);
        }
        cx.notify();
    }

    /// The list at the bottom of the messages, as wide as they are.
    pub(super) fn render_bot_commands(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ui = &self.bot_commands;
        let shown = ui.shown.value();
        if shown <= 0. {
            return None;
        }
        let bot = self.chat_item(ui.peer?)?;
        let p = self.palette();
        let font = scale::font(FONT_SIZE);
        let left = 2. * lg(PADDING.0) + lg(PHOTO);
        let rows = ui.rows.iter().enumerate().map(|(i, row)| {
            let over = i == ui.selected;
            let name = format!("/{}", row.command);
            let name_w = text_width(window, &name, FONT_SIZE, FontWeight::SEMIBOLD).ceil() + 1.;
            div()
                .id(("bot-command", i))
                .relative()
                .flex_none()
                .w_full()
                .h(px(ROW))
                .cursor_pointer()
                .when(over, |d| d.bg(c(p.window_bg_over)))
                .child(
                    div()
                        .absolute()
                        .left(px(PADDING.0))
                        .top(px(PADDING.1))
                        .child(self.chat_userpic(PHOTO, bot)),
                )
                .child(
                    div()
                        .absolute()
                        .left(gpui::px(left))
                        .right(px(PADDING.0))
                        .top(px(TEXT_TOP))
                        .h(font.line_height())
                        .flex()
                        .child(
                            div()
                                .flex_none()
                                .w(gpui::px(name_w))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c(p.window_fg))
                                .child(one_line(name)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .pl(px(PADDING.0))
                                .text_color(c(if over {
                                    p.window_sub_text_fg_over
                                } else {
                                    p.window_sub_text_fg
                                }))
                                .child(one_line(row.description.clone())),
                        ),
                )
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.bot_commands.selected != i {
                        this.bot_commands.selected = i;
                        cx.notify();
                    }
                }))
                // The field keeps the focus.
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choose_bot_command(i, false, cx);
                }))
        });
        let line = || {
            div()
                .flex_none()
                .w_full()
                .h(gpui::px(1.))
                .bg(c(p.shadow_fg))
        };
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .flex()
                .flex_col()
                .bg(c(p.window_bg))
                .text_size(font.size)
                .line_height(font.line_height())
                .opacity(shown)
                .child(line())
                .child(
                    div()
                        .id("bot-commands")
                        .w_full()
                        .max_h(px(ROW * MAX_ROWS))
                        .flex()
                        .flex_col()
                        .overflow_y_scroll()
                        .track_scroll(&ui.scroll)
                        .children(rows),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commands() -> Vec<BotCommand> {
        ["start", "Status", "help"]
            .map(|c| BotCommand {
                command: c.into(),
                description: String::new(),
            })
            .to_vec()
    }

    #[test]
    fn typed_text_filters_the_commands() {
        let names = |text: &str| {
            matching(&commands(), text)
                .into_iter()
                .map(|c| c.command)
                .collect::<Vec<_>>()
        };
        assert_eq!(names("/"), ["start", "Status", "help"]);
        assert_eq!(names("/ST"), ["start", "Status"]);
        assert!(names("/start now").is_empty());
        assert!(names("start").is_empty());
        assert!(names("").is_empty());
    }

    #[test]
    fn keys_go_around() {
        assert_eq!(step(0, -1, 3), 2);
        assert_eq!(step(2, 1, 3), 0);
        assert_eq!(step(1, 1, 3), 2);
    }
}
