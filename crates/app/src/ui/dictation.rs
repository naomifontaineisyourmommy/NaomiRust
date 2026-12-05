//! "Transcription" (`Settings::DictationBox`): the card about dictation with
//! "Learn More", "Transcribe while recording", the speech models by language
//! (download, update, cancel, choose, variants), "Delete all languages" and
//! how voice messages are transcribed (on device or in the cloud, Premium).
//! Over it: "Private by Design" (`DictationInfoBox`, its animated header from
//! `settings_dictation_header.cpp`) and the delete confirmation.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnyElement, Bounds, Context, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use super::layers::LayerBox;
use super::settings::{Lead, SKIP};
use super::{MainView, TITLE_HEIGHT, c, text_width};
use crate::icons::{Icon, icon};
use crate::scale::{self, lg, px};

/// `boxWideWidth`, `boxTitleHeight`, `boxTitlePosition`, the buttons' row.
const BOX_WIDTH: f32 = 364.;
const CONFIRM_WIDTH: f32 = 320.;
const TITLE_HEIGHT_BOX: f32 = 48.;
const TITLE_POSITION: (f32, f32) = (24., 13.);
const BUTTONS_HEIGHT: f32 = 54.;
/// Room kept above and below a box in the window.
const BOX_MARGIN: f32 = 20.;
/// `settingsButtonNoIcon.padding`.
const ROW_LEFT: f32 = 22.;
/// `infoStarsFeatureMargin`, `infoStarsFeatureIconPosition`,
/// `infoStarsFeatureLabelLeft`, `infoStarsFeatureSkip`.
const FEATURE_MARGIN: (f32, f32) = (8., 6.);
const FEATURE_ICON: (f32, f32) = (3., 7.);
const FEATURE_LABEL_LEFT: f32 = 46.;
const FEATURE_SKIP: f32 = 2.;
/// `defaultSubsectionTitlePadding`.
const SUBSECTION_PADDING: [f32; 4] = [22., 7., 10., 9.];
/// `defaultBoxDividerLabelPadding`.
const DIVIDER_LABEL_PADDING: [f32; 4] = [22., 8., 22., 16.];
/// `settingsUpdateToggle`: padding (22, 8, 22, 8) around a 40 px line, the size
/// at `settingsUpdateStatePosition`.
const LANGUAGE_ROW_HEIGHT: f32 = 56.;
const LANGUAGE_TEXT_TOP: f32 = 8.;
const SIZE_POSITION: (f32, f32) = (22., 29.);
/// `settingsButtonNoIcon`: (22, 10, 22, 8) around 20 px.
const PLAIN_ROW_HEIGHT: f32 = 38.;
const PLAIN_TEXT_TOP: f32 = 10.;
/// `defaultRadio`: diameter, thickness.
const RADIO: f32 = 22.;
const RADIO_LINE: f32 = 2.;
/// `stickersTrendingAdd`: height, text plus 16, `textTop`.
const ACTION_HEIGHT: f32 = 26.;
const ACTION_PAD: f32 = 16.;
const ACTION_TEXT_TOP: f32 = 4.;
/// `themesMenuToggle`: 44 x 44, a 36 px ripple at (4, 4).
const MENU_TOGGLE: f32 = 44.;
/// `settingsSendTypePadding`, `settingsSendTypeSkip`, `settingsCheckbox`'s
/// text position.
const SEND_TYPE_PADDING: [f32; 4] = [22., 5., 10., 5.];
const SEND_TYPE_SKIP: f32 = 5.;
const RADIO_TEXT: (f32, f32) = (15., 1.);
/// `buttonRadius`.
const BUTTON_RADIUS: f32 = 4.;
/// `stakeBox`: the wide button's padding and height (`textTop` 12).
const STAKE_PADDING: [f32; 4] = [24., 12., 24., 24.];
const STAKE_BUTTON: f32 = 42.;
const STAKE_TEXT_TOP: f32 = 12.;
/// `settingsAgeVerifyMargin` inside `boxRowPadding`.
const ROW_PADDING: f32 = 24.;
const AGE_MARGIN: f32 = 6.;

/// The Transcription box's state between frames.
pub(super) struct DictationUi {
    scroll: gpui::ScrollHandle,
    /// Where each language's "⋮" was last painted (its menu opens under it).
    toggles: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// When "Private by Design" opened (its header's time).
    info_started: Instant,
}

impl Default for DictationUi {
    fn default() -> Self {
        Self {
            scroll: gpui::ScrollHandle::new(),
            toggles: Default::default(),
            info_started: Instant::now(),
        }
    }
}

impl MainView {
    /// `ShowDictationSettings` / the "Transcription" row: the box, the model
    /// list asked for again (`Catalog::refresh`).
    pub(super) fn open_transcription_box(&mut self) {
        crate::speech::refresh();
        self.dictation.scroll = gpui::ScrollHandle::new();
        self.layers.show_layer(LayerBox::Transcription);
    }

    /// A row's text: one line, `size` px.
    fn plain_text(
        text: impl Into<gpui::SharedString>,
        size: f32,
        weight: FontWeight,
        color: tdr_theme::Color,
    ) -> gpui::Div {
        let font = scale::font(size);
        div()
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(weight)
            .text_color(c(color))
            .child(text.into())
    }

