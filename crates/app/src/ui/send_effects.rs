//! Effects of messages: the strip over a sticker's or a GIF's menu
//! (`SendMenu::AttachSendMenuEffect`) and the preview of a chosen one
//! (`EffectPreview`): the animation over a piece of a chat, "Send with Effect".

use std::time::Instant;

use gpui::{
    AnyElement, Bounds, Context, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, StatefulInteractiveElement, Styled, Window, canvas, div,
    prelude::FluentBuilder, px as gpx,
};
use tdr_data::describe::ReactionKey;
use tdr_data::stickers::{Effect, Options};

use super::panel_send::PanelItem;
use super::reactions::{Possible, StripState};
use super::{MainView, PaneRef, c, text_width};
use crate::anim::ease_out_circ;
use crate::bridge::MessageItem;
use crate::icons::Icon;
use crate::popup_menu::{Entry, MenuAction, PanelAct, PopupMenu};
use crate::scale::{self, lg, px};

/// `Sticker::MessageEffectSize`: `maxAnimatedEmojiSize` twice.
const SIDE: f32 = 224.;
/// previewMarkRead.
const SEND_HEIGHT: f32 = 39.;
const PROMO_PADDING: (f32, f32) = (4., 6.);
/// reactionInfoSize, effectInfoImage.
const INFO_SIZE: f32 = 15.;
const INFO_IMAGE: f32 = 12.;
const SHOW_MS: f32 = 400.;
/// The bubble's place for its text and its inner right side.
const BUBBLE_RIGHT: f32 = 11.;
const BUBBLE_AREA: f32 = 380.;

/// "Add an animated effect" over the strip.
const ABOUT_HEIGHT: f32 = 24.;

#[derive(Default)]
pub(super) struct Effects {
    list: Vec<Effect>,
    preview: Option<Preview>,
    /// The width of the bubble last made for a preview.
    pub(super) bubble_w: std::cell::Cell<f32>,
}

struct Preview {
    effect: Effect,
    item: PanelItem,
    center: Point<Pixels>,
    /// Its cell in the panel: it flies from there.
    cell: Option<Bounds<Pixels>>,
    message: Box<MessageItem>,
    shown: Instant,
    hiding: Option<Instant>,
}

impl Effects {
    /// Those with an animation of their own come first, then the stickers'.
    pub(super) fn set_list(&mut self, list: Vec<Effect>) {
        let (emoji, stickers): (Vec<_>, Vec<_>) =
            (list.into_iter().filter(|e| e.sticker.is_some())).partition(|e| e.animation.is_some());
        for d in emoji.iter().chain(&stickers) {
            let docs = [&d.sticker, &d.animation, &d.icon];
            for doc in docs.into_iter().flatten() {
                crate::custom_emoji::remember(doc);
            }
        }
        self.list = emoji;
        self.list.extend(stickers);
    }

    pub(super) fn emoticon(&self, index: usize) -> Option<&str> {
        self.list.get(index).map(|e| e.emoticon.as_str())
    }

    pub(super) fn previewing(&self) -> bool {
        self.preview.is_some()
    }
}

/// The message of the preview: "Good morning", a reply.
fn sample(id: i32) -> MessageItem {
    let author = crate::bridge::Author {
        key: None,
        initials: String::new(),
        color: 0,
        photo: None,
        verification: None,
        badge: crate::bridge::PeerBadge::None,
    };
    let reply = crate::bridge::ReplyLine {
        peer: tdr_data::tdr_storage::PeerKey::user(0),
        msg_id: 1,
        name: "Bob Harris".into(),
        color: Some(3),
        text: "Do you know what time it is?".into(),
        accent: 0,
        custom: Vec::new(),
        missing: false,
        quote: false,
        image: None,
        type_icon: None,
        multiline: false,
        peer_icon: None,
        group: None,
    };
    let mut item = crate::bridge::local_echo(id, "Good morning", &[], author, Some(reply));
    item.out = false;
    item.sending = false;
    item.read = None;
    item
}

impl MainView {
    /// The strip of effects over the panel's open menu.
    pub(super) fn attach_effects(&mut self) {
        let list = &self.effects.list;
        if list.is_empty() {
            return;
        }
        let keys = (list.iter())
            .filter_map(|e| Some(ReactionKey::Custom(e.sticker.as_ref()?.id)))
            .collect();
        let animated = list.iter().filter(|e| e.animation.is_some()).count();
        let possible = Possible {
            keys,
            custom_allowed: false,
            tags: false,
        };
        let Some(peer) = self.selected else { return };
        if let Some(open) = self.text_ui.menu.as_mut() {
            let mut strip = StripState::new(peer, 0, possible);
            strip.effects = Some(animated);
            let [_, et, _, _] = super::reactions::STRIP_EXTEND.map(lg);
            let about = lg(ABOUT_HEIGHT);
            open.menu.reserve_top = et + lg(super::reactions::STRIP_SHADOW[1]) + about;
            open.strip = Some(strip);
        }
    }

