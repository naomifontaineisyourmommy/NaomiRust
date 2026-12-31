//! The boxes of a phone number and a username bought on Fragment
//! (`CollectibleInfoBox`, `CollectibleUsernameBox`).

use std::sync::LazyLock;

use gpui::{
    AnyElement, ClipboardItem, Context, Div, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, StatefulInteractiveElement, Styled, Window, canvas, div,
};
use tdr_data::profile::{Bought, BoughtItem};
use tdr_data::tdr_storage::PeerKey;

use super::gifts::{behind, centered_words, gradient};
use super::pills::{gem, gram_parts};
use crate::bridge::profile::Request;
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::popup_menu::{Entry as MenuEntry, MenuAction, PopupMenu};
use crate::scale::{self, lg, px};
use crate::toast::ToastIcon;
use crate::ui::layers::{BOX_RADIUS, LayerBox};
use crate::ui::{MainView, c, text_width};

/// `boxWideWidth`.
const WIDTH: f32 = 364.;
const CIRCLE: f32 = 72.;
const ANIMATION: f32 = 64.;
/// `collectibleUsername*`.
const COVER: f32 = 200.;
const NAME_FONT: f32 = 38.;
const NAME_MIN: f32 = 8.;
const NAME_SIDE: f32 = 31.;
const NAME_Y: f32 = 107.;
const SUBTITLE_TOP: f32 = 134.;
/// Center, edge, pattern, text of a name without a backdrop.
const LOOK: [u32; 4] = [0x58b4c8, 0x538bc2, 0x07609b, 0xcde8fd];
type Sparkle = ((f32, f32), (f32, f32), f32);
/// The stars round the name: from which edge, the shift, when.
const SPARKLES: [Sparkle; 6] = [
    ((0., 1.), (-12., 15.), 0.),
    ((1., 0.), (-31., -26.), 0.5),
    ((0., 0.5), (-10., -7.), 1.),
    ((1., 1.), (11., 7.), 1.5),
    ((0., 0.), (12., -27.), 2.),
    ((1., 0.5), (13., -12.), 2.5),
];
const SPARKLE: f32 = 6.;
const SPARKLE_PERIOD: f32 = 3.;

/// What was clicked and what the server said of it.
#[derive(Default)]
pub(in crate::ui) struct Nft {
    asked: Option<(BoughtItem, String)>,
    shown: Option<(BoughtItem, String, Bought)>,
}

/// "UQCM Az4f …": an address in groups of four, every other one paler.
pub(super) fn address_text(
    address: &str,
    per_line: usize,
    colors: (gpui::Rgba, gpui::Rgba),
) -> Div {
    let chars: Vec<char> = address.chars().collect();
    let groups: Vec<String> = chars.chunks(4).map(|g| g.iter().collect()).collect();
    let font = scale::font(12.);
    div()
        .flex()
        .flex_col()
        .py(px(6.))
        .font_family("Consolas")
        .text_size(font.size)
        .line_height(font.line_height())
        .children(groups.chunks(per_line).enumerate().map(|(row, line)| {
            div()
                .flex()
                .gap(px(6.))
                .children(line.iter().enumerate().map(|(i, group)| {
                    let strong = (row * per_line + i).is_multiple_of(2);
                    div()
                        .flex_none()
                        .text_color(if strong { colors.0 } else { colors.1 })
                        .child(group.clone())
                }))
        }))
}

impl MainView {
    /// `AddPhoneMenu`, `UsernamesLinkHandler`: what is bought tells of itself, else
    /// (or when the server is silent) it is copied.
    pub(super) fn open_bought(&mut self, item: BoughtItem, shown: String) {
        self.info.nft.asked = Some((item.clone(), shown));
        self.send_profile(Request::Bought(item));
    }

    /// Is a phone number from Fragment (`fragment_prefixes`).
    pub(super) fn bought_phone(&self, digits: &str) -> bool {
        let prefixes = &self.info.ton.prefixes;
        prefixes.iter().any(|p| digits.starts_with(p.as_str()))
    }

    pub(super) fn bought_came(
        &mut self,
        item: BoughtItem,
        info: Option<Box<Bought>>,
        cx: &mut Context<Self>,
    ) {
        let asked = self.info.nft.asked.take_if(|(asked, _)| *asked == item);
        let Some((item, shown)) = asked else {
            return;
        };
        match info {
            Some(info) => {
                self.info.nft.shown = Some((item, shown, *info));
                self.layers.show_layer(LayerBox::Bought);
            }
            None => self.copy_bought(&item, &shown, cx),
        }
    }

