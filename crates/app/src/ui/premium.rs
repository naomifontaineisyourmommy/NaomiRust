//! "Telegram Premium" (`Settings::Premium`): the cover
//! (`Ui::Premium::TopBar` with `defaultPremiumCover`: the star in its
//! particles, the title and the text, shrinking into the top bar as the page
//! scrolls), the subscription options with the server's prices
//! (`SetupSubscriptionOptions`), the features in the server's order with
//! their gradient icons (`AddSummaryPremium`), and the pinned subscribe
//! button, which opens the bot that sells Premium. The features have no
//! pages of their own here (an intended difference), so their rows are not
//! buttons. Every place that offers Premium opens this section
//! (`MainView::show_premium`), never `ShowPremiumPreviewBox`.

use gpui::{
    AnyElement, Context, FontWeight, HighlightStyle, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, StyledImage, StyledText, Window, div, img,
    prelude::FluentBuilder,
};
use tdr_theme::Color;

use super::dictation::FeatureIcon;
use super::layers::{BOX_RADIUS, Page};
use super::{MainView, c, text_width};
use crate::anim::{Simple, linear};
use crate::bridge::Command;
use crate::icons::Icon;
use crate::scale::{self, lg, px};
use tdr_data::premium::PeriodOption;

/// `settingsPremiumTopHeight`, `defaultPremiumCover`.
const TOP_HEIGHT: f32 = 202.;
const STAR_SIZE: (f32, f32) = (84., 81.);
const STAR_TOP: f32 = 37.;
const TITLE_PADDING: (f32, f32) = (18., 11.);
const TITLE_FONT: f32 = 16.;
/// `premiumAboutTextStyle`, `boxRowPadding`.
const ABOUT_FONT: f32 = 12.;
const ABOUT_LINE: f32 = 18.;
const ROW_PADDING: f32 = 24.;
/// `kBodyAnimationPart`, `kTitleAdditionalScale`.
const BODY_PART: f32 = 0.9;
const TITLE_SCALE: f32 = 0.15;
/// `infoLayerTopBarHeight`; the section's bar (`infoTopBar`, 54 px and its
/// shadow line).
const LAYER_BAR: f32 = 56.;
const SECTION_BAR: f32 = 55.;
/// Where the title goes in the shrunk bar: after the back button or at
/// `titlePosition`.
const TITLE_BACK_LEFT: f32 = 60.;
const TITLE_LEFT: f32 = 24.;
const LAYER_TITLE_TOP: f32 = 17.;
const SECTION_TITLE_TOP: f32 = 16.;
/// `settingsPremiumRowTitlePadding`, `settingsPremiumRowAboutPadding`.
const ROW_TITLE_PADDING: [f32; 4] = [59., 5., 46., 1.];
const ROW_ABOUT_PADDING: [f32; 4] = [59., 0., 46., 6.];
/// `settingsButton.iconLeft`, the icons' size, `settingsIconRadius`.
const ICON_LEFT: f32 = 20.;
const ICON_SIZE: f32 = 24.;
const ICON_RADIUS: f32 = 6.;
/// `TopTransitionSkip() * 2` without subscription options.
const OPTIONS_SKIP: f32 = 14.;
/// `settingsPremiumOptionsPadding`, `premiumSubscriptionOption`.
const OPTIONS_PADDING: (f32, f32) = (9., 2.);
const OPTION_PADDING: [f32; 4] = [9., 2., 17., 3.];
const OPTION_HEIGHT: f32 = 39.;
const OPTION_RADIO_LEFT: f32 = 14.;
const OPTION_TEXT_LEFT: f32 = 51.;
const OPTION_TEXT_TOP: f32 = 1.;
const OPTION_RIGHT: f32 = 5.;
const BADGE_HEIGHT: f32 = 15.;
const BADGE_RADIUS: f32 = 4.;
const BADGE_MARGIN: f32 = 3.;
const BADGE_SHIFT: f32 = 9.;
/// `shareBoxListItem.nameStyle`, `windowFiltersButton.badgeStyle`.
const OPTION_COST_FONT: f32 = 11.;
const BADGE_FONT: f32 = 12.;
/// `defaultRadio`: its size, the dot's skip, `universalDuration`.
const RADIO: f32 = 22.;
const RADIO_SKIP: f32 = 6.;
const RADIO_MS: f32 = 120.;
/// `settingsPremiumButtonPadding`, `premiumPreviewBox.button` (44 px, text at
/// 12), `roundRadiusLarge`.
const BUTTON_PADDING: [f32; 4] = [11., 11., 11., 3.];
const BUTTON_HEIGHT: f32 = 44.;
const BUTTON_TEXT_TOP: f32 = 12.;
const BUTTON_RADIUS: f32 = 6.;
/// `kMinAcceptableContrast`.
const MIN_CONTRAST: f32 = 4.5;