    /// An effect of the strip: its preview takes the menu's place.
    pub(super) fn effect_chosen(&mut self, key: &ReactionKey, from: Option<Bounds<Pixels>>) {
        let found = (self.effects.list.iter()).find(|e| {
            e.sticker
                .as_ref()
                .is_some_and(|d| *key == ReactionKey::Custom(d.id))
        });
        let (Some(effect), Some(menu)) = (found.cloned(), self.panel_menu.take()) else {
            return;
        };
        let center = from.or(menu.cell).map_or(Point::default(), |b| b.center());
        let id = self.next_local_id;
        self.next_local_id -= 1;
        self.effects.preview = Some(Preview {
            effect,
            item: menu.item,
            center,
            cell: menu.cell,
            message: Box::new(sample(id)),
            shown: Instant::now(),
            hiding: None,
        });
    }

    /// Esc, a press anywhere.
    pub(super) fn hide_effect(&mut self) -> bool {
        match &mut self.effects.preview {
            Some(p) if p.hiding.is_none() => {
                p.hiding = Some(Instant::now());
                true
            }
            _ => false,
        }
    }

    pub(super) fn send_with_effect(
        &mut self,
        silent: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = &self.effects.preview else {
            return;
        };
        let item = p.item.clone();
        self.flight_from = p.cell;
        let options = Options {
            silent,
            effect: Some(p.effect.id),
            spoiler: false,
        };
        self.hide_effect();
        self.after_box_choice();
        self.send_panel_item(item, options, window, cx);
    }

    pub(super) fn render_effect_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let preview = self.effects.preview.as_ref()?;
        let since = |at: Instant| (at.elapsed().as_secs_f32() * 1000. / SHOW_MS).min(1.);
        let opacity = match preview.hiding {
            Some(at) => 1. - ease_out_circ(since(at)),
            None => ease_out_circ(since(preview.shown)),
        };
        if preview.hiding.is_some_and(|at| since(at) >= 1.) {
            self.effects.preview = None;
            return None;
        }
        if opacity < 1. {
            window.request_animation_frame();
        }
        let hiding = preview.hiding.is_some();
        let p = self.palette();
        let can_send = !preview.effect.premium || self.have_premium(cx);
        let side = lg(SIDE);
        let promo = scale::font(11.);
        // "Subscribe to Telegram Premium to add this / animated effect."
        let promo_lines = [
            ("Subscribe to ", "Telegram Premium", " to"),
            ("add this animated effect.", "", ""),
        ];
        let bottom_h = if can_send {
            lg(SEND_HEIGHT)
        } else {
            promo_lines.len() as f32 * promo.height + 2. * lg(PROMO_PADDING.1)
        };
        let room = window.viewport_size();
        let (w, h) = (side, side + bottom_h);
        let left = (f32::from(preview.center.x) - w / 2.)
            .min(f32::from(room.width) - w)
            .max(0.);
        let top = (f32::from(preview.center.y) - h / 2.)
            .min(f32::from(room.height) - h)
            .max(lg(super::TITLE_HEIGHT));

        // The bubble: its icon is a sixth of the side from the left, in the middle.
        let time = preview.message.time.clone();
        let time_w = text_width(window, &time, 12., FontWeight::NORMAL);
        let icon_center = (side / 6., side / 2.);
        let info = lg(INFO_SIZE);
        let bubble_right = icon_center.0 + info / 2. + time_w + lg(BUBBLE_RIGHT);
        let area = lg(BUBBLE_AREA);
        let messages = std::slice::from_ref(&*preview.message);
        let pane = PaneRef {
            peer: None,
            messages,
            unread_bar: None,
            highlight: None,
            live: false,
            page: None,
            thread_root: None,
        };
        let bubble = self.render_bubble(pane, 0, &messages[0], area, window, &self.me);
        // The time's line is as far from the bubble's bottom as in a chat.
        let below = scale::font(12.).height / 2. + lg(7.) + lg(super::MSG_MARGIN_BOTTOM);
        let bubble = div()
            .absolute()
            .left(gpx(bubble_right
                - lg(super::MSG_SIDE)
                - self.effects.bubble_w.get()))
            .bottom(gpx(side - icon_center.1 - below))
            .w(gpx(area))
            .child(bubble);