    /// `Ui::AddSubsectionTitle`.
    pub(super) fn subsection_title(&self, text: &'static str) -> gpui::Div {
        let p = self.palette();
        let [l, t, r, b] = SUBSECTION_PADDING;
        div()
            .flex_none()
            .pl(px(l))
            .pt(px(t))
            .pr(px(r))
            .pb(px(b))
            .child(Self::plain_text(
                text,
                14.,
                FontWeight::SEMIBOLD,
                p.window_active_text_fg,
            ))
    }

    /// `Ui::AddDividerText`: the divider's background under a grey label.
    pub(super) fn divider_text(&self, text: &'static str, width: f32) -> gpui::Div {
        let p = self.palette();
        let [l, t, r, b] = DIVIDER_LABEL_PADDING;
        let font = scale::font(13.);
        self.settings_divider().h_auto().child(
            div()
                .relative()
                .pl(px(l))
                .pt(px(t))
                .pr(px(r))
                .pb(px(b))
                .w(gpui::px(width))
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(p.window_sub_text_fg))
                .child(text),
        )
    }

    /// `Ui::MakeFeatureListEntry`: the icon, the title and the text under it.
    fn feature_entry(
        &self,
        glyph: FeatureIcon,
        title: &'static str,
        about: &'static str,
        width: f32,
        window: &Window,
    ) -> gpui::Div {
        let p = self.palette();
        let text_w = width - lg(FEATURE_LABEL_LEFT);
        let about_font = scale::font(13.);
        div()
            .flex_none()
            .relative()
            .w(gpui::px(width))
            .pt(px(FEATURE_MARGIN.0))
            .pb(px(FEATURE_MARGIN.1))
            .child(
                div()
                    .absolute()
                    .left(px(FEATURE_ICON.0))
                    .top(px(FEATURE_MARGIN.0 + FEATURE_ICON.1))
                    .child(glyph.render(p.menu_icon_fg, window)),
            )
            .child(
                div()
                    .pl(px(FEATURE_LABEL_LEFT))
                    .child(Self::plain_text(
                        title,
                        13.,
                        FontWeight::SEMIBOLD,
                        p.window_bold_fg,
                    ))
                    .child(div().h(px(FEATURE_SKIP)))
                    .child(
                        div()
                            .w(gpui::px(text_w))
                            .text_size(about_font.size)
                            .line_height(about_font.line_height())
                            .text_color(c(p.window_sub_text_fg))
                            .child(about),
                    ),
            )
    }

    /// The box's title row.
    pub(super) fn box_title(&self, text: &'static str) -> gpui::Div {
        let p = self.palette();
        let font = scale::font(16.);
        div()
            .flex_none()
            .h(px(TITLE_HEIGHT_BOX))
            .pl(px(TITLE_POSITION.0))
            .pt(px(TITLE_POSITION.1))
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(p.box_title_fg))
            .child(text)
    }

    /// Hover tracking for an element of the box (`button_hovered`).
    fn track_hover(
        id: &'static str,
        d: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        d.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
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
    }

    fn hovered(&self, id: &str) -> bool {
        self.button_hovered
            .as_ref()
            .is_some_and(|h| h.as_ref() == id)
    }

    /// `LanguageButton`'s indicator: the download's ring (`PaintProgress`) or
    /// the check when chosen, in a `defaultRadio`-sized square.
    fn language_indicator(
        &self,
        progress: Option<f32>,
        checked: bool,
        window: &Window,
    ) -> gpui::Div {
        let p = self.palette();
        let d = div()
            .flex_none()
            .relative()
            .size(px(RADIO))
            .flex()
            .items_center()
            .justify_center();
        match progress {
            Some(ready) => {
                let (ring, arc) = (c(p.checkbox_fg), c(p.window_bg_active));
                d.child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            paint_progress(bounds, ready, ring, arc, window);
                        },
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
            }
            None if checked => d.child(icon(Icon::PlayerCheck, p.media_player_active_fg, window)),
            None => d,
        }
    }

    /// A `RoundButton` with `stickersTrendingAdd` ("Download", "Update").
    fn action_button(
        &self,
        id: &'static str,
        text: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let over = self.hovered(id);
        let w = text_width(window, text, 13., FontWeight::SEMIBOLD) + lg(ACTION_PAD);
        let h = lg(ACTION_HEIGHT);
        let d = div()
            .id(id)
            .relative()
            .flex_none()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .rounded(px(BUTTON_RADIUS))
            .overflow_hidden()
            .bg(c(if over {
                p.active_button_bg_over
            } else {
                p.active_button_bg
            }))
            .cursor_pointer()
            .children(self.ripple_layer(id, w, h, p.active_button_bg_ripple, false))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(ACTION_TEXT_TOP))
                    .flex()
                    .justify_center()
                    .child(Self::plain_text(
                        text,
                        13.,
                        FontWeight::SEMIBOLD,
                        p.active_button_fg,
                    )),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.press_button(id.into(), (w / 2., h / 2.));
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
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.release_buttons();
                on_click(this);
                cx.notify();
            }));
        Self::track_hover(id, d, cx)
    }

    /// A row of the box (`SettingsButton`): the background under the mouse, the
    /// ripple from the press, `on_click`.
    fn box_row(
        &self,
        id: gpui::SharedString,
        height: f32,
        width: f32,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let over = self.button_hovered.as_ref().is_some_and(|h| *h == id);
        let hover_id = id.clone();
        let press_id = id.clone();
        div()
            .id(id.clone())
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .h(px(height))
            .overflow_hidden()
            .bg(c(if over { p.window_bg_over } else { p.window_bg }))
            .cursor_pointer()
            .children(self.ripple_layer(&id, width, lg(height), p.window_bg_ripple, false))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.button_hovered = Some(hover_id.clone());
                } else if this.button_hovered.as_ref() == Some(&hover_id) {
                    this.button_hovered = None;
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                    let left = this.dictation_box_left();
                    this.press_button(
                        press_id.clone(),
                        (f32::from(e.position.x) - left, lg(height) / 2.),
                    );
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
            .on_click(cx.listener(move |this, _, _, cx| {
                this.release_buttons();
                on_click(this);
                cx.notify();
            }))
    }

    /// The box's left edge in the window (rows ripple from the press).
    fn dictation_box_left(&self) -> f32 {
        ((self.window_w - lg(BOX_WIDTH)) / 2.).floor()
    }

    /// `AddLanguageRow`: the name (or the chosen variant), the model's size, and
    /// from the right the download / update button, the indicator and the
    /// variants' "⋮".
    fn language_row(
        &self,
        row: &crate::speech::LanguageRow,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let id: gpui::SharedString = format!("speech-row-{}", row.base).into();
        let loading = row.progress.total > 0;
        let name = if row.variants.is_empty() {
            crate::speech::language_name(&row.base)
        } else {
            crate::speech::variant_name(&row.variant)
        };
        let (key, base, downloaded, update) = (
            row.key.clone(),
            row.base.clone(),
            row.downloaded,
            row.update,
        );
        let start = {
            let key = key.clone();
            move || crate::speech::download(&key, update)
        };
        let click_start = start.clone();
        let click_key = key.clone();
        let mut right = div()
            .absolute()
            .right(px(ROW_LEFT))
            .top_0()
            .h_full()
            .flex()
            .flex_row_reverse()
            .items_center();
        let has_action = !downloaded || update;
        if has_action && !loading {
            let action_id = static_id(format!("speech-action-{}", row.base));
            right = right.child(self.action_button(
                action_id,
                if update { "Update" } else { "Download" },
                window,
                cx,
                move |_| start(),
            ));
        }
        if loading || !has_action {
            let ready = loading.then(|| row.progress.ready as f32 / row.progress.total as f32);
            right = right.child(self.language_indicator(ready, row.checked, window));
        }
        if !row.variants.is_empty() {
            right = right.child(self.variants_toggle(row, window, cx));
        }
        self.box_row(id, LANGUAGE_ROW_HEIGHT, width, cx, move |_| {
            if loading {
                crate::speech::cancel(&click_key);
            } else if !downloaded {
                click_start();
            } else {
                crate::speech::toggle_language(&base);
            }
        })
        .child(
            div()
                .absolute()
                .left(px(ROW_LEFT))
                .top(px(LANGUAGE_TEXT_TOP))
                .child(Self::plain_text(
                    name,
                    14.,
                    FontWeight::NORMAL,
                    p.window_bold_fg,
                )),
        )
        .child(
            div()
                .absolute()
                .left(px(SIZE_POSITION.0))
                .top(px(SIZE_POSITION.1))
                .child(Self::plain_text(
                    super::media::format_size(row.size),
                    13.,
                    FontWeight::NORMAL,
                    p.window_sub_text_fg,
                )),
        )
        .child(right)
    }

    /// The variants' "⋮" (`themesMenuToggle`): the popup under it.
    fn variants_toggle(
        &self,
        row: &crate::speech::LanguageRow,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let id = static_id(format!("speech-variants-{}", row.base));
        let over = self.hovered(id);
        let toggles = self.dictation.toggles.clone();
        let base = row.base.clone();
        let measure_base = base.clone();
        let d = div()
            .id(id)
            .relative()
            .flex_none()
            .size(px(MENU_TOGGLE))
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .left(px(4.))
                    .top(px(4.))
                    .size(px(36.))
                    .children(self.ripple_layer(id, 36., 36., p.window_bg_over, true)),
            )
            .child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(
                        Icon::MenuDots,
                        if over {
                            p.menu_icon_fg_over
                        } else {
                            p.menu_icon_fg
                        },
                        window,
                    )),
            )
            .child(
                gpui::canvas(
                    move |bounds, _, _| {
                        toggles.borrow_mut().insert(measure_base.clone(), bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.press_button(id.into(), (0., 0.));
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
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.release_buttons();
                this.open_variants_menu(&base);
                cx.notify();
            }));
        Self::track_hover(id, d, cx)
    }

    /// `ShowVariants`: the variants with a check at the chosen one, the menu's
    /// top right at the toggle's bottom right.
    fn open_variants_menu(&mut self, base: &str) {
        let state = crate::speech::box_state();
        let Some(row) = state.rows.iter().find(|r| r.base == base) else {
            return;
        };
        let Some(bounds) = self.dictation.toggles.borrow().get(base).copied() else {
            return;
        };
        let variants = row
            .variants
            .iter()
            .map(|code| (code.clone(), crate::speech::variant_name(code)))
            .collect();
        self.open_speech_variants_menu(
            gpui::point(bounds.right(), bounds.bottom()),
            base.to_string(),
            row.variant.clone(),
            variants,
        );
    }

    /// `AddAutoDetect`: checked while no language is chosen.
    fn auto_detect_row(
        &self,
        checked: bool,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        self.box_row(
            "speech-auto-detect".into(),
            PLAIN_ROW_HEIGHT,
            width,
            cx,
            |_| crate::speech::set_auto_detect(),
        )
        .child(
            div()
                .absolute()
                .left(px(ROW_LEFT))
                .top(px(PLAIN_TEXT_TOP))
                .child(Self::plain_text(
                    "Auto-Detect",
                    14.,
                    FontWeight::NORMAL,
                    p.window_bold_fg,
                )),
        )
        .child(
            div()
                .absolute()
                .right(px(ROW_LEFT))
                .top_0()
                .h_full()
                .flex()
                .items_center()
                .child(self.language_indicator(None, checked, window)),
        )
    }

    /// A `Ui::Radiobutton` with `settingsSendType` (and the Premium lock of
    /// `AddPremiumRequiredRow` while it needs Premium).
    #[allow(clippy::too_many_arguments)]
    fn radio_row(
        &self,
        id: &'static str,
        text: &'static str,
        checked: bool,
        locked: bool,
        window: &Window,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let [l, t, _, b] = SEND_TYPE_PADDING;
        let ring = if checked {
            p.window_bg_active
        } else {
            p.checkbox_fg
        };
        // The ring 2 px wide inside 1 px (`outerSkip`), the dot 6 px in.
        let radio = div()
            .absolute()
            .left(px(l))
            .top(px(t))
            .size(px(RADIO))
            .child(
                div()
                    .absolute()
                    .left(px(1.))
                    .top(px(1.))
                    .size(px(RADIO - 2.))
                    .rounded_full()
                    .border(px(RADIO_LINE))
                    .border_color(c(ring)),
            )
            .when(checked && !locked, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(px(6.))
                        .top(px(6.))
                        .size(px(RADIO - 12.))
                        .rounded_full()
                        .bg(c(p.window_bg_active)),
                )
            })
            .when(locked, |d| {
                d.child(
                    div()
                        .absolute()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(Icon::RightsLock, p.checkbox_fg, window)),
                )
            });
        let ripple_size = RADIO + 16.;
        div()
            .id(id)
            .relative()
            .flex_none()
            .h(px(t + RADIO + b))
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .left(px(l - 8.))
                    .top(px(t - 8.))
                    .size(px(ripple_size))
                    .children(self.ripple_layer(
                        id,
                        ripple_size,
                        ripple_size,
                        p.window_bg_over,
                        true,
                    )),
            )
            .child(radio)
            .child(
                div()
                    .absolute()
                    .left(px(l + RADIO + RADIO_TEXT.0))
                    .top(px(t + RADIO_TEXT.1))
                    .child(Self::plain_text(text, 14., FontWeight::NORMAL, p.window_fg)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.press_button(id.into(), (0., 0.));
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
            .on_click(cx.listener(move |this, _, _, cx| {
                this.release_buttons();
                on_click(this);
                cx.notify();
            }))
    }

    /// `DictationBox`.
    pub(super) fn render_transcription_box(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let state = crate::speech::box_state();
        let width = lg(BOX_WIDTH);
        let inner = width - 2. * lg(ROW_LEFT);
        let skip = || div().flex_none().h(px(SKIP));

        // `AddCard`.
        let more_over = self.hovered("speech-more");
        let more = Self::track_hover(
            "speech-more",
            div()
                .id("speech-more")
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(scale::font(13.).size)
                .line_height(scale::font(13.).line_height())
                .text_color(c(p.window_active_text_fg))
                .when(more_over, |d| d.underline())
                .child("Learn More")
                .child(div().ml(px(-2. + 3.)).mt(px(1.)).child(icon(
                    Icon::MoreArrow,
                    p.window_active_text_fg,
                    window,
                )))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.dictation.info_started = Instant::now();
                    this.layers.show_layer(LayerBox::DictationInfo);
                    cx.notify();
                })),
            cx,
        );
        let card = div()
            .flex_none()
            .pl(px(ROW_LEFT))
            .child(self.feature_entry(
                FeatureIcon::One(Icon::Dictation),
                "Dictation",
                "Speak a voice message and send it as text.",
                inner,
                window,
            ))
            .child(self.feature_entry(
                FeatureIcon::One(Icon::MenuLock),
                "100% Private",
                "Everything is processed on this device.",
                inner,
                window,
            ))
            .child(
                div()
                    .flex()
                    .pl(px(FEATURE_LABEL_LEFT))
                    .pb(px(FEATURE_MARGIN.1))
                    .child(more),
            );

        let mut content = div()
            .flex()
            .flex_col()
            .w(gpui::px(width))
            .child(skip())
            .child(card)
            .child(skip())
            .child(self.settings_divider())
            .child(skip())
            // `AddLiveText`.
            .child(self.settings_row(
                "speech-live-text",
                Lead::None,
                "Transcribe while recording",
                None,
                Some(state.live_text),
                width,
                window,
                cx,
            ))
            .child(skip())
            .child(self.divider_text("Lets you send text instead of a voice message.", width))
            .child(skip())
            .child(self.subsection_title("Supported languages"))
            .child(self.auto_detect_row(state.auto_detect, width, window, cx));
        // `AddLanguageRows`: a line between the models.
        let mut previous: Option<&str> = None;
        for row in &state.rows {
            if previous.is_some_and(|key| key != row.key) {
                content = content.child(
                    div()
                        .flex_none()
                        .ml(px(ROW_LEFT))
                        .h(gpui::px(lg(1.)))
                        .bg(c(p.shadow_fg)),
                );
            }
            previous = Some(&row.key);
            content = content.child(self.language_row(row, width, window, cx));
        }
        // `AddDeleteAll`.
        if state.any_installed {
            let over = self.hovered("speech-delete-all");
            content = content.child(
                self.box_row(
                    "speech-delete-all".into(),
                    PLAIN_ROW_HEIGHT,
                    width,
                    cx,
                    |this| this.layers.show_layer(LayerBox::DeleteSpeechModels),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(ROW_LEFT))
                        .top(px(PLAIN_TEXT_TOP))
                        .child(Self::plain_text(
                            "Delete all languages",
                            14.,
                            FontWeight::NORMAL,
                            if over {
                                p.attention_button_fg_over
                            } else {
                                p.attention_button_fg
                            },
                        )),
                ),
            );
        }
        // `AddVoiceMethod`.
        let premium = state.premium;
        content = content
            .child(skip())
            .child(self.settings_divider())
            .child(skip())
            .child(self.subsection_title("Voice message transcription"))
            .child(div().flex_none().h(px(SEND_TYPE_SKIP)))
            .child(self.radio_row(
                "speech-on-device",
                "On device",
                state.on_device,
                false,
                window,
                cx,
                |this| {
                    crate::speech::set_voice_cloud(false);
                    this.transcription_route_changed();
                },
            ))
            .child(self.radio_row(
                "speech-cloud",
                "Cloud-based",
                !state.on_device,
                !premium,
                window,
                cx,
                move |this| {
                    if premium {
                        crate::speech::set_voice_cloud(true);
                        this.transcription_route_changed();
                    } else {
                        this.show_premium();
                    }
                },
            ))
            .child(div().flex_none().h(px(SEND_TYPE_SKIP)))
            .child(skip())
            .child(self.divider_text(
                "Cloud-based transcription (Premium only) is more accurate and supports \
                 more languages.",
                width,
            ));

        // The rows ripple from where the box is.
        self.layers.settings_left.set(self.dictation_box_left());
        let window_h = f32::from(window.viewport_size().height) - lg(TITLE_HEIGHT);
        let max_h = (window_h - 2. * lg(BOX_MARGIN) - lg(TITLE_HEIGHT_BOX) - lg(BUTTONS_HEIGHT))
            .max(lg(100.));
        let body = div()
            .flex()
            .flex_col()
            .child(self.box_title("Transcription"))
            .child(
                div()
                    .id("speech-scroll")
                    .flex_none()
                    .max_h(gpui::px(max_h))
                    .overflow_y_scroll()
                    .track_scroll(&self.dictation.scroll)
                    .child(content),
            );
        let done = self.box_button("speech-done", "Done", false, window, cx, |this, _, _| {
            this.layers.hide_layer();
        });
        self.box_frame(BOX_WIDTH, body, vec![done])
            .into_any_element()
    }

    /// The confirmation of "Delete all languages".
    pub(super) fn render_delete_speech_models(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(14.);
        let body = div()
            .pt(px(10. + 14.))
            .pl(px(24.))
            .pr(px(24.))
            .pb(px(8.))
            .text_size(font.size)
            .line_height(px(22.))
            .text_color(c(p.box_text_fg))
            .child("Delete the downloaded speech models? They download again when you need them.");
        let confirm = self.box_button(
            "speech-delete-confirm",
            "Delete",
            true,
            window,
            cx,
            |this, _, _| {
                crate::speech::delete_all();
                this.layers.hide_layer();
            },
        );
        let cancel = self.box_button(
            "speech-delete-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| this.layers.hide_layer(),
        );
        self.box_frame(CONFIRM_WIDTH, body, vec![confirm, cancel])
            .into_any_element()
    }

    /// `DictationInfoBox`: the animated header, "Private by Design", the three
    /// features and "Understood".
    pub(super) fn render_dictation_info(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let width = lg(BOX_WIDTH);
        let inner = width - 2. * lg(ROW_PADDING);
        let started = self.dictation.info_started;
        let colors = HeaderColors {
            accent: c(p.window_bg_active),
            bg: c(p.box_bg),
            art: p.window_fg_active,
        };
        let header = gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                paint_header(bounds, started.elapsed().as_secs_f32(), colors, window, cx);
            },
        )
        .flex_none()
        .w(gpui::px(width))
        .h(px(HEADER_HEIGHT));
        let title_font = scale::font(16.);
        let text_font = scale::font(13.);
        let centered = |text: &'static str, font: scale::Font, weight, color| {
            div()
                .flex_none()
                .mx(px(ROW_PADDING))
                .my(px(AGE_MARGIN))
                .w(gpui::px(inner))
                .text_center()
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(weight)
                .text_color(c(color))
                .child(text)
        };
        let mut body = div()
            .flex()
            .flex_col()
            .child(header)
            .child(centered(
                "Private by Design",
                title_font,
                FontWeight::SEMIBOLD,
                p.box_title_fg,
            ))
            .child(centered(
                "Voice messages turn into text right here, on your device.",
                text_font,
                FontWeight::NORMAL,
                p.window_fg,
            ))
            .child(div().flex_none().h(px(SKIP)));
        let features = [
            (
                FeatureIcon::One(Icon::MenuLock),
                "Fully Private",
                "Transcription is done on your device. Only an AI rewrite you choose, like \
                 Enhance, sends the text to Telegram.",
            ),
            (
                FeatureIcon::Automation,
                "Models by Telegram",
                "Custom speech-to-text AI models trained in-house by Telegram.",
            ),
            (
                FeatureIcon::One(Icon::MenuDownload),
                "Compact Languages",
                "Only 30 MB per language group. Keep only the ones you need.",
            ),
        ];
        for (glyph, title, about) in features {
            body = body.child(
                div()
                    .pl(px(ROW_PADDING))
                    .child(self.feature_entry(glyph, title, about, inner, window)),
            );
        }
        // `stakeBox`: one wide button, "👌 Understood".
        let [bl, bt, br, bb] = STAKE_PADDING;
        let over = self.hovered("speech-understood");
        let button_w = width - lg(bl) - lg(br);
        let understood = Self::track_hover(
            "speech-understood",
            div()
                .id("speech-understood")
                .relative()
                .w(gpui::px(button_w))
                .h(px(STAKE_BUTTON))
                .rounded(px(BUTTON_RADIUS))
                .overflow_hidden()
                .bg(c(if over {
                    p.active_button_bg_over
                } else {
                    p.active_button_bg
                }))
                .cursor_pointer()
                .children(self.ripple_layer(
                    "speech-understood",
                    button_w,
                    lg(STAKE_BUTTON),
                    p.active_button_bg_ripple,
                    false,
                ))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(STAKE_TEXT_TOP - 1.))
                        .flex()
                        .justify_center()
                        .items_center()
                        .child(icon(Icon::Understood, p.active_button_fg, window))
                        .child(div().w(px(4.)))
                        .child(Self::plain_text(
                            "Understood",
                            13.,
                            FontWeight::SEMIBOLD,
                            p.active_button_fg,
                        )),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        let left = this.dictation_box_left() + lg(bl);
                        this.press_button(
                            "speech-understood".into(),
                            (f32::from(e.position.x) - left, lg(STAKE_BUTTON) / 2.),
                        );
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
                .on_click(cx.listener(|this, _, _, cx| {
                    this.release_buttons();
                    this.layers.hide_layer();
                    cx.notify();
                })),
            cx,
        );
        body = body.child(
            div()
                .flex_none()
                .pl(px(bl))
                .pt(px(bt))
                .pb(px(bb))
                .child(understood),
        );
        // `boxTitleClose` at the top right.
        let close = self.icon_button(
            "speech-info-close",
            Icon::BoxButtonClose,
            (TITLE_HEIGHT_BOX, TITLE_HEIGHT_BOX),
            None,
            ((4., 4.), 40.),
            (p.box_title_close_fg, p.box_title_close_fg_over),
            window,
            cx,
            |this, _, _| this.layers.hide_layer(),
        );
        // Animated while shown, at 30 frames a second (the GPU is weak).
        crate::repaint::at(Instant::now() + std::time::Duration::from_millis(33));
        div()
            .id("layer-box")
            .occlude()
            .relative()
            .w(gpui::px(width))
            .flex()
            .flex_col()
            .bg(c(p.box_bg))
            .rounded(px(super::layers::BOX_RADIUS))
            .shadow(super::layers::box_shadow())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(body)
            .child(div().absolute().top_0().right_0().child(close))
            .into_any_element()
    }
}

