//! The boxes of a phone number and a username bought on Fragment
//! (`CollectibleInfoBox`, `CollectibleUsernameBox`).

use crate::ui::ProfileLayer;
use std::sync::LazyLock;

use gpui::{
    AnyElement, ClipboardItem, Context, Div, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, StatefulInteractiveElement, Styled, Window, canvas, div,
};
use tdr_data::profile::{Bought, BoughtItem};
use tdr_data::tdr_storage::PeerKey;

use super::gifts::{behind, gradient};
use super::pills::gram_exact;
use super::words::{self, Lines, Run};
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
/// At the name's end (or start), the shift from there, its size, its opacity.
type Sparkle = (bool, (f32, f32), f32, f32);
/// The stars round the name.
const SPARKLES: [Sparkle; 6] = [
    (false, (-12., 15.), 0.75, 0.45),
    (true, (-31., -26.), 1., 0.45),
    (false, (-10., -7.), 1., 0.85),
    (true, (11., 7.), 5. / 6., 0.85),
    (false, (12., -27.), 0.75, 0.85),
    (true, (13., -12.), 0.75, 0.85),
];
const SPARKLE: f32 = 6.;
const SPARKLE_PERIOD: f32 = 3.;

/// What was clicked and what the server said of it.
#[derive(Default)]
pub(in crate::ui) struct Nft {
    asked: Option<(BoughtItem, String)>,
    /// Whose profile it is in.
    of: Option<PeerKey>,
    shown: Option<(BoughtItem, String, Bought)>,
}