        let icon_id = preview.effect.icon.as_ref().map(|d| d.id);
        let emoji = tdr_emoji::find(&preview.effect.emoticon).map(|e| e.0);
        let animation = (preview.effect.animation.as_ref())
            .or(preview.effect.sticker.as_ref())
            .map_or(0, |d| d.id);
        let date_fg = p.msg_in_date_fg;
        let radial = preview.shown;
        let effect = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let s = scale::get();
                let device = (f32::from(bounds.size.width) * s).round() as u32;
                let at = gpui::point(
                    bounds.origin.x + gpx(icon_center.0),
                    bounds.origin.y + gpx(icon_center.1),
                );
                let frame = crate::custom_emoji::pixels(animation, device);
                let Some((_, read)) = frame else {
                    // Before whatever the panel is still preparing.
                    crate::custom_emoji::focus(animation, device);
                    let size = info - 2. * lg(1.);
                    let circle = Bounds::new(
                        gpui::point(at.x - gpx(size / 2.), at.y - gpx(size / 2.)),
                        gpui::size(gpx(size), gpx(size)),
                    );
                    let ms = radial.elapsed().as_secs_f32() * 1000.;
                    super::chrome::paint_radial(circle, size, lg(2.), ms, date_fg, window);
                    crate::repaint::soon();
                    return;
                };
                let image = (lg(INFO_IMAGE) * s).round() as u32;
                let half = gpx(image as f32 / s / 2.);
                let corner = gpui::point(at.x - half, at.y - half);
                match (icon_id, emoji) {
                    (Some(id), _) => {
                        let none = gpui::Hsla::default();
                        crate::custom_emoji::paint(id, corner, image, none, window);
                    }
                    (None, Some(e)) => crate::emoji::paint(e, corner, image, window),
                    _ => {}
                }
                // The message is at the left: the animation is mirrored.
                let raw = read();
                if let Some(mut image) = image::RgbaImage::from_raw(device, device, raw) {
                    image::imageops::flip_horizontal_in_place(&mut image);
                    let origin = (
                        (f32::from(bounds.origin.x) * s).round(),
                        (f32::from(bounds.origin.y) * s).round(),
                    );
                    crate::vector::paint_animated_image("effect-preview", origin, image, window);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size(gpx(side));

        let bottom = div()
            .id("effect-send")
            .absolute()
            .left_0()
            .top(gpx(side))
            .w(gpx(w))
            .h(gpx(bottom_h))
            .rounded_b(px(super::layers::BOX_RADIUS))
            .bg(c(p.history_compose_button_bg))
            .cursor_pointer()
            .flex()
            .flex_col()
            .items_center()
            .justify_center();
        let bottom = if can_send {
            let f = scale::font(13.);
            bottom
                .text_size(f.size)
                .line_height(f.line_height())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(p.window_active_text_fg))
                .child("Send with Effect")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.send_with_effect(false, window, cx);
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                        let entries = vec![
                            Entry::action(
                                "Send without sound",
                                Icon::MenuMute,
                                MenuAction::Panel(PanelAct::EffectSilent),
                            ),
                            Entry::action("Schedule message", Icon::MenuCalendar, MenuAction::None),
                        ];
                        this.open_popup(PopupMenu::new(entries, true, e.position));
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
        } else {
            let (fg, link) = (c(p.window_sub_text_fg), c(p.window_active_text_fg));
            bottom
                .text_size(promo.size)
                .line_height(promo.line_height())
                .text_color(fg)
                .children(promo_lines.map(|(before, name, after)| {
                    div()
                        .flex()
                        .whitespace_nowrap()
                        .child(before)
                        .when(!name.is_empty(), |d| {
                            d.child(div().text_color(link).child(name))
                                .child(div().ml(px(3.)).child(after.trim_start()))
                        })
                }))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hide_effect();
                    this.show_premium();
                    cx.notify();
                }))
        };
        // The chat's own background (a rounded frame can't cut it: its corners are
        // covered by the frame of the same color below).
        let chat_bg = if self.dark {
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(gpx(w))
                .h(gpx(side))
                .rounded_t(px(super::layers::BOX_RADIUS))
                .bg(c(tdr_theme::NIGHT_CHAT_BACKGROUND))
        } else {
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(gpx(w))
                .h(gpx(side))
                .overflow_hidden()
                .child(crate::wallpaper::default_gradient())
                .children(self.day_background_image(window))
        };
        let card = div()
            .absolute()
            .left(gpx(left))
            .top(gpx(top))
            .w(gpx(w))
            .h(gpx(h))
            .rounded(px(super::layers::BOX_RADIUS))
            .shadow(super::layers::box_shadow())
            .opacity(opacity)
            .child(chat_bg)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(gpx(w))
                    .h(gpx(side))
                    .overflow_hidden()
                    .child(bubble)
                    .child(effect),
            )
            .child(bottom);
        Some(
            div()
                .id("effect-preview")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .when(!hiding, |d| d.occlude())
                // A press anywhere but on the button hides it.
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hide_effect();
                    cx.notify();
                }))
                .child(card)
                .into_any_element(),
        )
    }
}
