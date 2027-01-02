//! Settings (`Settings::Main` in an `Info::LayerWidget`): the account's cover, the
//! sections, the interface scale, Premium and help. The sections and buttons come
//! later (listed in ARCHITECTURE); the "⋮" menu's "Add Account" and "Log out" work.

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use super::layers::{BOX_RADIUS, Page, TITLE_FONT, box_shadow};
use super::{MainView, TITLE_HEIGHT, c, text_width};
use crate::bridge::Command;
use crate::icons::{self, Icon, icon, icon_width};
use crate::one_line::one_line;
use crate::scale::{self, lg, px};

/// `infoLayerTopBarHeight`, the title at `titlePosition`.
const TOP_BAR: f32 = 56.;
const TOP_TITLE: (f32, f32) = (24., 17.);
/// `infoLayerTopBarMenuPosition`: the "⋮" menu's top right, from the button.
const MENU_POSITION: (f32, f32) = (48., 37.);
/// `settingsPhotoLeft/Top/Bottom`, `infoProfilePhotoInnerSize`, `settingsNameLeft`
/// and the tops of the name, phone and username.
const PHOTO_LEFT: f32 = 22.;
const PHOTO_TOP: f32 = 8.;
const PHOTO_SIZE: f32 = 72.;
const PHOTO_BOTTOM: f32 = 16.;
const NAME_LEFT: f32 = 112.;
const NAME_TOP: f32 = 12.;
const PHONE_TOP: f32 = 37.;
const USERNAME_TOP: f32 = 58.;
/// `infoProfileCover.rightSkip`, `infoProfileLabeledButtonQr` (34 px) and its inset.
const RIGHT_SKIP: f32 = 20.;
const QR_SIZE: f32 = 34.;
const QR_INSET: f32 = 5.;
/// `settingsButton`: padding (60, 10, 22, 10) around a 20 px line, the icon at 20,
/// Our section's icon: the apple red, calmer.
const NAOMI_ICON_COLOR: tdr_theme::Color = tdr_theme::Color(0xd4645cff);

/// `toggleSkip`.
const ROW_LINE: f32 = 20.;
const ROW_TEXT_LEFT: f32 = 60.;
const ROW_TEXT_TOP: f32 = 10.;
const ROW_RIGHT: f32 = 22.;
const ROW_ICON_LEFT: f32 = 20.;
const TOGGLE_SKIP: f32 = 20.;
const ROW_FONT: f32 = 14.;
/// `boxDividerHeight`, `defaultVerticalListSkip`.
const DIVIDER: f32 = 8.;
pub(super) const SKIP: f32 = 6.;
/// The premium star: the 14 px font's ascent.
const STAR_SIZE: f32 = 15.;

/// What a row shows on its left.
#[derive(Clone, Copy)]
pub(super) enum Lead {
    /// `settingsButtonNoIcon`: the text at 22, padding (22, 10, 22, 8).
    None,
    Icon(Icon),
    /// `settingsCreditsButton`: a little lower than the other rows.
    Credits(Icon),
    /// The gradient star: Premium or Stars.
    Star {
        credits: bool,
    },
    /// The app's logo (our own section).
    App,
}

impl MainView {
    /// The top bar's button (`infoLayerTopBar*`): `w` wide, the icon at `x`, a 40 px
    /// round ripple at (0, 8).
    #[allow(clippy::too_many_arguments)]
    fn top_bar_button(
        &self,
        id: &'static str,
        glyph: Icon,
        w: f32,
        x: f32,
        window: &Window,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        // `iconPosition` with y < 0: centered vertically.
        let y = ((TOP_BAR - icons::style_size(glyph).1) / 2.).floor();
        self.icon_button(
            id,
            glyph,
            (w, TOP_BAR),
            Some((x, y)),
            ((0., 8.), 40.),
            (p.box_title_close_fg, p.box_title_close_fg_over),
            window,
            cx,
            on_click,
        )
    }

    /// `Ui::BoxContentDivider`: `boxDividerBg` with the `box_divider_top` and
    /// `box_divider_bottom` shades (5 px strips; their coverage is drawn as rows).
    pub(super) fn settings_divider(&self) -> gpui::Div {
        const TOP: [u8; 5] = [15, 8, 3, 0, 0];
        const BOTTOM: [u8; 5] = [0, 0, 0, 0, 3];
        let p = self.palette();
        let shade = |coverage: u8| {
            let mut color = c(p.box_divider_fg);
            color.a *= f32::from(coverage) / 255.;
            div().flex_none().h(px(1.)).bg(color)
        };
        let mut d = div()
            .flex_none()
            .relative()
            .h(px(DIVIDER))
            .bg(c(p.box_divider_bg));
        let mut top = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .flex()
            .flex_col();
        for k in TOP {
            top = top.child(shade(k));
        }
        let mut bottom = div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .flex()
            .flex_col();
        for k in BOTTOM {
            bottom = bottom.child(shade(k));
        }
        d = d.child(top).child(bottom);
        d
    }

