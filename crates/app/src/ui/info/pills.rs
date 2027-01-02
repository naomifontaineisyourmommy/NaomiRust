//! The row under a header's buttons (`Info::Profile::PillsRow`): the song of the
//! profile and the balance of its wallet.

use crate::ui::ProfileLayer;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    RenderImage, Rgba, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div,
};
use tdr_theme::Color;

use super::header::contrast;
use super::{InfoPage, Place};
use crate::anim::mix;
use crate::bridge::profile::ProfileKey;
use crate::icons::{Icon, icon, icon_width};
use crate::present;
use crate::scale::{self, lg, px};
use crate::ui::layers::LayerBox;
use crate::ui::{MainView, c, text_width_emoji};

/// `infoProfileBalancePill*`, `infoProfileTopBarPills*`.
const HEIGHT: f32 = 16.;
const PADDING: (f32, f32) = (6., 5.);
const LABEL_FONT: f32 = 10.;
const AMOUNT_FONT: f32 = 10.;
const FRACTION_FONT: f32 = 8.;
const GEM: f32 = 12.;
const LABEL_SKIP: f32 = 3.;
const GEM_SKIP: f32 = 2.;
const ARROW_SKIP: f32 = 2.;
pub(super) const SKIP: f32 = 10.;
const GAP: f32 = 6.;
/// The buttons' padding under them is taken over.
const RESERVE: f32 = SKIP + HEIGHT + SKIP - 16.;
const SIDE: f32 = 18.;
const BG_OPACITY: f32 = 0.16;
const GEM_TINT: f32 = 0.5;
/// `infoProfileTopBarBalanceSkip`: without buttons they are so far under the status.
pub(super) const UNDER_STATUS: f32 = 22.;
/// `kFadeStart`.
const FADE_START: f32 = 0.6;

/// `kCurrencyBody`, `kCurrencyShine` (`earn_icons.cpp`).
const GEM_BODY: &str = "M26.0148187,12.0018928 L45.6469002,12.0007985 C48.1777253,12.0066542 49.5893649,12.0554519 50.8804395,12.462099 C52.179101,12.873841 53.3833619,13.5432922 54.423511,14.4349062 C55.5981446,15.4450073 56.4762152,16.8342664 58.2300327,19.6157469 L62.7287285,26.754584 C64.0735736,28.8873486 64.7445438,29.956693 64.9272453,31.0793566 C65.0878715,32.0687224 64.9815619,33.0847478 64.6179018,34.0178323 C64.2054439,35.0753281 63.3244687,35.9728665 61.5657134,37.7649812 L40.9297474,58.8112207 C39.2046857,60.5707515 38.3420097,61.4505169 37.3471729,61.7822803 C36.4722974,62.0725732 35.5277107,62.0725732 34.6525447,61.7822803 C33.6579983,61.4505169 32.7950318,60.5707515 31.0699702,58.8112207 L10.4340042,37.7649812 C8.67524887,35.9728665 7.79427365,35.0753281 7.38181574,34.0178323 C7.01844614,33.0847478 6.91213657,32.0687224 7.07276278,31.0793566 C7.2554642,29.9537309 7.92875816,28.8873486 9.27389376,26.754584 L13.7699754,19.6157469 C15.5237928,16.8342664 16.4018634,15.4450073 17.5764971,14.4349062 C18.6163557,13.5432922 19.8209071,12.873841 21.1192781,12.462099 C22.3516674,12.0739358 23.6941154,12.0118297 26.0148187,12.0018928 Z";
const GEM_SHINE: &str = "M39.7838696,26.8434492 L31.9493683,29.8016705 C31.4490624,29.9905805 31.4492603,30.6983702 31.9496718,30.8870004 L39.7838696,33.8401019 L42.6683153,41.7951143 C42.8531134,42.3047691 43.5738691,42.3048571 43.7587917,41.7952475 L46.6454844,33.8401019 L54.4772842,30.8869792 C54.9776209,30.6983182 54.9778188,29.9906327 54.4775878,29.8016918 L46.6454844,26.8434492 L43.7587718,18.8907402 C43.5738178,18.3812036 42.8531647,18.3812916 42.6683351,18.8908734 Z";

/// `IconCurrencyTwoTone`: the Gram's sign, `side` logical pixels.
pub(super) fn gem_image(side: f32, color: Rgba) -> Option<Arc<RenderImage>> {
    let device = (side * scale::get()).round().max(1.) as u32;
    let rgb = u32::from(color) >> 8;
    crate::vector::cached_drawing(&("gem", device, rgb), || {
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"72\" height=\"72\" \
             viewBox=\"0 0 72 72\"><path fill=\"#{rgb:06x}\" d=\"{GEM_BODY}\"/>\
             <path fill=\"#ffffff\" d=\"{GEM_SHINE}\"/></svg>"
        );
        let options = resvg::usvg::Options::default();
        let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &options).ok()?;
        let mut pixmap = resvg::tiny_skia::Pixmap::new(device, device)?;
        let k = device as f32 / 72.;
        let at = resvg::tiny_skia::Transform::from_scale(k, k);
        resvg::render(&tree, at, &mut pixmap.as_mut());
        Some(pixmap)
    })
}

