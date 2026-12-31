//! Toasts (`Ui::Toast` with `st::defaultToast`): a dark rounded plate with a line of
//! text in the middle of the window, optionally with an animated icon on its left
//! ("Text copied to clipboard." with `toast/copy`). It fades in, stays 1.5 s and
//! fades out.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use gpui::{
    AnyElement, Corners, FontWeight, IntoElement, ParentElement, RenderImage, SharedString, Styled,
    TextRun, Window, canvas, div, font, size,
};
use tdr_theme::{Color, Palette};

use crate::scale::{self, lg, px};

// widgets.style: defaultToast.
const PADDING: [f32; 4] = [19., 13., 19., 12.];
const MAX_WIDTH: f32 = 480.;
const MARGIN: f32 = 13.;
const RADIUS: f32 = 8.;
const FADE_IN_MS: f32 = 200.;
const FADE_OUT_MS: f32 = 1000.;
/// `Ui::Toast::kDefaultDuration`.
const DURATION_MS: f32 = 1500.;
// chat_helpers.style: toastLottieIconSize; widgets.style: defaultToastIconPadding.
const ICON_SIZE: f32 = 20.;
const ICON_PADDING: [f32; 4] = [12., 2., 12., 2.];
const FONT_SIZE: f32 = 13.;
const LOTTIE_FPS: f32 = 60.;
/// `historyInfoToast`: its padding, the icon's place, the time.
const INFO_ICON: f32 = 24.;
const INFO_LEFT: f32 = 13.;
const INFO_SKIP: f32 = 14.;
const INFO_MS: f32 = 3000.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToastIcon {
    /// `toast/copy`.
    Copy,
}

/// `boxWideWidth`: a wide toast's width (`windowArchiveToast`).
const WIDE_WIDTH: f32 = 364.;

#[derive(Clone, Debug)]
pub struct Toast {
    /// At the top of the messages with an "i" (`historyInfoToast`).
    top: bool,
    text: SharedString,
    icon: Option<ToastIcon>,
    shown: Instant,
    duration_ms: f32,
    /// `boxWideWidth` wide, its lines wrapped.
    wide: bool,
    /// Bold ranges of a wide toast's text.
    bold: Vec<std::ops::Range<usize>>,
    /// A wide toast's link (`mediaviewTextLinkFg`): it opens Telegram
    /// Premium (`ShowPremiumPromoToast`, the trial toasts' filter).
    link: Option<std::ops::Range<usize>>,
    /// `Toast::Config::title`: a semibold line over the text.
    title: Option<SharedString>,
    /// `MakeCustomEmojiToastIcon`: a custom emoji at the left.
    emoji: Option<i64>,
}

impl Toast {
    pub fn new(text: impl Into<SharedString>, icon: Option<ToastIcon>) -> Self {
        Self {
            top: false,
            text: text.into(),
            icon,
            shown: Instant::now(),
            duration_ms: DURATION_MS,
            wide: false,
            bold: Vec::new(),
            link: None,
            title: None,
            emoji: None,
        }
    }

    /// `InfoTooltip`: about something in the messages.
    pub fn info(text: impl Into<SharedString>) -> Self {
        Self {
            top: true,
            duration_ms: INFO_MS,
            ..Self::new(text, None)
        }
    }

    pub fn at_top(&self) -> bool {
        self.top
    }

    /// A title over the text with a custom emoji at the left
    /// (`ShowToneToast`: `aiComposeToneToastIconSize`, 4 s).
    pub fn titled(
        title: impl Into<SharedString>,
        text: impl Into<SharedString>,
        emoji: Option<i64>,
        duration_ms: f32,
    ) -> Self {
        Self {
            title: Some(title.into()),
            emoji: emoji.filter(|&id| id != 0),
            duration_ms,
            ..Self::new(text, None)
        }
    }

    /// A wide toast of several lines, shown for `duration_ms`.
    pub fn wide(text: impl Into<SharedString>, duration_ms: f32) -> Self {
        Self {
            duration_ms,
            wide: true,
            ..Self::new(text, None)
        }
    }

    /// A wide toast with bold parts and a link (byte ranges of `text`).
    pub fn rich(
        text: impl Into<SharedString>,
        bold: Vec<std::ops::Range<usize>>,
        link: Option<std::ops::Range<usize>>,
        duration_ms: f32,
    ) -> Self {
        Self {
            bold,
            link,
            ..Self::wide(text, duration_ms)
        }
    }