/// `EntryMap` in the order the server's `premium_promo_order` gives today
/// (tdesktop's `FallbackOrder` lacks the newer rows), with the texts of the
/// current cloud language pack: key, icon, title, about.
const FEATURES: &[(&str, FeatureIcon, &str, &str)] = &[
    (
        "stories",
        FeatureIcon::One(Icon::SettingsStories),
        "Stories",
        "Unlimited posting, priority order, stealth mode, permanent view history and more.",
    ),
    (
        "more_upload",
        FeatureIcon::One(Icon::PremiumFiles),
        "Unlimited Cloud Storage",
        "4 GB per each document, unlimited storage for your chats and media overall.",
    ),
    (
        "double_limits",
        FeatureIcon::One(Icon::PremiumDouble),
        "Doubled Limits",
        "Up to 1000 channels, 30 folders, 10 pins, 20 public links, 4 accounts and more.",
    ),
    (
        "business",
        FeatureIcon::One(Icon::PremiumMarket),
        "Telegram Business",
        "Upgrade your account with business features such as location, opening hours and \
         quick replies.",
    ),
    (
        "last_seen",
        FeatureIcon::One(Icon::PremiumLastSeen),
        "Last Seen Times",
        "View the last seen and read times of others even if you hide yours.",
    ),
    (
        "voice_to_text",
        FeatureIcon::One(Icon::PremiumVoice),
        "Voice-to-Text Conversion",
        "Ability to read the transcript of any incoming voice message.",
    ),
    (
        "faster_download",
        FeatureIcon::One(Icon::PremiumSpeed),
        "Faster Download Speed",
        "No more limits on the speed with which media and documents are downloaded.",
    ),
    (
        "translations",
        FeatureIcon::One(Icon::PremiumTranslations),
        "Real-Time Translation",
        "Real-time translation of channels and chats into other languages.",
    ),
    (
        "animated_emoji",
        FeatureIcon::One(Icon::SettingsEmoji),
        "Animated Emoji",
        "Include animated emoji from different sets in any message you send.",
    ),
    (
        "emoji_status",
        FeatureIcon::One(Icon::PremiumStatus),
        "Emoji Statuses",
        "Choose from thousands of emoji to display current activity next to your name.",
    ),
    (
        "saved_tags",
        FeatureIcon::One(Icon::PremiumTags),
        "Tags for Messages",
        "Organize your Saved Messages with tags for quicker access.",
    ),
    (
        "peer_colors",
        FeatureIcon::One(Icon::PremiumPeerColors),
        "Name and Profile Colors",
        "Choose a color and logo for your profile and replies to your messages.",
    ),
    (
        "wallpapers",
        FeatureIcon::One(Icon::SettingsPhoto),
        "Wallpapers for Both Sides",
        "Set custom wallpapers for you and your chat partner.",
    ),
    (
        "profile_badge",
        FeatureIcon::One(Icon::StarLarge),
        "Profile Badge",
        "An exclusive badge next to your name showing that you subscribe to Telegram \
         Premium.",
    ),
    (
        "message_privacy",
        FeatureIcon::One(Icon::PremiumPrivacy),
        "Message Privacy",
        "Limit messages from strangers or charge for incoming messages.",
    ),
    (
        "advanced_chat_management",
        FeatureIcon::One(Icon::SettingsChat),
        "Advanced Chat Management",
        "Tools to set the default folder, auto-archive and hide new chats from \
         non-contacts.",
    ),
    (
        "no_ads",
        FeatureIcon::One(Icon::PremiumChannelsOff),
        "No Ads",
        "No more ads in public channels where Telegram sometimes shows ads.",
    ),
    (
        "infinite_reactions",
        FeatureIcon::One(Icon::PremiumLike),
        "Infinite Reactions",
        "React with thousands of emoji — with multiple reactions per message.",
    ),
    (
        "animated_userpics",
        FeatureIcon::One(Icon::PremiumPlay),
        "Animated Profile Pictures",
        "Video avatars animated in chat lists and chats to allow for additional \
         self-expression.",
    ),
    (
        "premium_stickers",
        FeatureIcon::One(Icon::SettingsStickers),
        "Premium Stickers",
        "Exclusive enlarged stickers featuring additional effects, updated regularly.",
    ),
    (
        "effects",
        FeatureIcon::One(Icon::PremiumEffects),
        "Message Effects",
        "Add over 500 animated effects to private messages.",
    ),
    (
        "ai_compose",
        FeatureIcon::Automation,
        "AI Tools",
        "Transform your messages and entire chats in your preferred style and language.",
    ),
    (
        "rich_formatting",
        FeatureIcon::One(Icon::PremiumRich),
        "Formatting Tools",
        "Add headers, tables, inline media and AI content to messages.",
    ),
    (
        "todo",
        FeatureIcon::One(Icon::PremiumChecklist),
        "Checklists",
        "Plan, assign, and complete tasks - seamlessly and efficiently.",
    ),
];