/// "UQCM Az4f …": an address in groups of four, every other one paler
/// (`AddAlternatingTones`).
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
                    let strong = (row + i).is_multiple_of(2);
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
    pub(super) fn open_bought(&mut self, item: BoughtItem, shown: String, of: PeerKey) {
        self.info.nft.of = Some(of);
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
                self.layers
                    .show_layer(LayerBox::Profile(ProfileLayer::Bought));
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
            .mt(px(24. + 32. - 24.))
            .size(px(CIRCLE))
            .rounded_full()
            .bg(c(p.active_button_bg))
            .flex()
            .items_center()
            .justify_center()
            .child(phone_animation(self.layers.layer_time()));
        let copied = phone.to_string();
        let view = cx.weak_entity();
        let link = c(p.window_active_text_fg);
        // `lng_collectible_phone_title`.
        let title = [
            Run::new(phone).bold().link(link, move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.copy_bought(&BoughtItem::Phone(String::new()), &copied, cx);
                });
            }),
            Run::new(" is a collectible phone number that belongs to").bold(),
        ];
        let title_lines = Lines {
            size: 16.,
            height: 21.,
            room,
            centered: true,
            similar: true,
        };
        let owner =
            (info.owner.or(self.info.nft.of)).and_then(|peer| self.owner_pill(peer, room, cx));
        let (whole, fraction) = gram_exact(info.crypto_amount, true);
        let crypto = if fraction.is_empty() {
            whole + ".00"
        } else {
            whole + &fraction
        };
        // `lng_collectible_phone_info`.
        let date = date_text(info.date, "%b %-d, %Y at %H:%M");
        let mut words = vec![
            Run::new("This phone number was bought on "),
            Run::new("Fragment").bold(),
            Run::new(format!(" on {date} for ")),
            Run::new(format!("\u{25c6}{crypto}"))
                .bold()
                .gem(p.window_fg),
        ];
        if info.amount > 0 {
            let money = crate::currency::format(info.amount, &info.currency);
            words.push(Run::new(format!(" ({money})")));
        }
        let lines = Lines {
            size: 13.,
            height: 18.,
            room,
            centered: true,
            similar: true,
        };
        let url = info.url.clone();
        let copy_again = phone.to_string();
        self.gift_frame(width, window)
            .items_center()
            .child(circle)
            .child(
                div()
                    .mt(px(12. + 16.))
                    .text_color(c(p.box_title_fg))
                    .child(words::text("nft-title", &title, title_lines, window)),
            )
            .children(owner.map(|o| div().mt(px(12. + 4.)).mb(px(8.)).child(o)))
            .child(
                div()
                    .mt(px(12.))
                    .mb(px(12.))
                    .text_color(c(p.window_fg))
                    .child(words::text("nft-info", &words, lines, window)),
            )
            .child(div().h(px(12.)))
            .child(self.round_wide_button(
                "nft-learn",
                "Learn More",
                room,
                true,
                window,
                cx,
                move |this, _, cx| this.open_web(&url, cx),
            ))
            .child(div().h(px(12.)))
            .child(self.round_wide_button(
                "nft-copy-phone",
                "Copy Phone Number",
                room,
                false,
                window,
                cx,
                move |this, _, cx| {
                    this.copy_bought(&BoughtItem::Phone(String::new()), &copy_again, cx);
                },
            ))
            .child(div().h(px(12.)))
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

    /// `defaultActiveButton` (`defaultLightButton`) as wide as the box: 36 px, its
    /// corners 6 px.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn round_wide_button(
        &self,
        id: &'static str,
        text: &'static str,
        width: f32,
        active: bool,
        _: &Window,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(14.);
        let height = lg(36.);
        let over = (self.button_hovered.as_ref()).is_some_and(|h| h.as_ref() == id);
        let (bg, bg_over, fg, ripple) = if active {
            (
                p.active_button_bg,
                p.active_button_bg_over,
                p.active_button_fg,
                p.active_button_bg_ripple,
            )
        } else {
            (
                p.light_button_bg,
                p.light_button_bg_over,
                p.light_button_fg,
                p.light_button_bg_ripple,
            )
        };
        div()
            .id(id)
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .h(gpui::px(height))
            .rounded(px(6.))
            .overflow_hidden()
            .bg(c(if over { bg_over } else { bg }))
            .cursor_pointer()
            .children(self.ripple_layer(id, width, height, ripple, false))
            .child(
                div()
                    .absolute()
                    .top(px(8.))
                    .left_0()
                    .w_full()
                    .flex()
                    .justify_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(fg))
                    .child(text),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.button_hovered = hovered.then(|| id.into());
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.press_button(id.into(), (width / 2., height / 2.));
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.release_buttons();
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.release_buttons();
                on_click(this, window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    /// `MakeOwnerCell`.
    fn owner_pill(&self, peer: PeerKey, room: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette();
        let profile = || self.info.views.values().find(|v| v.key.peer == peer);
        let item = (self.chat_item(peer)).or_else(|| profile().map(|v| &v.item))?;
        let font = scale::font(13.);
        Some(
            div()
                .id("nft-owner")
                .h(px(32.))
                .max_w(gpui::px(room))
                .rounded(px(16.))
                .bg(c(p.contacts_bg_over))
                .flex()
                .items_center()
                .gap(px(8.))
                .pr(px(12.))
                .cursor_pointer()
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(p.window_fg))
                .child(self.chat_userpic(32., item))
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
        let [center, edge, pattern, text] = info.backdrop.unwrap_or(LOOK);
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
                tdr_theme::Color(pattern << 8 | 0xff),
                window,
            )))
            .child(sparkles((width - name_w) / 2., name_w, lg(NAME_Y)))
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
            let colors = (c(p.window_fg), c(p.window_sub_text_fg));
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
            // `langDayOfMonthFull`.
            let day = |date| crate::present::local(date).map(|at| at.date_naive());
            let today = chrono::Local::now().date_naive();
            let date = day(info.date).map(|d| crate::present::day_divider(d, today));
            let date = date.unwrap_or_default();
            rows.push(("Purchased", div().child(date).into_any_element()));
        }
        if info.crypto_amount > 0 {
            let (whole, fraction) = gram_exact(info.crypto_amount, true);
            let fraction = if fraction.is_empty() {
                ".00".into()
            } else {
                fraction
            };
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
                .child(div().px(px(1.)).pt(px(2.)).child(icon(
                    Icon::PriceGram,
                    p.currency_fg,
                    window,
                )))
                .child(div().font_weight(semi).child(format!("{whole}{fraction}")))
                // The space at its start would be cut.
                .child(
                    div()
                        .whitespace_nowrap()
                        .child(money.replacen(' ', "\u{a0}", 1)),
                );
            rows.push(("Bought for", value.into_any_element()));
        }
        let link = format!("https://t.me/{name}");
        let menu_link = link.clone();
        // The bought name itself: its page on Fragment (ours; tdesktop has only the
        // link of whoever holds the name).
        let nft_link = (info.url.starts_with("https://")).then(|| info.url.clone());
        let white = p.video_play_icon_fg;
        self.gift_frame(width, window)
            .child(cover)
            .child(self.gift_table(width, rows, None, window))
            .child(self.box_wide_button(
                "nft-copy",
                "Copy Link",
                None,
                (width, super::gift_box::BUTTON_PAD),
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
                            let copy = |label: &str, icon, link: &String| {
                                let toast = Some("Link copied to clipboard.");
                                MenuEntry::action(
                                    label,
                                    icon,
                                    MenuAction::Copy(link.clone(), toast),
                                )
                            };
                            let share = |label: &str, link: &String| {
                                let act = MenuAction::ShareLink(link.clone());
                                MenuEntry::action(label, Icon::MenuShare, act)
                            };
                            let mut entries = vec![copy("Copy Link", Icon::MenuCopy, &menu_link)];
                            entries.extend(
                                (nft_link.as_ref())
                                    .map(|l| copy("Copy NFT Link", Icon::MenuLink, l)),
                            );
                            entries.push(share("Share", &menu_link));
                            entries.extend(nft_link.as_ref().map(|l| share("Share NFT", l)));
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
    crate::present::local(date).map_or_else(String::new, |at| at.format(format).to_string())
}

/// `collectible_phone.tgs`, once, then still.
fn phone_animation(since: f32) -> AnyElement {
    static ANIMATED: LazyLock<Option<tdr_lottie::Animation>> = LazyLock::new(|| {
        let bytes =
            include_bytes!("../../../../../assets/tdesktop-animations/collectible_phone.tgs");
        tdr_lottie::Animation::from_tgs(bytes).ok()
    });
    let side = lg(ANIMATION);
    div()
        .size(gpui::px(side))
        .mt(px(4.))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let Some(animation) = ANIMATED.as_ref() else {
                        return;
                    };
                    paint_lottie("nft-phone", animation, bounds, (side, since), window);
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// Plays `animation` once from the box's opening `since` milliseconds ago.
fn paint_lottie(
    key: &'static str,
    animation: &tdr_lottie::Animation,
    bounds: gpui::Bounds<gpui::Pixels>,
    (side, since): (f32, f32),
    window: &mut Window,
) {
    let k = scale::get();
    let device = (side * k).round().max(1.) as u32;
    let rate = animation.frame_rate.max(1.);
    let count = animation.frame_count().max(1);
    let frame = ((since / 1000. * rate) as usize).min(count - 1);
    if let Some(pixmap) = animation.render(frame, device, device) {
        let at = (
            (f32::from(bounds.origin.x) * k).round(),
            (f32::from(bounds.origin.y) * k).round(),
        );
        crate::vector::paint_animated(key, at, &pixmap, window);
    }
    if frame + 1 < count {
        crate::repaint::after_ms(16);
    }
}

/// `PaintSparkles`: stars at the ends of the name, dimmer and smaller in turn.
fn sparkles(left: f32, width: f32, middle: f32) -> Div {
    static START: LazyLock<std::time::Instant> = LazyLock::new(std::time::Instant::now);
    crate::repaint::after_ms(33);
    let phase = START.elapsed().as_secs_f32() / SPARKLE_PERIOD;
    let stars = SPARKLES.iter().enumerate();
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .children(stars.map(|(i, &(end, (dx, dy), size, opacity))| {
            let turn = (phase + i as f32 / SPARKLES.len() as f32) * std::f32::consts::TAU;
            let dip = (1. - turn.cos()) / 2.;
            let side = lg(SPARKLE) * size * (1. - 0.5 * dip);
            let x = left + if end { width } else { 0. } + lg(dx);
            let y = middle + lg(dy);
            div()
                .absolute()
                .left(gpui::px(x - side / 2.))
                .top(gpui::px(y - side / 2.))
                .size(gpui::px(side))
                .opacity(opacity * (1. - 0.7 * dip))
                .children(behind(star_image()))
        }))
}

/// A star of four points.
fn star_image() -> Option<std::sync::Arc<gpui::RenderImage>> {
    let side = (lg(SPARKLE) * 2. * scale::get()).round().max(2.) as u32;
    crate::vector::cached_drawing(&("username-sparkle", side), || {
        let mut pixmap = resvg::tiny_skia::Pixmap::new(side, side)?;
        // `SparklePath`, of the radius 1.
        let r = side as f32 / 2.;
        let at = |v: f32| r + r * v;
        let mut path = resvg::tiny_skia::PathBuilder::new();
        path.move_to(at(0.), at(-1.));
        let third = 2. / 3.;
        for (ax, ay, bx, by, x, y) in [
            (0.1, -third, third, -0.1, 1., 0.),
            (third, 0.1, 0.1, third, 0., 1.),
            (-0.1, third, -third, 0.1, -1., 0.),
            (-third, -0.1, -0.1, -third, 0., -1.),
        ] {
            path.cubic_to(at(ax), at(ay), at(bx), at(by), at(x), at(y));
        }
        path.close();
        let mut paint = resvg::tiny_skia::Paint::default();
        paint.set_color_rgba8(255, 255, 255, 255);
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