    fn copy_bought(&mut self, item: &BoughtItem, shown: &str, cx: &mut Context<Self>) {
        match item {
            BoughtItem::Username(name) => self.copy_link(&format!("https://t.me/{name}"), cx),
            BoughtItem::Phone(_) => {
                cx.write_to_clipboard(ClipboardItem::new_string(shown.to_string()));
                self.show_toast("Phone number copied to clipboard.", Some(ToastIcon::Copy));
                cx.notify();
            }
        }
    }

    /// An address or a wallet's name goes to the clipboard.
    pub(super) fn copy_address(&mut self, address: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(address.to_string()));
        self.show_toast("Address copied to clipboard.", Some(ToastIcon::Copy));
        cx.notify();
    }

    pub(in crate::ui) fn render_bought(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match &self.info.nft.shown {
            Some((BoughtItem::Phone(_), shown, info)) => self.phone_box(shown, info, window, cx),
            Some((BoughtItem::Username(name), _, info)) => {
                self.username_box(name, info, window, cx)
            }
            None => div().into_any_element(),
        }
    }

    /// `CollectibleInfoBox` of a number.
    fn phone_box(
        &self,
        phone: &str,
        info: &Bought,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let width = lg(WIDTH);
        let room = width - 2. * lg(24.);
        let circle = div()
            .mt(px(24.))
            .size(px(CIRCLE))
            .rounded_full()
            .bg(c(p.window_bg_active))
            .flex()
            .items_center()
            .justify_center()
            .child(phone_animation());
        let title = scale::font(14.);
        let bold = FontWeight::SEMIBOLD;
        let copied = phone.to_string();
        let copy_again = copied.clone();
        let phone_line = div()
            .id("nft-phone")
            .cursor_pointer()
            .text_color(c(p.window_active_text_fg))
            .child(phone.to_string())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.copy_bought(&BoughtItem::Phone(String::new()), &copied, cx);
            }));
        let owner = info.owner.and_then(|peer| self.owner_pill(peer, room, cx));
        let mut price = String::new();
        let (whole, fraction) = gram_parts(info.crypto_amount, true);
        let crypto = if fraction.is_empty() {
            whole + ".00"
        } else {
            whole + &fraction
        };
        if info.amount > 0 {
            price = format!(
                " ({})",
                crate::currency::format(info.amount, &info.currency)
            );
        }
        let words = [
            ("This phone number was bought on ".to_string(), false),
            ("Fragment".to_string(), true),
            (
                format!(" on {}", date_text(info.date, "%b %-d, %Y at %H:%M")),
                false,
            ),
        ];
        let small = scale::font(13.);
        let url = info.url.clone();
        self.gift_frame(width, window)
            .items_center()
            .child(circle)
            .child(
                div()
                    .mt(px(12.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .text_size(title.size)
                    .line_height(title.line_height())
                    .font_weight(bold)
                    .text_color(c(p.window_bold_fg))
                    .child(phone_line)
                    .child(centered_words(
                        &[("is a collectible phone number that belongs to".into(), true)],
                        14.,
                        20.,
                        room,
                        window,
                    )),
            )
            .children(owner.map(|o| div().mt(px(12.)).child(o)))
            .child(
                div()
                    .mt(px(12.))
                    .text_color(c(p.window_fg))
                    .child(centered_words(&words, 13., 18., room, window))
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .items_center()
                            .text_size(small.size)
                            .line_height(small.line_height())
                            .child("for")
                            .child(gem(lg(14.), c(p.currency_fg)).ml(px(4.)).mr(px(2.)))
                            .child(format!("{crypto}{price}")),
                    ),
            )
            .child(self.box_wide_button(
                "nft-learn",
                "Learn More",
                None,
                width,
                window,
                cx,
                move |this, _, cx| this.open_web(&url, cx),
            ))
            .child(
                div()
                    .id("nft-copy-phone")
                    .mb(px(18.))
                    .mt(px(-10.))
                    .cursor_pointer()
                    .text_size(small.size)
                    .font_weight(bold)
                    .text_color(c(p.window_active_text_fg))
                    .child("Copy Phone Number")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.copy_bought(&BoughtItem::Phone(String::new()), &copy_again, cx);
                        this.layers.hide_layer();
                    })),
            )
            .child(div().absolute().top_0().right_0().child(self.icon_button(
                "nft-close",
                Icon::BoxButtonClose,
                (48., 48.),
                None,
                ((4., 4.), 40.),
                (p.box_title_close_fg, p.box_title_close_fg_over),
                window,
                cx,
                |this, _, _| this.layers.hide_layer(),
            )))
            .into_any_element()
    }

    /// `MakeOwnerCell`.
    fn owner_pill(&self, peer: PeerKey, room: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette();
        let item = self.chat_item(peer)?;
        let font = scale::font(13.);
        Some(
            div()
                .id("nft-owner")
                .h(px(28.))
                .max_w(gpui::px(room))
                .rounded(px(14.))
                .bg(c(p.window_bg_over))
                .flex()
                .items_center()
                .gap(px(8.))
                .pr(px(12.))
                .cursor_pointer()
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(p.window_bold_fg))
                .child(self.chat_userpic(28., item))
                .child(div().whitespace_nowrap().child(item.name.clone()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.layers.hide_layer();
                    this.show_peer_info(peer, cx);
                }))
                .into_any_element(),
        )
    }

    /// `CollectibleUsernameBox`: the colored cover, the table, "Copy Link".
    fn username_box(
        &self,
        name: &str,
        info: &Bought,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let width = lg(WIDTH);
        let [center, edge, _, text] = info.backdrop.unwrap_or(LOOK);
        let title = format!("@{name}");
        let mut size = NAME_FONT;
        let room = width - 2. * lg(NAME_SIDE);
        let semi = FontWeight::SEMIBOLD;
        while size > NAME_MIN && text_width(window, &title, size, semi) > room {
            size -= 1.;
        }
        let font = scale::font(size);
        let name_h = f32::from(font.line_height());
        let name_w = text_width(window, &title, size, semi);
        let subtitle = scale::font(13.);
        let cover = div()
            .relative()
            .flex_none()
            .w_full()
            .h(px(COVER))
            .children(behind(gradient(
                (width, lg(COVER)),
                (lg(BOX_RADIUS), true),
                0.5,
                (center, edge),
            )))
            .child(div().absolute().top_0().left_0().child(icon(
                Icon::UsernamePattern,
                p.window_fg_active,
                window,
            )))
            .child(sparkles(
                ((width - name_w) / 2., lg(NAME_Y) - lg(size) * 0.4),
                (name_w, lg(size) * 0.8),
            ))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .w_full()
                    .top(gpui::px((lg(NAME_Y) - name_h / 2.).round()))
                    .flex()
                    .justify_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(semi)
                    .text_color(gpui::white())
                    .whitespace_nowrap()
                    .child(title),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .w_full()
                    .top(px(SUBTITLE_TOP))
                    .flex()
                    .justify_center()
                    .text_size(subtitle.size)
                    .line_height(subtitle.line_height())
                    .text_color(gpui::rgb(text))
                    .child("Telegram username"),
            );

        let value_w = width - lg(200.);
        let mut rows: Vec<(&'static str, AnyElement)> = Vec::new();
        if !info.owner_address.is_empty() {
            let address = info.owner_address.clone();
            let colors = (c(p.window_active_text_fg), c(p.window_sub_text_fg));
            let content = if address.contains('.') {
                div()
                    .w(gpui::px(value_w))
                    .text_color(colors.0)
                    .child(one_line(address.clone()))
            } else {
                address_text(&address, 4, colors)
            };
            let owner = div()
                .id("nft-address")
                .cursor_pointer()
                .child(content)
                .on_click(cx.listener(move |this, _, _, cx| this.copy_address(&address, cx)));
            rows.push(("Owner", owner.into_any_element()));
        } else if let Some(owner) = info.owner
            && let Some(value) = self.person_value("nft-person", owner, value_w, cx)
        {
            rows.push(("Owner", value));
        }
        if info.date > 0 {
            let date = date_text(info.date, "%b %-d, %Y at %H:%M");
            rows.push(("Purchased", div().child(date).into_any_element()));
        }
        if info.crypto_amount > 0 {
            let (whole, fraction) = gram_parts(info.crypto_amount, true);
            let money = if info.amount > 0 {
                format!(
                    " ({})",
                    crate::currency::format(info.amount, &info.currency)
                )
            } else {
                String::new()
            };
            let value = div()
                .flex()
                .items_center()
                .child(gem(lg(13.), c(p.currency_fg)).mr(px(3.)))
                .child(format!("{whole}{fraction}{money}"));
            rows.push(("Bought for", value.into_any_element()));
        }
        let link = format!("https://t.me/{name}");
        let menu_link = link.clone();
        let white = p.video_play_icon_fg;
        self.gift_frame(width, window)
            .child(cover)
            .child(self.gift_table(width, rows, None, window))
            .child(self.box_wide_button(
                "nft-copy",
                "Copy Link",
                None,
                width,
                window,
                cx,
                move |this, _, cx| {
                    this.copy_link(&link, cx);
                    this.layers.hide_layer();
                },
            ))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .flex()
                    .child(self.icon_button(
                        "nft-menu",
                        Icon::MenuDots,
                        (40., 48.),
                        None,
                        ((0., 4.), 40.),
                        (white, white),
                        window,
                        cx,
                        move |this, window, _| {
                            let act = |act| MenuAction::InfoList(super::Place::Layer, act);
                            this.info.gift_link = menu_link.clone();
                            let entries = vec![
                                MenuEntry::action(
                                    "Copy Link",
                                    Icon::MenuCopy,
                                    act(super::ListAct::GiftLink),
                                ),
                                MenuEntry::action(
                                    "Share",
                                    Icon::MenuShare,
                                    act(super::ListAct::Stub),
                                ),
                            ];
                            let at = window.mouse_position();
                            this.open_popup(PopupMenu::new(entries, true, at).top_right_origin());
                        },
                    ))
                    .child(self.icon_button(
                        "nft-close",
                        Icon::BoxButtonClose,
                        (48., 48.),
                        None,
                        ((4., 4.), 40.),
                        (white, white),
                        window,
                        cx,
                        |this, _, _| this.layers.hide_layer(),
                    )),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .into_any_element()
    }

    /// A page of the web, in the browser.
    pub(super) fn open_web(&mut self, url: &str, cx: &mut Context<Self>) {
        if url.starts_with("https://") {
            cx.open_url(url);
        }
    }
}