pub(super) fn gem(side: f32, color: Rgba) -> gpui::Div {
    let image = gem_image(side, color);
    div().flex_none().size(gpui::px(side)).child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                if let Some(image) = image {
                    let _ = window.paint_image(bounds, Default::default(), image, 0, false);
                }
            },
        )
        .size_full(),
    )
}

/// `GramMinorPart`: an amount in billionths as the whole Grams and always two digits
/// more (".60"); of an amount less than that, its first digit (".0004").
pub(super) fn gram_parts(nanos: i64, grouped: bool) -> (String, String) {
    let (whole, _) = gram_exact(nanos, grouped);
    let rest = nanos % 1_000_000_000;
    let fraction = match rest {
        0 => String::new(),
        _ if nanos < 10_000_000 => {
            let mut digits = format!("{nanos:09}");
            let first = digits.find(|c| c != '0').unwrap_or(8);
            let step = 10i64.pow(8 - first as u32);
            digits = format!("{:09}", (nanos + step / 2) / step * step);
            format!(".{}", digits.trim_end_matches('0'))
        }
        _ => format!(".{:02}", rest / 10_000_000),
    };
    (whole, fraction)
}

/// An amount in billionths: the whole Grams and the hundredths there are (".5").
pub(super) fn gram_exact(nanos: i64, grouped: bool) -> (String, String) {
    let whole = nanos / 1_000_000_000;
    let text = if grouped {
        present::count_decimal(whole.clamp(0, i32::MAX as i64) as i32)
    } else {
        whole.to_string()
    };
    let cents = nanos % 1_000_000_000 / 10_000_000;
    let fraction = match cents {
        0 => String::new(),
        n => format!(".{n:02}").trim_end_matches('0').to_string(),
    };
    (text, fraction)
}

/// `ComputePillColors`.
struct Colors {
    bg: Rgba,
    primary: Color,
    secondary: Color,
}

impl MainView {
    fn pill_colors(&self, edge: Option<Rgba>) -> Colors {
        let p = self.palette();
        match edge {
            None => Colors {
                bg: Rgba {
                    a: 1. - BG_OPACITY,
                    ..c(p.box_bg)
                },
                primary: p.window_bold_fg,
                secondary: p.window_sub_text_fg,
            },
            Some(edge) => {
                let k = 1. - BG_OPACITY;
                let light = contrast(edge, c(Color(0xffff_ffff))) < 1.6;
                Colors {
                    bg: Rgba {
                        r: edge.r * k,
                        g: edge.g * k,
                        b: edge.b * k,
                        a: 1.,
                    },
                    primary: if light {
                        Color(0x0000_00ff)
                    } else {
                        p.group_call_members_fg
                    },
                    secondary: if light {
                        Color(0x0000_00b4)
                    } else {
                        p.group_call_video_sub_text_fg
                    },
                }
            }
        }
    }

    /// The song's performer and title, the wallet's balance.
    fn pills_of(&self, key: ProfileKey) -> (Option<(String, String)>, i64) {
        let Some(view) = self.info.views.get(&key).filter(|_| key.topic.is_none()) else {
            return (None, 0);
        };
        let song = view.info.music.as_ref().map(|doc| {
            if doc.performer.is_empty() || doc.title.is_empty() {
                (
                    String::new(),
                    crate::ui::media_list::document_title(doc.as_ref()),
                )
            } else {
                (doc.performer.clone(), format!(" \u{2013} {}", doc.title))
            }
        });
        let balance = view.info.wallet.as_ref().map_or(0, |w| w.total().max(0));
        (song, balance)
    }

    /// How much taller the header is with them.
    pub(super) fn pills_reserve(&self, key: ProfileKey) -> f32 {
        match self.pills_of(key) {
            (None, 0) => 0.,
            _ => lg(RESERVE),
        }
    }

