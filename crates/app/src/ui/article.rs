//! Articles inside of messages (`iv/markdown`, rich messages): the pictures,
//! files and buttons that stand between the paragraphs of the text. The text
//! itself, its headings, lists and rules are `rich_text`'s.

use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, Corners, FontWeight, MouseButton, Pixels, SharedString, WeakEntity, Window,
    canvas, div,
};
use tdr_data::describe::{BotAction, BotButton, ButtonColor};
use tdr_data::rich::{ButtonsAlign, Object};
use tdr_data::tdr_storage::PeerKey;

use super::bot_keyboard::button_label;
use super::{MainView, c, icon, media, text_width_emoji};
use crate::icons::Icon;
use crate::rich_text::Layout;
use crate::scale::{self, lg, px};

// iv.style: defaultMarkdownButtonRow.
const BUTTON_HEIGHT: f32 = 26.;
const BUTTON_SPACING: f32 = 6.;
const BUTTON_PADDING: f32 = 17.;
const BUTTON_MIN_PADDING: f32 = 4.;
const BUTTON_ICON_EXTRA: f32 = 10.;
const BUTTON_ICON_POSITION: (f32, f32) = (6., 5.);
const BUTTON_FONT: f32 = 13.;
const TINT_BG_OPACITY: f32 = 0.12;
const TINT_RIPPLE_OPACITY: f32 = 0.22;
const DISABLED_OPACITY: f32 = 0.33;

/// `msgPadding`: what pictures go over.
pub(crate) fn bubble_padding() -> (f32, f32) {
    (lg(super::MSG_PADDING_X), lg(super::MSG_PADDING_Y))
}

pub(crate) fn is_media(object: &Object) -> bool {
    matches!(object, Object::Media(_))
}

fn button_icon(action: &BotAction) -> Option<Icon> {
    match action {
        BotAction::Url(_) | BotAction::UrlAuth(_) => Some(Icon::BotKbUrl),
        BotAction::SwitchInline { .. } => Some(Icon::BotKbSwitch),
        BotAction::Buy => Some(Icon::BotKbPayment),
        BotAction::WebView(_) => Some(Icon::BotKbWebview),
        BotAction::Copy(_) => Some(Icon::BotKbCopy),
        _ => None,
    }
}

/// `NaturalButtonWidth`.
fn button_width(button: &BotButton, window: &Window) -> f32 {
    let extra = button_icon(&button.action).map_or(0., |_| lg(BUTTON_ICON_EXTRA));
    let text = text_width_emoji(window, &button.text, BUTTON_FONT, FontWeight::SEMIBOLD).ceil();
    (text + 2. * lg(BUTTON_PADDING) + extra).max(lg(BUTTON_HEIGHT))
}

/// The width an object asks for, in the text's band.
pub(crate) fn natural_width(object: &Object, window: &Window) -> f32 {
    match object {
        Object::Media(views) => {
            let most = lg(super::MSG_MAX_WIDTH);
            media::article_media_width(views, most) - 2. * bubble_padding().0
        }
        Object::Buttons { buttons, .. } => {
            let widths: f32 = buttons.iter().map(|b| button_width(b, window)).sum();
            widths + buttons.len().saturating_sub(1) as f32 * lg(BUTTON_SPACING)
        }
        Object::Rule => 0.,
    }
}

/// An object's height at `width`.
pub(crate) fn height(object: &Object, width: f32) -> f32 {
    match object {
        Object::Media(views) => media::article_media_size(views, width).1,
        Object::Buttons { .. } => lg(BUTTON_HEIGHT),
        Object::Rule => lg(1.),
    }
}

