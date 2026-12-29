//! Bots' buttons: the inline keyboard under a message (`ReplyKeyboard` with
//! `Message::KeyboardStyle`) and the reply keyboard over the field
//! (`BotKeyboard`, `historyBotKeyboardShow` / `Hide`).

use std::sync::Arc;

use std::time::Instant;

use gpui::{
    AnyElement, Bounds, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled,
    WeakEntity, Window, canvas, div, prelude::FluentBuilder,
};
use tdr_data::describe::{BotAction, BotButton, ButtonColor, Markup};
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
/// `botKbButton`, and `botKbTinyButton` for rows of many long buttons: margin,
/// padding, height.
const KB_BUTTON: (f32, f32, f32) = (10., 10., 38.);
const KB_TINY: (f32, f32, f32) = (4., 3., 25.);
/// `botKbScroll` (`defaultSolidScroll`): over and under the buttons, the width of
/// its bar at their right.
const KB_DELTA: f32 = 6.;
const KB_SCROLL: f32 = 14.;
/// `historyComposeFieldMaxHeight`: the field with the keyboard under it.
const KB_MAX_HEIGHT: f32 = 224.;
/// `bubbleRadiusSmall`, `bubbleRadiusLarge`.
const RADIUS_SMALL: f32 = 6.;
const RADIUS_LARGE: f32 = 16.;

/// The reply keyboard the open chat shows (`History::lastKeyboardId`).
pub(super) struct ReplyKeyboard {
    pub msg_id: i32,
    pub rows: Vec<Vec<BotButton>>,
    pub single_use: bool,
    /// As low as its buttons; as high as it may be without it (`_maximizeSize`).
    pub resize: bool,
}

