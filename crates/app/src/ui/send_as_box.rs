//! Posting as another peer (tdesktop's `Ui::SendAsButton` beside the field and
//! `Ui::ChooseSendAsBox`).

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use tdr_data::tdr_storage::PeerKey;

use super::layers::{LayerBox, TITLE_FONT, TITLE_POSITION};
use super::{MainView, c};
use crate::bridge::{Command, SendAsItem};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::scale::{self, lg, px};

/// `defaultSendAsButton`: its size and the userpic's.
const BUTTON_SIZE: (f32, f32) = (44., 46.);
const BUTTON_USERPIC: f32 = 28.;
/// `defaultChooseSendAs.list.item`: the row, the userpic (its radius when
/// chosen: `imageSmallRadius`), the name and the status.
const ROW_HEIGHT: f32 = 56.;
const ROW_USERPIC: f32 = 38.;
const ROW_USERPIC_SMALL: f32 = 30.;
const ROW_USERPIC_POSITION: (f32, f32) = (24., 9.);
const ROW_NAME_POSITION: (f32, f32) = (73., 9.);
const ROW_STATUS_POSITION: (f32, f32) = (73., 28.);
/// `defaultRoundImageCheckbox.selectWidth`.
const RING_WIDTH: f32 = 2.;
/// `boxWidth`, `boxRowPadding`, `boxTitleHeight`, `membersMarginTop/Bottom`.
const BOX_WIDTH: f32 = 320.;
const ROW_PADDING: f32 = 24.;
const TITLE_HEIGHT: f32 = 48.;
const LIST_MARGIN: f32 = 10.;

impl MainView {
    /// Whom the open chat posts as, and the choice.
    fn send_as_state(&self) -> Option<(PeerKey, &[SendAsItem], PeerKey)> {
        let peer = self.selected?;
        let (list, chosen) = self.send_as.get(&peer)?;
        Some((peer, list.as_slice(), *chosen))
    }