/// `DistributeButtonCells`: the row shared by the buttons' natural widths, none
/// narrower than `floor` while there is room.
fn distribute(weights: &[f32], available: f32, spacing: f32, floor: f32) -> Vec<f32> {
    let count = weights.len();
    let free = (available - count.saturating_sub(1) as f32 * spacing).max(0.);
    let floor = if count as f32 * floor > free {
        0.
    } else {
        floor
    };
    let mut pinned = vec![false; count];
    loop {
        let pinned_count = pinned.iter().filter(|p| **p).count();
        let total: f32 = (weights.iter().zip(&pinned))
            .filter(|(_, p)| !**p)
            .map(|(w, _)| w)
            .sum();
        let share = free - pinned_count as f32 * floor;
        let widths: Vec<f32> = (weights.iter().zip(&pinned))
            .map(|(w, p)| {
                if *p {
                    floor
                } else if total > 0. {
                    share * w / total
                } else {
                    0.
                }
            })
            .collect();
        let mut added = false;
        for (k, w) in widths.iter().enumerate() {
            if !pinned[k] && *w < floor - 0.01 {
                pinned[k] = true;
                added = true;
            }
        }
        if !added {
            return widths;
        }
    }
}

impl MainView {
    /// The objects over the text, each at its place. `top` are the bubble's
    /// corners, for a picture that starts it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_article_objects(
        &self,
        layout: &Layout,
        key: (PeerKey, i32),
        out: bool,
        live: bool,
        top: Option<(Pixels, Pixels)>,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> Vec<AnyElement> {
        let mut elements = Vec::new();
        for (object, bounds, index) in layout.objects() {
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let element = match object.as_ref() {
                Object::Rule => continue,
                Object::Media(views) => {
                    let Some(plan) = self.article_plan(views, key.1) else {
                        continue;
                    };
                    let (own, _) = media::article_media_size(views, w);
                    let zero = gpui::px(0.);
                    // Rounded with the bubble when it takes its whole width.
                    let (tl, tr) = match top {
                        Some(corners) if index == 0 && own >= w - 0.5 => corners,
                        _ => (zero, zero),
                    };
                    let corners = Corners {
                        top_left: tl,
                        top_right: tr,
                        bottom_left: zero,
                        bottom_right: zero,
                    };
                    div()
                        .absolute()
                        .top_0()
                        .left(gpui::px((w - own) / 2.))
                        .child(self.render_media(
                            &plan,
                            key,
                            (own, h),
                            corners,
                            (out, true, true),
                            window,
                        ))
                        .into_any_element()
                }
                Object::Buttons { align, buttons } => self.render_article_buttons(
                    buttons,
                    *align,
                    (key, index),
                    w,
                    (out, live),
                    view,
                    window,
                ),
            };
            elements.push(
                div()
                    .absolute()
                    .left(bounds.origin.x)
                    .top(bounds.origin.y)
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .child(element)
                    .into_any_element(),
            );
        }
        elements
    }