/// An element id made from a string, kept for the whole run (one per language
/// row and button: a few dozen at most).
pub(super) fn static_id(id: String) -> &'static str {
    static IDS: std::sync::Mutex<Option<std::collections::HashSet<&'static str>>> =
        std::sync::Mutex::new(None);
    let mut ids = IDS.lock().unwrap_or_else(|e| e.into_inner());
    let ids = ids.get_or_insert_with(Default::default);
    if let Some(known) = ids.get(id.as_str()) {
        return known;
    }
    let leaked: &'static str = Box::leak(id.into_boxed_str());
    ids.insert(leaked);
    leaked
}

/// A feature's icon: one, or `settingsIconChatAutomation`'s three layers at
/// (2, 2) in 24 x 24.
#[derive(Clone, Copy)]
pub(super) enum FeatureIcon {
    One(Icon),
    Automation,
}

impl FeatureIcon {
    pub(super) fn render(self, color: tdr_theme::Color, window: &Window) -> gpui::Div {
        match self {
            FeatureIcon::One(glyph) => icon(glyph, color, window),
            FeatureIcon::Automation => {
                let layer = |glyph| {
                    div()
                        .absolute()
                        .left(px(2.))
                        .top(px(2.))
                        .child(icon(glyph, color, window))
                };
                div()
                    .relative()
                    .size(px(24.))
                    .child(layer(Icon::AiLetters))
                    .child(layer(Icon::AiStar1))
                    .child(layer(Icon::AiStar2))
            }
        }
    }
}