    /// A `SettingsButton` (`settingsButton`): the icon, the text, a label or a toggle
    /// on the right. The sections come later: a click only ripples.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn settings_row(
        &self,
        id: &'static str,
        lead: Lead,
        text: &'static str,
        label: Option<String>,
        toggle: Option<bool>,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let over = self
            .button_hovered
            .as_ref()
            .is_some_and(|h| h.as_ref() == id);
        let font = scale::font(ROW_FONT);
        // The paddings and the line are rounded each on its own.
        let text_top = match lead {
            Lead::Credits(_) => 8.,
            _ => ROW_TEXT_TOP,
        };
        let padded = lg(text_top) + lg(ROW_LINE);
        let (text_left, row_height) = match lead {
            Lead::None => (ROW_NO_ICON_LEFT, padded + lg(ROW_NO_ICON_BOTTOM)),
            _ => (ROW_TEXT_LEFT, padded + lg(text_top)),
        };
        let lead_el = match lead {
            Lead::None => div(),
            // The tray's plane, a softer red than the tray's.
            Lead::App => div()
                .absolute()
                .left(px(ROW_ICON_LEFT + 2.))
                .top_0()
                .h_full()
                .flex()
                .items_center()
                .child(icon(Icon::TrayPlane, NAOMI_ICON_COLOR, window)),
            Lead::Icon(glyph) | Lead::Credits(glyph) => div()
                .absolute()
                .left(px(ROW_ICON_LEFT))
                .top_0()
                .h_full()
                .flex()
                .items_center()
                .child(icon(glyph, p.window_bold_fg, window)),
            Lead::Star { credits } => {
                // `AddPremiumStar`: centered where a menu icon would be.
                let left = lg(ROW_ICON_LEFT)
                    + ((icon_width(Icon::MenuShop, window) - lg(STAR_SIZE)) / 2.).floor();
                let stops: Vec<(f32, tdr_theme::Color)> = if credits {
                    vec![(0., p.credits_bg1), (1., p.credits_bg2)]
                } else {
                    vec![
                        (0., p.premium_button_bg1),
                        (0.6, p.premium_button_bg2),
                        (1., p.premium_button_bg3),
                    ]
                };
                let colors = (c(stops[0].1), c(stops[stops.len() - 1].1));
                let key = if credits { "stars-row" } else { "premium-row" };
                let star = div()
                    .absolute()
                    .left(gpui::px(left))
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(icons::premium_star(&stops, STAR_SIZE, window));
                let around = lg(ROW_ICON_LEFT)
                    + ((icon_width(Icon::MenuShop, window) - row_height) / 2.).floor();
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .child(
                        super::premium_fx::row_stars(key, colors, credits)
                            .absolute()
                            .left(gpui::px(around))
                            .top_0()
                            .size(gpui::px(row_height)),
                    )
                    .child(star)
            }
        };
        let right = toggle.map(|on| {
            div()
                .absolute()
                .right(px(TOGGLE_SKIP))
                .top_0()
                .h_full()
                .flex()
                .items_center()
                .child(Self::toggle_view(p, on, over))
        });
        // `CreateRightLabel`: cut to the room after the text and a space.
        let label_el = label.map(|l| {
            let space = text_width(window, "a a", ROW_FONT, FontWeight::NORMAL)
                - text_width(window, "aa", ROW_FONT, FontWeight::NORMAL);
            let room = width
                - lg(text_left)
                - lg(ROW_RIGHT)
                - text_width(window, text, ROW_FONT, FontWeight::NORMAL)
                - space;
            // A pixel over: `one_line` cuts what doesn't fit exactly.
            let label_w = (text_width(window, &l, ROW_FONT, FontWeight::NORMAL).ceil() + 1.)
                .min(room.max(0.));
            div()
                .absolute()
                .right(px(ROW_RIGHT))
                .top(px(text_top))
                .h(px(20.))
                .w(gpui::px(label_w))
                .flex()
                .items_center()
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(p.window_active_text_fg))
                .child(one_line(l))
        });
        let w = width;
        div()
            .id(id)
            .relative()
            .flex_none()
            .h(gpui::px(row_height))
            .overflow_hidden()
            .bg(c(if over { p.window_bg_over } else { p.window_bg }))
            .cursor_pointer()
            .children(self.ripple_layer(id, w, row_height, p.window_bg_ripple, false))
            .child(lead_el)
            .child(
                div()
                    .absolute()
                    .left(px(text_left))
                    .right(px(ROW_RIGHT + 60.))
                    .top(px(text_top))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(if over {
                        p.window_bold_fg_over
                    } else {
                        p.window_bold_fg
                    }))
                    .child(one_line(text)),
            )
            .children(label_el)
            .children(right)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.button_hovered = Some(id.into());
                } else if this
                    .button_hovered
                    .as_ref()
                    .is_some_and(|h| h.as_ref() == id)
                {
                    this.button_hovered = None;
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                    let left = this.layers.settings_left.get();
                    this.press_button(id.into(), (f32::from(e.position.x) - left, row_height / 2.));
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
                this.settings_row_clicked(id, window, cx);
                cx.notify();
            }))
    }

    /// What a row opens or switches (most sections come later).
    fn settings_row_clicked(&mut self, id: &'static str, window: &Window, cx: &mut Context<Self>) {
        match id {
            "settings-scale" | "intro-scale" => self.toggle_default_scale(window, cx),
            "settings-account" => self.show_my_profile(cx),
            "settings-naomi" => self.open_settings_page(Page::Naomi),
            "settings-devices" => self.open_settings_page(Page::Calls),
            "settings-premium" => self.open_settings_page(Page::Premium),
            "settings-stars" => self.open_settings_page(Page::Stars),
            "stars-stats" => self.open_settings_page(Page::StarsStats),
            "stars-gift" => self.open_star_friends(cx),
            "stars-earn" => self.open_settings_page(Page::Affiliate),
            "calls-transcription" => self.open_transcription_box(),
            "calls-output" => self.open_device_box(tdr_devices::Kind::Playback),
            "calls-input" => self.open_device_box(tdr_devices::Kind::Capture),
            "calls-camera" => self.open_device_box(tdr_devices::Kind::Camera),
            // `OpenSystemSettings(SystemSettingsType::Audio)`: the Sound
            // control panel (`control.exe mmsys.cpl`).
            "calls-system-prefs" => {
                #[cfg(windows)]
                if let Err(e) = std::process::Command::new("control.exe")
                    .arg("mmsys.cpl")
                    .spawn()
                {
                    tracing::error!("sound preferences: {e}");
                }
            }
            "speech-live-text" => {
                crate::speech::set_live_text(!crate::speech::box_state().live_text);
            }
            "naomi-highlight-mono" => {
                crate::app_settings::set_highlight_mono(!crate::app_settings::highlight_mono());
            }
            "naomi-keep-drafts" => {
                crate::app_settings::set_keep_local_drafts(
                    !crate::app_settings::keep_local_drafts(),
                );
            }
            "naomi-all-media" => {
                crate::app_settings::set_all_media_in_downloads(
                    !crate::app_settings::all_media_in_downloads(),
                );
            }
            "naomi-hide-third-party" => {
                crate::app_settings::set_hide_third_party_verification(
                    !crate::app_settings::hide_third_party_verification(),
                );
            }
            "naomi-hide-news" => {
                crate::app_settings::set_hide_news(!crate::app_settings::hide_news());
            }
            "naomi-separate-players" => {
                self.separate_players(!crate::app_settings::separate_players());
            }
            "naomi-hide-affiliate" => {
                crate::app_settings::set_hide_affiliate(!crate::app_settings::hide_affiliate());
            }
            "naomi-menu-muted" => {
                crate::app_settings::set_menu_skips_muted(!crate::app_settings::menu_skips_muted());
            }
            "naomi-open-links" => {
                crate::app_settings::set_open_links_silently(
                    !crate::app_settings::open_links_silently(),
                );
            }
            "naomi-download-sizes" => {
                crate::app_settings::set_show_download_sizes(
                    !crate::app_settings::show_download_sizes(),
                );
            }
            "naomi-share-files" => {
                crate::app_settings::set_share_files(!crate::app_settings::share_files());
            }
            "naomi-card-stickers" => {
                crate::app_settings::set_animated_card_stickers(
                    !crate::app_settings::animated_card_stickers(),
                );
            }
            "naomi-transcript-glow" => {
                crate::app_settings::set_transcript_glow(!crate::app_settings::transcript_glow());
            }
            _ => {}
        }
    }

    /// Our own section: NaomiRust's settings (`app_settings`).
    fn naomi_content(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let rows = [
            (
                "naomi-highlight-mono",
                "Highlight monospaced text",
                crate::app_settings::highlight_mono(),
                "When the mouse is over a one-line piece of code (monospaced text) in a \
                 message, a soft band shows under it with a \"Click to copy\" hint beside \
                 the message. A click copies the code either way.",
            ),
            (
                "naomi-keep-drafts",
                "Ignore empty drafts from server",
                crate::app_settings::keep_local_drafts(),
                "Telegram on another device can send an empty draft for a chat you are \
                 typing in here (it just opened the chat), and the original app then \
                 erases your unsent text. With this on, an empty draft from the server \
                 never erases it; it is cleared when the message is sent from anywhere.",
            ),
            (
                "naomi-transcript-glow",
                "Glow while transcribing",
                crate::app_settings::transcript_glow(),
                "While a voice message or a round video is being turned into text on this \
                 computer, a soft moving light shows around it. Without it only the outline \
                 of the transcription button runs.",
            ),
            (
                "naomi-all-media",
                "Show all media in Downloads folder",
                crate::app_settings::all_media_in_downloads(),
                "Photos, videos and music you see in chats are saved to the Downloads \
                 folder. With this off, only what the original app puts there appears in \
                 it: files up to 8 MB from private chats and groups, and what you \
                 download yourself.",
            ),
            (
                "naomi-hide-third-party",
                "Hide Third-Party Verification",
                crate::app_settings::hide_third_party_verification(),
                "Some bots, channels and people have an icon before their name: a mark \
                 of an organization that verified them, not of Telegram. With this on, \
                 these icons are not shown.",
            ),
            (
                "naomi-hide-news",
                "Hide News in main menu",
                crate::app_settings::hide_news(),
                "Accounts with Telegram Premium have \"News\" in the main menu. With \
                 this on, the menu doesn't show it.",
            ),
            (
                "naomi-separate-players",
                "Separate bars for music and voice messages",
                crate::app_settings::separate_players(),
                "Music and voice messages share one bar over the chat. With this on, \
                 each has its own: a voice message pauses the music, and you can go \
                 back to either of them at any time.",
            ),
            (
                "naomi-hide-affiliate",
                "Hide affiliate programs",
                crate::app_settings::hide_affiliate(),
                "Mini apps pay Stars for users who come by your link. With this on, \
                 \"Affiliate Program\" in a bot's profile and \"Earn Stars from Mini \
                 Apps\" in My Stars are not shown.",
            ),
            (
                "naomi-menu-muted",
                "Skip muted chats in menu counters",
                crate::app_settings::menu_skips_muted(),
                "The unread counters beside your accounts in the main menu count every \
                 chat, the archive too. With this on, chats with notifications turned \
                 off are not counted.",
            ),
            (
                "naomi-open-links",
                "Open links without warning",
                crate::app_settings::open_links_silently(),
                "The original app asks \"Open this link?\" when a link's text hides its \
                 address or a bot's button opens a site. With this on, such links open in \
                 the browser at once.",
            ),
            (
                "naomi-download-sizes",
                "Show file size and download progress",
                crate::app_settings::show_download_sizes(),
                "Photos, videos and GIFs show how much of them is downloaded and their \
                 full size, also where the original app shows only the spinning ring.",
            ),
            (
                "naomi-share-files",
                "Share files between accounts",
                crate::app_settings::share_files(),
                "What one account downloaded is used by the others and isn't downloaded \
                 again. A file you delete from the disk is gone for all of them.",
            ),
            (
                "naomi-card-stickers",
                "Animated stickers on GRAM card",
                crate::app_settings::animated_card_stickers(),
                "The gifts stuck to the wallet's card, which opens from the balance in a \
                 profile, move. The original app shows them still.",
            ),
        ];
        let mut content = div().flex().flex_col().child(div().flex_none().h(px(SKIP)));
        for (id, text, on, tip) in rows {
            content = content.child(
                self.settings_row(id, Lead::None, text, None, Some(on), width, window, cx)
                    .tooltip(move |_, cx| gpui::AppContext::new(cx, |_| SettingTip(tip)).into()),
            );
        }
        content.child(div().flex_none().h(px(SKIP)))
    }

    /// A page's content, `width` wide.
    fn page_content(
        &self,
        page: Page,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        match page {
            Page::Main => self.settings_content(width, window, cx),
            Page::Naomi => self.naomi_content(width, window, cx),
            Page::Calls => self.calls_content(width, window, cx),
            Page::Premium => self.premium_content(width, window, cx),
            Page::Stars => self.stars_content(width, window, cx),
            Page::StarsStats => self.stats_content(width, window, cx),
            Page::Affiliate => self.affiliate_content(width, window, cx),
        }
    }

    /// A page's title in the top bar.
    fn page_title(page: Page) -> &'static str {
        match page {
            Page::Main => "Settings",
            Page::Naomi => "NaomiRust Settings",
            Page::Calls => "Speakers and Camera",
            Page::Premium => "Telegram Premium",
            Page::Stars => "Telegram Stars",
            Page::StarsStats => "Stars Balance",
            Page::Affiliate => "Affiliate Programs",
        }
    }

    /// The slide between two pages going on: the page left, forward, and the
    /// eased progress.
    pub(super) fn page_slide_state(&self) -> Option<(Page, bool, f32)> {
        let (start, from, forward) = self
            .layers
            .page_slide
            .get()
            .filter(|(start, ..)| start.elapsed() < PAGE_SLIDE)?;
        let t = start.elapsed().as_secs_f32() / PAGE_SLIDE.as_secs_f32();
        Some((from, forward, crate::anim::ease_out_circ(t.clamp(0., 1.))))
    }

    /// Where a page is during the slide: its left and its opacity (`None`:
    /// not shown).
    pub(super) fn page_place(&self, page: Page, width: f32) -> Option<(f32, f32)> {
        let current = self.layers.page();
        match self.page_slide_state() {
            None => (page == current).then_some((0., 1.)),
            Some((from, forward, p)) => {
                let dir = if forward { 1. } else { -1. };
                if page == current {
                    Some((dir * width * (1. - p), 1.))
                } else if page == from {
                    Some((-dir * width * PAGE_SLIDE_SHIFT * p, 1. - p))
                } else {
                    None
                }
            }
        }
    }

    /// The page shown, the page switch sliding (the new page from the right,
    /// the old one leaving to the left and fading, the height following:
    /// `Info::WrapWidget::showAnimated`).
    fn settings_pages(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let current = self.layers.page();
        let heights = self.layers.page_heights.clone();
        let measured = |content: gpui::Div, page: Page| {
            let heights = heights.clone();
            content.relative().child(
                gpui::canvas(
                    move |bounds, _, _| {
                        let h = f32::from(bounds.size.height);
                        heights.borrow_mut().insert(page, h);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .left_0()
                .top_0()
                .size_full(),
            )
        };
        let page = |this: &Self, page: Page, cx: &mut Context<Self>| {
            measured(this.page_content(page, width, window, cx), page)
        };
        let Some((from, _, p)) = self.page_slide_state() else {
            self.layers.page_slide.set(None);
            return page(self, current, cx);
        };
        window.request_animation_frame();
        let (from_h, to_h) = {
            let heights = self.layers.page_heights.borrow();
            (
                heights.get(&from).copied().unwrap_or(0.),
                heights.get(&current).copied().unwrap_or(0.),
            )
        };
        let h = if from_h > 0. && to_h > 0. {
            from_h + (to_h - from_h) * p
        } else {
            to_h.max(from_h)
        };
        let mut d = div()
            .relative()
            .overflow_hidden()
            .w(gpui::px(width))
            .h(gpui::px(h));
        for shown in [from, current] {
            if let Some((left, opacity)) = self.page_place(shown, width) {
                d = d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(gpui::px(left))
                        .w(gpui::px(width))
                        .opacity(opacity)
                        .child(page(self, shown, cx)),
                );
            }
        }
        d
    }

    fn start_page_slide(&mut self, from: Page, forward: bool) {
        self.layers
            .page_slide
            .set(Some((std::time::Instant::now(), from, forward)));
        self.layers
            .settings_scroll
            .set_offset(gpui::point(px(0.), px(0.)));
    }

    /// Opens a page of Settings over the one shown, sliding.
    pub(super) fn open_settings_page(&mut self, page: Page) {
        let from = self.layers.page();
        if from == page {
            return;
        }
        match page {
            Page::Premium => self.premium_opened(),
            Page::Stars => self.stars_opened(),
            Page::StarsStats => self.stats_opened(),
            Page::Affiliate => self.programs_opened(),
            _ => {}
        }
        self.layers.pages.borrow_mut().push(page);
        self.start_page_slide(from, true);
    }

    /// Back to the page before, or Settings closes (`showBackFromStack`).
    pub(super) fn settings_back(&mut self) {
        if !self.layers.can_go_back() {
            self.layers.hide_all();
            return;
        }
        let from = self.layers.pages.borrow_mut().pop().unwrap_or(Page::Main);
        self.start_page_slide(from, false);
    }

    /// `Settings::ShowPremium`: the Telegram Premium section, over Settings
    /// when they are open, else Settings opened at it (never the preview box).
    pub(super) fn show_premium(&mut self) {
        self.layers.close_box();
        if self.layers.settings_shown() {
            self.open_settings_page(Page::Premium);
        } else {
            self.layers.show_special(super::layers::Special::Settings);
            self.premium_opened();
            *self.layers.pages.borrow_mut() = vec![Page::Premium];
        }
    }

    /// The cover (`Settings::Cover`): userpic, name, phone, username, QR button.
    fn settings_cover(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.palette();
        let me = self.accounts.read(cx).active().and_then(|s| s.me.clone());
        let name = me.as_ref().map(|m| m.name.clone()).unwrap_or_default();
        let phone = me
            .as_ref()
            .and_then(|m| m.phone.clone())
            .unwrap_or_default();
        let username = me.as_ref().and_then(|m| m.username.clone());
        let own = me.as_ref().map(|m| m.peer);
        let qr = div()
            .absolute()
            .right(px(RIGHT_SKIP - QR_INSET))
            .top(px(
                ((PHOTO_TOP + PHOTO_SIZE + PHOTO_BOTTOM - QR_SIZE) / 2.).floor()
            ))
            .child(self.icon_button(
                "settings-qr",
                Icon::MenuQrCode,
                (QR_SIZE, QR_SIZE),
                None,
                ((0., 0.), QR_SIZE),
                (p.window_active_text_fg, p.window_active_text_fg),
                window,
                cx,
                |this, _, _| this.open_my_qr(),
            ));
        // `Cover`: the name and the phone are selectable labels with "Copy Name" /
        // "Copy Phone Number" in their menus; the username is a link copying the
        // profile's link ("Add username" without one).
        let width = (self.layers.settings_width.get()
            - lg(NAME_LEFT)
            - lg(RIGHT_SKIP + QR_SIZE + RIGHT_SKIP))
        .max(lg(40.));
        let place =
            |top: f32, el: AnyElement| div().absolute().left(px(NAME_LEFT)).top(px(top)).child(el);
        let phone_hidden = me.as_ref().is_some_and(|m| m.phone_hidden);
        let name_el = own.map(|peer| {
            self.selectable_label(
                (peer, LABEL_NAME),
                &name,
                (TITLE_FONT, true, p.window_bold_fg),
                width,
                CoverLabel::Name,
                window,
                cx,
            )
        });
        let badge = me.as_ref().map(|m| m.badge).unwrap_or_default();
        let status_at = self.status_after(&name, TITLE_FONT, width, badge, window);
        let name_line = f32::from(scale::font(TITLE_FONT).line_height());
        let status_el = status_at.map(|(left, w)| {
            let left = lg(NAME_LEFT) + left;
            div()
                .absolute()
                .top(px(NAME_TOP))
                .left_0()
                .child(
                    div()
                        .absolute()
                        .left(gpui::px(left))
                        .top_0()
                        .child(self.badge_alone(badge, TITLE_FONT, window)),
                )
                .child(self.status_spot(
                    super::status_panel::StatusSpot::Settings,
                    (left, 0., w, name_line),
                    cx,
                ))
        });
        let phone_el = own.map(|peer| {
            self.selectable_label(
                (peer, LABEL_PHONE),
                &phone,
                (13., false, p.window_fg),
                width,
                CoverLabel::Phone {
                    hidden: phone_hidden,
                },
                window,
                cx,
            )
        });
        use super::layers::{LinkTarget, Part};
        let username_el = self.linked_label(
            "settings-username",
            vec![match &username {
                Some(u) => Part::Link(
                    format!("@{u}"),
                    LinkTarget::CopyLink(format!("https://t.me/{u}")),
                ),
                None => Part::Link("Add username".into(), LinkTarget::None),
            }],
            None,
            13.,
            None,
            FontWeight::NORMAL,
            (p.window_sub_text_fg, p.window_sub_text_fg),
            cx,
        );
        div()
            .flex_none()
            .relative()
            .h(px(PHOTO_TOP + PHOTO_SIZE + PHOTO_BOTTOM))
            .child(
                div()
                    .absolute()
                    .left(px(PHOTO_LEFT))
                    .top(px(PHOTO_TOP))
                    .child(self.active_userpic(PHOTO_SIZE, cx))
                    // `UserpicButton` plays the photo's video over it.
                    .children(
                        self.video_userpic_frame(lg(PHOTO_SIZE))
                            .map(|(image, size)| {
                                let side = lg(PHOTO_SIZE);
                                gpui::canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        super::media::paint_frame_cover(
                                            window,
                                            bounds,
                                            gpui::Corners::all(gpui::px(side / 2.)),
                                            image.clone(),
                                            size,
                                        );
                                    },
                                )
                                .absolute()
                                .left_0()
                                .top_0()
                                .size(gpui::px(side))
                            }),
                    ),
            )
            .children(name_el.map(|el| place(NAME_TOP, el)))
            .children(status_el)
            .children(phone_el.map(|el| place(PHONE_TOP, el)))
            .child(place(USERNAME_TOP, username_el))
            .child(qr)
    }

    /// A selectable one-line `FlatLabel` (`setSelectable`): drag, double and triple
    /// clicks select, Ctrl+C copies, its menu copies the selection or `copy` the
    /// whole text.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn selectable_label(
        &self,
        key: super::message_text::TextKey,
        text: &str,
        (size, semibold, fg): (f32, bool, tdr_theme::Color),
        width: f32,
        label: CoverLabel,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::rich_text::{Kind, TextEntity};
        let mut entities = Vec::new();
        if semibold && !text.is_empty() {
            entities.push(TextEntity {
                range: 0..text.len(),
                kind: Kind::Bold,
            });
        }
        // `updatePhoneText`: the hidden number is one spoiler (a click shows it).
        if label == (CoverLabel::Phone { hidden: true }) && !text.is_empty() {
            entities.push(TextEntity {
                range: 0..text.len(),
                kind: Kind::Spoiler,
            });
        }
        self.selectable_rich(
            key,
            text,
            &entities,
            (size, fg, fg),
            width,
            label,
            window,
            cx,
        )
    }

    /// The address in "Open this link?", its domain bold; suspicious letters in
    /// `attentionButtonFg`.
    pub(super) fn link_label(
        &self,
        peer: tdr_data::tdr_storage::PeerKey,
        shown: &crate::links::Shown,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::rich_text::{Kind, TextEntity};
        let p = self.palette();
        let mut entities = Vec::new();
        for range in &shown.bold {
            entities.push(TextEntity {
                range: range.clone(),
                kind: Kind::Bold,
            });
            if shown.suspicious {
                // A link's color; a click on it does nothing.
                entities.push(TextEntity {
                    range: range.clone(),
                    kind: Kind::Hashtag,
                });
            }
        }
        self.selectable_rich(
            (peer, LABEL_LINK),
            &shown.text,
            &entities,
            (14., p.box_text_fg, p.attention_button_fg),
            width,
            CoverLabel::Link,
            window,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn selectable_rich(
        &self,
        key: super::message_text::TextKey,
        text: &str,
        entities: &[crate::rich_text::TextEntity],
        (size, fg, link): (f32, tdr_theme::Color, tdr_theme::Color),
        width: f32,
        label: CoverLabel,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::rich_text::TextColors;
        let p = self.palette();
        let measured = self.rich_measured_sized(key, text, entities, size, window);
        let layout = self.rich_layout(key, &measured, width, (0., 0.));
        let (state, dragging) = self.text_state(key);
        // `defaultTextPalette`: the selection over the text in its own color.
        let colors = TextColors {
            fg,
            link,
            mono: fg,
            select_bg: p.msg_in_bg_selected,
            select_fg: fg,
            select_link: fg,
            select_mono: fg,
            // `defaultTextPalette.spoilerFg`.
            spoiler: p.msg_in_date_fg,
            select_spoiler: p.msg_in_date_fg_selected,
            quote: fg,
            dark: self.dark,
            syntax: [fg; 8],
            copy_hint: false,
            article: Default::default(),
            full_width_selection: false,
        };
        let view = cx.entity().downgrade();
        let handler_layout = layout.clone();
        let full = text.to_string();
        crate::rich_text::view(
            gpui::SharedString::from(format!("label-{}-{}", key.0.id, key.1)),
            layout,
            colors,
            state,
            dragging,
            move |event, window, cx| {
                let full = full.clone();
                let _ = view.update(cx, |this, cx| match event {
                    crate::rich_text::TextEvent::Context { position, .. } => {
                        let selected = this.text_ui_selection_key().is_some_and(|k| k == key);
                        this.open_label_menu(position, selected, label, full);
                        cx.notify();
                    }
                    event => this.on_text_event(key, &handler_layout, event, window, cx),
                });
            },
        )
        .into_any_element()
    }

    /// The Settings layer, `width` wide and at most `max_h` tall.
    /// `Settings::Main`'s content, `width` wide.
    fn settings_content(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let skip = || div().flex_none().h(px(SKIP));
        let row = |this: &Self, id, lead, text, label: Option<String>, cx: &mut Context<Self>| {
            this.settings_row(id, lead, text, label, None, width, window, cx)
        };
        let mut content = div()
            .flex()
            .flex_col()
            .child(self.settings_cover(window, cx))
            .child(self.settings_divider())
            .child(skip());
        let sections = [
            ("settings-account", Icon::MenuProfile, "My Account"),
            (
                "settings-notify",
                Icon::MenuNotifications,
                "Notifications and Sounds",
            ),
            ("settings-privacy", Icon::MenuLock, "Privacy and Security"),
            ("settings-chat", Icon::MenuChatBubble, "Chat Settings"),
            ("settings-folders", Icon::MenuShowInFolder, "Chat Folders"),
            ("settings-advanced", Icon::MenuManage, "Advanced"),
            ("settings-naomi", Icon::MenuManage, "NaomiRust Settings"),
            ("settings-devices", Icon::MenuUnmute, "Speakers and Camera"),
            (
                "settings-power",
                Icon::MenuPowerUsage,
                "Battery and Animations",
            ),
        ];
        for (id, glyph, text) in sections {
            // Our own section after "Advanced", with the app's logo.
            let lead = if id == "settings-naomi" {
                Lead::App
            } else {
                Lead::Icon(glyph)
            };
            content = content.child(row(self, id, lead, text, None, cx));
        }
        content = content
            .child(row(
                self,
                "settings-language",
                Lead::Icon(Icon::MenuTranslate),
                "Language",
                Some("English".into()),
                cx,
            ))
            .child(skip())
            // `BuildInterfaceScale`.
            .child(self.settings_divider())
            .child(skip())
            .child(self.settings_row(
                "settings-scale",
                Lead::Icon(Icon::MenuShowInChat),
                "Default interface scale",
                None,
                Some(crate::app_settings::interface_scale() == 0),
                width,
                window,
                cx,
            ))
            .child(self.scale_slider(width, false, window, cx))
            .child(skip())
            // `BuildPremiumSection`.
            .child(self.settings_divider())
            .child(skip())
            .child(row(
                self,
                "settings-premium",
                Lead::Star { credits: false },
                "Telegram Premium",
                None,
                cx,
            ))
            .child(row(
                self,
                "settings-stars",
                Lead::Star { credits: true },
                "My Stars",
                self.stars_label(),
                cx,
            ))
            .child(row(
                self,
                "settings-business",
                Lead::Icon(Icon::MenuShop),
                "Telegram Business",
                None,
                cx,
            ))
            .child(row(
                self,
                "settings-gift",
                Lead::Icon(Icon::MenuGiftPremium),
                "Send a Gift",
                None,
                cx,
            ))
            .child(skip())
            // `BuildHelpSection`.
            .child(self.settings_divider())
            .child(skip())
            .child(row(
                self,
                "settings-faq",
                Lead::Icon(Icon::MenuFaq),
                "Telegram FAQ",
                None,
                cx,
            ))
            .child(row(
                self,
                "settings-features",
                Lead::Icon(Icon::MenuEmojiObjects),
                "Telegram Features",
                None,
                cx,
            ))
            .child(row(
                self,
                "settings-ask",
                Lead::Icon(Icon::MenuDiscussion),
                "Ask a Question",
                None,
                cx,
            ))
            .child(skip());
        content
    }

    pub(super) fn render_settings(
        &self,
        width: f32,
        max_h: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        self.layers.settings_width.set(width);
        let page = self.layers.page();
        let main = page == Page::Main;
        let content = self.settings_pages(width, window, cx);
        let (box_left, box_top, ..) = {
            let size = window.viewport_size();
            Self::settings_geometry(
                f32::from(size.width),
                f32::from(size.height) - lg(TITLE_HEIGHT),
            )
        };
        let buttons = div()
            .flex()
            .when(main, |d| {
                d.child(self.top_bar_button(
                    "settings-search",
                    Icon::TopBarSearch,
                    48.,
                    7.,
                    window,
                    cx,
                    |_, _, _| {},
                ))
            })
            .when(main, |d| {
                d.child(self.top_bar_button(
                    "settings-menu",
                    Icon::MenuDots,
                    40.,
                    16.,
                    window,
                    cx,
                    move |this, _, cx| {
                        // The menu's top right at `infoLayerTopBarMenuPosition` from
                        // the button.
                        let toggle_left = box_left + width - lg(48.) - lg(40.);
                        let at = gpui::point(
                            gpui::px(toggle_left + lg(MENU_POSITION.0)),
                            gpui::px(lg(TITLE_HEIGHT) + box_top + lg(MENU_POSITION.1)),
                        );
                        this.open_settings_menu(at, cx);
                    },
                ))
            })
            .child(self.top_bar_button(
                "settings-close",
                Icon::InfoClose,
                48.,
                4.,
                window,
                cx,
                |this, _, _| this.layers.hide_all(),
            ));
        let _ = p;
        self.layers.settings_left.set(box_left);
        let back = self.layers.can_go_back().then(|| {
            self.top_bar_button(
                "settings-page-back",
                Icon::Back,
                56.,
                16.,
                window,
                cx,
                |this, _, _| this.settings_back(),
            )
        });
        // Under the Premium cover the top bar keeps the page it came from.
        let bar_page = match (page, self.page_slide_state()) {
            (page, Some((from, ..))) if page.covered() => from,
            _ => page,
        };
        let extra = FrameExtra {
            overlay: self.page_covers(width, false, window, cx),
            bottom: self.premium_subscribe(width, window, cx),
        };
        self.info_layer_frame(
            width,
            max_h,
            (Self::page_title(bar_page), back),
            buttons,
            content,
            extra,
            cx,
        )
    }

    /// The scrolled content of Settings with its `ScrollArea` bar: shown when the
    /// mouse comes in or the content scrolls, gone a second later, wider and
    /// darker under the mouse; the thumb can be dragged (as in the chat list).
    /// `fill`: the section fills its height; the layer takes the content's.
    fn settings_scroll_area(
        &self,
        content: gpui::Div,
        fill: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        use super::Area;
        let scroll = div()
            .id("settings-scroll")
            .flex_shrink()
            .min_h(gpui::px(0.))
            .when(fill, |d| d.flex_1())
            .overflow_y_scroll()
            .track_scroll(&self.layers.settings_scroll)
            .child(content);
        div()
            .id("settings-scroll-area")
            .relative()
            .flex_shrink()
            .min_h(gpui::px(0.))
            .when(fill, |d| d.flex_1())
            .flex()
            .flex_col()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.area_hovered(Area::Settings, *hovered, cx);
            }))
            .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                this.scrolled(Area::Settings, cx);
            }))
            .child(scroll)
            .children(self.render_scrollbar(Area::Settings, cx))
    }

    /// The covers of the pages that have them, two while one slides over another.
    fn page_covers(
        &self,
        width: f32,
        section: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let current = self.layers.page();
        let leaving = self.page_slide_state().map(|(from, ..)| from);
        let pages = leaving.into_iter().chain([current]);
        let covers: Vec<AnyElement> = (pages)
            .filter_map(|page| match page {
                Page::Premium => self.premium_cover(width, section, window, cx),
                Page::Stars | Page::Affiliate => self.light_cover(page, width, section, window, cx),
                _ => None,
            })
            .collect();
        (!covers.is_empty()).then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .children(covers)
                .into_any_element()
        })
    }

    /// Settings as a section (`Info::WrapWidget` in one column): the top bar with the
    /// back arrow, "Settings", search and "⋮"; the content under it, `width` wide.
    pub(super) fn render_settings_section(
        &self,
        left: f32,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        self.layers.settings_left.set(left);
        self.layers.settings_width.set(width);
        let page = self.layers.page();
        let main = page == Page::Main;
        let content = self.settings_pages(width, window, cx);
        let bar_page = match (page, self.page_slide_state()) {
            (page, Some((from, ..))) if page.covered() => from,
            _ => page,
        };
        let title_font = scale::font(SECTION_TITLE_FONT);
        let back_y = ((SECTION_TOP_BAR - icons::style_size(Icon::Back).1) / 2.).floor();
        let top_bar = div()
            .flex_none()
            .relative()
            .h(px(SECTION_TOP_BAR))
            .bg(c(p.window_bg))
            .child(self.icon_button(
                "settings-section-back",
                Icon::Back,
                (SECTION_BACK_WIDTH, SECTION_TOP_BAR),
                Some((SECTION_BACK_ICON_LEFT, back_y)),
                ((6., 6.), 42.),
                (p.box_title_close_fg, p.box_title_close_fg_over),
                window,
                cx,
                |this, _, _| this.settings_back(),
            ))
            .child(
                div()
                    .absolute()
                    .left(px(SECTION_BACK_WIDTH))
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_bold_fg))
                    .child(Self::page_title(bar_page)),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .flex()
                    .when(!main, |d| d.invisible())
                    .child(self.icon_button(
                        "settings-section-search",
                        Icon::TopBarSearch,
                        (56., SECTION_TOP_BAR),
                        None,
                        ((6., 6.), 42.),
                        (p.box_title_close_fg, p.box_title_close_fg_over),
                        window,
                        cx,
                        |_, _, _| {},
                    ))
                    .child(self.icon_button(
                        "settings-section-menu",
                        Icon::MenuDots,
                        (48., SECTION_TOP_BAR),
                        None,
                        ((1., 6.), 42.),
                        (p.box_title_close_fg, p.box_title_close_fg_over),
                        window,
                        cx,
                        move |this, _, cx| {
                            // Under the button, its top right at the bar's right.
                            let at = gpui::point(
                                gpui::px(left + width),
                                gpui::px(lg(TITLE_HEIGHT) + lg(SECTION_TOP_BAR)),
                            );
                            this.open_settings_menu(at, cx);
                        },
                    )),
            );
        div()
            .id("settings-section")
            .occlude()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(c(p.window_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .relative()
            .child(top_bar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(gpui::px(0.))
                    .flex()
                    .flex_col()
                    .child(self.settings_scroll_area(content, true, cx))
                    // `_topShadow`: only over scrolled content.
                    .when(self.layers.settings_scroll.offset().y < gpui::px(0.), |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .h(gpui::px(lg(1.)))
                                .bg(c(p.shadow_fg)),
                        )
                    }),
            )
            .children(self.premium_subscribe(width, window, cx))
            .children(self.page_covers(width, true, window, cx))
            .into_any_element()
    }

    /// `Info::LayerWidget` / `Settings::LayerWidget`: the rounded box with the top
    /// bar ("Settings", the buttons on the right) over the scrolled content.
    #[allow(clippy::too_many_arguments)]
    fn info_layer_frame(
        &self,
        width: f32,
        max_h: f32,
        (title, back): (&'static str, Option<gpui::Stateful<gpui::Div>>),
        buttons: gpui::Div,
        content: gpui::Div,
        extra: FrameExtra,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let title_font = scale::font(TITLE_FONT);
        // A section's page: the back arrow at the left, the title after it.
        let title_left = if back.is_some() { 56. } else { TOP_TITLE.0 };
        let top_bar = div()
            .flex_none()
            .relative()
            .h(px(TOP_BAR))
            .children(back.map(|b| div().absolute().left_0().top_0().child(b)))
            .child(
                div()
                    .absolute()
                    .left(px(title_left))
                    .top(px(TOP_TITLE.1))
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.box_title_fg))
                    .child(title),
            )
            .child(div().absolute().top_0().right_0().child(buttons));
        div()
            .id("settings-layer")
            .occlude()
            .w(gpui::px(width))
            .max_h(gpui::px(max_h))
            .flex()
            .flex_col()
            .bg(c(p.box_bg))
            .rounded(px(BOX_RADIUS))
            .shadow(box_shadow())
            // The Premium cover and button slide with the page: never past the
            // layer's edges (the shadow is painted outside the clip).
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .relative()
            .child(top_bar)
            // The statistics are an info section: its bar has a line under it.
            .when(self.layers.page() == Page::StarsStats, |d| {
                d.child(div().flex_none().h(gpui::px(lg(1.))).bg(c(p.shadow_fg)))
            })
            .child(self.settings_scroll_area(content, false, cx))
            .children(extra.bottom)
            .child(div().flex_none().h(px(BOX_RADIUS)))
            .children(extra.overlay)
            .into_any_element()
    }

    /// The Downloads' frame: the layer's top bar with "⋮" and the cross (a
    /// section's in one column), the search row, the list; `selection` covers
    /// the top bar.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn downloads_frame(
        &self,
        section: bool,
        width: f32,
        max_h: f32,
        field: gpui::Div,
        content: gpui::Div,
        selection: Option<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        self.layers.settings_width.set(width);
        let bar_h = if section { SECTION_TOP_BAR } else { TOP_BAR };
        let title_font = scale::font(if section {
            SECTION_TITLE_FONT
        } else {
            TITLE_FONT
        });
        let colors = (p.box_title_close_fg, p.box_title_close_fg_over);
        let ripple = ((0., (bar_h - 40.) / 2.), 40.);
        let empty = self.downloads_empty();
        let buttons = div()
            .absolute()
            .top_0()
            .right_0()
            .flex()
            .child(
                self.icon_button(
                    "downloads-menu",
                    Icon::MenuDots,
                    (48., bar_h),
                    None,
                    ripple,
                    colors,
                    window,
                    cx,
                    |this, window, _| this.open_downloads_menu(window.mouse_position()),
                )
                .when(empty, |d| d.invisible()),
            )
            .when(!section, |d| {
                d.child(self.icon_button(
                    "downloads-close",
                    Icon::InfoClose,
                    (48., bar_h),
                    None,
                    ripple,
                    colors,
                    window,
                    cx,
                    |this, _, _| this.layers.hide_all(),
                ))
            });
        let title_left = if section {
            SECTION_BACK_WIDTH
        } else {
            TOP_TITLE.0
        };
        let top_bar = div()
            .flex_none()
            .relative()
            .h(px(bar_h))
            .when(section, |d| {
                d.child(self.icon_button(
                    "downloads-back",
                    Icon::Back,
                    (SECTION_BACK_WIDTH, SECTION_TOP_BAR),
                    None,
                    ((6., 6.), 42.),
                    colors,
                    window,
                    cx,
                    |this, _, _| this.layers.hide_all(),
                ))
            })
            .child(
                div()
                    .absolute()
                    .left(px(title_left))
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.box_title_fg))
                    .child("Downloads"),
            )
            .child(buttons)
            .children(selection);
        div()
            .id("downloads-layer")
            .occlude()
            .w(gpui::px(width))
            .h(gpui::px(max_h))
            .flex()
            .flex_col()
            .bg(c(p.box_bg))
            .overflow_hidden()
            .when(!section, |d| d.rounded(px(BOX_RADIUS)).shadow(box_shadow()))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(top_bar)
            .child(field)
            .child(self.settings_scroll_area(content, section, cx))
            .when(!section, |d| d.child(div().flex_none().h(px(BOX_RADIUS))))
            .into_any_element()
    }

    /// The login's settings (`Settings::CreateIntroSettings`): language, connection,
    /// the tray and window options, the interface scale, the themes, the FAQ. All
    /// of them come later; the layer only shows them.
    pub(super) fn render_intro_settings(
        &self,
        width: f32,
        max_h: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let skip = || div().flex_none().h(px(SKIP));
        let mut content = div()
            .flex()
            .flex_col()
            .child(self.settings_divider())
            .child(skip())
            .child(self.settings_row(
                "intro-language",
                Lead::Icon(Icon::MenuTranslate),
                "Language",
                Some("English".into()),
                None,
                width,
                window,
                cx,
            ))
            // `SetupConnectionType`.
            .child(self.settings_row(
                "intro-connection",
                Lead::Icon(Icon::MenuNetwork),
                "Connection type",
                Some("Default (TCP used)".into()),
                None,
                width,
                window,
                cx,
            ))
            .child(skip())
            // `SetupSystemIntegrationContent`, `SetupWindowTitleContent` (Windows,
            // no account yet).
            .child(self.settings_divider())
            .child(skip());
        let checks = [
            ("intro-tray", "Show tray icon", true),
            ("intro-monochrome", "Use monochrome icon", false),
            ("intro-taskbar", "Show taskbar icon", true),
            ("intro-sendto", "Place Telegram in \"Send to\" menu", false),
            ("intro-frame", "Use system window frame", false),
        ];
        for (id, label, checked) in checks {
            content = content.child(self.settings_checkbox(id, label, checked, window, cx));
        }
        content = content
            .child(skip())
            // `SetupInterfaceScale` without icons and `SetupDefaultThemes`.
            .child(self.settings_divider())
            .child(skip())
            .child(self.settings_row(
                "intro-scale",
                Lead::None,
                "Default interface scale",
                None,
                Some(crate::app_settings::interface_scale() == 0),
                width,
                window,
                cx,
            ))
            .child(self.scale_slider(width, true, window, cx))
            .child(div().flex_none().h(px(THUMB_SKIP)))
            .child(self.theme_previews(width, window))
            .child(self.accent_palette(width))
            .child(self.settings_checkbox("intro-accent", "System accent color", false, window, cx))
            .child(skip())
            .child(self.settings_divider())
            .child(skip())
            .child(self.settings_row(
                "intro-faq",
                Lead::None,
                "Telegram FAQ",
                None,
                None,
                width,
                window,
                cx,
            ));
        let buttons = div().flex().child(self.top_bar_button(
            "intro-settings-close",
            Icon::InfoClose,
            48.,
            4.,
            window,
            cx,
            |this, _, _| this.layers.hide_all(),
        ));
        self.info_layer_frame(
            width,
            max_h,
            ("Settings", None),
            buttons,
            content,
            FrameExtra::default(),
            cx,
        )
    }

    /// A `Ui::Checkbox` with `settingsCheckbox` (rows with `settingsCheckboxPadding`):
    /// the rounded square, the check when on, the label. Not wired yet.
    pub(super) fn settings_checkbox(
        &self,
        id: &'static str,
        label: impl Into<gpui::SharedString>,
        checked: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let label: gpui::SharedString = label.into();
        let p = self.palette();
        let [pl, pt, _, pb] = CHECKBOX_PADDING;
        let font = scale::font(13.);
        let check = div()
            .absolute()
            .left(px(pl))
            .top(px(pt))
            .size(px(CHECK_SIZE))
            .rounded(px(3.))
            .border(px(2.))
            .border_color(c(if checked {
                p.window_bg_active
            } else {
                p.checkbox_fg
            }))
            .when(checked, |d| {
                d.bg(c(p.window_bg_active)).child(
                    div()
                        .absolute()
                        .left(px(4. - 2.))
                        .top(px(7. - 2.))
                        .child(icon(
                            Icon::CheckboxCheck,
                            p.overview_check_fg_active,
                            window,
                        )),
                )
            });
        let ripple_size = CHECK_SIZE + 16.;
        let ripple = div()
            .absolute()
            .left(px(pl - 8.))
            .top(px(pt - 8.))
            .size(px(ripple_size))
            .children(self.ripple_layer(
                id,
                lg(ripple_size),
                lg(ripple_size),
                p.window_bg_over,
                true,
            ));
        div()
            .id(id)
            .relative()
            .flex_none()
            .h(px(pt + CHECK_SIZE + pb))
            .child(ripple)
            .child(check)
            .child(
                div()
                    .absolute()
                    .left(px(pl + CHECK_SIZE + CHECK_TEXT_LEFT))
                    .top(px(pt + CHECK_TEXT_TOP))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(p.window_fg))
                    .child(label),
            )
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.press_button(id.into(), (0., 0.));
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
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.release_buttons();
                    cx.notify();
                }),
            )
    }

    /// `SetupDefaultThemes`: the four built-in themes (`CloudListCheck` previews
    /// with their radio), the shown one chosen.
    fn theme_previews(&self, width: f32, window: &Window) -> gpui::Div {
        let p = self.palette();
        let chosen = if self.dark { 2 } else { 0 };
        let inner = width - 2. * lg(ROW_NO_ICON_LEFT);
        let count = SCHEMES.len() as f32;
        let min_skip = lg(THEME_MIN_SKIP);
        let desired = lg(THEME_PREVIEW.0);
        let single = if inner >= 3. * min_skip + count * desired {
            desired
        } else {
            ((inner - 3. * min_skip) / count).floor()
        };
        let gap = (inner - count * single) / 3.;
        let font = scale::font(13.);
        let mut row = div()
            .flex_none()
            .relative()
            .h(gpui::px(lg(THEME_TEXT_TOP) + font.height));
        for (i, scheme) in SCHEMES.iter().enumerate() {
            let left = (lg(ROW_NO_ICON_LEFT) + i as f32 * (single + gap)).round();
            let on = i == chosen;
            let radio_color = if on {
                scheme.radio_active
            } else {
                scheme.radio_inactive
            };
            let rgb = |hex: u32| c(tdr_theme::Color((hex << 8) | 0xff));
            let bubble = |x: f32, y: f32, color: u32| {
                div()
                    .absolute()
                    .left(gpui::px(x))
                    .top(px(y))
                    .w(px(THEME_BUBBLE.0))
                    .h(px(THEME_BUBBLE.1))
                    .rounded(px(2.))
                    .bg(rgb(color))
            };
            let radio = lg(RADIO_SIZE);
            let mut radio_el = div()
                .absolute()
                .left(gpui::px(((single - radio) / 2.).floor()))
                .top(px(THEME_PREVIEW.1 - RADIO_SIZE - THEME_RADIO_BOTTOM))
                .size(gpui::px(radio))
                .child(
                    // `RadioView`: the ring (`outerSkip` 1 px, 2 px thick).
                    div()
                        .absolute()
                        .left(px(1.))
                        .top(px(1.))
                        .size(px(RADIO_SIZE - 2.))
                        .rounded_full()
                        .border(px(2.))
                        .border_color(rgb(radio_color)),
                );
            if on {
                // The dot: 6 px in from the edge.
                radio_el = radio_el.child(
                    div()
                        .absolute()
                        .left(px(6.))
                        .top(px(6.))
                        .size(px(RADIO_SIZE - 12.))
                        .rounded_full()
                        .bg(rgb(radio_color)),
                );
            }
            let preview = div()
                .absolute()
                .left(gpui::px(left))
                .top_0()
                .w(gpui::px(single))
                .h(px(THEME_PREVIEW.1))
                .rounded(px(6.))
                .overflow_hidden()
                .bg(rgb(scheme.background))
                .child(bubble(
                    lg(THEME_BUBBLE_POS.0),
                    THEME_BUBBLE_POS.1,
                    scheme.received,
                ))
                .child(bubble(
                    single - lg(THEME_BUBBLE.0) - lg(THEME_BUBBLE_POS.0),
                    THEME_BUBBLE_POS.1 + THEME_BUBBLE.1 + THEME_BUBBLE_SKIP,
                    scheme.sent,
                ))
                .child(radio_el);
            row = row.child(preview).child(
                div()
                    .absolute()
                    .left(gpui::px(left))
                    .top(px(THEME_TEXT_TOP))
                    .w(gpui::px(single))
                    .flex()
                    .justify_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(if on {
                        p.window_active_text_fg
                    } else {
                        p.window_sub_text_fg
                    }))
                    .child(scheme.name),
            );
        }
        let _ = window;
        row
    }

    /// `ColorsPalette` of the chosen theme: its accent and eight more, the shown one
    /// ringed, and the custom color button (seven dots).
    fn accent_palette(&self, width: f32) -> gpui::Div {
        let p = self.palette();
        let scheme = &SCHEMES[if self.dark { 2 } else { 0 }];
        let mut colors = vec![scheme.accent];
        colors.extend_from_slice(scheme.accents);
        let rgb = |hex: u32| c(tdr_theme::Color((hex << 8) | 0xff));
        let size = lg(ACCENT_SIZE);
        let count = colors.len() as f32 + 1.;
        let inner = width - 2. * lg(ROW_NO_ICON_LEFT);
        let skip = (inner - size * count) / (count - 1.);
        let top = lg(2. * SKIP);
        let mut row = div()
            .flex_none()
            .relative()
            .h(gpui::px(top + size + lg(SKIP)));
        for (i, color) in colors.iter().enumerate() {
            let x = (lg(ROW_NO_ICON_LEFT) + i as f32 * (size + skip)).round();
            let mut circle = div()
                .absolute()
                .left(gpui::px(x))
                .top(gpui::px(top))
                .size(gpui::px(size))
                .rounded_full()
                .bg(rgb(*color));
            if i == 0 {
                // `PaintRoundColorButton`, selected: a ring of the box color.
                let line = ACCENT_LINE;
                let inset = ACCENT_SKIP - line / 2.;
                circle = circle.child(
                    div()
                        .absolute()
                        .left(px(inset))
                        .top(px(inset))
                        .size(px(ACCENT_SIZE - 2. * inset))
                        .rounded_full()
                        .border(px(line))
                        .border_color(c(p.box_bg)),
                );
            }
            row = row.child(circle);
        }
        // `PaintCustomButton`: one dot in the middle, six around.
        let x = (lg(ROW_NO_ICON_LEFT) + (count - 1.) * (size + skip)).round();
        let dot = ACCENT_SIZE / 8.;
        let mut custom = div()
            .absolute()
            .left(gpui::px(x))
            .top(gpui::px(top))
            .size(gpui::px(size));
        for i in 0..7 {
            let (dx, dy) = if i == 0 {
                (0., 0.)
            } else {
                let angle = (i - 1) as f32 * std::f32::consts::PI / 3.;
                let r = 1. - 2. * dot / ACCENT_SIZE;
                (angle.cos() * r, angle.sin() * r)
            };
            let cx_ = ACCENT_SIZE * (1. + dx) / 2.;
            let cy_ = ACCENT_SIZE * (1. + dy) / 2.;
            custom = custom.child(
                div()
                    .absolute()
                    .left(gpui::px(lg(cx_ - dot)))
                    .top(gpui::px(lg(cy_ - dot)))
                    .size(gpui::px(lg(2. * dot)))
                    .rounded_full()
                    .bg(rgb(colors[i.min(colors.len() - 1)])),
            );
        }
        row.child(custom)
    }
}