impl MainView {
    /// The buttons under a message, as wide as its bubble.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_inline_keyboard(
        &self,
        (peer, msg_id): (Option<PeerKey>, i32),
        rows: &[Vec<BotButton>],
        width: f32,
        (small_left, small_right): (bool, bool),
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
                    if last_row && b == 0 && !small_left {
                        RADIUS_LARGE
                    } else {
                        RADIUS_SMALL
                    },
                    if last_row && b + 1 == row.len() && !small_right {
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
                let id = SharedString::from(format!("bot-kb-{msg_id}-{r}-{b}"));
                // `KeyboardStyle::paintButtonBg` / `paintButtonStart`.
                let (bg, fg) = match button.color {
                    ButtonColor::Normal => (p.msg_service_bg, p.msg_service_fg),
                    ButtonColor::Primary => (p.bot_kb_inline_primary_bg, WHITE),
                    ButtonColor::Danger => (p.bot_kb_inline_danger_bg, WHITE),
                    ButtonColor::Success => (p.bot_kb_inline_success_bg, WHITE),
                };
                let hover_group = SharedString::from(format!("{id}-g"));
                let loading = peer
                    .and_then(|peer| self.bot_loading.get(&(peer, msg_id, r, b)))
                    .copied();
                if loading.is_some() {
                    window.request_animation_frame();
                }
                let radii = (RADIUS_SMALL, RADIUS_SMALL, bl, br);
                let ripple = self.rounded_ripple(&id, radii, c(p.msg_bot_kb_ripple_bg));
                let view_down = view.clone();
                let view_up = view.clone();
                let view = view.clone();
                let bounds_map = self.bot_button_bounds.clone();
                let bounds_set = self.bot_button_bounds.clone();
                let (down_id, bounds_id) = (id.clone(), id.clone());
                line = line.child(
                    div()
                        .id(id.clone())
                        .relative()
                        .flex_none()
                        .w(gpui::px(button_w))
                        .h(px(INLINE_HEIGHT))
                        .when(b > 0, |d| d.ml(gpui::px(margin)))
                        .rounded_tl(px(RADIUS_SMALL))
                        .rounded_tr(px(RADIUS_SMALL))
                        .rounded_bl(px(bl))
                        .rounded_br(px(br))
                        .overflow_hidden()
                        .bg(c(bg))
                        .group(hover_group.clone())
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(fg))
                        .cursor_pointer()
                        // `msgBotKbOverBgAdd` over the button under the mouse.
                        .child(
                            rounded(div(), radii)
                                .absolute()
                                .size_full()
                                .group_hover(hover_group, |s| s.bg(c(p.msg_bot_kb_over_bg_add))),
                        )
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    bounds_set.borrow_mut().insert(bounds_id.clone(), bounds);
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                        .children(ripple)
                        .children(loading.map(|start| {
                            let outer = width;
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    paint_loading(window, bounds, radii, outer, start);
                                },
                            )
                            .absolute()
                            .size_full()
                        }))
                        .children(loading.map(|_| {
                            // The outline (`kBgOutlineAlpha` of `premiumButtonFg`).
                            div()
                                .absolute()
                                .size_full()
                                .rounded_tl(px(RADIUS_SMALL))
                                .rounded_tr(px(RADIUS_SMALL))
                                .rounded_bl(px(bl))
                                .rounded_br(px(br))
                                .border(gpui::px(lg(1.)))
                                .border_color(gpui::Rgba {
                                    r: 1.,
                                    g: 1.,
                                    b: 1.,
                                    a: 0.5,
                                })
                        }))
                        .child(button_label(button, text_w, fg, 13., window))
                        .children(kind_icon.map(|glyph| {
                            div()
                                .absolute()
                                .top(px(INLINE_ICON_PADDING))
                                .right(px(INLINE_ICON_PADDING))
                                .child(icon(glyph, p.msg_bot_kb_icon_fg, window))
                        }))
                        .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                            let origin = bounds_map
                                .borrow()
                                .get(&down_id)
                                .map(|b: &Bounds<Pixels>| b.origin);
                            let _ = view_down.update(cx, |this, cx| {
                                let center = origin.map_or((0., 0.), |o| {
                                    (f32::from(e.position.x - o.x), f32::from(e.position.y - o.y))
                                });
                                this.press_button(down_id.clone(), center);
                                cx.notify();
                            });
                        })
                        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                            let _ = view_up.update(cx, |this, cx| {
                                this.release_buttons();
                                cx.notify();
                            });
                        })
                        .on_click(move |_, window, cx| {
                            let (true, Some(peer)) = (live, peer) else {
                                return;
                            };
                            let _ = view.update(cx, |this, cx| {
                                if matches!(action, BotAction::Callback(_)) {
                                    this.bot_loading
                                        .entry((peer, msg_id, r, b))
                                        .or_insert_with(Instant::now);
                                }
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

    /// The ripple of a rounded button. GPUI cuts children by a rectangle only, so
    /// it is drawn in columns of a device pixel, each cut by the corners.
    pub(super) fn rounded_ripple(
        &self,
        id: &str,
        radii: (f32, f32, f32, f32),
        color: gpui::Rgba,
    ) -> Option<AnyElement> {
        let (center, shown, fade) = self.ripple_state(id)?;
        let mut color = color;
        color.a *= fade;
        Some(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    let reach = [(0., 0.), (w, 0.), (0., h), (w, h)]
                        .iter()
                        .map(|(x, y): &(f32, f32)| (x - center.0).hypot(y - center.1))
                        .fold(0., f32::max);
                    let radius = reach * shown;
                    let step = 1. / window.scale_factor();
                    let mut x = 0.;
                    while x < w - step / 2. {
                        let dx = x + step / 2. - center.0;
                        let half = (radius * radius - dx * dx).max(0.).sqrt();
                        let (top, bottom) = column_insets(radii, x, step, w);
                        let from = (center.1 - half).max(top);
                        let to = (center.1 + half).min(h - bottom);
                        if to > from {
                            window.paint_quad(gpui::fill(
                                Bounds::new(
                                    bounds.origin + gpui::point(gpui::px(x), gpui::px(from)),
                                    gpui::size(gpui::px(step), gpui::px(to - from)),
                                ),
                                color,
                            ));
                        }
                        x += step;
                    }
                },
            )
            .absolute()
            .size_full()
            .into_any_element(),
        )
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
                // Verified bots' buttons don't ask (`item->getMessageBot()`).
                let verified = |b: &crate::bridge::PeerBadge| {
                    use crate::bridge::PeerBadge as B;
                    matches!(b, B::Verified | B::Status { verified: true, .. })
                };
                // Only bots: a verified channel's post does ask.
                let bot = |k: &PeerKey| k.kind == tdr_data::tdr_storage::PeerKind::User;
                let trusted = (self.chat_item(peer)).is_some_and(|d| {
                    d.kind == tdr_data::describe::PeerKind::Bot && verified(&d.badge)
                }) || (self.messages.iter()).any(|m| {
                    m.id == msg_id
                        && m.post.is_none()
                        && m.author.key.as_ref().is_some_and(bot)
                        && verified(&m.author.badge)
                });
                if trusted {
                    self.open_url(&url, window, cx);
                } else {
                    self.open_hidden_url(&url, window, cx);
                }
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
        // `updateBotKeyboard`: none while replying or editing.
        let replying = self
            .selected
            .is_some_and(|p| self.reply_to.contains_key(&p));
        if self.newer_available || self.thread.is_some() || replying || self.editing.is_some() {
            return None;
        }
        for m in self.messages.iter().rev() {
            match m.markup.as_deref() {
                Some(Markup::Keyboard {
                    rows,
                    single_use,
                    resize,
                    ..
                }) if !m.out => {
                    return Some(ReplyKeyboard {
                        msg_id: m.id,
                        rows: rows.clone(),
                        single_use: *single_use,
                        resize: *resize,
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
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let peer = self.selected?;
        let kb = self.reply_keyboard()?;
        if self.keyboard_hidden(peer, kb.msg_id) {
            return None;
        }
        let p = self.palette();
        let font = scale::font(15.);
        let text_w = |b: &BotButton| {
            super::text_width_emoji(window, &b.text, 15., FontWeight::SEMIBOLD).max(1.)
                + if b.icon.is_some() { lg(24.) } else { 0. }
        };
        // `ReplyKeyboard::isEnoughSpace`: rows of up to three may be cut.
        let enough = kb.rows.iter().filter(|r| r.len() > 3).all(|r| {
            let n = r.len() as f32;
            let room = width
                - lg(KB_BUTTON.0)
                - lg(KB_SCROLL)
                - (n - 1.) * lg(KB_BUTTON.0)
                - n * 2. * lg(KB_BUTTON.1);
            r.iter().map(text_w).sum::<f32>() <= room
        });
        let (margin, padding, height) = if enough { KB_BUTTON } else { KB_TINY };
        let (margin, padding, height) = (lg(margin), lg(padding), lg(height));
        let inner = width - margin - lg(KB_SCROLL);
        // `computeMaxFieldHeight` without the field's one line.
        let available = f32::from(window.viewport_size().height)
            - lg(super::TITLE_HEIGHT)
            - lg(super::TOP_BAR_HEIGHT)
            - 2. * lg(9.)
            - lg(49.);
        let max_h = (lg(KB_MAX_HEIGHT).min(available) - lg(28.)).max(lg(28.));
        let count = kb.rows.len() as f32;
        let mut full_h = 2. * lg(KB_DELTA) + count * height + (count - 1.) * margin;
        if !kb.resize {
            full_h = full_h.max(max_h);
        }
        // `ReplyKeyboard::resize`: the rows share the height.
        let row_h = (full_h - 2. * lg(KB_DELTA) + margin) / count;
        let is_user = self.chat_item(peer).is_some_and(|c| {
            matches!(
                c.kind,
                tdr_data::describe::PeerKind::User | tdr_data::describe::PeerKind::Bot
            )
        });
        let rows = Arc::new(kb.rows);
        let mut column = div().relative().flex_none().w_full().h(gpui::px(full_h));
        let grid = |v: f32| f32::from(scale::dpx((v * scale::get()).round()));
        for (r, row) in rows.iter().enumerate() {
            let texts: Vec<f32> = row.iter().map(text_w).collect();
            let places = row_places(&texts, inner, margin, padding);
            let top = grid(r as f32 * row_h);
            let button_h = grid(row_h - margin);
            for (b, button) in row.iter().enumerate() {
                let action = button.action.clone();
                let text = button.text.clone();
                let msg_id = kb.msg_id;
                let single_use = kb.single_use;
                let id = SharedString::from(format!("reply-kb-{r}-{b}"));
                // `BotKeyboard`'s `Style::paintButtonBg` / `paintButtonStart`;
                // colored buttons ripple in `shadowFg`.
                let (bg, fg, ripple_color, over) = match button.color {
                    ButtonColor::Normal => (
                        p.bot_kb_bg,
                        p.bot_kb_color,
                        p.bot_kb_down_bg,
                        half(c(p.bot_kb_down_bg)),
                    ),
                    color => (
                        match color {
                            ButtonColor::Primary => p.bot_kb_primary_bg,
                            ButtonColor::Danger => p.bot_kb_danger_bg,
                            _ => p.bot_kb_success_bg,
                        },
                        WHITE,
                        p.shadow_fg,
                        c(p.msg_bot_kb_over_bg_add),
                    ),
                };
                let hover_group = SharedString::from(format!("{id}-g"));
                let webview = matches!(button.action, BotAction::WebView(_));
                let (left, button_w) = places[b];
                // `kBotKeyboardRounding`: the keyboard's own corners are large.
                let corner = |yes: bool| if yes { RADIUS_LARGE } else { RADIUS_SMALL };
                let (first, last) = (r == 0, r + 1 == rows.len());
                let radii = (
                    corner(first && b == 0),
                    corner(first && b + 1 == row.len()),
                    corner(last && b == 0),
                    corner(last && b + 1 == row.len()),
                );
                let ripple = self.rounded_ripple(&id, radii, c(ripple_color));
                let (down_id, bounds_id) = (id.clone(), id.clone());
                let bounds_map = self.bot_button_bounds.clone();
                let bounds_set = self.bot_button_bounds.clone();
                column = column.child(
                    rounded(div(), radii)
                        .id(id)
                        .absolute()
                        .left(gpui::px(margin + left))
                        .top(gpui::px(lg(KB_DELTA) + top))
                        .w(gpui::px(button_w))
                        .h(gpui::px(button_h))
                        .overflow_hidden()
                        .bg(c(bg))
                        .group(hover_group.clone())
                        // Not in tdesktop (only inline buttons light up there).
                        .child(
                            rounded(div(), radii)
                                .absolute()
                                .size_full()
                                .group_hover(hover_group, move |s| s.bg(over)),
                        )
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    bounds_set.borrow_mut().insert(bounds_id.clone(), bounds);
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                        .children(ripple)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                                let origin = bounds_map.borrow().get(&down_id).map(|b| b.origin);
                                let center = origin.map_or((0., 0.), |o| {
                                    (f32::from(e.position.x - o.x), f32::from(e.position.y - o.y))
                                });
                                this.press_button(down_id.clone(), center);
                                cx.notify();
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.release_buttons();
                                cx.notify();
                            }),
                        )
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(fg))
                        .cursor_pointer()
                        .child(button_label(
                            button,
                            (button_w - 2. * padding).max(lg(10.)),
                            fg,
                            15.,
                            window,
                        ))
                        .when(webview, |d| {
                            // `markupWebview` in the text's color.
                            d.child(div().absolute().top(px(2.5)).right(px(2.5)).child(icon(
                                Icon::BotKbWebview,
                                fg,
                                window,
                            )))
                        })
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
                                        quote: None,
                                    }),
                                    typed: false,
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
        }
        Some(
            div()
                .id("reply-keyboard")
                .flex_none()
                .w_full()
                .h(gpui::px(full_h.min(max_h)))
                .overflow_y_scroll()
                // One area with the field (`drawField` fills both): no line
                // between them.
                .bg(c(p.history_compose_area_bg))
                .child(column)
                .into_any_element(),
        )
    }
}

fn rounded(d: gpui::Div, (tl, tr, bl, br): (f32, f32, f32, f32)) -> gpui::Div {
    d.rounded_tl(px(tl))
        .rounded_tr(px(tr))
        .rounded_bl(px(bl))
        .rounded_br(px(br))
}

/// `ReplyKeyboard::resize` for one row: the left and the width of each button,
/// `texts` being the widths of their texts.
fn row_places(texts: &[f32], width: f32, skip: f32, padding: f32) -> Vec<(f32, f32)> {
    let n = texts.len() as f32;
    let buttons = width - (n - 1.) * skip;
    let enough = buttons - n * 2. * padding >= texts.iter().sum::<f32>();
    let w = if enough {
        buttons / n
    } else {
        ((buttons - n * 2. * padding) / n + 2. * padding).max(2. * padding)
    };
    let s = scale::get();
    let floor = |v: f32| (v * s + 0.01).floor() / s;
    (0..texts.len())
        .map(|i| {
            let x = i as f32 * (w + skip);
            (floor(x), floor(x + w) - floor(x))
        })
        .collect()
}

const WHITE: tdr_theme::Color = tdr_theme::Color(0xffffffff);

fn half(mut color: gpui::Rgba) -> gpui::Rgba {
    color.a *= 0.5;
    color
}

/// A button's text, one line cut to `width`: a custom emoji first when it has
/// one (`Visual::iconId`), the stars currency of a Buy button as a star
/// (`kCreditsCurrency` replaced in `ReplyKeyboard`).
pub(super) fn button_label(
    button: &BotButton,
    width: f32,
    color: tdr_theme::Color,
    font_size: f32,
    window: &Window,
) -> AnyElement {
    if button.action == BotAction::Buy {
        // The stars currency and the star emoji become `starIconEmojiLarge`
        // (the star in the text's color, `padding.top` -2).
        let text = replace_word(&button.text, "XTR", "\u{2b50}").replace('\u{fe0f}', "");
        let mut row = div()
            .flex()
            .items_center()
            .justify_center()
            .w(gpui::px(width));
        for (i, part) in text.split('\u{2b50}').enumerate() {
            if i > 0 {
                row = row.child(div().flex_none().relative().top(px(-2.)).child(icon(
                    Icon::StarLarge,
                    color,
                    window,
                )));
            }
            if !part.is_empty() {
                row = row.child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .child(part.to_string()),
                );
            }
        }
        return row.into_any_element();
    }
    let text = button.text.clone();
    let side = crate::custom_emoji::size_normal();
    let size = f32::from(scale::dpx(side as f32));
    let emoji = button.icon.map(|id| {
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let y = bounds.top() + (bounds.size.height - gpui::px(size)) / 2.;
                crate::custom_emoji::paint(
                    id,
                    gpui::point(bounds.left(), y),
                    side,
                    c(color).into(),
                    window,
                );
            },
        )
        .flex_none()
        .w(gpui::px(size))
        .h_full()
        .when(!text.is_empty(), |d| d.mr(px(4.)))
    });
    let room = width - emoji.as_ref().map_or(0., |_| size + lg(4.));
    div()
        .flex()
        .h_full()
        .items_center()
        .justify_center()
        .w(gpui::px(width))
        .children(emoji)
        .when(!text.is_empty(), |d| {
            d.child(
                // `one_line` takes its parent's width: as wide as the text
                // (centered with its emoji), cut at the room left.
                div()
                    .flex()
                    .justify_center()
                    .w(gpui::px(
                        (super::text_width_emoji(window, &text, font_size, FontWeight::SEMIBOLD)
                            .ceil()
                            + 1.)
                            .min(room.max(lg(10.))),
                    ))
                    .child(one_line(text).centered()),
            )
        })
        .into_any_element()
}