pub(super) fn date_text(date: i32, format: &str) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_opt(i64::from(date), 0) {
        chrono::LocalResult::Single(at) => at.format(format).to_string(),
        _ => String::new(),
    }
}

/// `collectible_phone.tgs`, once, then still.
fn phone_animation() -> AnyElement {
    static ANIMATED: LazyLock<Option<tdr_lottie::Animation>> = LazyLock::new(|| {
        let bytes =
            include_bytes!("../../../../../assets/tdesktop-animations/collectible_phone.tgs");
        tdr_lottie::Animation::from_tgs(bytes).ok()
    });
    let side = lg(ANIMATION);
    div()
        .size(gpui::px(side))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let Some(animation) = ANIMATED.as_ref() else {
                        return;
                    };
                    paint_lottie("nft-phone", animation, bounds, side, window);
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// Plays `animation` in a loop at its own speed (30 frames a second at most).
fn paint_lottie(
    key: &'static str,
    animation: &tdr_lottie::Animation,
    bounds: gpui::Bounds<gpui::Pixels>,
    side: f32,
    window: &mut Window,
) {
    static START: LazyLock<std::time::Instant> = LazyLock::new(std::time::Instant::now);
    let k = scale::get();
    let device = (side * k).round().max(1.) as u32;
    let rate = animation.frame_rate.max(1.);
    let count = animation.frame_count().max(1);
    let frame = (START.elapsed().as_secs_f32() * rate) as usize % count;
    if let Some(pixmap) = animation.render(frame, device, device) {
        let at = (
            (f32::from(bounds.origin.x) * k).round(),
            (f32::from(bounds.origin.y) * k).round(),
        );
        crate::vector::paint_animated(key, at, &pixmap, window);
    }
    crate::repaint::after_ms(33);
}

/// `UsernameSparkles`: small stars that come and go round the name.
fn sparkles((left, top): (f32, f32), (w, h): (f32, f32)) -> Div {
    static START: LazyLock<std::time::Instant> = LazyLock::new(std::time::Instant::now);
    crate::repaint::after_ms(33);
    let now = START.elapsed().as_secs_f32();
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .children(SPARKLES.iter().map(|&((ax, ay), (dx, dy), delay)| {
            let t = ((now + delay) % SPARKLE_PERIOD) / SPARKLE_PERIOD;
            let shown = (std::f32::consts::PI * (t * 2.).min(1.)).sin();
            let side = lg(SPARKLE) * 2. * (0.4 + 0.6 * shown);
            let x = left + ax * w + lg(dx);
            let y = top + ay * h + lg(dy);
            div()
                .absolute()
                .left(gpui::px(x - side / 2.))
                .top(gpui::px(y - side / 2.))
                .size(gpui::px(side))
                .opacity(shown)
                .children(behind(star_image()))
        }))
}

/// A star of four points.
fn star_image() -> Option<std::sync::Arc<gpui::RenderImage>> {
    let side = (lg(SPARKLE) * 2. * scale::get()).round().max(2.) as u32;
    crate::vector::cached_drawing(&("username-sparkle", side), || {
        let mut pixmap = resvg::tiny_skia::Pixmap::new(side, side)?;
        let s = side as f32;
        let (m, a) = (s / 2., s * 0.44);
        let mut path = resvg::tiny_skia::PathBuilder::new();
        path.move_to(m, 0.);
        path.quad_to(s - a, a, s, m);
        path.quad_to(s - a, s - a, m, s);
        path.quad_to(a, s - a, 0., m);
        path.quad_to(a, a, m, 0.);
        path.close();
        let mut paint = resvg::tiny_skia::Paint::default();
        paint.set_color_rgba8(255, 255, 255, 230);
        paint.anti_alias = true;
        pixmap.fill_path(
            &path.finish()?,
            &paint,
            resvg::tiny_skia::FillRule::Winding,
            Default::default(),
            None,
        );
        Some(pixmap)
    })
}