    /// `PillsRow::place`: `top` in the header, `t`: how open it is.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn cover_pills(
        &self,
        place: Place,
        key: ProfileKey,
        edge: Option<Rgba>,
        width: f32,
        top: f32,
        t: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let opacity = ((t - FADE_START) / (1. - FADE_START)).clamp(0., 1.);
        let (song, balance) = self.pills_of(key);
        if opacity <= 0. || (song.is_none() && balance == 0) {
            return None;
        }
        let colors = self.pill_colors(edge);
        let label = scale::font(LABEL_FONT);
        let semi = FontWeight::SEMIBOLD;
        let arrow_w = icon_width(Icon::MoreArrow, window);
        let pill = |id: &str, cx: &mut Context<Self>| {
            let id: SharedString = format!("info-pill-{id}-{}", place == Place::Side).into();
            div()
                .id(id)
                .flex_none()
                .h(px(HEIGHT))
                .rounded(px(HEIGHT / 2.))
                .overflow_hidden()
                .bg(colors.bg)
                .pl(px(PADDING.0))
                .pr(px(PADDING.1))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .text_size(label.size)
                .line_height(px(HEIGHT))
                .text_color(c(colors.primary))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
        };
        let arrow = || {
            div().flex_none().ml(px(ARROW_SKIP)).child(icon(
                Icon::MoreArrow,
                colors.primary,
                window,
            ))
        };
        let peer = key.peer;
        let room = width - 2. * lg(SIDE);
        let mut used = 0.;
        let balance = (balance > 0).then(|| {
            let (whole, fraction) = gram_parts(balance, true);
            let tint = match edge {
                Some(e) => {
                    let fg = c(colors.primary);
                    Rgba {
                        r: mix(e.r, fg.r, GEM_TINT),
                        g: mix(e.g, fg.g, GEM_TINT),
                        b: mix(e.b, fg.b, GEM_TINT),
                        a: 1.,
                    }
                }
                None => c(self.palette().currency_fg),
            };
            used = text_width_emoji(window, "Balance:", LABEL_FONT, FontWeight::NORMAL)
                + text_width_emoji(window, &whole, AMOUNT_FONT, semi)
                + text_width_emoji(window, &fraction, FRACTION_FONT, semi)
                + lg(PADDING.0 + PADDING.1 + LABEL_SKIP + GEM + GEM_SKIP + ARROW_SKIP + GAP)
                + arrow_w
                + 4.;
            // The wallet's card comes out of the pill: what is in it goes up.
            let (lift, stands) = self.wallet_pill();
            let content = div()
                .relative()
                .top(gpui::px(-lift * lg(HEIGHT)))
                .flex()
                .items_center()
                .child(
                    div()
                        .text_color(c(colors.secondary))
                        .mr(px(LABEL_SKIP))
                        .child("Balance:"),
                )
                .child(gem(lg(GEM), tint).mr(px(GEM_SKIP)))
                .child(div().font_weight(semi).child(whole))
                .child(
                    div()
                        .font_weight(semi)
                        .text_size(scale::font(FRACTION_FONT).size)
                        .pt(px(1.))
                        .child(fraction),
                )
                .child(arrow());
            pill("balance", cx)
                .relative()
                .child(stands)
                .child(content)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.layers
                        .show_layer(LayerBox::Profile(ProfileLayer::WalletCard(peer)));
                    cx.notify();
                }))
        });
        let song = song.map(|(performer, title)| {
            let bold = !performer.is_empty();
            let performer_w = text_width_emoji(window, &performer, AMOUNT_FONT, semi).ceil();
            let title_w = text_width_emoji(window, &title, LABEL_FONT, FontWeight::NORMAL).ceil();
            let note = "\u{266b} ";
            let note_w = text_width_emoji(window, note, LABEL_FONT, FontWeight::NORMAL).ceil();
            let fixed = note_w + lg(PADDING.0 + PADDING.1 + ARROW_SKIP) + arrow_w + 2.;
            let text = (room - used - fixed).max(0.);
            let first = (performer_w + 1.).min(text);
            let second = (title_w + 1.).min(text - first);
            pill("song", cx)
                .child(div().flex_none().w(gpui::px(note_w)).child(note))
                .children(bold.then(|| {
                    div()
                        .flex_none()
                        .w(gpui::px(first))
                        .font_weight(semi)
                        .child(crate::one_line::one_line(performer))
                }))
                .child(
                    div()
                        .flex_none()
                        .w(gpui::px(second))
                        .child(crate::one_line::one_line(title)),
                )
                .child(arrow())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.push_page(place, InfoPage::Songs(peer), cx);
                    cx.notify();
                }))
        });
        Some(
            div()
                .absolute()
                .left_0()
                .top(gpui::px(top.round()))
                .w_full()
                .h(px(HEIGHT))
                .flex()
                .justify_center()
                .gap(px(GAP))
                .opacity(opacity)
                .children(song)
                .children(balance)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grams_are_written() {
        let of = |n, grouped| {
            let (whole, fraction) = gram_parts(n, grouped);
            whole + &fraction
        };
        assert_eq!(of(6_695_843_000_000, true), "6,695.84");
        assert_eq!(of(6_695_843_000_000, false), "6695.84");
        assert_eq!(of(1_500_000_000, true), "1.50");
        assert_eq!(of(2_000_000_000, true), "2");
        assert_eq!(of(50_000_000, true), "0.05");
        assert_eq!(of(1_000, true), "0.000001");
        assert_eq!(of(456_000, true), "0.0005");
        assert_eq!(gram_exact(1_500_000_000, true).1, ".5");
    }
}