/// `PaintProgress`: the radio's ring with the arc of what is loaded, from the
/// top clockwise.
fn paint_progress(
    bounds: Bounds<Pixels>,
    ready: f32,
    ring: gpui::Rgba,
    arc: gpui::Rgba,
    window: &mut Window,
) {
    let line = lg(RADIO_LINE);
    let center = (
        f32::from(bounds.origin.x) + f32::from(bounds.size.width) / 2.,
        f32::from(bounds.origin.y) + f32::from(bounds.size.height) / 2.,
    );
    let radius = lg(RADIO) / 2. - line / 2.;
    window.paint_quad(gpui::quad(
        Bounds::new(
            gpui::point(
                gpui::px(center.0 - radius - line / 2.),
                gpui::px(center.1 - radius - line / 2.),
            ),
            gpui::size(gpui::px(2. * radius + line), gpui::px(2. * radius + line)),
        ),
        gpui::px(radius + line / 2.),
        gpui::transparent_black(),
        gpui::px(line),
        ring,
        gpui::BorderStyle::Solid,
    ));
    // Whole percents: the stroke images are cached per shape.
    let ready = (ready.clamp(0., 1.) * 100.).round() / 100.;
    if ready <= 0. {
        return;
    }
    let steps = (ready * 48.).ceil().max(2.) as usize;
    let points: Vec<(f32, f32)> = (0..=steps)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2
                + std::f32::consts::TAU * ready * i as f32 / steps as f32;
            (center.0 + radius * a.cos(), center.1 + radius * a.sin())
        })
        .collect();
    crate::vector::paint_strokes(
        &[&points],
        crate::vector::Stroke::new(line).cap(crate::vector::Cap::Round),
        arc,
        window,
    );
}