impl MainView {
    /// Covers the own number's spoiler again (a click showed it).
    pub(super) fn hide_phone_spoiler(&mut self) {
        let phone = |key: i32| key == LABEL_PHONE || super::info::body::is_phone_label(key);
        self.text_ui.revealed.retain(|key, _| !phone(key.1));
    }
}

/// Which label of the cover a menu is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CoverLabel {
    Name,
    Phone {
        hidden: bool,
    },
    /// The address in "Open this link?".
    Link,
    /// A detail of a profile: what its menu copies it as.
    Info(&'static str),
}

/// Keys of the cover's selectable labels (message ids are positive).
const LABEL_NAME: i32 = -1;
const LABEL_PHONE: i32 = -2;
const LABEL_LINK: i32 = -3;

/// `infoTopBar` of a section: its height, the back arrow (`infoTopBarBack`: 60 px,
/// the icon at 11), the 14 px semibold title.
const SECTION_TOP_BAR: f32 = 54.;
const SECTION_BACK_WIDTH: f32 = 60.;
const SECTION_BACK_ICON_LEFT: f32 = 11.;
const SECTION_TITLE_FONT: f32 = 14.;

/// `settingsCheckbox` (`defaultBoxCheckbox`): the square, the label after it,
/// `settingsCheckboxPadding`.
const CHECKBOX_PADDING: [f32; 4] = [22., 10., 10., 10.];
const CHECK_SIZE: f32 = 22.;
const CHECK_TEXT_LEFT: f32 = 15.;
const CHECK_TEXT_TOP: f32 = 1.;
/// `settingsButtonNoIcon`: padding (22, 10, 22, 8).
const ROW_NO_ICON_LEFT: f32 = 22.;
const ROW_NO_ICON_BOTTOM: f32 = 8.;
/// `settingsThumbSkip`.
const THUMB_SKIP: f32 = 16.;
/// `settingsTheme*`.
const THEME_PREVIEW: (f32, f32) = (80., 92.);
const THEME_BUBBLE: (f32, f32) = (40., 14.);
const THEME_BUBBLE_POS: (f32, f32) = (6., 8.);
const THEME_BUBBLE_SKIP: f32 = 6.;
const THEME_RADIO_BOTTOM: f32 = 12.;
const THEME_MIN_SKIP: f32 = 4.;
const THEME_TEXT_TOP: f32 = 99.;
const RADIO_SIZE: f32 = 22.;
/// `settingsAccentColor*`.
const ACCENT_SIZE: f32 = 24.;
const ACCENT_SKIP: f32 = 4.;
const ACCENT_LINE: f32 = 3.;

