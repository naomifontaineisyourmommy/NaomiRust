//! Pinned messages: the bar over the history (`HistoryView::PinnedBar` on
//! `Ui::MessageBar`), pinning and unpinning (`PinMessageBox`).

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, canvas, div,
};
use tdr_data::tdr_storage::PeerKey;

use super::layers::LayerBox;
use super::{MainView, c};
use crate::bridge::{Command, DialogItem, PinnedItem};
use crate::icons::Icon;
use crate::one_line::one_line;
use crate::scale::{self, lg, px};

/// `historyReplyHeight`, `msgReplyBarSkip`, `msgReplyBarPos`, `msgReplyBarSize`,
/// `msgReplyPadding` (top, right), `historyReplyPreview`.
const BAR_HEIGHT: f32 = 49.;
const BAR_SKIP: f32 = 10.;
const BAR_POS: (f32, f32) = (1., 0.);
const BAR_SIZE: (f32, f32) = (2., 36.);
const PADDING_TOP: f32 = 6.;
const PADDING_RIGHT: f32 = 11.;
const PREVIEW: f32 = 32.;
/// `historyReplyCancel`: the button at the right.
const BUTTON: f32 = 49.;

/// The pinned messages of a chat and the one shown (`PinnedId::index`, the
/// oldest is 0).
#[derive(Default)]
pub(super) struct Pinned {
    pub list: Vec<PinnedItem>,
    pub index: usize,
}

impl MainView {
    pub(super) fn set_pinned(&mut self, peer: PeerKey, list: Vec<PinnedItem>) {
        let index = list.len().saturating_sub(1);
        self.pinned.insert(peer, Pinned { list, index });
    }

    /// We may pin in this chat (`PeerData::canPinMessages`): our own and private
    /// chats, the groups and channels we manage.
    pub(super) fn can_pin(chat: &DialogItem) -> bool {
        use tdr_data::describe::PeerKind as K;
        match chat.kind {
            K::User | K::Bot => true,
            K::Group | K::Channel => chat.rights.creator || chat.rights.admin,
        }
    }