// ----- The header of "Private by Design" (`settings_dictation_header.cpp`) -----

/// `settingsDictationHeader*`.
const HEADER_HEIGHT: f32 = 168.;
const HEADER_FONT: f32 = 20.;
const BAR_WIDTH: f32 = 3.;
const BAR_STEP: f32 = 6.;
const BAR_MIN: f32 = 5.;
const BAR_MAX: f32 = 38.;
const BARS_FADE: f32 = 43.;
const BREAK_DISTANCE: f32 = 86.;
const GRAVITY_PULL: f32 = 16.;
const GRAVITY_REACH: f32 = 32.;
const TEXT_START: f32 = 30.;
/// `kSpeed`, `kButtonBreath`, `kMicScale`, `kTextFadeIn/Out`, `kTextOpacity`.
const SPEED: f32 = 48.;
const BUTTON_BREATH: f32 = 0.012;
const MIC_SCALE: f32 = 1.25;
const TEXT_FADE_IN: f32 = 0.17;
const TEXT_FADE_OUT: f32 = 0.62;
const TEXT_OPACITY: f32 = 0.85;
/// The button: `settingsDictationArt` grown by `settingsAgeVerifyIconPadding`.
const ART_PADDING: f32 = 16.;
const SAMPLE: &str = "Hey! Running ten minutes late, see you at the café near the station  ·  ";

