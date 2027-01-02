//! A voice message that can be played once (`ChatHelpers::ShowTTLMediaLayerWidget`): its
//! bubble in the middle of the window, the waveform burning down with sparks
//! (`Ui::VoiceOnceParticles`), what it means over it and a button to close it, which
//! stops the message.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Bounds, Context, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, RenderImage, StatefulInteractiveElement, Styled, Window, canvas, div,
    point, size,
};
use resvg::tiny_skia::{FillRule, LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform};
use tdr_theme::Color;

use super::PlayerLayer;
use crate::bridge::MessageItem;
use crate::bridge::player::Place;
use crate::player::document;
use crate::scale::{self, lg, px};
use crate::ui::important_tooltip::{self as tooltip, Tip};
use crate::ui::layers::LayerBox;
use crate::ui::record_bar::{random, sk_color};
use crate::ui::{MainView, c, text_width};

/// `ttlMediaButton`, `ttlMediaButtonBottomSkip`.
const BUTTON_HEIGHT: f32 = 31.;
const BUTTON_TEXT_TOP: f32 = 6.;
const BUTTON_PAD: f32 = 34.;
const BUTTON_SKIP: f32 = 14.;
const BUTTON_FONT: f32 = 13.;
/// `dialogsStoriesTooltipMaxWidth`.
const TIP_MAX: f32 = 200.;
/// The countdown's line (`kPenWidth`).
const LINE: f32 = 1.5;
/// `TimerParticles`, `WaveformParticles`: how many of each, and the longest step.
const RADIAL: usize = 50;
const SPARKS: usize = 250;
const MAX_STEP: f32 = 20.;
/// The bubble's radius and its padding at the time (`PAD`, `MSG_DATE_DELTA_*`).
const RADIUS: f32 = 16.;
const DATE_RIGHT: f32 = 9.;
const DATE_BOTTOM: f32 = 3.;
const DATE_FONT: f32 = 12.;

/// The message of the layer: it is shown while the layer fades out, too.
pub(super) struct Once {
    place: Place,
    item: Arc<MessageItem>,
    flames: Rc<RefCell<Flames>>,
}

impl Once {
    pub fn new(place: Place, item: Arc<MessageItem>) -> Self {
        Self {
            place,
            item,
            flames: Default::default(),
        }
    }
}

#[derive(Default)]
struct Particle {
    at: (f32, f32),
    speed: (f32, f32),
    /// The part of its life left.
    left: f32,
    life: f32,
}

/// The sparks of the countdown around the button and of the waveform's edge.
#[derive(Default)]
pub(in crate::ui) struct Flames {
    radial: Vec<Particle>,
    sparks: Vec<Particle>,
    last: Option<Instant>,
}

/// 0..1.
fn chance() -> f32 {
    random().abs()
}

impl Flames {
    /// `from`: where the countdown's line ends and where it goes; `edge`: the last bar
    /// of the waveform that is left.
    fn step(&mut self, from: ((f32, f32), (f32, f32)), edge: Option<[f32; 4]>) {
        let now = Instant::now();
        let passed = (self.last.replace(now))
            .map_or(0., |t| (now - t).as_secs_f32() * 1000.)
            .min(MAX_STEP * 3.);
        let k = scale::get();
        // `TimerParticles::paint`.
        let free = RADIAL.saturating_sub(self.radial.len());
        let ((x, y), (dx, dy)) = from;
        for _ in 0..(free / 12).clamp(1, 3).min(free) {
            let (s, c) = (chance() * 140. - 70.).to_radians().sin_cos();
            let speed = (20. + chance() * 4.) * k / 200.;
            self.radial.push(Particle {
                at: (x, y),
                speed: ((dx * c - dy * s) * speed, (dx * s + dy * c) * speed),
                left: 1.,
                life: 400. + chance() * 100.,
            });
        }
        // `WaveformParticles::paint`.
        if let Some([left, top, width, height]) = edge {
            for _ in 0..4.min(SPARKS.saturating_sub(self.sparks.len())) {
                let (s, c) = (chance() * 200. - 125.).to_radians().sin_cos();
                let speed = (10. + chance() * 7.) * k / 500.;
                self.sparks.push(Particle {
                    at: (left + width * chance(), top + height * chance()),
                    speed: ((c - s) * 0.8 * speed, (s + c - 0.2) * speed),
                    left: 1.,
                    life: 420. + chance() * 130.,
                });
            }
        }
        let lift = 0.33 * k * 10. * k / (500. * 500.);
        for (list, lift) in [(&mut self.radial, 0.), (&mut self.sparks, lift)] {
            for p in list.iter_mut() {
                p.at.0 += p.speed.0 * passed;
                p.at.1 += p.speed.1 * passed;
                p.speed.1 -= lift * passed;
                p.left -= passed / p.life;
            }
            list.retain(|p| p.left > 0.);
        }
    }

