//! `Ui::GlareTooltip`: the name of the collectible in a person's emoji status,
//! over it for a while after the profile is opened, with a light running over it.

use std::time::Instant;

use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, Rgba, Styled, Window, canvas, div};
use resvg::tiny_skia::{
    self, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, SpreadMode, Stroke,
    Transform,
};

use super::header::TITLE_TOP;
use crate::anim;
use crate::bridge::profile::ProfileKey;
use crate::scale::{self, lg, px};
use crate::ui::{MainView, c, text_width, text_width_emoji};

/// `kWaitBeforeGiftBadge`, `kGiftBadgeGlares`.
const WAIT: f32 = 1000.;
const GLARES: f32 = 3.;
const PAUSE: f32 = 1000.;
const PER_GLARE: f32 = 320.;
/// `defaultImportantTooltip.duration`, `shift`, `arrow`.
const FADE: f32 = 200.;
const SHIFT: f32 = 12.;
const ARROW: f32 = 5.;
const PADDING: (f32, f32, f32) = (8., 2., 3.);
const FONT: f32 = 11.;
const MARGIN: f32 = 8.;

/// How visible it is `ms` after the opening and where the light is (its left edge
/// from the pill's), for a pill of `w` x `h`.
fn state(ms: f32, w: f32, h: f32) -> Option<(f32, Option<f32>)> {
    let glare = 3. * h;
    let slide = (w + glare) * PER_GLARE / glare;
    let period = slide + PAUSE;
    let ms = ms - WAIT;
    let end = GLARES * period - 1.5 * FADE;
    if ms < 0. || ms > end + FADE {
        return None;
    }
    let shown = (ms / FADE).min((end + FADE - ms) / FADE).clamp(0., 1.);
    let at = ms % period;
    let light = (at < slide).then(|| at / slide * (w + glare) - glare);
    Some((shown, light))
}

