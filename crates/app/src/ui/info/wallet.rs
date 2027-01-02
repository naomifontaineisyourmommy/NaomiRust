//! A person's public wallet (`Wallet::ShowProfileBalance`): the card with its
//! balance over the darkened window, in the colors of the gift it is dressed in.

mod card;
mod motion;

use crate::ui::ProfileLayer;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    AnyElement, Bounds, Context, Corners, DevicePixels, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, RenderImage, Styled, Window, canvas, div, point, size,
};
use resvg::tiny_skia::{FilterQuality, Pixmap, PixmapPaint, PremultipliedColorU8, Transform};
use tdr_data::tdr_storage::PeerKey;

use super::gifts::centered_words;
use super::pills::{gram_exact, gram_parts};
use crate::bridge::profile::ProfileKey;
use crate::scale::{self, lg, px};
use crate::ui::layers::LayerBox;
use crate::ui::{MainView, c};
pub(in crate::ui) use motion::CLOSING;

/// `walletCard*`.
const WIDTH: f32 = 312.;
const HEIGHT: f32 = 190.;
const RADIUS: f32 = 16.;
const LEFT: f32 = 20.;
const BALANCE_TOP: f32 = 70.;
const MAJOR: f32 = 22.;
const MINOR: f32 = 16.;
const GEM: f32 = 20.;
const FIAT_TOP: f32 = 98.;
const FIAT: f32 = 14.;
const NAME: f32 = 13.;
const NAME_BOTTOM: f32 = 17.;
const ADDRESS: f32 = 9.;
const ADDRESS_TOP: f32 = 13.;
const ADDRESS_RIGHT: f32 = 14.;
const SOFTNESS: f32 = 55.;
const LABEL_WIDTH: f32 = 188.;
const LABEL_SKIP: f32 = 24.;
/// `kOutlineRatio`.
const OUTLINE: f32 = 0.028;

/// `kSweep`: the card's own colors, one every 15 degrees.
const SWEEP: [u32; 24] = [
    0x0773fe, 0x046bfe, 0x0368fe, 0x046cff, 0x0872ff, 0x0b7aff, 0x1084ff, 0x1594ff, 0x1ea3fe,
    0x1da4fe, 0x169cfe, 0x0e94ff, 0x098cff, 0x0483ff, 0x027eff, 0x057efe, 0x0980ff, 0x0c82ff,
    0x1083fe, 0x178efe, 0x1b9afe, 0x1a96fe, 0x1488ff, 0x0d7dff,
];
/// `kSoftness`: how much of the middle's color is left by the way from it.
const SOFT: [f32; 12] = [
    1., 0.87, 0.69, 0.46, 0.33, 0.24, 0.18, 0.15, 0.11, 0.05, 0.03, 0.,
];
const SOFT_COLOR: u32 = 0x0e7fff;
/// White text is read on it, and it is told from what is around.
const TEXT_CONTRAST: f32 = 3.1;
const SURFACE_CONTRAST: f32 = 1.55;

type Rgb = [f32; 3];