/// `text` with `word` (whole) replaced by `with`.
fn replace_word(text: &str, word: &str, with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(word) {
        let before = rest[..at].chars().next_back();
        let after = rest[at + word.len()..].chars().next();
        let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '_');
        out.push_str(&rest[..at]);
        if boundary(before) && boundary(after) {
            out.push_str(with);
        } else {
            out.push_str(word);
        }
        rest = &rest[at + word.len()..];
    }
    out.push_str(rest);
    out
}

/// How much the corners cut a `step` wide column at `x` of a `w` wide button, at
/// its top and bottom.
fn column_insets((tl, tr, bl, br): (f32, f32, f32, f32), x: f32, step: f32, w: f32) -> (f32, f32) {
    let inset = |radius: f32, dx: f32| {
        let r = lg(radius);
        if dx >= r {
            0.
        } else {
            let d = r - dx;
            r - (r * r - d * d).max(0.).sqrt()
        }
    };
    let right = w - x - step;
    (
        inset(tl, x).max(inset(tr, right)),
        inset(bl, x).max(inset(br, right)),
    )
}

/// `KeyboardStyle::paintButtonLoading`: a glare (`Ui::GlareEffect`, as wide
/// as the keyboard, its middle half as opaque as `premiumButtonFg`) sweeps
/// over the button every 1.1 s, inside its rounded shape (drawn in columns
/// of a device pixel, each cut by the corners).
fn paint_loading(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    radii: (f32, f32, f32, f32),
    outer: f32,
    start: Instant,
) {
    const DURATION: f32 = 1.1;
    const MAX_OPAQUE: f32 = 0.5;
    let progress = (start.elapsed().as_secs_f32() % DURATION) / DURATION;
    let scale = window.scale_factor();
    let (left, top) = (f32::from(bounds.left()), f32::from(bounds.top()));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let glare_w = outer.max(w);
    let from = -glare_w + 2. * glare_w * progress;
    let step = 1. / scale;
    let mut x = from.max(0.);
    let till = (from + glare_w).min(w);
    while x < till {
        let t = (x + step / 2. - from) / glare_w;
        let alpha = MAX_OPAQUE * (1. - (2. * t - 1.).abs());
        let (top_inset, bottom_inset) = column_insets(radii, x, step, w);
        if alpha > 0.004 && h - top_inset - bottom_inset > 0. {
            window.paint_quad(gpui::fill(
                Bounds::new(
                    gpui::point(gpui::px(left + x), gpui::px(top + top_inset)),
                    gpui::size(gpui::px(step), gpui::px(h - top_inset - bottom_inset)),
                ),
                gpui::Rgba {
                    r: 1.,
                    g: 1.,
                    b: 1.,
                    a: alpha,
                },
            ));
        }
        x += step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_share_the_row() {
        assert_eq!(
            row_places(&[20., 30.], 210., 10., 10.),
            [(0., 100.), (110., 100.)]
        );
        // Long texts are cut, the widths stay equal.
        let places = row_places(&[300., 30.], 210., 10., 10.);
        assert_eq!(places, [(0., 100.), (110., 100.)]);
    }
}