#[derive(Clone, Copy)]
struct HeaderColors {
    accent: gpui::Rgba,
    bg: gpui::Rgba,
    /// `settingsDictationArt`'s `windowFgActive`.
    art: tdr_theme::Color,
}

/// `Noise`: a stable pseudo-random value in 0..1 for (a, b, salt).
fn noise(a: i64, b: i64, salt: i64) -> f32 {
    let mut x = (a as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (b as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ (salt as u64).wrapping_mul(0x1656_67b1_9e37_79f9)
        ^ 0x5eec4;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^= x >> 33;
    (x % (1 << 24)) as f32 / (1 << 24) as f32
}

/// `GenerateLevels`: syllables of loud bars between short pauses.
fn levels() -> &'static [f32] {
    static LEVELS: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    LEVELS.get_or_init(|| {
        let mut result = Vec::new();
        let mut n = 0i64;
        let mut random = |lo: f32, hi: f32| {
            n += 1;
            lo + (hi - lo) * noise(n, 7, 3)
        };
        while result.len() < 140 {
            let syllables = 1 + (random(0., 2.999) as usize);
            let loudness = random(0.55, 1.);
            for _ in 0..syllables {
                let length = 3 + (random(0., 3.999) as usize);
                let peak = loudness * random(0.7, 1.);
                for j in 0..length {
                    let shape = (std::f32::consts::PI * (j as f32 + 0.5) / length as f32)
                        .sin()
                        .powf(0.7);
                    let jitter = random(0.82, 1.18);
                    result.push((peak * shape * jitter).clamp(0.06, 1.));
                }
            }
            let pause = 1 + (random(0., 2.999) as usize);
            for _ in 0..pause {
                result.push(random(0.04, 0.12));
            }
        }
        result
    })
}

/// `Header::barHeight`.
fn bar_height(k: i64, x: f32, at: f32) -> f32 {
    let levels = levels();
    let count = levels.len() as i64;
    let loudness = levels[(((k % count) + count) % count) as usize];
    let frequency = 0.6 + 0.7 * noise(k, 0, 20);
    let pulse = 0.5 + 0.5 * (std::f32::consts::TAU * (frequency * at + noise(k, 0, 21))).sin();
    let ripple = 0.5 + 0.5 * (x * 0.04 - at * 3.).sin();
    let level = (loudness * (0.45 + 0.4 * pulse + 0.25 * ripple)).min(1.);
    BAR_MIN + (BAR_MAX - BAR_MIN) * level
}

/// `Gravity`: a bar's point pulled towards the button near it.
fn gravity((x, y): (f32, f32), time: f32) -> (f32, f32) {
    let distance = x.hypot(y).max(1.);
    let pull = (GRAVITY_PULL * 1.6)
        .min(GRAVITY_PULL * ((BREAK_DISTANCE - distance) / GRAVITY_REACH).exp());
    let closeness = pull / GRAVITY_PULL;
    let factor = pull.min(distance - 24.) / distance;
    let bow = 4.5 * closeness * (1. - y * y / (24. * 24.)).max(0.);
    let squeeze = 0.12 * closeness.min(1.) * y;
    let wave = 0.5 * closeness * closeness * (y * 0.18 - time * 9.).sin();
    (x * (1. - factor) + bow + wave, y * (1. - factor) - squeeze)
}

fn with_alpha(color: gpui::Rgba, a: f32) -> gpui::Rgba {
    gpui::Rgba {
        a: color.a * a,
        ..color
    }
}

/// `Header::paintEvent` without the dust and sparks: the voice's bars come
/// from the left into the button and the text tape leaves it to the right.
fn paint_header(
    bounds: Bounds<Pixels>,
    time: f32,
    colors: HeaderColors,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let (ox, oy) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let s = lg(1.);
    let (cx0, cy0) = (ox + (w / 2.).floor(), oy + (h / 2.).floor());
    let rect = |x: f32, y: f32, rw: f32, rh: f32| {
        Bounds::new(
            gpui::point(gpui::px(x), gpui::px(y)),
            gpui::size(gpui::px(rw), gpui::px(rh)),
        )
    };
    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        // `paintBars`, in style units around the center.
        let shift = time * SPEED;
        let left = -(w / 2.) / s;
        let break_x = -BREAK_DISTANCE;
        let first = (shift / BAR_STEP).floor() as i64 + 1;
        let last = ((break_x - left + shift + BAR_WIDTH) / BAR_STEP).floor() as i64;
        for k in first..=last {
            let x = break_x + shift - k as f32 * BAR_STEP;
            let bar = bar_height(k, x, time);
            let half = ((bar - BAR_WIDTH) / 2.).max(0.);
            let line_x = x + BAR_WIDTH / 2.;
            let top = gravity((line_x, -half), time);
            let bottom = gravity((line_x, half), time);
            let mid_x = (top.0 + bottom.0) / 2.;
            let length = (bottom.1 - top.1).abs() + BAR_WIDTH;
            window.paint_quad(gpui::quad(
                rect(
                    cx0 + (mid_x - BAR_WIDTH / 2.) * s,
                    cy0 + (top.1.min(bottom.1) - BAR_WIDTH / 2.) * s,
                    BAR_WIDTH * s,
                    length * s,
                ),
                gpui::px(BAR_WIDTH * s / 2.),
                colors.accent,
                gpui::px(0.),
                gpui::transparent_black(),
                gpui::BorderStyle::Solid,
            ));
        }
        // `paintText`: the tape moving right from the button.
        let font = scale::font(HEADER_FONT);
        let text_left = cx0 + TEXT_START * s;
        let text_top = oy + ((h - font.height) / 2.).floor();
        let run = gpui::TextRun {
            len: SAMPLE.len(),
            font: gpui::font(super::FONT_FAMILY),
            color: with_alpha(colors.accent, TEXT_OPACITY).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(SAMPLE.into(), font.size, &[run], None);
        let advance = f32::from(line.width);
        let text_rect = rect(text_left, text_top, ox + w - text_left, font.height);
        if advance > 0. {
            let offset = (time * SPEED * s).rem_euclid(advance);
            window.with_content_mask(Some(gpui::ContentMask { bounds: text_rect }), |window| {
                let mut x = text_left + offset - advance;
                while x < ox + w {
                    let _ = line.paint(
                        gpui::point(gpui::px(x), gpui::px(text_top)),
                        font.line_height(),
                        window,
                        cx,
                    );
                    x += advance;
                }
            });
        }
        // The fades over the bars' left end and the tape's ends.
        let clear = with_alpha(colors.bg, 0.);
        let band = (BAR_MAX / 2. + BAR_WIDTH) * s;
        let fade = |window: &mut Window, b: Bounds<Pixels>, from: gpui::Rgba, to: gpui::Rgba| {
            window.paint_quad(gpui::fill(
                b,
                gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(from, 0.),
                    gpui::linear_color_stop(to, 1.),
                ),
            ));
        };
        fade(
            window,
            rect(ox, cy0 - band, BARS_FADE * s, 2. * band),
            colors.bg,
            clear,
        );
        let tw = f32::from(text_rect.size.width);
        fade(
            window,
            rect(text_left, text_top, tw * TEXT_FADE_IN, font.height),
            colors.bg,
            clear,
        );
        fade(
            window,
            rect(
                text_left + tw * TEXT_FADE_OUT,
                text_top,
                tw * (1. - TEXT_FADE_OUT) + 1.,
                font.height,
            ),
            clear,
            colors.bg,
        );
        // `paintButton`: the blobs, the breathing circle and the microphone.
        let art = crate::icons::style_size(Icon::RecordFilled);
        let scale = 1. + BUTTON_BREATH * (std::f32::consts::PI * time).sin();
        let radius = (art.0 + 2. * ART_PADDING) * scale / 2. * s;
        for (k, (grow, alpha)) in [(1.42, 0.12), (1.22, 0.22)].into_iter().enumerate() {
            let wobble = 1. + 0.03 * (time * (1.7 + k as f32 * 0.6) + k as f32).sin();
            let r = radius * grow * wobble;
            window.paint_quad(gpui::quad(
                rect(cx0 - r, cy0 - r, 2. * r, 2. * r),
                gpui::px(r),
                with_alpha(colors.accent, alpha),
                gpui::px(0.),
                gpui::transparent_black(),
                gpui::BorderStyle::Solid,
            ));
        }
        window.paint_quad(gpui::quad(
            rect(cx0 - radius, cy0 - radius, 2. * radius, 2. * radius),
            gpui::px(radius),
            colors.accent,
            gpui::px(0.),
            gpui::transparent_black(),
            gpui::BorderStyle::Solid,
        ));
        let mic = MIC_SCALE * scale;
        if let Some((image, iw, ih, pad)) =
            crate::icons::tinted_image(Icon::RecordFilled, colors.art, window.scale_factor())
        {
            let (iw, ih, pad) = (iw * mic, ih * mic, pad * mic);
            let _ = window.paint_image(
                rect(
                    cx0 - iw / 2. - pad,
                    cy0 - ih / 2. - pad,
                    iw + 2. * pad,
                    ih + 2. * pad,
                ),
                gpui::Corners::default(),
                image,
                0,
                false,
            );
        }
    });
}