    /// How much it is shown (0..1), `None` once it is gone.
    pub fn level(&self) -> Option<f32> {
        let ms = self.shown.elapsed().as_secs_f32() * 1000.;
        if ms < FADE_IN_MS {
            Some(ms / FADE_IN_MS)
        } else if ms < self.duration_ms {
            Some(1.)
        } else if ms < self.duration_ms + FADE_OUT_MS {
            Some(1. - (ms - self.duration_ms) / FADE_OUT_MS)
        } else {
            None
        }
    }
}

type Frames = HashMap<(ToastIcon, u32, u32), (Arc<RenderImage>, usize)>;
static FRAMES: LazyLock<Mutex<Frames>> = LazyLock::new(Default::default);

/// Every frame of the icon's animation, tinted.
fn icon_frames(
    icon: ToastIcon,
    color: Color,
    scale_factor: f32,
) -> Option<(Arc<RenderImage>, usize)> {
    let key = (icon, color.rgba(), scale_factor.to_bits());
    if let Some(f) = FRAMES.lock().unwrap().get(&key) {
        return Some(f.clone());
    }
    let bytes: &[u8] = match icon {
        ToastIcon::Copy => include_bytes!("../../../assets/tdesktop-animations/toast__copy.tgs"),
    };
    let animation = crate::lottie::Animation::from_tgs(bytes)?;
    let side = scale::device(ICON_SIZE).max(1.) as u32;
    let rgba = color.rgba();
    let (r, g, b, a) = (
        (rgba >> 24) as u8,
        (rgba >> 16) as u8,
        (rgba >> 8) as u8,
        (rgba & 0xff) as f32 / 255.,
    );
    let frames: Vec<image::Frame> = (0..animation.frames)
        .map(|f| {
            let coverage = animation.render(f as f64, side);
            let mut img = image::RgbaImage::new(side, side);
            for (px, c) in img.pixels_mut().zip(coverage) {
                px.0 = [b, g, r, (c as f32 * a).round() as u8];
            }
            image::Frame::new(img)
        })
        .collect();
    let count = frames.len();
    let out = (
        Arc::new(RenderImage::new(smallvec::SmallVec::from_vec(frames))),
        count,
    );
    FRAMES.lock().unwrap().insert(key, out.clone());
    Some(out)
}

fn text_width(window: &Window, text: &str) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: font("Open Sans"),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .layout_line(text, scale::font(FONT_SIZE).size, &[run], None)
            .width,
    )
}

