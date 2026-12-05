//! "Speakers and Camera" (`Settings::Calls`, `BuildCallsSectionContent`): the
//! devices, the microphone's level, the calls' own devices, the camera and the
//! other settings. The devices are chosen in `ChooseMediaDeviceBox`, the
//! microphone's level and the camera's picture show (`ui/devices.rs`);
//! "Transcription" opens the Transcription box. The calls' own devices and
//! the toggles are shown as tdesktop shows them by default (docs/BACKLOG.md).

use gpui::{Context, FontWeight, ParentElement, Styled, Window, div};
use tdr_devices::Kind;

use super::devices::LEVEL_LINES;
use super::settings::{Lead, SKIP};
use super::{MainView, c, text_width};
use crate::icons::Icon;
use crate::scale::{self, lg, px};

/// `settingsLevelMeterPadding`, `defaultLevelMeter`.
const LEVEL_PADDING: [f32; 4] = [22., 10., 20., 10.];
const LEVEL_HEIGHT: f32 = 18.;
const LEVEL_LINE: f32 = 3.;
const LEVEL_SPACING: f32 = 5.;
/// `settingsButton.padding` (left, top), `settingsPremiumNewBadgePadding`.
const BUTTON_TEXT: (f32, f32) = (60., 10.);
const BADGE_PADDING: [f32; 4] = [4., 1., 4., 1.];
/// `Ui::NewBadge::AddAfterButtonText` for "Transcription": shown until two
/// months after its first release (2026-12-03).
const TRANSCRIPTION_BADGE_UNTIL: (i32, u32, u32) = (2027, 2, 3);

impl MainView {
    /// `Ui::LevelMeter` (`defaultLevelMeter`: 44 lines, the first `lit` of
    /// them active).
    fn level_meter(&self, width: f32, lit: usize) -> gpui::Div {
        let p = self.palette();
        let [l, t, r, b] = LEVEL_PADDING;
        let total = LEVEL_LINES as f32 * LEVEL_LINE + (LEVEL_LINES - 1) as f32 * LEVEL_SPACING;
        let inner = width - lg(l) - lg(r);
        let left = ((inner - lg(total)) / 2.).floor().max(0.);
        let mut lines = div().relative().h(px(LEVEL_HEIGHT)).w(gpui::px(inner));
        for i in 0..LEVEL_LINES {
            lines = lines.child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(left + lg(i as f32 * (LEVEL_LINE + LEVEL_SPACING))))
                    .w(px(LEVEL_LINE))
                    .h(px(LEVEL_HEIGHT))
                    .rounded(px(LEVEL_LINE / 2.))
                    .bg(c(if i < lit {
                        p.media_player_active_fg
                    } else {
                        p.media_player_inactive_fg
                    })),
            );
        }
        div()
            .flex_none()
            .pl(px(l))
            .pt(px(t))
            .pr(px(r))
            .pb(px(b))
            .child(lines)
    }

    /// `Ui::NewBadge::CreateNewBadge` after a `settingsButton` row's text.
    fn new_badge_after(&self, text: &str, window: &Window) -> Option<gpui::Div> {
        let (y, m, d) = TRANSCRIPTION_BADGE_UNTIL;
        let until = chrono::NaiveDate::from_ymd_opt(y, m, d)?;
        if chrono::Local::now().date_naive() >= until {
            return None;
        }
        let p = self.palette();
        let font = scale::font(14.);
        let badge_font = scale::font(10.);
        let space = text_width(window, "a a", 14., FontWeight::NORMAL)
            - text_width(window, "aa", 14., FontWeight::NORMAL);
        let left = lg(BUTTON_TEXT.0) + text_width(window, text, 14., FontWeight::NORMAL) + space;
        let [bl, bt, br, bb] = BADGE_PADDING;
        let top = lg(BUTTON_TEXT.1) + font.ascent - badge_font.ascent - lg(bt);
        Some(
            div()
                .absolute()
                .left(gpui::px(left.round()))
                .top(gpui::px(top.round()))
                .pl(px(bl))
                .pt(px(bt))
                .pr(px(br))
                .pb(px(bb))
                .rounded(px(bl))
                .bg(c(p.window_bg_active))
                .text_size(badge_font.size)
                .line_height(badge_font.line_height())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(p.window_fg_active))
                .child("NEW"),
        )
    }

    /// The page's content, `width` wide.
    pub(super) fn calls_content(
        &self,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        self.devices_shown(cx);
        let skip = || div().flex_none().h(px(SKIP));
        let row = |this: &Self,
                   id: &'static str,
                   text: &'static str,
                   label: Option<String>,
                   toggle: Option<bool>,
                   cx: &mut Context<Self>| {
            this.settings_row(id, Lead::None, text, label, toggle, width, window, cx)
        };
        let mut content = div()
            .flex()
            .flex_col()
            // `BuildOutputSection`.
            .child(skip())
            .child(self.subsection_title("Speakers and headphones"))
            .child(row(
                self,
                "calls-output",
                "Output device",
                Some(self.device_label(Kind::Playback)),
                None,
                cx,
            ))
            // `BuildInputSection`.
            .child(skip())
            .child(self.settings_divider())
            .child(skip())
            .child(self.subsection_title("Microphone"))
            .child(row(
                self,
                "calls-input",
                "Input device",
                Some(self.device_label(Kind::Capture)),
                None,
                cx,
            ))
            .child(self.level_meter(width, self.level_lit()))
            // `BuildCallDevicesSection`.
            .child(skip())
            .child(self.settings_divider())
            .child(skip())
            .child(self.subsection_title("Calls and video chats"))
            .child(row(
                self,
                "calls-same-devices",
                "Use the same devices for calls",
                None,
                Some(true),
                cx,
            ));
        // `BuildCameraSection`: only with a camera.
        if self.has_camera() {
            content = content
                .child(skip())
                .child(self.settings_divider())
                .child(skip())
                .child(self.subsection_title("Camera"))
                .child(row(
                    self,
                    "calls-camera",
                    "Input device",
                    Some(self.device_label(Kind::Camera)),
                    None,
                    cx,
                ))
                .children(self.camera_preview(width));
        }
        content = content
            // `BuildOtherSection`.
            .child(skip())
            .child(self.settings_divider())
            .child(skip())
            .child(self.subsection_title("Other settings"));
        if crate::speech::supported() {
            let text = "Transcription";
            content = content.child(
                self.settings_row(
                    "calls-transcription",
                    Lead::Icon(Icon::Dictation),
                    text,
                    None,
                    None,
                    width,
                    window,
                    cx,
                )
                .children(self.new_badge_after(text, window)),
            );
        }
        content
            .child(row(
                self,
                "calls-accept",
                "Accept calls on this device",
                None,
                Some(true),
                cx,
            ))
            .child(row(
                self,
                "calls-system-prefs",
                "Open system sound preferences",
                None,
                None,
                cx,
            ))
            .child(skip())
    }
}