/// A built-in theme (`EmbeddedScheme`): preview colors, its accent and the accents
/// offered for it (`DefaultAccentColors`).
struct Scheme {
    name: &'static str,
    background: u32,
    sent: u32,
    received: u32,
    radio_inactive: u32,
    radio_active: u32,
    accent: u32,
    accents: &'static [u32],
}

const SCHEMES: [Scheme; 4] = [
    Scheme {
        name: "Classic",
        background: 0x9bd494,
        sent: 0xeaffdc,
        received: 0xffffff,
        radio_inactive: 0xeaffdc,
        radio_active: 0xffffff,
        accent: 0x40a7e3,
        accents: &[
            0x45bce7, 0x52b440, 0xd46c99, 0xdf8a49, 0x9978c8, 0xc55245, 0x687b98, 0xdea922,
        ],
    },
    Scheme {
        name: "Day",
        background: 0x7ec4ea,
        sent: 0xd7f0ff,
        received: 0xffffff,
        radio_inactive: 0xd7f0ff,
        radio_active: 0xffffff,
        accent: 0x40a7e3,
        accents: &[
            0x45bce7, 0x52b440, 0xd46c99, 0xdf8a49, 0x9978c8, 0xc55245, 0x687b98, 0xdea922,
        ],
    },
    Scheme {
        name: "Tinted",
        background: 0x485761,
        sent: 0x5ca7d4,
        received: 0x6b808d,
        radio_inactive: 0x6b808d,
        radio_active: 0x5ca7d4,
        accent: 0x5288c1,
        accents: &[
            0x58bfe8, 0x466f42, 0xaa6084, 0xa46d3c, 0x917bbd, 0xab5149, 0x697b97, 0x9b834b,
        ],
    },
    Scheme {
        name: "Night",
        background: 0x485761,
        sent: 0x6b808d,
        received: 0x6b808d,
        radio_inactive: 0x6b808d,
        radio_active: 0x75bfb5,
        accent: 0x3fc1b0,
        accents: &[
            0x60a8e7, 0x4e9c57, 0xca7896, 0xcc925c, 0xa58ed2, 0xd27570, 0x7b8799, 0xcbac67,
        ],
    },
];