/// The toast over an area `area_width` x `area_height` at (`left`, `top`): its
/// middle (`Widget::updateGeometry` with no slide side). `on_link` runs when
/// its link is clicked.
#[allow(clippy::too_many_arguments)]
pub fn render(
    toast: &Toast,
    p: &Palette,
    left: f32,
    top: f32,
    area_width: f32,
    area_height: f32,
    on_link: impl Fn(&mut Window, &mut gpui::App) + 'static,
    window: &mut Window,
) -> Option<AnyElement> {
    let level = toast.level()?;
    let f = scale::font(FONT_SIZE);
    let [pl, pt, pr, pb] = PADDING.map(lg);
    if toast.wide {
        // Its lines wrap in the fixed width; the plate sits in the middle.
        let width = lg(WIDE_WIDTH).min(area_width - 2. * lg(MARGIN)).max(0.);
        window.request_animation_frame();
        return Some(
            div()
                .absolute()
                .left(gpui::px(left))
                .top(gpui::px(top))
                .w(gpui::px(area_width))
                .h(gpui::px(area_height))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(gpui::px(width))
                        .pl(gpui::px(pl))
                        .pr(gpui::px(pr))
                        .pt(gpui::px(pt))
                        .pb(gpui::px(pb))
                        .opacity(level)
                        .rounded(px(RADIUS))
                        .bg(gpui::rgba(p.toast_bg.rgba()))
                        .text_color(gpui::rgba(p.toast_fg.rgba()))
                        .text_size(f.size)
                        .line_height(f.line_height())
                        .font_weight(FontWeight::NORMAL)
                        .flex()
                        .flex_col()
                        .children(wide_text(toast, p, on_link)),
                )
                .into_any_element(),
        );
    }
    if let Some(title) = &toast.title {
        return Some(render_titled(
            toast,
            title,
            p,
            (left, top, area_width, area_height),
            level,
            window,
        ));
    }
    let icon = toast
        .icon
        .and_then(|i| icon_frames(i, p.toast_fg, window.scale_factor()));
    let icon_full = if icon.is_some() {
        lg(ICON_PADDING[0]) + lg(ICON_SIZE) + lg(ICON_PADDING[2])
    } else {
        0.
    };
    let left_pad = if toast.top {
        lg(INFO_LEFT) + lg(INFO_ICON) + lg(INFO_SKIP)
    } else if icon.is_some() {
        icon_full
    } else {
        pl
    };
    // A pixel more than measured: the layout snaps the text's box to device
    // pixels, and a box a fraction narrower than the line cuts its last
    // letter into an ellipsis.
    let natural = left_pad + text_width(window, &toast.text).ceil() + 1. + pr;
    let width = natural
        .min(lg(MAX_WIDTH))
        .min(area_width - 2. * lg(MARGIN))
        .max(0.);
    let mut height = pt + f.height + pb;
    if icon.is_some() {
        height = height.max(lg(ICON_PADDING[1]) + lg(ICON_SIZE) + lg(ICON_PADDING[3]));
    }
    let x = left + ((area_width - width) / 2.).floor();
    // It slides from the top's edge.
    let y = if toast.top {
        top + (lg(MARGIN) * level).round()
    } else {
        top + ((area_height - height) / 2.).floor()
    };
    let info = toast.top.then(|| {
        div()
            .absolute()
            .left(px(INFO_LEFT))
            .top(gpui::px(((height - lg(INFO_ICON)) / 2.).floor()))
            .child(crate::icons::icon(
                crate::icons::Icon::ToastInfo,
                p.toast_fg,
                window,
            ))
    });
    let elapsed = toast.shown.elapsed().as_secs_f32();
    let icon_el = icon.map(|(image, count)| {
        let frame = ((elapsed * LOTTIE_FPS) as usize).min(count.saturating_sub(1));
        let side = lg(ICON_SIZE);
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let _ = window.paint_image(
                    gpui::Bounds::new(bounds.origin, size(gpui::px(side), gpui::px(side))),
                    Corners::default(),
                    image.clone(),
                    frame,
                    false,
                );
                if frame + 1 < count {
                    window.request_animation_frame();
                }
            },
        )
        .absolute()
        .left(px(ICON_PADDING[0]))
        .top(gpui::px(((height - side) / 2.).floor()))
        .w(gpui::px(side))
        .h(gpui::px(side))
    });
    window.request_animation_frame();
    Some(
        div()
            .absolute()
            .left(gpui::px(x))
            .top(gpui::px(y))
            .w(gpui::px(width))
            .h(gpui::px(height))
            .opacity(level)
            .rounded(px(RADIUS))
            .bg(gpui::rgba(p.toast_bg.rgba()))
            .text_color(gpui::rgba(p.toast_fg.rgba()))
            .text_size(f.size)
            .line_height(f.line_height())
            .font_weight(FontWeight::NORMAL)
            .children(icon_el)
            .children(info)
            .child(
                div()
                    .absolute()
                    .left(gpui::px(left_pad))
                    .top(gpui::px(((height - f.height) / 2.).floor()))
                    .w(gpui::px((width - left_pad - pr).max(0.)))
                    .h(f.line_height())
                    .overflow_hidden()
                    .child(crate::one_line::one_line(toast.text.to_string())),
            )
            .into_any_element(),
    )
}

/// `aiComposeToneToastIconSize` / `aiComposeToneToastIconPadding`.
const EMOJI_SIZE: f32 = 32.;
const EMOJI_PADDING: [f32; 4] = [12., 6., 12., 6.];