    /// Over the bubble: the countdown around the button (`button`: its left, top and
    /// side), `left` of it still to play, and the sparks; the line's color and the
    /// waveform's. Logical pixels.
    pub fn paint(
        &mut self,
        bounds: Bounds<Pixels>,
        button: (f32, f32, f32),
        left: f32,
        edge: Option<[f32; 4]>,
        (line, sparks): (Color, Color),
        window: &mut Window,
    ) {
        let k = scale::get();
        // The sparks fly out of the waveform a little.
        let margin = (16. * k).round();
        let w = (f32::from(bounds.size.width) * k + 2. * margin).ceil();
        let h = (f32::from(bounds.size.height) * k + 2. * margin).ceil();
        let Some(mut pixmap) = Pixmap::new(w as u32, h as u32) else {
            return;
        };
        let at = |v: f32| v * k + margin;
        let inside = LINE * k * 2.;
        let radius = button.2 * k / 2. - inside;
        let center = (at(button.0 + button.2 / 2.), at(button.1 + button.2 / 2.));
        // Counterclockwise from the top, as Qt's arcs go.
        let on_arc = |part: f32| {
            let (s, c) = (90. + 360. * part).to_radians().sin_cos();
            ((center.0 + radius * c, center.1 - radius * s), (-s, -c))
        };
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        paint.set_color(sk_color(line, 1.));
        let mut arc = PathBuilder::new();
        let steps = ((left * 90.).ceil() as usize).max(1);
        for i in 0..=steps {
            let (x, y) = on_arc(left * i as f32 / steps as f32).0;
            if i == 0 {
                arc.move_to(x, y);
            } else {
                arc.line_to(x, y);
            }
        }
        if let Some(path) = arc.finish() {
            let stroke = Stroke {
                width: LINE * k,
                line_cap: LineCap::Round,
                ..Default::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
        let edge = edge.map(|[x, y, w, h]| [at(x), at(y), w * k, h * k]);
        self.step(on_arc(left), edge);
        let all = (self.radial.iter().map(|p| (p, line, p.left * p.left, 1.66)))
            .chain(self.sparks.iter().map(|p| (p, sparks, p.left, 1.33)));
        for (p, color, alpha, across) in all {
            paint.set_color(sk_color(color, alpha));
            if let Some(dot) = PathBuilder::from_circle(p.at.0, p.at.1, across * k / 2.) {
                pixmap.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        let origin = (
            (f32::from(bounds.left()) * k - margin).round(),
            (f32::from(bounds.top()) * k - margin).round(),
        );
        crate::vector::paint_animated("voice-once", origin, &pixmap, window);
    }
}

/// `voice_ttl_idle`: the flame in the button, `side` logical pixels, its frame now.
pub(in crate::ui) fn flame(color: Color, side: f32) -> Option<AnyElement> {
    type Frames = HashMap<(u32, u32), Arc<RenderImage>>;
    static FRAMES: LazyLock<Mutex<Frames>> = LazyLock::new(Default::default);
    static SINCE: LazyLock<Instant> = LazyLock::new(Instant::now);
    let pixels = (side * scale::get()).round().max(1.) as u32;
    let key = (color.rgba(), pixels);
    let mut cached = FRAMES.lock().ok()?;
    let image = match cached.get(&key) {
        Some(image) => image.clone(),
        None => {
            let animation = crate::lottie::Animation::from_tgs(include_bytes!(
                "../../../../../assets/tdesktop-animations/voice_ttl_idle.tgs"
            ))?;
            let [r, g, b, a] = color.rgba().to_be_bytes();
            let frames = (0..animation.frames).map(|n| {
                let mut image = image::RgbaImage::new(pixels, pixels);
                let coverage = animation.render(n as f64, pixels);
                for (to, part) in image.pixels_mut().zip(coverage) {
                    to.0 = [b, g, r, (u32::from(part) * u32::from(a) / 255) as u8];
                }
                image::Frame::new(image)
            });
            let image = Arc::new(RenderImage::new(frames.collect::<smallvec::SmallVec<_>>()));
            cached.insert(key, image.clone());
            image
        }
    };
    let count = image.frame_count().max(1);
    let frame = (SINCE.elapsed().as_secs_f32() * 60.) as usize % count;
    Some(crate::ui::record_bar::frame_element(image, frame, side))
}

impl MainView {
    /// The sparks of the message while it is drawn in its layer.
    pub(in crate::ui) fn once_flames(&self) -> Option<Rc<RefCell<Flames>>> {
        self.player.once.as_ref().map(|o| o.flames.clone())
    }

    pub(in crate::ui) fn render_player_layer(
        &mut self,
        layer: PlayerLayer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let PlayerLayer::Once = layer;
        let Some(once) = &self.player.once else {
            return div().into_any_element();
        };
        let (place, item) = (once.place, once.item.clone());
        let Some(doc) = document(&item) else {
            return div().into_any_element();
        };
        let p = self.palette();
        let view = window.viewport_size();
        let top = lg(crate::ui::TITLE_HEIGHT);
        let (area_w, area_h) = (f32::from(view.width), f32::from(view.height) - top);
        let time_w = text_width(window, &item.time, DATE_FONT, FontWeight::NORMAL).ceil();
        let (w, h) = self.voice_bubble_size(doc, &item, time_w, window);
        let (x, y) = (((area_w - w) / 2.).floor(), ((area_h - h) / 2.).floor());
        let (bubble_bg, date_fg) = if item.out {
            (p.msg_out_bg, p.msg_out_date_fg)
        } else {
            (p.msg_in_bg, p.msg_in_date_fg)
        };
        let round = doc.kind == tdr_data::media::DocKind::Round;
        let bubble = div()
            .absolute()
            .left(gpui::px(x))
            .top(gpui::px(y))
            .w(gpui::px(w))
            .h(gpui::px(h))
            .when(!round, |d| d.rounded(px(RADIUS)).bg(c(bubble_bg)))
            .child(self.render_once_voice(doc, (place.peer, place.id), (w, h), item.out, window))
            .children((!round).then(|| {
                div()
                    .absolute()
                    .right(px(DATE_RIGHT))
                    .bottom(px(DATE_BOTTOM))
                    .text_size(scale::font(DATE_FONT).size)
                    .line_height(scale::font(DATE_FONT).line_height())
                    .text_color(c(date_fg))
                    .child(item.time.clone())
            }));

        // The button under it, at the window's bottom.
        let label = if item.out {
            "Close"
        } else {
            "Delete and close"
        };
        let button_w =
            text_width(window, label, BUTTON_FONT, FontWeight::SEMIBOLD).ceil() + lg(BUTTON_PAD);
        let font = scale::font(BUTTON_FONT);
        let button = div()
            .id("voice-once-close")
            .absolute()
            .left(gpui::px(x + ((w - button_w) / 2.).floor()))
            .top(gpui::px(area_h - lg(BUTTON_HEIGHT) - lg(BUTTON_SKIP)))
            .w(gpui::px(button_w))
            .h(px(BUTTON_HEIGHT))
            .rounded_full()
            .bg(c(p.shadow_fg))
            .flex()
            .justify_center()
            .pt(px(BUTTON_TEXT_TOP))
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(p.active_button_fg))
            .cursor_pointer()
            .child(label)
            .on_click(cx.listener(|this, _, _, cx| {
                this.layers.hide_layer();
                cx.notify();
            }));

        let about = if item.out {
            let name = self.chat_item(place.peer).map_or("", |d| d.name.as_str());
            let name = name.split_whitespace().next().unwrap_or("the user");
            format!("This message will disappear after {name} plays it once.")
        } else if round {
            "This video message can only be played once.".to_string()
        } else {
            "This voice message can only be played once.".to_string()
        };
        let (lines, label_w) =
            tooltip::nice_lines(window, &about, tooltip::LABEL_FONT, lg(TIP_MAX));
        let line = f32::from(scale::font(tooltip::LABEL_FONT).line_height());
        let [pl, pt, pr, pb] = tooltip::WITH_CLOSE_PADDING.map(lg);
        let content_size = (label_w + pl + pr, line * lines.len() as f32 + pt + pb);
        let fg = gpui::Hsla::from(c(p.important_tooltip_fg));
        let content = div()
            .pl(gpui::px(pl))
            .pr(gpui::px(pr))
            .pt(gpui::px(pt))
            .pb(gpui::px(pb))
            .child(tooltip::label(lines, tooltip::LABEL_FONT, fg));
        let mut tip = Tip::default();
        tip.toggle_fast(self.layers.shows(LayerBox::Player(layer)));
        let place = tooltip::Placement {
            area: Bounds::new(
                point(
                    gpui::px(x),
                    gpui::px(top + y - scale::font(BUTTON_FONT).height - pt),
                ),
                size(gpui::px(w), gpui::px(h)),
            ),
            parent: Bounds::new(Default::default(), view),
            side: tooltip::Side::Top,
            left: false,
            position: None,
        };
        let tip = tooltip::render(
            &tooltip::RECORD,
            &tip,
            place,
            content.into_any_element(),
            content_size,
            p.important_tooltip_bg,
            window,
        );
        div()
            .id("voice-once")
            .relative()
            .size_full()
            // A press beside it closes nothing (`closeByOutsideClick`).
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(bubble)
            .child(button)
            .children(tip)
            .into_any_element()
    }
}

/// The waveform with its edge burning: what is left of it, painted by `waveform`, which
/// says where its last bar is.
pub(in crate::ui) fn burning(
    flames: Rc<RefCell<Flames>>,
    button: (f32, f32, f32),
    wave: (f32, f32, f32, f32),
    left: f32,
    colors: (Color, Color),
    waveform: impl Fn(Bounds<Pixels>, &mut Window) -> Option<(f32, f32, f32, f32)> + 'static,
) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (x, y, w, h) = wave;
            let origin = bounds.origin + point(gpui::px(x), gpui::px(y));
            let bar = waveform(Bounds::new(origin, size(gpui::px(w), gpui::px(h))), window);
            let edge = bar
                .filter(|_| left < 1.)
                .map(|(bx, by, bw, bh)| [x + bx, y + by, bw * 2., bh]);
            (flames.borrow_mut()).paint(bounds, button, left, edge, colors, window);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparks_burn_out() {
        let mut flames = Flames::default();
        flames.step(((0., 0.), (1., 0.)), Some([0., 0., 2., 10.]));
        assert!(!flames.radial.is_empty() && flames.sparks.len() == 4);
        // Nothing new at the waveform: the old ones are gone after their time.
        for _ in 0..20 {
            flames.last = Instant::now().checked_sub(std::time::Duration::from_millis(60));
            flames.step(((0., 0.), (1., 0.)), None);
        }
        assert!(flames.sparks.is_empty());
        assert!(flames.radial.len() <= RADIAL);
    }

    #[test]
    fn the_flame_is_drawn() {
        let bytes = include_bytes!("../../../../../assets/tdesktop-animations/voice_ttl_idle.tgs");
        let animation = crate::lottie::Animation::from_tgs(bytes).unwrap();
        assert!(animation.frames > 1);
        for frame in [0, animation.frames / 2, animation.frames - 1] {
            let covered = animation.render(frame as f64, 64);
            assert!(covered.iter().filter(|c| **c > 128).count() > 50, "{frame}");
        }
    }
}