    /// `PinnedBar`: "Pinned message" (or "Previous message", "#N"), the
    /// message's line and picture, the bar of parts at the left; a click shows
    /// the message and then the one pinned before it.
    pub(super) fn render_pinned_bar(
        &self,
        chat: &DialogItem,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let peer = chat.peer;
        let state = self.pinned.get(&peer)?;
        let count = state.list.len();
        let index = state.index.min(count.checked_sub(1)?);
        let item = state.list.get(index)?.clone();
        // Hidden (the close button for those who can't unpin) until a newer pin.
        let newest = state.list.last().map(|m| m.id)?;
        if self.pinned_hidden.get(&peer) == Some(&newest) {
            return None;
        }
        let p = self.palette();
        let title = if index + 1 >= count {
            "Pinned message".to_string()
        } else if count == 2 {
            "Previous message".to_string()
        } else {
            format!("Pinned message #{}", index + 1)
        };
        let font = scale::font(13.);
        let image = item.image.as_ref().map(|image| {
            div()
                .absolute()
                .left(px(2. * BAR_SKIP))
                .top(gpui::px(((lg(BAR_HEIGHT) - lg(PREVIEW)) / 2.).floor()))
                .size(px(PREVIEW))
                .child(self.reply_preview(image, window))
        });
        let body_left = 2. * BAR_SKIP
            + if image.is_some() {
                PREVIEW + BAR_SKIP
            } else {
                0.
            };
        let bar_color = p.msg_in_reply_bar_color;
        let parts = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| paint_parts(bounds, count, index, bar_color, window),
        )
        .absolute()
        .left_0()
        .top_0()
        .size_full();
        let jump_to = item.id;
        let body = div()
            .id("pinned-bar")
            .relative()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .cursor_pointer()
            .child(parts)
            .children(image)
            .child(
                div()
                    .absolute()
                    .left(px(body_left))
                    .right(px(PADDING_RIGHT))
                    .top(px(PADDING_TOP))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.window_active_text_fg))
                            .child(one_line(title)),
                    )
                    .child(
                        div()
                            .text_color(c(p.history_compose_area_fg))
                            .child(one_line(item.text.clone())),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.go_to_original(peer, Some(jump_to), window, cx);
                // `PinnedTracker`: the shown one is now in view, the bar
                // shows the one pinned before it (the newest after the first).
                if let Some(state) = this.pinned.get_mut(&peer) {
                    let n = state.list.len();
                    state.index = if state.index == 0 {
                        n.saturating_sub(1)
                    } else {
                        state.index - 1
                    };
                }
                cx.notify();
            }));
        // `historyPinnedShowAll` with several (their list is not here yet:
        // it shows the newest), else the close button: unpin when we may,
        // else hide until a newer pin.
        let can_pin = Self::can_pin(chat);
        let (glyph, id) = if count > 1 {
            (Icon::PinnedShowAll, "pinned-all")
        } else {
            (Icon::BoxButtonClose, "pinned-close")
        };
        let button = self.icon_button(
            id,
            glyph,
            (BUTTON, BAR_HEIGHT),
            None,
            ((4., 4.), 40.),
            (p.history_reply_cancel_fg, p.history_reply_cancel_fg_over),
            window,
            cx,
            move |this, _, cx| {
                if count > 1 {
                    if let Some(state) = this.pinned.get_mut(&peer) {
                        state.index = state.list.len().saturating_sub(1);
                    }
                } else if can_pin {
                    this.layers.show_layer(LayerBox::Pin {
                        peer,
                        id: jump_to,
                        unpin: true,
                    });
                } else {
                    this.pinned_hidden.insert(peer, newest);
                }
                cx.notify();
            },
        );
        Some(
            div()
                .flex_none()
                .relative()
                .h(px(BAR_HEIGHT))
                .w_full()
                .flex()
                .bg(c(p.history_pinned_bg))
                .child(body)
                .child(button)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(gpui::px(lg(1.)))
                        .bg(c(p.shadow_fg)),
                )
                .into_any_element(),
        )
    }

    /// `PinMessageBox` / the unpin confirmation.
    pub(super) fn render_pin_box(
        &self,
        peer: PeerKey,
        id: i32,
        unpin: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(14.);
        let text = if unpin {
            "Would you like to unpin this message?"
        } else {
            "Would you like to pin this message?"
        };
        let body = div()
            .px(px(24.))
            .pt(px(24.))
            .pb(px(14.))
            .text_size(font.size)
            .line_height(px(22.))
            .text_color(c(p.box_text_fg))
            .child(text);
        let confirm = self.box_button(
            "pin-confirm",
            if unpin { "Unpin" } else { "Pin" },
            false,
            window,
            cx,
            move |this, _, cx| {
                this.layers.hide_layer();
                let _ = this.commands.send(Command::Pin { peer, id, unpin });
                cx.notify();
            },
        );
        let cancel = self.box_button("pin-cancel", "Cancel", false, window, cx, |this, _, _| {
            this.layers.hide_layer();
        });
        self.box_frame(320., body, vec![confirm, cancel])
            .into_any_element()
    }
}

/// `MessageBar::paintLeftBar`: a part per pinned message (four shown at most,
/// the bar scrolling to the shown one), the shown one solid, the rest a third
/// as opaque.
fn paint_parts(
    bounds: gpui::Bounds<gpui::Pixels>,
    count: usize,
    index: usize,
    color: tdr_theme::Color,
    window: &mut Window,
) {
    let line = lg(BAR_SIZE.0);
    let height = lg(BAR_SIZE.1);
    let count = count.max(1);
    let shown = count.min(4) as f32;
    let size = (height - (shown - 1.) * line) / shown;
    let full = count as f32 * size + (count as f32 - 1.) * line;
    let top_of = |i: usize| i as f32 * (size + line);
    let scroll = if count < 5 || index < 2 {
        0.
    } else if index >= count - 2 {
        full - height
    } else {
        top_of(index) - (height - size) / 2.
    };
    let x = f32::from(bounds.left()) + lg(BAR_SKIP) + lg(BAR_POS.0);
    let y0 = f32::from(bounds.top()) + lg(PADDING_TOP) + lg(BAR_POS.1);
    let active = super::c(color);
    let mut inactive = active;
    inactive.a /= 3.;
    for i in 0..count {
        let top = top_of(i) - scroll;
        let bottom = top + size;
        if bottom <= 0. || top >= height {
            continue;
        }
        let (from, till) = (top.max(0.), bottom.min(height));
        window.paint_quad(
            gpui::fill(
                gpui::Bounds::new(
                    gpui::point(gpui::px(x), gpui::px(y0 + from)),
                    gpui::size(gpui::px(line), gpui::px(till - from)),
                ),
                if i == index { active } else { inactive },
            )
            .corner_radii(gpui::px(line / 2.)),
        );
    }
}
