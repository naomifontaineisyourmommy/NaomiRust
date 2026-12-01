//! Bots' buttons: the inline keyboard under a message (`ReplyKeyboard` with
//! `Message::KeyboardStyle`) and the reply keyboard over the field
//! (`BotKeyboard`, `historyBotKeyboardShow` / `Hide`).

use std::sync::Arc;

use gpui::{
    AnyElement, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, div,
    prelude::FluentBuilder,
};
use tdr_data::describe::{BotAction, BotButton, Markup};
use tdr_data::tdr_storage::PeerKey;

use super::{MainView, c};
use crate::bridge::Command;
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::scale::{self, lg, px};

/// `msgBotKbButton`: the gap between buttons (and above them), the text's side
/// padding, the height; `msgBotKbIconPadding`.
const INLINE_MARGIN: f32 = 2.;
const INLINE_PADDING: f32 = 10.;
const INLINE_HEIGHT: f32 = 36.;
const INLINE_ICON_PADDING: f32 = 4.;
/// `botKbButton`: margin, padding, height; the panel's own padding.
const KB_MARGIN: f32 = 10.;
const KB_HEIGHT: f32 = 38.;
/// The panel at most this tall (`historyComposeFieldMaxHeight` and more).
const KB_MAX_HEIGHT: f32 = 240.;
/// `bubbleRadiusSmall`, `bubbleRadiusLarge`.
const RADIUS_SMALL: f32 = 6.;
const RADIUS_LARGE: f32 = 16.;

/// The reply keyboard the open chat shows (`History::lastKeyboardId`).
pub(super) struct ReplyKeyboard {
    pub msg_id: i32,
    pub rows: Vec<Vec<BotButton>>,
    pub single_use: bool,
}