    /// `lng_send_anonymous_ph` while posting as the group itself.
    pub(super) fn field_placeholder(&self) -> &'static str {
        match self.send_as_state() {
            Some((peer, _, chosen)) if chosen == peer => "Send anonymously…",
            _ if (self.selected.and_then(|key| self.chat_item(key)))
                .is_some_and(|d| d.kind == tdr_data::describe::PeerKind::Channel) =>
            {
                "Broadcast a message…"
            }
            _ => "Write a message…",
        }
    }

    /// `Ui::SendAsButton`: the chosen peer's userpic after the attach button.
    pub(super) fn render_send_as_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (peer, list, chosen) = self.send_as_state()?;
        let item = list.iter().find(|i| i.key == chosen)?;
        let userpic = self.userpic(
            BUTTON_USERPIC,
            Some(item.key),
            item.photo,
            &item.initials,
            item.color,
            false,
        );
        Some(
            div()
                .id("compose-send-as")
                .flex_none()
                .w(px(BUTTON_SIZE.0))
                .h(px(BUTTON_SIZE.1))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(userpic)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.layers.show_layer(LayerBox::SendAs(peer));
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    /// `Ui::ChooseSendAsBox`: the title, the about text, the peers (the
    /// chosen one ringed), "Done".
    pub(super) fn render_send_as_box(
        &self,
        peer: PeerKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let (list, chosen) = self
            .send_as
            .get(&peer)
            .map(|(l, c)| (l.clone(), *c))
            .unwrap_or((Vec::new(), peer));
        let title_font = scale::font(TITLE_FONT);
        let font = scale::font(13.);
        let name_font = scale::font(14.);
        let premium = self
            .accounts
            .read(cx)
            .active()
            .and_then(|s| s.me.as_ref())
            .is_some_and(|m| m.premium);
        let mut rows = div().flex().flex_col().py(px(LIST_MARGIN));
        for item in list {
            let checked = item.key == chosen;
            let key = item.key;
            let locked = item.premium_required && !premium;
            let side = if checked {
                ROW_USERPIC_SMALL
            } else {
                ROW_USERPIC
            };
            let userpic = self.userpic(
                side,
                Some(item.key),
                item.photo,
                &item.initials,
                item.color,
                false,
            );
            let id = SharedString::from(format!("send-as-{}-{}", key.kind as u8, key.id));
            let hovered = self.button_hovered.as_ref().is_some_and(|h| *h == id);
            let name_w = super::text_width(window, &item.name, 14., FontWeight::SEMIBOLD).ceil();
            let room = lg(BOX_WIDTH) - lg(ROW_NAME_POSITION.0) - lg(ROW_PADDING);
            let hover_id = id.clone();
            rows = rows.child(
                div()
                    .id(id)
                    .relative()
                    .h(px(ROW_HEIGHT))
                    .w_full()
                    .cursor_pointer()
                    .when(hovered, |d| d.bg(c(p.contacts_bg_over)))
                    .child(
                        div()
                            .absolute()
                            .left(px(ROW_USERPIC_POSITION.0))
                            .top(px(ROW_USERPIC_POSITION.1))
                            .size(px(ROW_USERPIC))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(checked, |d| {
                                d.border(px(RING_WIDTH)).border_color(c(p.window_bg_active))
                            })
                            .child(userpic),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(ROW_NAME_POSITION.0))
                            .top(px(ROW_NAME_POSITION.1))
                            .w(gpui::px(room))
                            .flex()
                            .items_center()
                            .text_size(name_font.size)
                            .line_height(name_font.line_height())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(if checked {
                                p.window_active_text_fg
                            } else {
                                p.contacts_name_fg
                            }))
                            .child(
                                div()
                                    .flex_none()
                                    .max_w(gpui::px(room - if locked { lg(20.) } else { 0. }))
                                    .w(gpui::px(name_w.min(room)))
                                    .child(one_line(item.name.clone())),
                            )
                            // `emojiPremiumRequired` after the name.
                            .when(locked, |d| {
                                d.child(div().flex_none().ml(px(4.)).child(icon(
                                    Icon::PremiumLock,
                                    p.contacts_status_fg,
                                    window,
                                )))
                            }),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(ROW_STATUS_POSITION.0))
                            .top(px(ROW_STATUS_POSITION.1))
                            .text_size(font.size)
                            .line_height(font.line_height())
                            .text_color(c(p.contacts_status_fg))
                            .child(item.status.clone()),
                    )
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        if *over {
                            this.button_hovered = Some(hover_id.clone());
                        } else if this.button_hovered.as_ref() == Some(&hover_id) {
                            this.button_hovered = None;
                        }
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if key == chosen {
                            return;
                        }
                        // `SetupSendAsButton`'s `done`: Premium first.
                        if locked {
                            // `ShowPremiumPromoToast` (twice the default
                            // duration), its bold link opens Premium.
                            const LINK: &str = "Telegram Premium";
                            let text = format!(
                                "Subscribe to {LINK} to be able to comment on behalf of your \
                                 channels in group chats."
                            );
                            let at = text.find(LINK).unwrap_or(0);
                            this.show_premium_toast(&text, Some(at..at + LINK.len()), LINK, 3000.);
                            cx.notify();
                            return;
                        }
                        if let Some((_, c)) = this.send_as.get_mut(&peer) {
                            *c = key;
                        }
                        let _ = this
                            .commands
                            .send(Command::SaveSendAs { peer, chosen: key });
                        this.layers.hide_layer();
                        cx.notify();
                    })),
            );
        }
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(TITLE_HEIGHT))
                    .pl(px(TITLE_POSITION.0))
                    .pt(px(TITLE_POSITION.1))
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.box_title_fg))
                    .child("Send message as..."),
            )
            .child(
                div()
                    .px(px(ROW_PADDING))
                    .text_size(font.size)
                    .text_color(c(p.window_fg))
                    .child(
                        "Choose whether you want to be displayed as your personal account \
                         or as your channel.",
                    ),
            )
            .child(rows);
        let done = self.box_button("send-as-done", "Done", false, window, cx, |this, _, _| {
            this.layers.hide_layer();
        });
        self.box_frame(BOX_WIDTH, body, vec![done])
            .into_any_element()
    }
}