/// `lng_premium_summary_top_about`: (text, bold).
const ABOUT: &[(&str, bool)] = &[
    ("Go ", false),
    ("beyond the limits", true),
    (" and ", false),
    ("unlock dozens of exclusive", true),
    (" features by subscribing to ", false),
    ("Telegram Premium", true),
    (".", false),
];

/// A color between stops (`anim::gradient_color_at`).
fn gradient_at(stops: &[(f32, Color)], at: f32) -> gpui::Rgba {
    let at = at.clamp(0., 1.);
    let (mut a, mut b) = (stops[0], stops[stops.len() - 1]);
    for pair in stops.windows(2) {
        if at >= pair[0].0 && at <= pair[1].0 {
            (a, b) = (pair[0], pair[1]);
            break;
        }
    }
    let f = if b.0 > a.0 {
        (at - a.0) / (b.0 - a.0)
    } else {
        0.
    };
    let (ca, cb) = (c(a.1), c(b.1));
    gpui::Rgba {
        r: ca.r + (cb.r - ca.r) * f,
        g: ca.g + (cb.g - ca.g) * f,
        b: ca.b + (cb.b - ca.b) * f,
        a: ca.a + (cb.a - ca.a) * f,
    }
}

/// `CountContrast`: the WCAG contrast of two colors.
fn contrast(a: Color, b: Color) -> f32 {
    let luminance = |color: Color| {
        let v = c(color);
        let channel = |x: f32| {
            if x <= 0.03928 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(v.r) + 0.7152 * channel(v.g) + 0.0722 * channel(v.b)
    };
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The options of the subscription and the chosen one.
#[derive(Default)]
pub(super) struct PremiumUi {
    options: Vec<PeriodOption>,
    chosen: usize,
    /// The option chosen before and the radio buttons' change.
    change: Option<(usize, Simple)>,
}

impl PremiumUi {
    pub(super) fn set_options(&mut self, options: Vec<PeriodOption>) {
        if self.chosen >= options.len() {
            self.chosen = 0;
        }
        self.change = None;
        self.options = options;
    }

    fn chosen(&self) -> Option<&PeriodOption> {
        self.options.get(self.chosen)
    }

    fn select(&mut self, index: usize) {
        if index != self.chosen {
            self.change = Some((self.chosen, Simple::new(0., 1., RADIO_MS, linear)));
            self.chosen = index;
        }
    }

    /// How far the option's radio button is on.
    fn toggled(&self, index: usize) -> f32 {
        let now = match &self.change {
            Some((was, change)) if change.animating() => {
                crate::repaint::after_ms(16);
                if index == *was {
                    return 1. - change.value();
                }
                change.value()
            }
            _ => 1.,
        };
        if index == self.chosen { now } else { 0. }
    }
}

/// `lng_premium_subscribe_months_*`, other periods as `FormatTTL`.
fn duration(months: i32) -> String {
    match months {
        1 => "Monthly".into(),
        6 => "Semiannual".into(),
        12 => "Annual".into(),
        24 => "2-Year".into(),
        m if m <= 11 => format!("{m} months"),
        m => format!("{} years", (f64::from(m * 31) / 365.).round()),
    }
}

impl MainView {
    /// The page opens: the star flies in, the prices are asked for.
    pub(super) fn premium_opened(&mut self) {
        super::premium_fx::open_cover();
        self.premium_ui.chosen = 0;
        self.premium_ui.change = None;
        let _ = self.commands.send(Command::LoadPremium);
    }

    /// `ButtonGradientStops`.
    pub(super) fn button_stops(&self) -> Vec<(f32, Color)> {
        let p = self.palette();
        vec![
            (0., p.premium_button_bg1),
            (0.6, p.premium_button_bg2),
            (1., p.premium_button_bg3),
        ]
    }

    /// The about text's lines at `width` (words wrapped as the label does).
    fn premium_about_lines(&self, width: f32, window: &Window) -> usize {
        let mut lines = 1;
        let mut line = 0.;
        let space = text_width(window, "a a", ABOUT_FONT, FontWeight::NORMAL)
            - text_width(window, "aa", ABOUT_FONT, FontWeight::NORMAL);
        for (part, bold) in ABOUT {
            let weight = if *bold {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            };
            for word in part.split(' ').filter(|w| !w.is_empty()) {
                let w = text_width(window, word, ABOUT_FONT, weight);
                let next = if line > 0. { line + space + w } else { w };
                if next > width && line > 0. {
                    lines += 1;
                    line = w;
                } else {
                    line = next;
                }
            }
        }
        lines
    }

    /// The cover's full height: `settingsPremiumTopHeight` and the text's lines
    /// after the first (`additionalHeight`).
    fn premium_cover_height(&self, width: f32, window: &Window) -> f32 {
        let lines = self.premium_about_lines(width - 2. * lg(ROW_PADDING), window);
        lg(TOP_HEIGHT) + lg(ABOUT_LINE) * (lines.saturating_sub(1)) as f32
    }

    /// The shrunk cover's height: the top bar it becomes.
    pub(super) fn premium_bar_height(&self) -> f32 {
        lg(if self.window_w < lg(super::layers::INFO_MINIMAL_WIDTH) {
            SECTION_BAR
        } else {
            LAYER_BAR
        })
    }

    /// The page's content: room for the cover, then the features.
    pub(super) fn premium_content(
        &self,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.palette();
        let top = self.premium_cover_height(width, window) - self.premium_bar_height();
        let options = self.premium_options(width, window, cx);
        let shown = options.is_some();
        let mut content = div()
            .flex()
            .flex_col()
            .child(div().flex_none().h(gpui::px(top.max(0.))))
            .children(options);
        // `lastSkip`, less `defaultVerticalListSkip` under the divider.
        let skip = lg(OPTIONS_SKIP) - if shown { lg(super::settings::SKIP) } else { 0. };
        content = content.child(div().flex_none().h(gpui::px(skip)));
        // `AddPremiumSummaryIcons`: one gradient down the icons' column, each
        // icon's square taking its own part.
        let stops = [
            (0.0, p.premium_icon_bg1),
            (0.28, p.premium_icon_bg2),
            (0.55, p.premium_button_bg2),
            (0.75, p.premium_button_bg1),
            (1.0, p.premium_icon_bg3),
        ];
        let count = FEATURES.len() as f32;
        let title_font = scale::font(13.);
        for (i, (key, glyph, title, about)) in FEATURES.iter().enumerate() {
            let ratio = (i as f32 + 1.) / count;
            let bg = gradient_at(&stops, ratio);
            content = content.child(self.premium_row(
                key,
                *glyph,
                (title, about),
                bg,
                width,
                title_font,
                window,
            ));
        }
        content.child(div().flex_none().h(px(ROW_ABOUT_PADDING[3])))
    }

    /// `AddPremiumSummaryRow`: the bold title, the grey text, the icon on its
    /// square (without the arrow: nothing opens).
    #[allow(clippy::too_many_arguments)]
    fn premium_row(
        &self,
        key: &'static str,
        glyph: FeatureIcon,
        (title, about): (&'static str, &'static str),
        bg: gpui::Rgba,
        width: f32,
        title_font: scale::Font,
        window: &Window,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let id: gpui::SharedString = format!("premium-row-{key}").into();
        let [tl, tt, tr, tb] = ROW_TITLE_PADDING;
        let [al, at, ar, ab] = ROW_ABOUT_PADDING;
        let about_font = scale::font(13.);
        // The icon's top: the title's top plus its height less its ascent.
        let icon_top = lg(tt) + title_font.height - title_font.ascent;
        div()
            .id(id)
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .left(px(ICON_LEFT))
                    .top(gpui::px(icon_top.round()))
                    .size(px(ICON_SIZE))
                    .rounded(px(ICON_RADIUS))
                    .bg(bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(glyph.render(p.settings_icon_fg, window)),
            )
            .child(
                div()
                    .pl(px(tl))
                    .pt(px(tt))
                    .pr(px(tr))
                    .pb(px(tb))
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_fg))
                    .child(title),
            )
            .child(
                div()
                    .pl(px(al))
                    .pt(px(at))
                    .pr(px(ar))
                    .pb(px(ab))
                    .text_size(about_font.size)
                    .line_height(about_font.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .child(about),
            )
    }

    /// The options of the subscription (`SetupSubscriptionOptions`,
    /// `AddGiftOptions`) and the divider under them; not with Premium, nor
    /// with less than two.
    fn premium_options(
        &self,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let options = &self.premium_ui.options;
        if self.reactions_ui.premium || options.len() < 2 {
            return None;
        }
        let row = OPTION_PADDING[1] + OPTION_HEIGHT + OPTION_PADDING[3];
        // `PartialGradient`: the gradient runs down all the rows.
        let whole = row * options.len() as f32 - OPTION_PADDING[1] - OPTION_PADDING[3];
        let mut list = div()
            .flex_none()
            .flex()
            .flex_col()
            .pt(px(OPTIONS_PADDING.0));
        for (i, option) in options.iter().enumerate() {
            let bottom = (row * i as f32 + OPTION_HEIGHT) / whole;
            list = list.child(self.premium_option(i, option, bottom, width, window, cx));
        }
        Some(
            list.child(div().flex_none().h(px(OPTIONS_PADDING.1)))
                .child(self.settings_divider()),
        )
    }

    /// A row of `AddGiftOptions`.
    fn premium_option(
        &self,
        index: usize,
        option: &PeriodOption,
        gradient: f32,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let money = |amount| crate::currency::format(amount, &option.currency);
        let accent =
            super::premium_fx::mix_rgb(c(p.premium_button_bg1), c(p.premium_button_bg2), gradient);
        let [l, t, r, b] = OPTION_PADDING;
        let row_w = width - lg(l) - lg(r);
        let title_font = scale::font(13.);
        let title = duration(option.months);
        let title_w = text_width(window, &title, 13., FontWeight::SEMIBOLD);
        let toggled = self.premium_ui.toggled(index);
        // `GradientRadioView`.
        let side = lg(RADIO);
        let ring = |color: gpui::Rgba, opacity: f32| {
            div()
                .absolute()
                .top(px(1.))
                .left(px(1.))
                .size(px(RADIO - 2.))
                .rounded_full()
                .border(px(2.))
                .border_color(color)
                .opacity(opacity)
        };
        let skip = side / 2. * (1. - toggled) + lg(RADIO_SKIP) * toggled;
        let radio = div()
            .absolute()
            .left(px(OPTION_RADIO_LEFT))
            .top(gpui::px(((lg(OPTION_HEIGHT) - side) / 2.).floor()))
            .size(gpui::px(side))
            .when(toggled < 1., |d| d.child(ring(c(p.checkbox_fg), 1.)))
            .when(toggled > 0., |d| {
                d.child(ring(accent, toggled)).child(
                    div()
                        .absolute()
                        .top(gpui::px(skip))
                        .left(gpui::px(skip))
                        .size(gpui::px(side - 2. * skip))
                        .rounded_full()
                        .bg(accent)
                        .opacity(toggled),
                )
            });
        let title_top = if option.months == 1 {
            ((lg(OPTION_HEIGHT) - title_font.height) / 2.).floor()
        } else {
            lg(OPTION_TEXT_TOP)
        };
        let name = div()
            .absolute()
            .left(px(OPTION_TEXT_LEFT))
            .top(gpui::px(title_top))
            .whitespace_nowrap()
            .text_size(title_font.size)
            .line_height(title_font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(p.box_text_fg))
            .child(title);
        let badge = (option.discount > 0).then(|| {
            let font = scale::font(BADGE_FONT);
            let top = lg(OPTION_TEXT_TOP) + ((title_font.height - lg(BADGE_HEIGHT)) / 2.).floor();
            div()
                .absolute()
                .left(gpui::px(lg(OPTION_TEXT_LEFT) + title_w + lg(BADGE_SHIFT)))
                .top(gpui::px(top))
                .h(px(BADGE_HEIGHT))
                .px(px(BADGE_MARGIN))
                .rounded(px(BADGE_RADIUS))
                .bg(accent)
                .flex()
                .items_center()
                .whitespace_nowrap()
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(p.premium_button_fg))
                .child(format!("\u{2212}{}%", option.discount))
        });
        let right_font = scale::font(13.);
        let right = format!("{} / month", money(option.per_month));
        let right_w = text_width(window, &right, 13., FontWeight::NORMAL);
        let sub = c(p.window_sub_text_fg);
        let cost = (option.months != 1).then(|| {
            let font = scale::font(OPTION_COST_FONT);
            let per_year = format!("{} per year", money(option.per_year));
            let (text, struck) = match option.no_discount {
                Some(full) => {
                    let full = money(full);
                    (format!("{full} {per_year}"), full.len())
                }
                None => (per_year, 0),
            };
            let line = gpui::StrikethroughStyle {
                thickness: gpui::px(1.),
                color: Some(sub.into()),
            };
            let struck = (struck > 0).then(|| {
                (
                    0..struck,
                    HighlightStyle {
                        strikethrough: Some(line),
                        ..Default::default()
                    },
                )
            });
            div()
                .absolute()
                .left(px(OPTION_TEXT_LEFT))
                .top(gpui::px((lg(OPTION_HEIGHT) / 2.).floor() + lg(1.)))
                .w(gpui::px((row_w - lg(OPTION_TEXT_LEFT) - right_w).max(0.)))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(sub)
                .child(StyledText::new(text).with_highlights(struck))
        });
        div()
            .id(("premium-option", index))
            .flex_none()
            .relative()
            .ml(px(l))
            .mt(px(t))
            .mb(px(b))
            .w(gpui::px(row_w))
            .h(px(OPTION_HEIGHT))
            .cursor_pointer()
            .child(radio)
            .child(name)
            .children(badge)
            .children(cost)
            .child(
                div()
                    .absolute()
                    .right(px(OPTION_RIGHT))
                    .top(gpui::px(
                        ((lg(OPTION_HEIGHT) - right_font.height) / 2.).floor(),
                    ))
                    .whitespace_nowrap()
                    .text_size(right_font.size)
                    .line_height(right_font.line_height())
                    .text_color(sub)
                    .child(right),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.premium_ui.select(index);
                cx.notify();
            }))
    }

    /// The cover over the page's top (`Premium::createPinnedToTop`): `section`
    /// in one column (square, the back arrow always), else in the layer
    /// (rounded, the back arrow when there is a page to go back to, and the
    /// close button). It slides with its page.
    pub(super) fn premium_cover(
        &self,
        width: f32,
        section: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (left, opacity) = self.page_place(Page::Premium, width)?;
        let p = self.palette();
        let full = self.premium_cover_height(width, window);
        let min = self.premium_bar_height();
        let scrolled = if self.layers.page() == Page::Premium && self.page_slide_state().is_none() {
            -f32::from(self.layers.settings_scroll.offset().y)
        } else {
            0.
        };
        let h = (full - scrolled).clamp(min, full);
        // `TopBar::resizeEvent`.
        let progress = if full > min {
            (h - min) / (full - min)
        } else {
            1.
        };
        let top_p = 1. - ((1. - progress) / BODY_PART).clamp(0., 1.);
        let body = top_p;
        let title_p = 1. - progress;
        let title_scale = 1. + TITLE_SCALE * progress;
        let dark = contrast(p.box_bg, p.premium_button_fg) > MIN_CONTRAST;
        let radius = if section { 0. } else { lg(BOX_RADIUS) };
        let corners = |d: gpui::Div| d.rounded_tl(gpui::px(radius)).rounded_tr(gpui::px(radius));
        // The background: the button's gradient across (light themes), or
        // the box's color darkened twice (`paintEdges`).
        let background = if dark {
            corners(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(c(p.box_bg)),
            )
            .child(corners(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(c(p.shadow_fg)),
            ))
            .child(corners(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(c(p.shadow_fg)),
            ))
        } else {
            let scale = window.scale_factor();
            let image = crate::icons::gradient_image(
                (width * scale).round() as u32,
                (full * scale).round() as u32,
                (0., 2. / 3.),
                (1., 1. / 3.),
                &self.button_stops(),
            );
            div().absolute().top_0().left_0().size_full().child(
                img(image)
                    .size_full()
                    .object_fit(gpui::ObjectFit::Fill)
                    .rounded_tl(gpui::px(radius))
                    .rounded_tr(gpui::px(radius)),
            )
        };
        // The star (`starRect`) in its particles: white on the gradient, the
        // gradient's on dark.
        let star_w = lg(STAR_SIZE.0) * body;
        let star_h = lg(STAR_SIZE.1) * body;
        let star_top = lg(STAR_TOP) * top_p;
        let star_rect = ((width - star_w) / 2., star_top, star_w, star_h);
        let (star_colors, particle_color) = if dark {
            let middle = c(p.premium_button_bg2);
            ((c(p.premium_button_bg1), middle), middle)
        } else {
            let white = gpui::rgb(0xffffff);
            ((white, gpui::rgb(0xe3ecfa)), white)
        };
        let star_el = super::premium_fx::cover_canvas(star_rect, body, star_colors, particle_color);
        let star_mouse = div()
            .absolute()
            .left(gpui::px(star_rect.0 - star_w / 2.))
            .top(gpui::px(star_top - star_h / 2.))
            .size(gpui::px(star_w * 2.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, e: &gpui::MouseDownEvent, _, cx| {
                    super::premium_fx::press_star(e.position);
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        // The title moves from under the star to the bar's title place.
        let title = if self.reactions_ui.premium {
            "You are all set!"
        } else {
            "Telegram Premium"
        };
        let title_font = scale::font(TITLE_FONT);
        let title_w = text_width(window, title, TITLE_FONT, FontWeight::SEMIBOLD);
        let back_shown = section || self.layers.can_go_back();
        let bar_x = lg(if back_shown {
            TITLE_BACK_LEFT
        } else {
            TITLE_LEFT
        });
        let bar_y = lg(if section {
            SECTION_TITLE_TOP
        } else {
            LAYER_TITLE_TOP
        });
        let full_title_top = lg(STAR_TOP) + lg(STAR_SIZE.1) + lg(TITLE_PADDING.0);
        let title_x = (width - title_w) / 2. + (bar_x - (width - title_w) / 2.) * title_p;
        let title_y = full_title_top + (bar_y - full_title_top) * title_p;
        let scaled_w = title_w * title_scale;
        let title_el = div()
            .absolute()
            .left(gpui::px(title_x - (scaled_w - title_w) / 2.))
            .top(gpui::px(
                title_y - title_font.height * (title_scale - 1.) / 2.,
            ))
            .whitespace_nowrap()
            .text_size(title_font.size * title_scale)
            .line_height(gpui::px(title_font.height * title_scale))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(p.premium_button_fg))
            .child(title);
        // The text under the title, fading with the star.
        // `titlePathRect`: the letters' height, not the line's.
        let title_glyphs = title_font.height - lg(5.);
        let about_top =
            star_top + star_h + lg(TITLE_PADDING.0) + title_glyphs + lg(TITLE_PADDING.1);
        let mut text = String::new();
        let mut highlights = Vec::new();
        for (part, bold) in ABOUT {
            let start = text.len();
            text.push_str(part);
            if *bold {
                highlights.push((
                    start..text.len(),
                    HighlightStyle {
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                ));
            }
        }
        let about_font = scale::font(ABOUT_FONT);
        let about_el = div()
            .absolute()
            .left(px(ROW_PADDING))
            .top(gpui::px(about_top))
            .w(gpui::px(width - 2. * lg(ROW_PADDING)))
            .opacity(body)
            .text_center()
            .text_size(about_font.size)
            .line_height(px(ABOUT_LINE))
            .text_color(c(p.premium_button_fg))
            .child(StyledText::new(text).with_highlights(highlights));
        // The buttons in `premiumButtonFg`.
        let white_fg = (p.premium_button_fg, p.premium_button_fg);
        let back = back_shown.then(|| {
            let (w, bar) = if section { (60., 54.) } else { (60., 56.) };
            let icon_x = if section { 11. } else { 10. };
            let y = ((bar - crate::icons::style_size(Icon::Back).1) / 2.).floor();
            self.icon_button(
                "premium-back",
                Icon::Back,
                (w, bar),
                Some((icon_x, y)),
                (
                    if section { (6., 6.) } else { (6., 8.) },
                    if section { 42. } else { 40. },
                ),
                white_fg,
                window,
                cx,
                |this, _, _| this.settings_back(),
            )
        });
        let close = (!section).then(|| {
            let y = ((LAYER_BAR - crate::icons::style_size(Icon::InfoClose).1) / 2.).floor();
            self.icon_button(
                "premium-close",
                Icon::InfoClose,
                (48., LAYER_BAR),
                Some((5., y)),
                ((0., 8.), 40.),
                white_fg,
                window,
                cx,
                |this, _, _| this.layers.hide_all(),
            )
        });
        Some(
            div()
                .id("premium-cover")
                .occlude()
                .absolute()
                .top_0()
                .left(gpui::px(left))
                .w(gpui::px(width))
                .h(gpui::px(h))
                .opacity(opacity)
                .overflow_hidden()
                .child(background)
                .child(star_el)
                .child(star_mouse)
                .child(title_el)
                .child(about_el)
                .children(back.map(|b| div().absolute().top_0().left_0().child(b)))
                .children(close.map(|b| div().absolute().top_0().right_0().child(b)))
                .on_scroll_wheel(cx.listener(|this, e: &gpui::ScrollWheelEvent, window, cx| {
                    // The cover scrolls the page under it.
                    let delta = e.delta.pixel_delta(window.line_height());
                    let handle = &this.layers.settings_scroll;
                    let max = f32::from(handle.max_offset().height);
                    let y = (f32::from(handle.offset().y) + f32::from(delta.y)).clamp(-max, 0.);
                    handle.set_offset(gpui::point(handle.offset().x, gpui::px(y)));
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    /// The pinned subscribe button (`SetupPinnedSubscribeButton`), hidden with
    /// Premium.
    pub(super) fn premium_subscribe(
        &self,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.layers.page() != Page::Premium || self.reactions_ui.premium {
            return None;
        }
        let (left, opacity) = self.page_place(Page::Premium, width)?;
        let p = self.palette();
        let [l, t, r, b] = BUTTON_PADDING;
        let button_w = width - lg(l) - lg(r);
        let scale = window.scale_factor();
        let image = crate::icons::gradient_image(
            (button_w * scale).round() as u32,
            (lg(BUTTON_HEIGHT) * scale).round() as u32,
            (0., 0.5),
            (1., 0.5),
            &self.button_stops(),
        );
        let font = scale::font(13.);
        // `lng_premium_subscribe_button`; before the options load the cost is
        // 500 USD cents.
        let cost = match self.premium_ui.chosen() {
            Some(option) => crate::currency::format(option.per_month, &option.currency),
            None => crate::currency::format(500, "USD"),
        };
        let text = format!("Subscribe for {cost} per month");
        let over = self
            .button_hovered
            .as_ref()
            .is_some_and(|h| h.as_ref() == "premium-subscribe");
        let button = div()
            .id("premium-subscribe")
            .relative()
            .w(gpui::px(button_w))
            .h(px(BUTTON_HEIGHT))
            .cursor_pointer()
            .child(
                img(image)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Fill)
                    .rounded(px(BUTTON_RADIUS)),
            )
            .when(over, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded(px(BUTTON_RADIUS))
                        .bg(gpui::Rgba {
                            r: 1.,
                            g: 1.,
                            b: 1.,
                            a: 0.08,
                        }),
                )
            })
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(BUTTON_TEXT_TOP))
                    .flex()
                    .justify_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.premium_button_fg))
                    .child(text),
            )
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if *hovered {
                    this.button_hovered = Some("premium-subscribe".into());
                } else if this
                    .button_hovered
                    .as_ref()
                    .is_some_and(|h| h.as_ref() == "premium-subscribe")
                {
                    this.button_hovered = None;
                }
                cx.notify();
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                let url = this.premium_ui.chosen().map(|o| o.bot_url.clone());
                let _ = this
                    .commands
                    .send(Command::OpenPremiumBot(url.unwrap_or_default()));
                cx.notify();
            }));
        Some(
            div()
                .flex_none()
                .relative()
                .left(gpui::px(left))
                .opacity(opacity)
                .bg(c(p.box_bg))
                .pl(px(l))
                .pt(px(t))
                .pb(px(b))
                .child(button)
                .into_any_element(),
        )
    }
}