fn draw(
    (w, h): (f32, f32),
    arrow_at: f32,
    light: Option<f32>,
    (edge, center, rim): (Rgba, Rgba, Rgba),
    k: f32,
) -> Option<Pixmap> {
    let line = k.max(1.);
    let pad = 2. * line;
    let arrow = ARROW * k;
    let mut out = Pixmap::new(
        (w + 2. * pad).ceil() as u32,
        (h + arrow + 2. * pad).ceil() as u32,
    )?;
    let r = h / 2.;
    let c4 = 0.552_284_8 * r;
    let mut pb = PathBuilder::new();
    let (l, t, right, b) = (pad, pad, pad + w, pad + h);
    pb.move_to(l + r, t);
    pb.line_to(right - r, t);
    pb.cubic_to(right - r + c4, t, right, t + r - c4, right, t + r);
    pb.cubic_to(right, b - r + c4, right - r + c4, b, right - r, b);
    let x = pad + arrow_at;
    if x - arrow > l + r && x + arrow < right - r {
        pb.line_to(x + arrow, b);
        pb.line_to(x, b + arrow);
        pb.line_to(x - arrow, b);
    }
    pb.line_to(l + r, b);
    pb.cubic_to(l + r - c4, b, l, b - r + c4, l, b - r);
    pb.cubic_to(l, t + r - c4, l + r - c4, t, l + r, t);
    pb.close();
    let path = pb.finish()?;
    let color = |v: Rgba, a: f32| {
        tiny_skia::Color::from_rgba(v.r, v.g, v.b, a).unwrap_or(tiny_skia::Color::BLACK)
    };
    let across = |from: f32, side, middle| {
        LinearGradient::new(
            tiny_skia::Point::from_xy(pad + from, 0.),
            tiny_skia::Point::from_xy(pad + from + 3. * h, 0.),
            vec![
                GradientStop::new(0., side),
                GradientStop::new(0.5, middle),
                GradientStop::new(1., side),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
    };
    let mut paint = Paint {
        anti_alias: true,
        ..Default::default()
    };
    paint.set_color(color(edge, 1.));
    if let Some(shader) = light.and_then(|x| across(x, color(edge, 1.), color(center, 1.))) {
        paint.shader = shader;
    }
    out.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    if let Some(shader) = light.and_then(|x| across(x, color(rim, 0.), color(rim, 1.))) {
        paint.shader = shader;
        let stroke = Stroke {
            width: line,
            ..Default::default()
        };
        out.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
    Some(out)
}

impl MainView {
    /// The plate over the status after the name (`TopBar::setupUniqueBadgeTooltip`).
    pub(super) fn badge_tip(
        &self,
        key: ProfileKey,
        name: &str,
        width: f32,
        t: f32,
        window: &Window,
    ) -> Option<AnyElement> {
        let view = self.info.views.get(&key).filter(|_| key.topic.is_none())?;
        let worn = view.info.collectible.as_ref()?;
        let since = match self.info.tip.get() {
            Some((k, id, at)) if k == key && id == worn.id => at,
            _ => {
                let now = Instant::now();
                self.info.tip.set(Some((key, worn.id, now)));
                now
            }
        };
        let ms = since.elapsed().as_secs_f32() * 1000.;
        let font = scale::font(FONT);
        let text_w = text_width(window, &worn.title, FONT, FontWeight::SEMIBOLD).ceil();
        let w = text_w + 2. * lg(PADDING.0);
        let h = f32::from(font.line_height()) + lg(PADDING.1 + PADDING.2);
        if ms < WAIT {
            crate::repaint::after_ms((WAIT - ms) as u64 + 1);
            return None;
        }
        let (shown, light) = state(ms, w, h)?;
        let busy = shown < 1. || light.is_some();
        crate::repaint::after_ms(if busy { 16 } else { 60 });
        let opacity = shown * t;
        if opacity <= 0. {
            return None;
        }
        let shift = lg(SHIFT) * (1. - anim::ease_in_circ(shown));

        // The badge is the last thing of the centered name.
        let badge = view.item.badge;
        let badge_w = self.badge_width(badge, window);
        let verified = (self.verification(view.item.verification, false, 2.)).map_or(0., |v| v.1);
        let name_w = text_width_emoji(window, name, 14., FontWeight::SEMIBOLD).ceil();
        let end = ((width + verified + name_w + badge_w) / 2.).min(width - lg(18.));
        let middle = end - crate::custom_emoji::size_normal() as f32 / scale::get() / 2. - lg(2.);
        let left = (middle - w / 2.)
            .clamp(lg(MARGIN), (width - lg(MARGIN) - w).max(lg(MARGIN)))
            .round();
        let top = (lg(TITLE_TOP) - h - lg(ARROW) - lg(1.) - shift).round();
        let k = scale::get();
        let rgb = |v: u32| c(tdr_theme::Color(v << 8 | 0xff));
        let colors = (rgb(worn.edge), rgb(worn.center), rgb(worn.text));
        let arrow_at = (middle - left) * k;
        let unit = lg(1.) * k;
        Some(
            div()
                .absolute()
                .left(gpui::px(left))
                .top(gpui::px(top))
                .w(gpui::px(w))
                .h(gpui::px(h))
                .opacity(opacity)
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let pad = 2. * unit.max(1.);
                            let light = light.map(|v| v * k);
                            if let Some(image) = draw((w * k, h * k), arrow_at, light, colors, unit)
                            {
                                let at = (
                                    (f32::from(bounds.origin.x) * k - pad).round(),
                                    (f32::from(bounds.origin.y) * k - pad).round(),
                                );
                                crate::vector::paint_animated("gift-tip", at, &image, window);
                            }
                        },
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(PADDING.1))
                        .w_full()
                        .flex()
                        .justify_center()
                        .whitespace_nowrap()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(gpui::white())
                        .child(worn.title.clone()),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_shines_and_goes() {
        assert_eq!(state(500., 100., 20.), None);
        let (shown, light) = state(WAIT + 100., 100., 20.).unwrap();
        assert!(shown > 0. && shown < 1. && light.is_some());
        // Between the lights.
        let (shown, light) = state(WAIT + 1000., 100., 20.).unwrap();
        assert_eq!((shown, light), (1., None));
        assert_eq!(state(WAIT + 20_000., 100., 20.), None);
    }
}