    /// `PaintButtonRow`: pills over the row's width or at a side of it.
    #[allow(clippy::too_many_arguments)]
    fn render_article_buttons(
        &self,
        buttons: &[BotButton],
        align: ButtonsAlign,
        ((peer, msg_id), index): ((PeerKey, i32), usize),
        width: f32,
        (out, live): (bool, bool),
        view: &WeakEntity<Self>,
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let spacing = lg(BUTTON_SPACING);
        let natural: Vec<f32> = buttons.iter().map(|b| button_width(b, window)).collect();
        let total: f32 =
            natural.iter().sum::<f32>() + buttons.len().saturating_sub(1) as f32 * spacing;
        let (widths, mut x) = if align == ButtonsAlign::Stretch || total > width {
            (distribute(&natural, width, spacing, lg(BUTTON_HEIGHT)), 0.)
        } else {
            let x = match align {
                ButtonsAlign::Center => (width - total) / 2.,
                ButtonsAlign::Right => width - total,
                _ => 0.,
            };
            (natural, x)
        };
        let font = scale::font(BUTTON_FONT);
        let radius = BUTTON_HEIGHT / 2.;
        let tint = |color: tdr_theme::Color, alpha: f32| {
            let mut tinted = c(color);
            tinted.a = alpha;
            tinted
        };
        let mut row = div().relative().w(gpui::px(width)).h(px(BUTTON_HEIGHT));
        for (k, (button, w)) in buttons.iter().zip(widths).enumerate() {
            let (bg, ripple, fg) = match button.color {
                ButtonColor::Primary if out => (
                    c(p.msg_out_reply_bar_color),
                    c(p.msg_file_out_bg),
                    p.msg_out_bg,
                ),
                ButtonColor::Primary => (
                    c(p.active_button_bg),
                    c(p.active_button_bg_ripple),
                    p.active_button_fg,
                ),
                ButtonColor::Success | ButtonColor::Danger => {
                    let color = if button.color == ButtonColor::Success {
                        p.history_peer2_name_fg
                    } else {
                        p.history_peer1_name_fg
                    };
                    (
                        tint(color, TINT_BG_OPACITY),
                        tint(color, TINT_RIPPLE_OPACITY),
                        color,
                    )
                }
                ButtonColor::Normal if out => (
                    tint(p.msg_out_reply_bar_color, TINT_BG_OPACITY),
                    tint(p.msg_out_reply_bar_color, TINT_RIPPLE_OPACITY),
                    p.msg_out_reply_bar_color,
                ),
                ButtonColor::Normal => {
                    (c(p.window_bg_over), c(p.window_bg_ripple), p.window_bold_fg)
                }
            };
            let id = SharedString::from(format!("article-{}-{msg_id}-{index}-{k}", peer.id));
            let radii = (radius, radius, radius, radius);
            let disabled = button.action == BotAction::Disabled;
            let action = button.action.clone();
            let bounds_set = self.bot_button_bounds.clone();
            let bounds_map = self.bot_button_bounds.clone();
            let (set_id, down_id) = (id.clone(), id.clone());
            let (view_down, view_up, view) = (view.clone(), view.clone(), view.clone());
            let label_w = (w - 2. * lg(BUTTON_MIN_PADDING)).max(1.);
            row = row.child(
                div()
                    .id(id.clone())
                    .absolute()
                    .top_0()
                    .left(gpui::px(x))
                    .w(gpui::px(w))
                    .h(px(BUTTON_HEIGHT))
                    .rounded(px(radius))
                    .bg(bg)
                    .when(disabled, |d| d.opacity(DISABLED_OPACITY))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(fg))
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                bounds_set.borrow_mut().insert(set_id.clone(), bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .children(self.rounded_ripple(&id, radii, ripple))
                    .child(button_label(button, label_w, fg, BUTTON_FONT, window))
                    .children(button_icon(&button.action).map(|glyph| {
                        div()
                            .absolute()
                            .right(px(BUTTON_ICON_POSITION.0))
                            .top(px(BUTTON_ICON_POSITION.1))
                            .child(icon(glyph, fg, window))
                    }))
                    .when(live && !disabled, |d| {
                        d.cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                                cx.stop_propagation();
                                let origin = bounds_map
                                    .borrow()
                                    .get(&down_id)
                                    .map(|b: &Bounds<Pixels>| b.origin);
                                let _ = view_down.update(cx, |this, cx| {
                                    let center = origin.map_or((0., 0.), |o| {
                                        (
                                            f32::from(e.position.x - o.x),
                                            f32::from(e.position.y - o.y),
                                        )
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
                                let _ = view.update(cx, |this, cx| {
                                    this.press_bot_button(peer, msg_id, &action, window, cx);
                                    cx.notify();
                                });
                            })
                    }),
            );
            x += w + spacing;
        }
        row.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::distribute;

    #[test]
    fn rows_are_shared_by_natural_widths() {
        assert_eq!(distribute(&[100.], 300., 6., 26.), vec![300.]);
        let widths = distribute(&[100., 200.], 306., 6., 26.);
        assert!((widths[0] - 100.).abs() < 0.01 && (widths[1] - 200.).abs() < 0.01);
        // A cell under the floor gets it, the rest share what is left.
        let widths = distribute(&[1., 100.], 106., 6., 26.);
        assert!((widths[0] - 26.).abs() < 0.01 && (widths[1] - 74.).abs() < 0.01);
    }
}