/// A setting's explanation under the mouse (`Ui::Tooltip`'s look: `tooltipBg`,
/// `tooltipFg`, `tooltipBorderFg`), shown after GPUI's tooltip delay.
pub(super) struct SettingTip(pub(super) &'static str);

impl gpui::Render for SettingTip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = (window, cx);
        let p =
            tdr_theme::palette(crate::tray_menu::DARK.load(std::sync::atomic::Ordering::Relaxed));
        let font = scale::font(13.);
        div()
            .max_w(gpui::px(lg(320.)))
            .px(px(8.))
            .py(px(5.))
            .bg(c(p.tooltip_bg))
            .border_1()
            .border_color(c(p.tooltip_border_fg))
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.tooltip_fg))
            .child(self.0)
    }
}

/// What a page adds to the layer's frame: the Premium cover over its top and
/// the pinned subscribe button under the content.
#[derive(Default)]
struct FrameExtra {
    overlay: Option<AnyElement>,
    bottom: Option<AnyElement>,
}

/// `slideDuration` and how far the old page moves aside.
const PAGE_SLIDE: std::time::Duration = std::time::Duration::from_millis(240);
const PAGE_SLIDE_SHIFT: f32 = 0.25;

/// The menus of Settings.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SettingsAct {
    /// The phone number's "Hide with Spoiler" in Settings.
    TogglePhoneSpoiler,
    // Settings' "⋮" menu.
    AddAccount,
    EditProfile,
    LogOut,
    /// A speech model's variant chosen in the Transcription box (base, code).
    SpeechVariant(String, String),
}

impl MainView {
    pub(in crate::ui) fn settings_act(
        &mut self,
        act: SettingsAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            SettingsAct::AddAccount => self.add_account_clicked(window, cx),
            SettingsAct::SpeechVariant(base, code) => crate::speech::set_variant(&base, &code),
            SettingsAct::TogglePhoneSpoiler => {
                let hidden = self
                    .accounts
                    .read(cx)
                    .active()
                    .and_then(|s| s.me.as_ref())
                    .is_some_and(|m| m.phone_hidden);
                let _ = self.commands.send(Command::SetPhoneHidden(!hidden));
                // Turned on: the number is covered at once, even if it was shown.
                self.hide_phone_spoiler();
            }
            // It comes with the profile section.
            SettingsAct::EditProfile => {}
            SettingsAct::LogOut => {
                let id = self.accounts.read(cx).registry.active;
                self.layers.show_layer(super::layers::LayerBox::LogOut(id));
            }
        }
    }
}