fn linear(rgb: u32) -> Rgb {
    [16, 8, 0].map(|shift| {
        let v = ((rgb >> shift) & 0xff) as f32 / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn encoded(v: f32) -> u8 {
    let v = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    };
    (v.clamp(0., 1.) * 255.).round() as u8
}

fn luminance(v: Rgb) -> f32 {
    0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]
}

/// The color with another luminance, its hue kept.
fn with_luminance(color: Rgb, wanted: f32) -> Rgb {
    let own = luminance(color);
    if own <= 0.0005 {
        return [wanted; 3];
    }
    let scaled = color.map(|v| v * wanted / own);
    if scaled.iter().all(|v| *v <= 1.) {
        return scaled;
    }
    // Lighter than its hue can be: white is mixed in.
    let most = color.iter().fold(0f32, |a, v| a.max(*v));
    let full = color.map(|v| v / most);
    let light = luminance(full);
    let t = ((wanted - light) / (1. - light).max(0.001)).clamp(0., 1.);
    full.map(|v| v + (1. - v) * t)
}

/// `ComputeCardTint`: the darkest and the lightest color of a card dressed in a
/// gift's backdrop, both away from the `surfaces` around it.
fn card_tint(center: u32, edge: u32, surfaces: [u32; 2]) -> (Rgb, Rgb) {
    let (a, b) = (linear(center), linear(edge));
    let (light, dark) = if luminance(a) >= luminance(b) {
        (a, b)
    } else {
        (b, a)
    };
    let log = |l: f32| (l + 0.05).ln();
    let (from, till) = (log(luminance(dark)), log(luminance(light)));
    let most = 1.05 / TEXT_CONTRAST - 0.05;
    let mut free = vec![(log(0.), log(most))];
    for surface in surfaces {
        let at = log(luminance(linear(surface)));
        let (low, high) = (at - SURFACE_CONTRAST.ln(), at + SURFACE_CONTRAST.ln());
        free = (free.into_iter())
            .flat_map(|(a, b)| [(a, b.min(low)), (a.max(high), b)])
            .filter(|(a, b)| b - a > 0.01)
            .collect();
    }
    let place = |(a, b): (f32, f32)| {
        if till - from >= b - a {
            (a, b)
        } else {
            let shift = (a - from).max(0.) + (b - till).min(0.);
            (from + shift, till + shift)
        }
    };
    let cost = |span: &(f32, f32)| {
        let (a, b) = place(*span);
        (a - from).abs() + (b - till).abs()
    };
    let (low, high) = (free.into_iter())
        .min_by(|x, y| cost(x).total_cmp(&cost(y)))
        .map_or((from, till), place);
    let back = |v: f32| (v.exp() - 0.05).max(0.);
    (
        with_luminance(dark, back(low)),
        with_luminance(light, back(high)),
    )
}

/// How light the darkest and the lightest color of the sweep are.
fn sweep_ends() -> (f32, f32) {
    (SWEEP.iter())
        .map(|v| luminance(linear(*v)))
        .fold((f32::MAX, 0f32), |(a, b), v| (a.min(v), b.max(v)))
}

/// The card's field turned by `angle` degrees: the sweep with its soft middle, or
/// their luminance between the colors of `tint`. Rounded.
fn field((w, h): (u32, u32), k: f32, tint: Option<(Rgb, Rgb)>, angle: f32) -> Option<Pixmap> {
    let mut pixmap = Pixmap::new(w, h)?;
    let (cx, cy) = (w as f32 / 2., h as f32 / 2.);
    let radius = lg(RADIUS) * k;
    let bytes = |v: u32| [16, 8, 0].map(|s| ((v >> s) & 0xff) as f32);
    let sweep = SWEEP.map(bytes);
    let soft = bytes(SOFT_COLOR);
    let ends = sweep_ends();
    // `MakeTintRamp`: by how light a color of the sweep is.
    let light: Vec<f32> = (0..256).map(|v| linear(v as u32 * 0x01_0101)[0]).collect();
    let ramp: Vec<[u8; 3]> = tint.map_or_else(Vec::new, |(dark, bright)| {
        (0..=1024)
            .map(|i| {
                let t = i as f32 / 1024.;
                std::array::from_fn(|j| encoded(dark[j] + (bright[j] - dark[j]) * t))
            })
            .collect()
    });
    let turned = angle / 360.;
    for (i, pixel) in pixmap.pixels_mut().iter_mut().enumerate() {
        let x = (i as u32 % w) as f32 + 0.5;
        let y = (i as u32 / w) as f32 + 0.5;
        let turn = (x - cx).atan2(cy - y) / std::f32::consts::TAU - turned;
        let at = turn.rem_euclid(1.) * 24.;
        let (n, part) = (at as usize % 24, at.fract());
        let next = sweep[(n + 1) % 24];
        let far = (x - cx).hypot(y - cy) / (lg(SOFTNESS) * k) * 11.;
        let middle = if far >= 11. {
            0.
        } else {
            let j = far as usize;
            SOFT[j] + (SOFT[j + 1] - SOFT[j]) * far.fract()
        };
        let color: Rgb = std::array::from_fn(|j| {
            let own = sweep[n][j] + (next[j] - sweep[n][j]) * part;
            own + (soft[j] - own) * middle
        });
        let bytes = if ramp.is_empty() {
            color.map(|v| v.round() as u8)
        } else {
            let own = luminance(color.map(|v| light[(v.round() as usize).min(255)]));
            let t = ((own - ends.0) / (ends.1 - ends.0)).clamp(0., 1.);
            ramp[(t * 1024.).round() as usize]
        };
        let cover = corner_cover((x, y), (w as f32, h as f32), radius);
        let of = |v: u8| (f32::from(v) * cover).round() as u8;
        let a = (255. * cover).round() as u8;
        *pixel = PremultipliedColorU8::from_rgba(
            of(bytes[0]).min(a),
            of(bytes[1]).min(a),
            of(bytes[2]).min(a),
            a,
        )?;
    }
    Some(pixmap)
}

/// How much of a pixel is inside of a rounded rectangle.
fn corner_cover((x, y): (f32, f32), (w, h): (f32, f32), r: f32) -> f32 {
    let dx = (r - x).max(x - (w - r)).max(0.);
    let dy = (r - y).max(y - (h - r)).max(0.);
    (r - dx.hypot(dy) + 0.5).clamp(0., 1.)
}

/// `CardStickerOutlined`: a frame (straight BGRA) with a white edge round it.
fn outlined(frame: &[u8], side: u32) -> Option<Pixmap> {
    let edge = (side as f32 * OUTLINE).round().max(1.) as i32;
    let full = side as i32 + 2 * edge + 2;
    let mut picture = Pixmap::new(side, side)?;
    for (to, from) in picture
        .pixels_mut()
        .iter_mut()
        .zip(frame.as_chunks::<4>().0)
    {
        let [b, g, r, a] = *from;
        *to = resvg::tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    // Its silhouette in white, moved round a circle.
    let mut white = Pixmap::new(side, side)?;
    for (to, from) in white.pixels_mut().iter_mut().zip(picture.pixels()) {
        let a = from.alpha();
        *to = PremultipliedColorU8::from_rgba(a, a, a, a)?;
    }
    let mut out = Pixmap::new(full as u32, full as u32)?;
    let at = (edge + 1) as f32;
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..Default::default()
    };
    for i in 0..12 {
        let (sin, cos) = (std::f32::consts::TAU * i as f32 / 12.).sin_cos();
        let shift = Transform::from_translate(at + cos * edge as f32, at + sin * edge as f32);
        out.draw_pixmap(0, 0, white.as_ref(), &paint, shift, None);
    }
    let own = Transform::from_translate(at, at);
    out.draw_pixmap(0, 0, picture.as_ref(), &paint, own, None);
    Some(out)
}

/// `walletCardViewDimNight`, `walletCardViewDimDay`, `kDimColor`.
const DIM: (f32, f32) = (0.25, 0.07);
/// How much smaller the blurred window is kept, and how far it is blurred.
const BLUR_STEP: f32 = 4.;
const BLUR_RADIUS: usize = 24;
/// `CardAngle`: the most it turns, how near the mouse has to be, how long it
/// takes and the jump that needs no animation (degrees).
const ANGLE: f32 = 60.;
const ANGLE_REACH: f32 = 320.;
const ANGLE_MS: f32 = 340.;
const ANGLE_JUMP: f32 = 6.;

/// The open card: since when, what is behind it, and its picture.
#[derive(Default)]
pub(super) struct WalletFx {
    peer: Option<PeerKey>,
    opened: Option<Instant>,
    /// Since when it goes away, and from what.
    closing: Option<(Instant, motion::Frame)>,
    shown: Option<motion::Frame>,
    /// The pill it comes from.
    pill: Option<Bounds<Pixels>>,
    /// How much was painted into the last frame.
    painted: usize,
    behind: Option<Behind>,
    /// Where the field turns: from, to, since when.
    angle: Option<(f32, f32, Instant)>,
    painter: card::Painter,
}

struct Behind {
    image: Arc<RenderImage>,
    /// The part of it that is shown, and the size it is shown at (device pixels):
    /// the rest keeps its neighbours in the atlas off its edges.
    source: Bounds<DevicePixels>,
    size: (f32, f32),
}

impl WalletFx {
    fn frame_now(&self, places: &motion::Places) -> motion::Frame {
        let ms = |at: Instant| at.elapsed().as_secs_f32() * 1000.;
        match (&self.closing, self.opened) {
            (Some((at, from)), _) => motion::closing(ms(*at), from, places),
            (None, Some(at)) => motion::opening(ms(at), places),
            (None, None) => motion::opening(0., places),
        }
    }

    /// The window as it was before the card, blurred.
    fn take_behind(&mut self, body: motion::Rect, k: f32, window: &mut Window) {
        if self.behind.is_some() || self.closing.is_some() {
            return;
        }
        let (w, h) = (body.2 as i32, body.3 as i32);
        if w < 8 || h < 8 {
            return;
        }
        let place = Bounds::new(
            point(DevicePixels(body.0 as i32), DevicePixels(body.1 as i32)),
            size(DevicePixels(w), DevicePixels(h)),
        );
        let Some(pixels) = window.capture_rendered(0..self.painted, place) else {
            return;
        };
        self.behind = blurred(
            &pixels,
            (w as usize, h as usize),
            (BLUR_STEP * k).round().max(1.) as usize,
        );
    }

    /// The angle for the mouse `dx` logical pixels from the card's middle, in
    /// quarters of a degree; whether it still turns.
    fn turned(&mut self, dx: f32) -> (i32, bool) {
        let wanted = ANGLE.copysign(dx) * dx * dx / (dx * dx + ANGLE_REACH * ANGLE_REACH);
        let wanted = (wanted * 4.).trunc() / 4.;
        let now = Instant::now();
        let at = |(from, to, since): (f32, f32, Instant)| {
            let t = (since.elapsed().as_secs_f32() * 1000. / ANGLE_MS).min(1.);
            from + (to - from) * t * t * (3. - 2. * t)
        };
        match self.angle {
            None => self.angle = Some((wanted, wanted, now)),
            Some(turn) if turn.1 != wanted => {
                let shown = at(turn);
                self.angle = Some(if (wanted - shown).abs() <= ANGLE_JUMP {
                    (wanted, wanted, now)
                } else if (wanted - turn.1).abs() <= ANGLE_JUMP {
                    (turn.0, wanted, turn.2)
                } else {
                    (shown, wanted, now)
                });
            }
            Some(_) => {}
        }
        let turn = self.angle.unwrap_or((0., 0., now));
        let shown = at(turn);
        ((shown * 4.).round() as i32, shown != turn.1)
    }
}

/// `ProcessBackground`: a picture of the window (BGRA) made `step` times smaller and
/// blurred, with a pixel more on every side.
fn blurred(pixels: &[u8], (w, h): (usize, usize), step: usize) -> Option<Behind> {
    let (sw, sh) = (w.div_ceil(step), h.div_ceil(step));
    let mut now = vec![[0f32; 3]; sw * sh];
    for (y, row) in now.chunks_exact_mut(sw).enumerate() {
        for (x, to) in row.iter_mut().enumerate() {
            let mut count = 0.;
            for py in y * step..((y + 1) * step).min(h) {
                for px in x * step..((x + 1) * step).min(w) {
                    let from = &pixels[(py * w + px) * 4..][..3];
                    for (t, v) in to.iter_mut().zip(from) {
                        *t += f32::from(*v);
                    }
                    count += 1.;
                }
            }
            to.iter_mut().for_each(|v| *v /= count);
        }
    }
    // `BlurLargeImage` weighs the pixels as a triangle `BLUR_RADIUS` wide on each
    // side: two box blurs of half of it.
    let r = BLUR_RADIUS / 2;
    let mut line = Vec::new();
    let mut pass = |now: &mut [[f32; 3]], start: usize, stride: usize, count: usize| {
        line.clear();
        line.extend((0..count).map(|i| now[start + i * stride]));
        let at = |i: isize| line[i.clamp(0, count as isize - 1) as usize];
        let mut sum = [0f32; 3];
        for i in -(r as isize)..=r as isize {
            for (s, v) in sum.iter_mut().zip(at(i)) {
                *s += v;
            }
        }
        for i in 0..count {
            now[start + i * stride] = sum.map(|v| v / (2 * r + 1) as f32);
            let (new, old) = (at((i + r + 1) as isize), at(i as isize - r as isize));
            for (j, s) in sum.iter_mut().enumerate() {
                *s += new[j] - old[j];
            }
        }
    };
    for _ in 0..2 {
        for y in 0..sh {
            pass(&mut now, y * sw, 1, sw);
        }
        for x in 0..sw {
            pass(&mut now, x, sw, sh);
        }
    }
    let (fw, fh) = (sw as u32 + 2, sh as u32 + 2);
    let image = image::RgbaImage::from_fn(fw, fh, |x, y| {
        let of = |v: u32, most: usize| (v.max(1) as usize - 1).min(most - 1);
        let [b, g, r] = now[of(y, sh) * sw + of(x, sw)].map(|v| v.round().clamp(0., 255.) as u8);
        image::Rgba([b, g, r, 255])
    });
    Some(Behind {
        image: Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            image
        )])),
        source: Bounds::new(
            point(DevicePixels(1), DevicePixels(1)),
            size(DevicePixels(sw as i32), DevicePixels(sh as i32)),
        ),
        size: ((sw * step) as f32, (sh * step) as f32),
    })
}