impl MainView {
    /// The buttons under a message, as wide as its bubble.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_inline_keyboard(
        &self,
        peer: Option<PeerKey>,
        msg_id: i32,
        rows: &[Vec<BotButton>],
        width: f32,
        live: bool,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(13.);
        let margin = lg(INLINE_MARGIN);
        let count = rows.len();
        let mut column = div().flex_none().w(gpui::px(width)).flex().flex_col();
        for (r, row) in rows.iter().enumerate() {
            let n = row.len().max(1) as f32;
            let button_w = ((width - (n - 1.) * margin) / n).floor();
            let mut line = div().flex().mt(gpui::px(margin));
            for (b, button) in row.iter().enumerate() {
                let last_row = r + 1 == count;
                // The keyboard's outer bottom corners follow the bubble's.
                let (bl, br) = (
                    if last_row && b == 0 {
                        RADIUS_LARGE
                    } else {
                        RADIUS_SMALL
                    },
                    if last_row && b + 1 == row.len() {
                        RADIUS_LARGE
                    } else {
                        RADIUS_SMALL
                    },
                );
                let kind_icon = match &button.action {
                    BotAction::Url(_) | BotAction::UrlAuth(_) => Some(Icon::BotKbUrl),
                    BotAction::SwitchInline { .. } => Some(Icon::BotKbSwitch),
                    BotAction::Buy => Some(Icon::BotKbPayment),
                    BotAction::WebView(_) => Some(Icon::BotKbWebview),
                    BotAction::Copy(_) => Some(Icon::BotKbCopy),
                    _ => None,
                };
                let text_w = (button_w - 2. * lg(INLINE_PADDING)).max(lg(10.));
                let action = button.action.clone();
                let view = view.clone();
                line = line.child(
                    div()
                        .id(SharedString::from(format!("bot-kb-{msg_id}-{r}-{b}")))
                        .relative()
                        .flex_none()
                        .w(gpui::px(button_w))
                        .h(px(INLINE_HEIGHT))
                        .when(b > 0, |d| d.ml(gpui::px(margin)))
                        .rounded_tl(px(RADIUS_SMALL))
                        .rounded_tr(px(RADIUS_SMALL))
                        .rounded_bl(px(bl))
                        .rounded_br(px(br))
                        .bg(c(p.msg_service_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.msg_service_fg))
                        .cursor_pointer()
                        .child(
                            div()
                                .flex()
                                .justify_center()
                                .w(gpui::px(text_w))
                                .child(one_line(button.text.clone()).centered()),
                        )
                        .children(kind_icon.map(|glyph| {
                            div()
                                .absolute()
                                .top(px(INLINE_ICON_PADDING))
                                .right(px(INLINE_ICON_PADDING))
                                .child(icon(glyph, p.msg_service_fg, window))
                        }))
                        .on_click(move |_, window, cx| {
                            let (true, Some(peer)) = (live, peer) else {
                                return;
                            };
                            let _ = view.update(cx, |this, cx| {
                                this.press_bot_button(peer, msg_id, &action, window, cx);
                                cx.notify();
                            });
                        }),
                );
            }
            column = column.child(line);
        }
        column.into_any_element()
    }

    /// `ReplyMarkupClickHandler::onClick` for each kind of button.
    pub(super) fn press_bot_button(
        &mut self,
        peer: PeerKey,
        msg_id: i32,
        action: &BotAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            BotAction::Url(url) | BotAction::UrlAuth(url) => {
                let url = url.clone();
                self.open_url(&url, window, cx);
            }
            BotAction::Callback(data) => {
                let _ = self.commands.send(Command::BotCallback {
                    peer,
                    msg_id,
                    data: data.clone(),
                });
            }
            BotAction::Copy(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                self.show_toast("Text copied to clipboard.", None);
            }
            BotAction::UserProfile(id) => {
                self.go_to_original(PeerKey::user(*id), None, window, cx);
            }
            BotAction::Text => {}
            // Mini apps, inline mode, games, payments and the requests are
            // not here yet (`docs/BACKLOG.md`).
            _ => self.show_toast("This button is not supported yet.", None),
        }
    }

    /// The open chat's reply keyboard: the newest message with a keyboard (or
    /// its removal) among the latest ones shown.
    pub(super) fn reply_keyboard(&self) -> Option<ReplyKeyboard> {
        if self.newer_available || self.thread.is_some() {
            return None;
        }
        for m in self.messages.iter().rev() {
            match m.markup.as_deref() {
                Some(Markup::Keyboard {
                    rows, single_use, ..
                }) if !m.out => {
                    return Some(ReplyKeyboard {
                        msg_id: m.id,
                        rows: rows.clone(),
                        single_use: *single_use,
                    });
                }
                Some(Markup::Hide | Markup::ForceReply { .. }) => return None,
                _ => {}
            }
        }
        None
    }

    fn keyboard_hidden(&self, peer: PeerKey, msg_id: i32) -> bool {
        self.bot_keyboard_hidden.get(&peer) == Some(&msg_id)
    }

    /// `historyBotKeyboardShow` / `Hide` by the emoji button.
    pub(super) fn render_bot_keyboard_toggle(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let peer = self.selected?;
        let kb = self.reply_keyboard()?;
        let hidden = self.keyboard_hidden(peer, kb.msg_id);
        let p = self.palette();
        let msg_id = kb.msg_id;
        Some(self.icon_button(
            "compose-bot-kb",
            if hidden {
                Icon::BotKeyboardShow
            } else {
                Icon::BotKeyboardHide
            },
            (
                super::chrome::COMPOSE_BUTTON_WIDTH,
                super::chrome::COMPOSE_BUTTON_HEIGHT,
            ),
            None,
            (super::chrome::COMPOSE_RIPPLE, 40.),
            (p.history_compose_icon_fg, p.history_compose_icon_fg_over),
            window,
            cx,
            move |this, _, cx| {
                if this.bot_keyboard_hidden.get(&peer) == Some(&msg_id) {
                    this.bot_keyboard_hidden.remove(&peer);
                } else {
                    this.bot_keyboard_hidden.insert(peer, msg_id);
                }
                cx.notify();
            },
        ))
    }

    /// `BotKeyboard`: the rows of buttons over the field.
    pub(super) fn render_reply_keyboard(
        &self,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let peer = self.selected?;
        let kb = self.reply_keyboard()?;
        if self.keyboard_hidden(peer, kb.msg_id) {
            return None;
        }
        let p = self.palette();
        let font = scale::font(15.);
        let margin = lg(KB_MARGIN);
        let is_user = self.chat_item(peer).is_some_and(|c| {
            matches!(
                c.kind,
                tdr_data::describe::PeerKind::User | tdr_data::describe::PeerKind::Bot
            )
        });
        let rows = Arc::new(kb.rows);
        let mut column = div().flex().flex_col().p(gpui::px(margin / 2.));
        for (r, row) in rows.iter().enumerate() {
            let n = row.len().max(1) as f32;
            let inner = width - margin;
            let button_w = ((inner - n * margin) / n).floor();
            let mut line = div().flex().py(gpui::px(margin / 2.));
            for (b, button) in row.iter().enumerate() {
                let action = button.action.clone();
                let text = button.text.clone();
                let msg_id = kb.msg_id;
                let single_use = kb.single_use;
                line = line.child(
                    div()
                        .id(SharedString::from(format!("reply-kb-{r}-{b}")))
                        .flex_none()
                        .mx(gpui::px(margin / 2.))
                        .w(gpui::px(button_w))
                        .h(px(KB_HEIGHT))
                        .rounded(px(RADIUS_SMALL))
                        .bg(c(p.bot_kb_bg))
                        .hover(|s| s.bg(c(p.bot_kb_down_bg)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.bot_kb_color))
                        .cursor_pointer()
                        .child(
                            div()
                                .w(gpui::px((button_w - 2. * lg(KB_MARGIN)).max(lg(10.))))
                                .flex()
                                .justify_center()
                                .child(one_line(button.text.clone()).centered()),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if action == BotAction::Text {
                                // `HistoryWidget::sendBotCommand`: in groups
                                // it replies to the keyboard's message.
                                let _ = this.commands.send(Command::Send {
                                    peer,
                                    text: text.clone(),
                                    entities: Vec::new(),
                                    reply_to: (!is_user).then_some(tdr_data::OutReply {
                                        msg_id,
                                        top_id: None,
                                    }),
                                });
                                this.stick_to_bottom = true;
                                if single_use {
                                    this.bot_keyboard_hidden.insert(peer, msg_id);
                                }
                            } else {
                                this.press_bot_button(peer, msg_id, &action, window, cx);
                            }
                            cx.notify();
                        })),
                );
            }
            column = column.child(line);
        }
        Some(
            div()
                .id("reply-keyboard")
                .flex_none()
                .w_full()
                .max_h(px(KB_MAX_HEIGHT))
                .overflow_y_scroll()
                .bg(c(p.history_compose_area_bg))
                .border_t_1()
                .border_color(c(p.shadow_fg))
                .child(column)
                .into_any_element(),
        )
    }
}