/// A toast with a title line (semibold) over its text, and a custom emoji.
fn render_titled(
    toast: &Toast,
    title: &SharedString,
    p: &Palette,
    (left, top, area_width, area_height): (f32, f32, f32, f32),
    level: f32,
    window: &mut Window,
) -> AnyElement {
    let f = scale::font(FONT_SIZE);
    let [pl, pt, pr, pb] = PADDING.map(lg);
    let left_pad = if toast.emoji.is_some() {
        lg(EMOJI_PADDING[0]) + lg(EMOJI_SIZE) + lg(EMOJI_PADDING[2])
    } else {
        pl
    };
    let bold_w = {
        let run = TextRun {
            len: title.len(),
            font: gpui::Font {
                weight: FontWeight::SEMIBOLD,
                ..font("Open Sans")
            },
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(
            window
                .text_system()
                .layout_line(title, f.size, &[run], None)
                .width,
        )
    };
    let text_w = bold_w.max(text_width(window, &toast.text)).ceil() + 1.;
    let width = (left_pad + text_w + pr)
        .min(lg(MAX_WIDTH))
        .min(area_width - 2. * lg(MARGIN))
        .max(0.);
    let line_h = f32::from(f.line_height());
    let height =
        (pt + 2. * line_h + pb).max(lg(EMOJI_PADDING[1]) + lg(EMOJI_SIZE) + lg(EMOJI_PADDING[3]));
    let x = left + ((area_width - width) / 2.).floor();
    let y = top + ((area_height - height) / 2.).floor();
    let fg = gpui::Hsla::from(gpui::rgba(p.toast_fg.rgba()));
    let emoji = toast.emoji.map(|id| {
        let side = lg(EMOJI_SIZE);
        let device = scale::device(EMOJI_SIZE).max(1.) as u32;
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                crate::custom_emoji::paint(id, bounds.origin, device, fg, window);
            },
        )
        .absolute()
        .left(px(EMOJI_PADDING[0]))
        .top(gpui::px(((height - side) / 2.).floor()))
        .w(gpui::px(side))
        .h(gpui::px(side))
    });
    let mut bold_fg = fg;
    bold_fg.a = (bold_fg.a - 1. / 512.).max(0.);
    window.request_animation_frame();
    div()
        .absolute()
        .left(gpui::px(x))
        .top(gpui::px(y))
        .w(gpui::px(width))
        .h(gpui::px(height))
        .opacity(level)
        .rounded(px(RADIUS))
        .bg(gpui::rgba(p.toast_bg.rgba()))
        .text_color(fg)
        .text_size(f.size)
        .line_height(f.line_height())
        .font_weight(FontWeight::NORMAL)
        .children(emoji)
        .child(
            div()
                .absolute()
                .left(gpui::px(left_pad))
                .top(gpui::px(((height - 2. * line_h) / 2.).floor()))
                .w(gpui::px((width - left_pad - pr).max(0.)))
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .h(f.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(bold_fg)
                        .child(crate::one_line::one_line(title.to_string())),
                )
                .child(
                    div()
                        .h(f.line_height())
                        .child(crate::one_line::one_line(toast.text.to_string())),
                ),
        )
        .into_any_element()
}

/// A wide toast's lines; with bold parts or a link, one styled text (bold in
/// a color off by 1/512 of alpha: GPUI keeps a run's font while its color
/// stays, see `rich_text::separate_fonts`).
fn wide_text(
    toast: &Toast,
    p: &Palette,
    on_link: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> Vec<AnyElement> {
    if toast.bold.is_empty() && toast.link.is_none() {
        return toast
            .text
            .split('\n')
            .map(|line| div().w_full().child(line.to_string()).into_any_element())
            .collect();
    }
    let mut bold_fg = gpui::Hsla::from(gpui::rgba(p.toast_fg.rgba()));
    bold_fg.a = (bold_fg.a - 1. / 512.).max(0.);
    let link_fg = gpui::Hsla::from(gpui::rgba(p.mediaview_text_link_fg.rgba()));
    let inside = |b: &std::ops::Range<usize>, r: &std::ops::Range<usize>| {
        b.start <= r.start && r.end <= b.end
    };
    let mut highlights: Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> = toast
        .bold
        .iter()
        .filter(|b| toast.link.as_ref().is_none_or(|l| !inside(b, l)))
        .map(|r| {
            (
                r.clone(),
                gpui::HighlightStyle {
                    color: Some(bold_fg),
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..Default::default()
                },
            )
        })
        .collect();
    if let Some(r) = &toast.link {
        let bold = toast.bold.iter().any(|b| inside(b, r));
        highlights.push((
            r.clone(),
            gpui::HighlightStyle {
                color: Some(link_fg),
                font_weight: bold.then_some(FontWeight::SEMIBOLD),
                ..Default::default()
            },
        ));
    }
    highlights.sort_by_key(|(r, _)| r.start);
    let styled = gpui::StyledText::new(toast.text.clone()).with_highlights(highlights);
    let text = match toast.link.clone() {
        Some(link) => gpui::InteractiveText::new("toast-text", styled)
            .on_click(vec![link], move |_, window, cx| on_link(window, cx))
            .into_any_element(),
        None => styled.into_any_element(),
    };
    vec![div().w_full().child(text).into_any_element()]
}