fn device_rect(bounds: Bounds<Pixels>, k: f32) -> motion::Rect {
    let of = |v: Pixels| (f32::from(v) * k).round();
    let (left, top) = (of(bounds.left()), of(bounds.top()));
    (
        left,
        top,
        of(bounds.right()) - left,
        of(bounds.bottom()) - top,
    )
}

/// The card's place: in the middle.
fn rest_of(body: motion::Rect, k: f32) -> motion::Rect {
    let (w, h) = ((lg(WIDTH) * k).round(), (lg(HEIGHT) * k).round());
    (
        body.0 + ((body.2 - w) / 2.).floor(),
        body.1 + ((body.3 - h) / 2.).floor(),
        w,
        h,
    )
}

impl MainView {
    /// How far what is in the balance's pill went up, and what tells where the pill
    /// is.
    pub(super) fn wallet_pill(&self) -> (f32, impl IntoElement + use<>) {
        let fx = self.info.wallet.clone();
        let lift = fx.borrow().shown.map_or(0., |f| f.lift);
        let stands = canvas(
            move |bounds, _, _| fx.borrow_mut().pill = Some(bounds),
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        (lift, stands)
    }

    /// Painted last in the window: how much of it there is, for the picture of what
    /// is behind the card. Forgets a card that is gone.
    pub(in crate::ui) fn wallet_frame_end(&self) -> impl IntoElement + use<> {
        let fx = self.info.wallet.clone();
        if !self.layers.wallet_drawn() {
            let mut fx = fx.borrow_mut();
            if fx.peer.is_some() {
                let (pill, painted) = (fx.pill, fx.painted);
                *fx = WalletFx {
                    pill,
                    painted,
                    ..Default::default()
                };
            }
        }
        canvas(
            |_, _, _| {},
            move |_, _, window, _| fx.borrow_mut().painted = window.paint_position(),
        )
        .absolute()
        .top_0()
        .left_0()
        .size_0()
    }

    /// The box's content is the whole window: the text and the card in its middle.
    pub(in crate::ui) fn render_wallet_card(
        &self,
        peer: PeerKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = self.info.views.get(&ProfileKey::of(peer));
        let Some((view, card)) = view.and_then(|v| Some((v, v.info.wallet.as_ref()?))) else {
            return div().into_any_element();
        };
        let p = self.palette();
        let shows = self
            .layers
            .shows(LayerBox::Profile(ProfileLayer::WalletCard(peer)));
        let finished = {
            let mut fx = self.info.wallet.borrow_mut();
            if shows && (fx.peer != Some(peer) || fx.closing.is_some()) {
                let (pill, painted) = (fx.pill, fx.painted);
                *fx = WalletFx {
                    peer: Some(peer),
                    pill,
                    painted,
                    ..Default::default()
                };
            } else if !shows
                && fx.closing.is_none()
                && let Some(shown) = fx.shown
            {
                fx.closing = Some((Instant::now(), shown));
            }
            fx.shown.is_some_and(|f| f.finished)
        };
        if !finished || !shows {
            window.request_animation_frame();
        }
        let shown = self.info.wallet.borrow().shown;
        let (label, blur, dim) = shown.map_or((0., 0., 0.), |f| (f.label, f.blur, f.dim));
        let grams = |nanos| {
            let (whole, fraction) = gram_parts(nanos, true);
            whole + &fraction
        };
        let exact = |nanos| {
            let (whole, fraction) = gram_exact(nanos, true);
            whole + &fraction
        };
        let name = &view.item.name;
        let text = if view.me {
            "Your balance is public due to blockchain transparency.".to_string()
        } else if card.staked > 0 {
            format!(
                "{name} owns {},\nincluding {} staked.",
                exact(card.total()),
                exact(card.staked)
            )
        } else {
            let plural = if card.total() == 1_000_000_000 {
                ""
            } else {
                "s"
            };
            format!(
                "{name} owns {} Gram{plural}\non the TON blockchain.",
                grams(card.total())
            )
        };
        let k = scale::get();
        let usd = self.info.ton.usd * card.total() as f64 / 1e9;
        let rgb = |color: tdr_theme::Color| color.rgba() >> 8;
        let args = card::CardArgs {
            card: card.clone(),
            name: name.clone(),
            fiat: (usd > 0.).then(|| crate::currency::format((usd * 100.).round() as i64, "USD")),
            surfaces: [rgb(p.window_bg), rgb(p.window_bg_over)],
            link: rgb(p.window_active_text_fg),
            sub: p.window_sub_text_fg,
            animated: crate::app_settings::animated_card_stickers(),
            k,
        };
        let night = if self.dark { DIM.0 } else { DIM.1 };
        let whole = || div().absolute().top_0().left_0().size_full();
        let (first, second) = (self.info.wallet.clone(), self.info.wallet.clone());
        let third = self.info.wallet.clone();
        let half = lg(HEIGHT) / 2.;
        div()
            .relative()
            .size_full()
            .on_mouse_move(cx.listener(|_, _, _, cx| cx.notify()))
            .child(
                whole().opacity(blur).child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let mut fx = first.borrow_mut();
                            let body = device_rect(bounds, k);
                            fx.take_behind(body, k, window);
                            let Some(behind) = fx.behind.as_ref().filter(|_| blur > 0.) else {
                                return;
                            };
                            let to = Bounds::new(
                                bounds.origin,
                                size(
                                    gpui::px(behind.size.0.max(body.2) / k),
                                    gpui::px(behind.size.1.max(body.3) / k),
                                ),
                            );
                            let _ = window.paint_image_cropped(
                                to,
                                Corners::default(),
                                behind.image.clone(),
                                0,
                                behind.source,
                            );
                        },
                    )
                    .size_full(),
                ),
            )
            .child(whole().bg(gpui::Rgba {
                a: night * dim,
                ..gpui::rgb(0x10_1010)
            }))
            .child(
                whole()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_end()
                    .bottom(gpui::relative(0.5))
                    .top_auto()
                    .pb(gpui::px(half + lg(LABEL_SKIP)))
                    .opacity(label)
                    .text_color(c(p.window_sub_text_fg))
                    .children(text.lines().map(|line| {
                        centered_words(
                            &[(line.to_string(), false)],
                            13.,
                            18.,
                            // Another's text breaks its own lines.
                            lg(if view.me { LABEL_WIDTH } else { WIDTH }),
                            window,
                        )
                    })),
            )
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let mut fx = second.borrow_mut();
                        let fx = &mut *fx;
                        let body = device_rect(bounds, k);
                        let rest = rest_of(body, k);
                        let places = motion::Places {
                            rest,
                            pill: fx.pill.map(|b| device_rect(b, k)),
                        };
                        let frame = fx.frame_now(&places);
                        fx.shown = Some(frame);
                        let middle = (rest.0 + rest.2 / 2.) / k;
                        let mouse = f32::from(window.mouse_position().x);
                        let (angle, turns) = fx.turned(mouse - middle);
                        if turns {
                            window.request_animation_frame();
                        }
                        let Some(card) = fx.painter.frame(args.clone(), angle) else {
                            return;
                        };
                        let own = motion::opening(f32::MAX, &places).card;
                        if frame.card == own {
                            crate::vector::paint_animated(
                                "wallet-card",
                                (rest.0, rest.1),
                                card,
                                window,
                            );
                        } else if let Some((picture, at)) =
                            motion::askew(card, &frame.card, frame.slot, body)
                        {
                            crate::vector::paint_animated("wallet-card", at, &picture, window);
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            // The clock starts once the first frame is there: it draws the whole card
            // and blurs the window, and would eat the beginning.
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, _, _| {
                        third.borrow_mut().opened.get_or_insert_with(Instant::now);
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_0(),
            )
            .child(
                whole().flex().items_center().justify_center().child(
                    div()
                        .w(px(WIDTH))
                        .h(px(HEIGHT))
                        .rounded(px(RADIUS))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tints_are_read_and_seen() {
        for (center, edge) in [
            (0xffffff, 0xf0e0d0),
            (0x808080, 0x303030),
            (0x000000, 0x050505),
        ] {
            for surfaces in [[0xffffff, 0xf1f1f1], [0x17212b, 0x202b36]] {
                let (dark, light) = card_tint(center, edge, surfaces);
                assert!(luminance(dark) <= luminance(light) + 0.001);
                assert!(1.05 / (luminance(light) + 0.05) >= TEXT_CONTRAST - 0.05);
            }
        }
    }

    #[test]
    fn hue_is_kept() {
        let red = with_luminance(linear(0x800000), 0.1);
        assert!(red[0] > red[1] && red[1] == red[2]);
        let pale = with_luminance(linear(0x0000ff), 0.5);
        assert!((luminance(pale) - 0.5).abs() < 0.01);
        assert!(pale[2] >= pale[0]);
    }

    #[test]
    fn stickers_get_an_edge() {
        let side = 40u32;
        let mut frame = vec![0u8; (side * side * 4) as usize];
        let at = ((20 * side + 20) * 4) as usize;
        frame[at..at + 4].copy_from_slice(&[0, 0, 255, 255]);
        let out = outlined(&frame, side).unwrap();
        // The pixel itself, white beside it.
        assert_eq!(out.pixel(22, 22).unwrap().red(), 255);
        assert_eq!(out.pixel(22, 22).unwrap().blue(), 0);
        assert_eq!(out.pixel(23, 22).unwrap().blue(), 255);
    }
}
