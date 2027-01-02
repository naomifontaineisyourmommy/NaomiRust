//! Recording voice messages from the message field (`VoiceRecordBar`,
//! `VoiceRecordButton`, `RecordLock`, `TTLButton`, `ListenWrap`): pressing
//! the record button starts recording 200 ms later (`universalDuration`), a
//! click switches voice <-> round instead (with the tip toast); the bar
//! covers the field (red dot, duration, "Release outside this field to
//! cancel"), the level circle with its blobs sits over the send button and
//! the lock above it. Dragging up locks: the circle becomes Send, the lock a
//! pause button, the Play Once button appears in private chats. Pausing
//! shows the listen state (delete, the waveform, play/pause with the
//! duration); the lock then resumes. Releasing outside the bar and its circle
//! cancels; Esc asks to discard; Enter sends while locked.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, Corners, InteractiveElement, IntoElement, ParentElement, Pixels,
    Point, RenderImage, StatefulInteractiveElement, Styled, Window, canvas, div, point,
    prelude::FluentBuilder,
};
use resvg::tiny_skia::{self as sk, FillRule, Paint, PathBuilder, Pixmap, Transform};
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;

use super::{Fade, MainView, c};
use crate::bridge::Command;
use crate::icons::{Icon, icon};
use crate::record::{Capture, Listen};
use crate::scale::{self, lg, px};

/// `st::universalDuration`, `historyRecordLockShowDuration`.
/// A round video's bytes per second (`round::VIDEO_BITRATE` and the sound):
/// the local copy's size before the file is finished.
const ROUND_BYTES_PER_SECOND: usize = 140_000;

const UNIVERSAL: Duration = Duration::from_millis(120);
const LOCK_SHOW: Duration = Duration::from_millis(150);
/// The recorder's height (`historySendSize`), the send button's width.
const BAR_H: f32 = 46.;
const SEND_W: f32 = 44.;
/// `historyRecordSignalRadius`, `historyRecordFont`, `historyRecordDurationSkip`,
/// `historyRecordTextLeft/Right/WidthForWrap`.
const SIGNAL_RADIUS: f32 = 5.;
const FONT: f32 = 13.;
const DURATION_SKIP: f32 = 12.;
const TEXT_LEFT: f32 = 15.;
const TEXT_RIGHT: f32 = 25.;
const TEXT_WRAP: f32 = 210.;
const CANCEL_W: f32 = 100.;
/// The lock (`historyRecordLockTopShadow` wide, `historyRecordLockSize` tall),
/// `historyRecordLockPosition`, `historyRecordLockMargin`, its caps.
const LOCK_W: f32 = 48.;
const LOCK_H: f32 = 133.;
const LOCK_RIGHT: f32 = 1.;
const LOCK_ABOVE: f32 = 22.;
const LOCK_MARGIN: f32 = 4.;
const CAP: f32 = 20.;
const SHADOW_CAP: f32 = 24.;
/// `kLockArcAngle`; the lock icon (`historyRecordLockIcon*`).
const LOCK_ARC_ANGLE: f32 = 15.;
/// `historyRecordMainBlob*Radius`, the blobs (`Blobs()`).
const MAIN_MIN: f32 = 23.;
const MAIN_MAX: f32 = 37.;
const BLOB_MAX: f32 = 50.;
pub(super) const BLOB_ALPHA: f32 = 76. / 255.;
/// `kMaxLevel`, `kLevelDuration`.
const MAX_LEVEL: f32 = 1800.;
const LEVEL_DURATION: f32 = 100. + 500. * 0.33;
/// `kMaxSamples`: 100 minutes; the tip shows for a press shorter than
/// `universalDuration` + `kMinSamples` (0.2 s).
const MAX_SAMPLES: usize = 100 * 60 * tdr_voice::RATE as usize;
const TIP_WINDOW: Duration = Duration::from_millis(120 + 200);
/// `historyRecordWaveformBgMargins`, `...BgRadius`, `...OutsideAlpha`,
/// `historyRecordCenterControl*`, `historyRecordTrimHandleWidth`.
const WAVE_BG: [f32; 4] = [5., 8., 5., 9.];
const WAVE_RADIUS: f32 = 7.;
const WAVE_OUTSIDE_ALPHA: f32 = 0.6;
const WAVE_INACTIVE_ALPHA: f32 = 0.7;
const CONTROL_H: f32 = 18.;
const CONTROL_PADDING: f32 = 4.;
const CONTROL_TEXT_SKIP: f32 = 2.;
const HANDLE_W: f32 = 10.;
/// `kHideWaveformBgOffset`.
const HIDE_WAVE_OFFSET: f32 = 50.;
/// The chat action is sent again this often while recording.
const ACTION_EVERY: Duration = Duration::from_secs(5);
/// The round preview: `ConvertScale(kSide * 3 / 4)`, `radialLine`.
const ROUND_SIDE: f32 = 300.;
const ROUND_STROKE: f32 = 3.;

/// One of the level circle's blobs (lib_ui's `RadialBlob`).
pub(super) struct Blob {
    segments: Vec<Segment>,
    min_scale: f32,
    min_r: f32,
    max_r: f32,
    seg_len: f32,
    seg_angle: f32,
    angle_diff: f32,
    scale: f32,
    /// `BlobData::maxSpeed`.
    pub(super) max_speed: f32,
}

#[derive(Default, Clone, Copy)]
struct Segment {
    radius: (f32, f32),
    angle: (f32, f32),
    progress: f32,
    speed: f32,
}

/// `kMinSpeed`, `kBlobMaxSpeed`, `kMinSegmentSpeed`, `kSegmentSpeedDiff`.
const MIN_SPEED: f32 = 0.8;
const MAX_SPEED: f32 = 5.;
const SEGMENT_SPEED: f32 = 0.017;
const SEGMENT_SPEED_DIFF: f32 = 0.003;

pub(super) fn random() -> f32 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static STATE: AtomicU64 = AtomicU64::new(0);
    let mut x = STATE.load(Ordering::Relaxed);
    if x == 0 {
        x = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9e37_79b9, |d| d.as_nanos() as u64)
            | 1;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    STATE.store(x, Ordering::Relaxed);
    // `RandomValue<int>() % 100 / 100.`: -0.99..0.99.
    ((x as i64 % 100) as f32) / 100.
}

impl Blob {
    pub(super) fn new(n: usize, min_scale: f32, min_r: f32, max_r: f32) -> Blob {
        let mut blob = Blob {
            segments: vec![Segment::default(); n],
            min_scale,
            min_r,
            max_r,
            seg_len: (4. / 3.) * (std::f32::consts::PI / (2 * n) as f32).tan(),
            seg_angle: 360. / n as f32,
            angle_diff: 360. / n as f32 * 0.05,
            scale: 0.,
            max_speed: MAX_SPEED,
        };
        for i in 0..n {
            blob.single(i);
            blob.two(i);
            blob.two(i);
        }
        blob
    }

    fn single(&mut self, i: usize) {
        let s = &mut self.segments[i];
        s.progress = 0.;
        s.speed = SEGMENT_SPEED + SEGMENT_SPEED_DIFF * random().abs();
    }

    fn two(&mut self, i: usize) {
        let angle = self.seg_angle * i as f32 + random() * self.angle_diff;
        let radius = self.min_r + random().abs() * (self.max_r - self.min_r);
        let s = &mut self.segments[i];
        s.angle = (s.angle.1, angle);
        s.radius = (s.radius.1, radius);
    }

    fn update(&mut self, level: f32, rate: f32) {
        self.scale = level;
        for i in 0..self.segments.len() {
            let s = &mut self.segments[i];
            s.progress += (MIN_SPEED + level * self.max_speed) * s.speed * rate;
            if s.progress >= 1. {
                self.single(i);
                self.two(i);
            }
        }
    }

    fn point(&self, i: usize) -> (f32, f32) {
        let s = &self.segments[i];
        let mix = |v: (f32, f32)| v.0 * (1. - s.progress) + v.1 * s.progress;
        (mix(s.radius), mix(s.angle))
    }

    /// The blob's outline around (0, 0), in style pixels.
    pub(super) fn path(&self, outer_scale: f32) -> Option<sk::Path> {
        let scaled = (self.min_scale + (1. - self.min_scale) * self.scale) * outer_scale;
        if scaled <= 0. {
            return None;
        }
        let rotate = |(x, y): (f32, f32), deg: f32| {
            let (s, c) = deg.to_radians().sin_cos();
            ((x * c - y * s) * scaled, (x * s + y * c) * scaled)
        };
        let n = self.segments.len();
        let mut pb = PathBuilder::new();
        for i in 0..n {
            let (r1, a1) = self.point(i);
            let (r2, a2) = self.point((i + 1) % n);
            let l = self.seg_len * (r1.min(r2) + (r1.max(r2) - r1.min(r2)) / 2.);
            let start1 = rotate((0., -r1), a1);
            let start2 = rotate((l, -r1), a1);
            let end1 = rotate((0., -r2), a2);
            let end2 = rotate((-l, -r2), a2);
            if i == 0 {
                pb.move_to(start1.0, start1.1);
            }
            pb.cubic_to(start2.0, start2.1, end2.0, end2.1, end1.0, end1.1);
        }
        pb.close();
        pb.finish()
    }
}

/// The level and both blobs (`Ui::Paint::Blobs` with `VoiceRecordButton`'s data).
pub(super) struct Blobs {
    pub(super) blobs: [Blob; 2],
    max: f32,
    level: f32,
    to: f32,
    delta: f32,
}

impl Blobs {
    /// `max`: the level of a full circle.
    pub(super) fn new(max: f32) -> Blobs {
        let small = Blob::new(9, 0.605_229, 40., 47.);
        Blobs::of(max, [small, Blob::new(12, 0.553_943, 43., 50.)])
    }

    pub(super) fn of(max: f32, blobs: [Blob; 2]) -> Blobs {
        Blobs {
            max,
            blobs,
            level: 0.,
            to: 0.,
            delta: 0.,
        }
    }

    pub(super) fn set_level(&mut self, value: f32) {
        self.to = value.min(self.max) / self.max;
        self.delta = (self.to - self.level) / LEVEL_DURATION;
    }

    /// `Blobs::updateLevel`: steps of at most a 60th of a second (a longer
    /// frame is several steps, so the speed never depends on the frame rate).
    pub(super) fn update(&mut self, dt_ms: f32) {
        let mut left = dt_ms.min(250.);
        while left > 0. {
            let dt = left.min(1000. / 60.);
            left -= dt;
            self.level += self.delta * dt;
            if (self.delta > 0. && self.level > self.to)
                || (self.delta < 0. && self.level < self.to)
            {
                self.level = self.to;
            }
            for b in &mut self.blobs {
                b.update(self.level, dt / (1000. / 60.));
            }
        }
    }
}

enum Outcome {
    Send,
    Cancel,
}

/// The Play Once button (`TTLButton`).
struct Ttl {
    on: bool,
    active: Fade,
    /// The tip and when it goes (a click shows the active tip for 3 s).
    tip_until: Option<Instant>,
}

struct Rec {
    peer: PeerKey,
    video: bool,
    capture: Capture,
    started: Instant,
    show: Fade,
    closing: Option<Outcome>,
    /// The mouse is over the bar or the circle (`_inField`), animated.
    in_field: bool,
    active: Fade,
    /// The mouse still holds the record button.
    held: bool,
    lock_shown: Fade,
    lock: f32,
    lock_anim: Option<(Instant, f32)>,
    cursor: f32,
    captured: bool,
    counter: f32,
    lock_to_stop: Fade,
    listen: Option<(Listen, tdr_voice::Voice)>,
    listen_shown: Fade,
    ttl: Option<Ttl>,
    /// The circle shows Send (`VoiceRecordButton::Type::Send`) since when.
    send_since: Option<Instant>,
    blobs: Blobs,
    last_tick: Instant,
    last_action: Option<Instant>,
    level_image: Option<Arc<RenderImage>>,
    lock_image: Option<(u64, Arc<RenderImage>)>,
    /// A round video's camera and encoder, its preview's newest frame.
    round: Option<crate::round::RoundRecorder>,
    round_image: Option<(u64, Arc<RenderImage>)>,
    /// A round video reached its limit (`_fullRecord`): paused for good, the
    /// lock goes away and Play Once takes its place.
    full: bool,
}

impl Rec {
    fn locked(&self) -> bool {
        self.lock >= 1.
    }

    fn stop_state(&self) -> bool {
        self.locked() && self.lock_to_stop.value() >= 1.
    }

    fn samples(&self) -> usize {
        self.capture.samples()
    }

    /// `activeAnimationRatio`.
    fn active_ratio(&self) -> f32 {
        if self.locked() {
            1.
        } else {
            self.active.value()
        }
    }

    /// `showListenAnimationRatio`.
    fn listen_ratio(&self) -> f32 {
        let v = self.listen_shown.value();
        if self.listen.is_some() { v * v } else { v }
    }
}

/// Recording state of the message field.
#[derive(Default)]
pub(super) struct RecordUi {
    /// The record button is pressed: when (`_startTimer`).
    press: Option<Instant>,
    rec: Option<Rec>,
    /// The composer's bounds in the window, as last painted.
    pub(super) composer: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The send button's voice <-> round switch: when, and to round.
    pub(super) switch: Option<(Instant, bool)>,
    /// The live text over the bar (voice recordings with "Transcribe while
    /// recording" on).
    pub(super) live: Option<super::live_text::LivePanel>,
}

impl RecordUi {
    /// The bar is up (recording, paused or animating).
    pub(super) fn active(&self) -> bool {
        self.rec.is_some()
    }

    /// The mouse holds the record button (the window follows it).
    pub(super) fn held(&self) -> bool {
        self.press.is_some() || self.rec.as_ref().is_some_and(|r| r.held)
    }

    /// Paused and listening: the send button shows Send.
    pub(super) fn listening(&self) -> bool {
        self.rec.as_ref().is_some_and(|r| r.listen.is_some())
    }
}

pub(super) fn mix_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0., 1.);
    let ch = |shift: u32| {
        let x = ((a.0 >> shift) & 0xff) as f32;
        let y = ((b.0 >> shift) & 0xff) as f32;
        ((x + (y - x) * t).round() as u32) << shift
    };
    Color(ch(24) | ch(16) | ch(8) | ch(0))
}

fn with_alpha(color: Color, alpha: f32) -> Color {
    let a = ((color.0 & 0xff) as f32 * alpha.clamp(0., 1.)).round() as u32;
    Color((color.0 & 0xffff_ff00) | a)
}

pub(super) fn sk_color(color: Color, opacity: f32) -> sk::Color {
    let v = color.0;
    sk::Color::from_rgba8(
        (v >> 24) as u8,
        (v >> 16) as u8,
        (v >> 8) as u8,
        ((v & 0xff) as f32 * opacity.clamp(0., 1.)).round() as u8,
    )
}

/// `FormatVoiceDuration`: "0:05,3".
fn duration_text(samples: usize) -> String {
    let tenths = samples as u64 * 10 / u64::from(tdr_voice::RATE);
    format!(
        "{}{}{}",
        crate::present::duration_text(tenths / 10),
        crate::present::decimal_point(),
        tenths % 10
    )
}

/// The voice <-> round icons of the send button and the circle
/// (`voice_to_video.tgs`, `video_to_voice.tgs` at `historySend.recordSize`),
/// tinted: every frame, cached per color and scale.
pub(super) fn record_icon_frames(
    to_round: bool,
    color: Color,
    scale_factor: f32,
) -> Option<(Arc<RenderImage>, usize, f32)> {
    type Frames = HashMap<(bool, u32, u32), (Arc<RenderImage>, usize)>;
    static FRAMES: LazyLock<Mutex<Frames>> = LazyLock::new(Default::default);
    let side_lg = lg(26.);
    let key = (to_round, color.rgba(), scale_factor.to_bits());
    if let Some((image, count)) = FRAMES.lock().ok()?.get(&key) {
        return Some((image.clone(), *count, side_lg));
    }
    let bytes: &[u8] = if to_round {
        include_bytes!("../../../../assets/tdesktop-animations/chat__voice_to_video.tgs")
    } else {
        include_bytes!("../../../../assets/tdesktop-animations/chat__video_to_voice.tgs")
    };
    let animation = crate::lottie::Animation::from_tgs(bytes)?;
    let side = scale::device(26.).max(1.) as u32;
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
    let image = Arc::new(RenderImage::new(smallvec::SmallVec::from_vec(frames)));
    FRAMES.lock().ok()?.insert(key, (image.clone(), count));
    Some((image, count, side_lg))
}

/// The lottie frames at 60 a second (12 frames: 200 ms).
pub(super) const SWITCH_FRAME_MS: f32 = 1000. / 60.;

/// An image of `count` frames drawn at frame `frame`, `side` logical pixels.
pub(super) fn frame_element(image: Arc<RenderImage>, frame: usize, side: f32) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let _ = window.paint_image(bounds, Corners::default(), image.clone(), frame, false);
        },
    )
    .w(gpui::px(side))
    .h(gpui::px(side))
    .into_any_element()
}

/// Play or pause (`MediaPlayerPlayIcon` of the center control), white,
/// `side` style pixels.
fn play_pause_image(playing: bool, color: Color, side: f32) -> Option<Arc<RenderImage>> {
    type Cache = HashMap<(bool, u32, u32), Arc<RenderImage>>;
    static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);
    let key = (playing, color.0, scale::get().to_bits());
    if let Some(i) = CACHE.lock().ok()?.get(&key) {
        return Some(i.clone());
    }
    let d = scale::device(side).max(1.);
    let mut pixmap = Pixmap::new(d as u32, d as u32)?;
    let k = d / 17.;
    let mut paint = Paint::default();
    paint.set_color(sk_color(color, 1.));
    paint.anti_alias = true;
    if playing {
        for x in [2., 10.] {
            let rect = sk::Rect::from_xywh(x * k, 2. * k, 5. * k, 13. * k)?;
            pixmap.fill_rect(rect, &paint, Transform::identity(), None);
        }
    } else {
        let mut pb = PathBuilder::new();
        pb.move_to(3. * k, 1. * k);
        pb.line_to(16. * k, 8.5 * k);
        pb.line_to(3. * k, 16. * k);
        pb.close();
        let path = pb.finish()?;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let image = crate::vector::to_image(&pixmap);
    CACHE.lock().ok()?.insert(key, image.clone());
    Some(image)
}

/// The lock's icon (`RecordLock::drawProgress`) in `inner` (style px) at
/// device scale: the open shackle turning with `progress`, morphing into the
/// pause bars with `to_stop`.
fn lock_icon_image(
    inner: (f32, f32),
    progress: f32,
    to_stop: f32,
    color: Color,
) -> Option<Arc<RenderImage>> {
    let s = scale::get();
    let (w, h) = (
        scale::device(inner.0).max(1.) as u32,
        scale::device(inner.1).max(1.) as u32,
    );
    let mut pixmap = Pixmap::new(w, h)?;
    let mut paint = Paint::default();
    paint.set_color(sk_color(color, 1.));
    paint.anti_alias = true;
    let (iw, ih) = (14f32, 17f32);
    let line_skip = 3.;
    let arc_w = iw - line_skip * 2.;
    let arc_h = 4.;
    let line_h = 2.;
    let pen = 2.;
    let block_h = 9.;
    let stop_w = 12.;
    let mix = crate::anim::mix;
    let bw = mix(iw, stop_w, to_stop);
    let bh = mix(block_h, stop_w, to_stop);
    let btop = mix(ih - block_h, ((ih - bh) / 2.).round(), to_stop);
    let bx = (iw - bw) / 2.;
    let x_radius = mix(2., 3., to_stop);
    let pause_offset = bw / 2. + 2.;
    let base = Transform::from_scale(s, s)
        .pre_translate(((40. - iw) / 2.).floor(), ((CAP * 2. - ih) / 2.).floor());
    let rounded = |x: f32, y: f32, w: f32, h: f32| -> Option<sk::Path> {
        if w <= 0. || h <= 0. {
            return None;
        }
        let r = x_radius.min(w / 2.).min(h / 2.);
        let ry = 3f32.min(h / 2.);
        let mut pb = PathBuilder::new();
        pb.move_to(x + r, y);
        pb.line_to(x + w - r, y);
        pb.quad_to(x + w, y, x + w, y + ry);
        pb.line_to(x + w, y + h - ry);
        pb.quad_to(x + w, y + h, x + w - r, y + h);
        pb.line_to(x + r, y + h);
        pb.quad_to(x, y + h, x, y + h - ry);
        pb.line_to(x, y + ry);
        pb.quad_to(x, y, x + r, y);
        pb.close();
        pb.finish()
    };
    let offset = mix(0., pause_offset, to_stop);
    for path in [
        rounded(bx, btop, bw - offset, bh),
        rounded(bx + offset, btop, bw - offset, bh),
    ]
    .into_iter()
    .flatten()
    {
        pixmap.fill_path(&path, &paint, FillRule::Winding, base, None);
    }
    let lock_progress = 1. - to_stop;
    if lock_progress > 0. {
        let mut t =
            base.pre_translate(iw - line_skip, btop + to_stop * (line_h + arc_h + pen * 2.));
        if progress > 0. && progress < 1. {
            t = t.pre_rotate(LOCK_ARC_ANGLE * progress);
        }
        let mut pb = PathBuilder::new();
        pb.move_to(0., 0.);
        pb.line_to(0., -line_h);
        // The upper half of the ellipse in (-arc_w, -8, arc_w, 8).
        let (cx, cy, rx, ry) = (
            -arc_w / 2.,
            -line_h - pen - arc_h + arc_h,
            arc_w / 2.,
            arc_h,
        );
        let steps = 16;
        for i in 0..=steps {
            let a = std::f32::consts::PI * i as f32 / steps as f32;
            let (x, y) = (cx + rx * a.cos(), cy - ry * a.sin());
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if progress >= 1. && lock_progress < 1. {
            pb.move_to(-arc_w, -line_h);
            pb.line_to(-arc_w, -line_h * lock_progress);
        }
        if let Some(path) = pb.finish() {
            let stroke = sk::Stroke {
                width: pen * lock_progress,
                line_cap: sk::LineCap::Square,
                ..Default::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, t, None);
        }
    }
    Some(crate::vector::to_image(&pixmap))
}

impl MainView {
    /// The record button was pressed (`prepareOnSendPress` and the start timer).
    pub(super) fn record_press(&mut self, cx: &mut Context<Self>) {
        if self.record.rec.is_some() || self.selected.is_none() {
            return;
        }
        let at = Instant::now();
        self.record.press = Some(at);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(UNIVERSAL).await;
            let _ = this.update(cx, |this, cx| {
                if this.record.press == Some(at) {
                    this.record_start(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `VoiceRecordBar::startRecording`.
    fn record_start(&mut self, cx: &mut Context<Self>) {
        self.record.press = None;
        let Some(peer) = self.selected else {
            return;
        };
        let video = crate::device_settings::record_video();
        // `Recognizer::Allowed`: the live text hears the voice from the start.
        let live = (!video && crate::speech::live_allowed()).then(crate::live::Live::new);
        let round = video.then(crate::round::RoundRecorder::start);
        let tap = match (&live, &round) {
            (_, Some(round)) => Some(round.tap()),
            (Some(live), None) => Some(live.tap()),
            (None, None) => None,
        };
        let capture = match Capture::start(tap) {
            Ok(c) => c,
            Err(e) => {
                tracing::error!("record: {e}");
                self.show_toast("Could not start recording.", None);
                return;
            }
        };
        let now = Instant::now();
        let mut show = Fade::new(0., UNIVERSAL);
        show.set(1.);
        let mut lock_shown = Fade::new(0., LOCK_SHOW);
        lock_shown.set(1.);
        let mut active = Fade::new(1., UNIVERSAL);
        active.set(1.);
        self.record.rec = Some(Rec {
            peer,
            video,
            capture,
            started: now,
            show,
            closing: None,
            in_field: true,
            active,
            held: true,
            lock_shown,
            lock: 0.,
            lock_anim: None,
            cursor: 0.,
            captured: false,
            counter: 0.,
            lock_to_stop: Fade::new(0., UNIVERSAL),
            listen: None,
            listen_shown: Fade::new(0., UNIVERSAL),
            ttl: None,
            send_since: None,
            blobs: Blobs::new(MAX_LEVEL),
            last_tick: now,
            last_action: None,
            level_image: None,
            lock_image: None,
            round,
            round_image: None,
            full: false,
        });
        self.record.live = live.map(super::live_text::LivePanel::new);
        cx.notify();
    }

    /// The mouse moved while holding the record button.
    pub(super) fn record_mouse_moved(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(bar) = self.record_bar_bounds() else {
            return;
        };
        let Some(rec) = &mut self.record.rec else {
            return;
        };
        if !rec.held || rec.locked() {
            return;
        }
        let (x, y) = (f32::from(position.x), f32::from(position.y));
        let (bx, by, bw, bh) = bar;
        let in_bar = x >= bx && x < bx + bw && y >= by && y < by + bh;
        let (cx0, cy0) = (bx + bw - lg(SEND_W) / 2., by + bh / 2.);
        let (dx, dy) = (x - cx0, y - cy0);
        let in_circle = dx * dx + dy * dy <= lg(MAIN_MAX) * lg(MAIN_MAX);
        let in_field = in_bar || in_circle;
        if in_field != rec.in_field {
            rec.in_field = in_field;
            rec.active.set(if in_field { 1. } else { 0. });
        }
        if !rec.lock_shown.animating() && rec.samples() > 0 {
            // `calcLockProgress`: up by the lock's height locks.
            let progress = ((y - by) / -lg(LOCK_H)).clamp(0., 1.);
            if progress > rec.cursor {
                rec.cursor = progress;
            }
        }
        cx.notify();
    }

    /// The mouse was released (or left the window released).
    pub(super) fn record_released(&mut self, cx: &mut Context<Self>) {
        if self.record.press.take().is_some() && self.record.rec.is_none() {
            // A click: the tip and the other type (`checkTipRequired`).
            self.record_toggle_type(cx);
            return;
        }
        let Some(rec) = &mut self.record.rec else {
            return;
        };
        if !rec.held {
            return;
        }
        rec.held = false;
        if rec.locked() {
            return;
        }
        let tip = rec.started.elapsed() < TIP_WINDOW;
        let send = rec.in_field && !tip;
        self.record_stop(send, cx);
        if tip {
            self.record_toggle_type(cx);
        }
    }

    /// The record button switches between voice and round, with its tip.
    fn record_toggle_type(&mut self, cx: &mut Context<Self>) {
        let video = !crate::device_settings::record_video();
        crate::device_settings::set_record_video(video);
        self.record.switch = Some((Instant::now(), video));
        self.show_toast(
            if video {
                "Hold to record video. Click to switch to audio."
            } else {
                "Hold to record audio. Click to switch to video."
            },
            None,
        );
        cx.notify();
    }

    /// `VoiceRecordBar::stop`: the bar hides, then the recording is sent or
    /// dropped.
    pub(super) fn record_stop(&mut self, send: bool, cx: &mut Context<Self>) {
        let Some(rec) = &mut self.record.rec else {
            return;
        };
        if rec.closing.is_some() {
            return;
        }
        rec.held = false;
        rec.closing = Some(if send { Outcome::Send } else { Outcome::Cancel });
        rec.show.set(0.);
        if let Some((listen, _)) = &mut rec.listen
            && listen.playing()
        {
            listen.toggle();
        }
        cx.notify();
    }

    /// The bar went away: what it recorded is sent, or nothing.
    fn record_finish(&mut self, cx: &mut Context<Self>) {
        let Some(rec) = self.record.rec.take() else {
            return;
        };
        self.record.live = None;
        let send = matches!(rec.closing, Some(Outcome::Send));
        let view_once = rec.ttl.as_ref().is_some_and(|t| t.on);
        let peer = rec.peer;
        let _ = self.commands.send(Command::SendAction {
            peer,
            action: tdr_data::OutAction::Cancel,
        });
        if let Some(round) = rec.round {
            drop(rec.capture);
            let poster = rec.round_image.map(|(_, image)| image);
            if !send && let Some(image) = poster.clone() {
                crate::video::replaced(image);
            }
            if send {
                let duration_ms = round.duration_ms();
                let reply = self.reply_line_for_echo(peer);
                let reply_to = self.take_reply_for_send(peer);
                self.stick_to_bottom = true;
                // The local copy shows at once, while the video is finished
                // and uploaded (its size estimated by the bitrate).
                let estimate = (duration_ms as usize * ROUND_BYTES_PER_SECOND) / 1000;
                let progress_key = self.echo_recorded(
                    peer,
                    tdr_data::media::DocKind::Round,
                    duration_ms,
                    &[],
                    crate::round::SIDE,
                    estimate,
                    reply,
                );
                // The camera's last frame stands in the circle while the
                // video is finished.
                if let Some(image) = poster {
                    match &progress_key {
                        Some(key) => self.set_upload_poster(key.clone(), image),
                        None => crate::video::replaced(image),
                    }
                }
                let commands = self.commands.clone();
                round.finish(move |mp4| {
                    let Some(mp4) = mp4 else {
                        let _ = commands.send(Command::RecordedFailed { peer });
                        return;
                    };
                    let _ = commands.send(Command::SendRecorded {
                        peer,
                        media: tdr_data::OutRecorded::Round {
                            mp4,
                            duration_ms,
                            side: crate::round::SIDE,
                            view_once,
                        },
                        reply_to,
                        progress_key,
                    });
                });
            }
        } else if send && let Some(voice) = rec.capture.finish() {
            let reply = self.reply_line_for_echo(peer);
            let reply_to = self.take_reply_for_send(peer);
            self.stick_to_bottom = true;
            let waveform = tdr_voice::encode_waveform(&voice.waveform);
            let progress_key = self.echo_recorded(
                peer,
                tdr_data::media::DocKind::Voice,
                voice.duration_ms,
                &waveform,
                0,
                voice.ogg.len(),
                reply,
            );
            let _ = self.commands.send(Command::SendRecorded {
                peer,
                media: tdr_data::OutRecorded::Voice {
                    ogg: voice.ogg,
                    duration_ms: voice.duration_ms,
                    waveform,
                    view_once,
                },
                reply_to,
                progress_key,
            });
        }
        cx.notify();
    }

    /// The reply the next message sends (the field's reply, or the thread's
    /// root), taken from the field.
    pub(super) fn take_reply_for_send(&mut self, peer: PeerKey) -> Option<tdr_data::OutReply> {
        let root = self.thread.as_ref().and_then(|t| t.root);
        match (self.reply_to.remove(&peer), root) {
            (Some(r), root) => Some(tdr_data::OutReply {
                msg_id: r.msg_id,
                top_id: root,
                quote: r.quote,
            }),
            (None, Some(root)) => Some(tdr_data::OutReply {
                msg_id: root,
                top_id: Some(root),
                quote: None,
            }),
            (None, None) => None,
        }
    }

    /// The text of the discard box.
    pub(super) fn record_discard_text(&self) -> &'static str {
        let rec = self.record.rec.as_ref();
        let video = rec.is_some_and(|r| r.video);
        match (rec.is_some_and(|r| r.listen.is_some()), video) {
            (true, false) => "Do you want to discard your recorded voice message?",
            (true, true) => "Do you want to discard your recorded video message?",
            (false, false) => "Do you want to stop recording and discard your voice message?",
            (false, true) => "Do you want to stop recording and discard your video message?",
        }
    }

    /// "Discard" in the box: the recording goes.
    pub(super) fn record_discard(&mut self, cx: &mut Context<Self>) {
        self.record_stop(false, cx);
    }

    /// Esc while the bar is up asks to discard (`showDiscardBox`).
    pub(super) fn record_escape(&mut self) -> bool {
        if self
            .record
            .rec
            .as_ref()
            .is_some_and(|r| r.closing.is_none())
        {
            self.layers
                .show_layer(super::layers::LayerBox::DiscardRecording);
            return true;
        }
        false
    }

    /// Enter sends while locked or listening.
    pub(super) fn record_key(&mut self, e: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let locked = self
            .record
            .rec
            .as_ref()
            .is_some_and(|r| r.closing.is_none() && (r.locked() || r.listen.is_some()));
        if locked && e.keystroke.key == "enter" && !self.layers.any() {
            self.record_stop(true, cx);
            return true;
        }
        false
    }

    /// The send button's click while listening sends the recording.
    pub(super) fn record_send_clicked(&mut self, cx: &mut Context<Self>) -> bool {
        if self.record.listening() {
            self.record_stop(true, cx);
            return true;
        }
        false
    }

    /// Pause (`stopRecording(StopType::Listen)`): the listen state.
    fn record_pause(&mut self, cx: &mut Context<Self>) {
        let Some(rec) = &mut self.record.rec else {
            return;
        };
        if rec.listen.is_some() || rec.closing.is_some() {
            return;
        }
        let voice = rec.capture.pause();
        if voice.ogg.is_empty() {
            self.record_stop(false, cx);
            return;
        }
        if let Some(round) = &rec.round {
            round.set_paused(true);
        }
        if let Some(live) = &mut self.record.live {
            live.pause();
        }
        rec.listen = Some((Listen::new(&voice), voice));
        rec.listen_shown = Fade::new(0., UNIVERSAL);
        rec.listen_shown.set(1.);
        cx.notify();
    }

    /// The lock in the listen state resumes recording.
    fn record_resume(&mut self, cx: &mut Context<Self>) {
        let Some(rec) = &mut self.record.rec else {
            return;
        };
        // A full round video can't go on.
        if rec.full || rec.listen.take().is_none() {
            return;
        }
        rec.capture.resume();
        if let Some(round) = &rec.round {
            round.set_paused(false);
        }
        if let Some(live) = &mut self.record.live {
            live.resume();
        }
        rec.listen_shown = Fade::new(1., UNIVERSAL * 2);
        rec.listen_shown.set(0.);
        cx.notify();
    }

    /// Per frame: levels, blobs, the lock's float, timers.
    pub(super) fn record_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected;
        let Some(rec) = &mut self.record.rec else {
            return;
        };
        // Another chat: the recording goes (`hideFast`).
        if Some(rec.peer) != selected && rec.closing.is_none() {
            rec.closing = Some(Outcome::Cancel);
            rec.show = Fade::new(0., UNIVERSAL);
        }
        if rec.closing.is_some() && !rec.show.animating() {
            self.record_finish(cx);
            self.focus_chat(window, cx);
            return;
        }
        let now = Instant::now();
        let dt = now.duration_since(rec.last_tick).as_secs_f32() * 1000.;
        rec.last_tick = now;
        rec.blobs.set_level(f32::from(rec.capture.level()));
        rec.blobs.update(dt);
        // "Transcribe while recording" turned off: the live text goes.
        if self.record.live.is_some() && !crate::speech::live_allowed() {
            self.record.live = None;
        }
        if let Some(live) = &mut self.record.live {
            live.level = rec.blobs.level;
            if rec.locked() {
                live.lock();
            }
        }
        // `FloatingState`: the lock breathes until the mouse takes it.
        if !rec.locked() && rec.lock_anim.is_none() {
            const THRESHOLD: f32 = 0.35;
            if rec.cursor > THRESHOLD {
                rec.captured = true;
            }
            let target = if rec.captured {
                if rec.cursor < 0.01 {
                    rec.captured = false;
                    rec.counter = 0.;
                }
                rec.cursor
            } else {
                let ratio = (1. - (rec.counter % std::f32::consts::TAU).cos()) * 0.5;
                rec.counter += 0.01 * dt / (1000. / 60.);
                crate::anim::mix(rec.cursor, THRESHOLD, ratio)
            };
            // `requestPaintProgress`: a jump from nothing animates.
            if rec.lock == 0. && target > 0.3 {
                rec.lock_anim = Some((now, target));
            } else {
                rec.lock = target;
            }
        }
        if let Some((start, to)) = rec.lock_anim {
            let t = (start.elapsed().as_secs_f32() / UNIVERSAL.as_secs_f32()).min(1.);
            rec.lock = to * t;
            if t >= 1. {
                rec.lock_anim = None;
            }
        }
        if rec.locked() && rec.lock_to_stop.value() == 0. && !rec.lock_to_stop.animating() {
            // `locks()`: Send, the pause button, Play Once.
            rec.held = false;
            rec.lock_to_stop.set(1.);
            rec.send_since = Some(now);
            let private = self
                .dialogs
                .iter()
                .find(|d| d.peer == rec.peer)
                .is_some_and(|d| d.kind == tdr_data::describe::PeerKind::User && !d.is_saved);
            if private {
                rec.ttl = Some(Ttl {
                    on: false,
                    active: Fade::new(0., UNIVERSAL),
                    tip_until: None,
                });
            }
        }
        if let Some((listen, _)) = &mut rec.listen {
            listen.check_ended();
        }
        let samples = rec.samples();
        if let Some(round) = &rec.round
            && rec.closing.is_none()
        {
            if round.camera_failed() {
                // `lng_record_video_problem`.
                self.record_stop(false, cx);
                self.show_toast("Could not record video. Please check your camera.", None);
                return;
            }
            if rec.listen.is_none() && round.duration_ms() >= crate::round::MAX_MS {
                // `update.finished`: the listen state, nothing is sent yet.
                rec.full = true;
                rec.held = false;
                rec.lock = 1.;
                rec.lock_shown = Fade::new(1., LOCK_SHOW);
                rec.lock_shown.set(0.);
                self.record_pause(cx);
                return;
            }
        }
        if samples >= MAX_SAMPLES && rec.closing.is_none() && rec.listen.is_none() {
            let send = rec.in_field || rec.locked();
            self.record_stop(send, cx);
            return;
        }
        if rec.closing.is_none()
            && rec.listen.is_none()
            && rec.last_action.is_none_or(|t| t.elapsed() >= ACTION_EVERY)
        {
            rec.last_action = Some(now);
            let action = if rec.video {
                tdr_data::OutAction::RecordRound
            } else {
                tdr_data::OutAction::RecordVoice
            };
            let _ = self.commands.send(Command::SendAction {
                peer: rec.peer,
                action,
            });
        }
        // 30 frames a second while the bar is up (`repaint`).
        crate::repaint::after_ms(33);
    }

    /// The bar's place: (left, top, width, height) in the window.
    fn record_bar_bounds(&self) -> Option<(f32, f32, f32, f32)> {
        let b = self.record.composer.get()?;
        let h = lg(BAR_H);
        Some((
            f32::from(b.origin.x),
            f32::from(b.origin.y + b.size.height) - h,
            f32::from(b.size.width),
            h,
        ))
    }

    /// What the composer draws for recording: its bounds' tracker, the bar,
    /// the level circle, the lock and Play Once.
    pub(super) fn render_record(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tracker = {
            let cell = self.record.composer.clone();
            canvas(move |bounds, _, _| cell.set(Some(bounds)), |_, _, _, _| {})
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .into_any_element()
        };
        let mut out = vec![tracker];
        if self.record.rec.is_none() {
            return out;
        }
        let Some((_, _, width, _)) = self.record_bar_bounds() else {
            return out;
        };
        let show = self.record.rec.as_ref().map_or(0., |r| r.show.value());
        out.extend(self.render_round_preview(width));
        out.extend(self.render_live_text(width, show, window, cx));
        out.push(self.render_record_bar(width, window, cx));
        out.extend(self.render_record_level(window, cx));
        out.extend(self.render_record_lock(window, cx));
        out.extend(self.render_record_ttl(window, cx));
        out
    }

    fn render_record_bar(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let rec = self.record.rec.as_ref().expect("bar");
        let show = rec.show.value();
        let listen = rec.listen_ratio();
        let opacity = show.min(1. - listen);
        let f = scale::font(FONT);
        let bar_h = lg(BAR_H);
        let center = (bar_h / 2.).floor();
        // The red dot (`drawRedCircle`), the duration (`drawDuration`).
        let phase = rec.started.elapsed().as_secs_f32() * 1000. / 400.;
        let red = 1. - phase.sin().abs();
        let radius = lg(SIGNAL_RADIUS) * show;
        let dot_left = center - lg(SIGNAL_RADIUS);
        let duration = duration_text(rec.samples());
        let duration_left = dot_left + 2. * lg(SIGNAL_RADIUS) + lg(DURATION_SKIP);
        let duration_w = super::text_width(
            window,
            &duration_text(MAX_SAMPLES),
            FONT,
            gpui::FontWeight::NORMAL,
        );
        // The message (`drawMessage`), centered between the duration and the
        // send button; it fades as the lock turns into the pause button.
        let message = "Release outside this field to cancel";
        let text_w = super::text_width(window, message, FONT, gpui::FontWeight::NORMAL).ceil();
        let left = duration_left + duration_w + lg(TEXT_LEFT);
        let right = width - lg(SEND_W) - lg(TEXT_RIGHT);
        let msg_w = if right - left < text_w {
            lg(TEXT_WRAP)
        } else {
            text_w
        };
        let msg_left = left + (right - left - msg_w) / 2.;
        let to_stop = rec.lock_to_stop.value();
        let msg_color = mix_color(
            p.window_sub_text_fg,
            p.history_send_icon_fg,
            1. - rec.active_ratio(),
        );
        let stop_state = rec.stop_state();
        let recording = div()
            .absolute()
            .size_full()
            .opacity(opacity)
            .child(
                div()
                    .absolute()
                    .left(gpui::px(dot_left + lg(SIGNAL_RADIUS) - radius + lg(1.)))
                    .top(gpui::px(dot_left + lg(SIGNAL_RADIUS) - radius + lg(1.)))
                    .size(gpui::px(radius * 2.))
                    .rounded_full()
                    .bg(c(p.attention_button_fg))
                    .opacity(red),
            )
            .child(
                div()
                    .absolute()
                    .left(gpui::px(duration_left))
                    .top(gpui::px((bar_h - f.height) / 2.))
                    .text_size(f.size)
                    .line_height(f.line_height())
                    .text_color(c(p.history_compose_area_fg))
                    .child(duration),
            )
            .when(to_stop < 1., |d| {
                d.child(
                    div()
                        .absolute()
                        .left(gpui::px(msg_left))
                        .w(gpui::px(msg_w + 1.))
                        .top_0()
                        .h(gpui::px(bar_h))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_center()
                        .text_size(f.size)
                        .line_height(f.line_height())
                        .text_color(c(msg_color))
                        .opacity(1. - to_stop)
                        .child(message),
                )
            })
            .when(to_stop > 0., |d| {
                // `CancelButton`: "Cancel" in the middle.
                d.child(
                    div()
                        .id("record-cancel")
                        .absolute()
                        .left(gpui::px((width - lg(CANCEL_W)) / 2.))
                        .top_0()
                        .w(px(CANCEL_W))
                        .h(gpui::px(bar_h))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(f.size)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(c(p.history_send_icon_fg))
                        .opacity(to_stop)
                        .when(stop_state, |d| d.cursor_pointer())
                        .child("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.record.rec.as_ref().is_some_and(Rec::stop_state) {
                                this.record_stop(false, cx);
                            }
                        })),
                )
            });
        let listen_el = (listen > 0.).then(|| self.render_record_listen(width, window, cx));
        div()
            .id("record-bar")
            .absolute()
            .left_0()
            .bottom_0()
            .w_full()
            .h(gpui::px(bar_h))
            .bg(c(p.history_compose_area_bg))
            .opacity(show)
            .occlude()
            .child(recording)
            .children(listen_el)
            .into_any_element()
    }

    /// `ListenWrap`: delete, the waveform with the play control.
    fn render_record_listen(
        &self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let rec = self.record.rec.as_ref().expect("bar");
        let progress = rec.listen_shown.value();
        let showing = rec.listen.is_some();
        let bar_h = lg(BAR_H);
        let [ml, mt, mr, mb] = WAVE_BG.map(lg);
        let bg_full = (ml, mt, width - ml - mr, bar_h - mt - mb);
        let delete_icon_left = lg(10.);
        let remove_w = lg(SEND_W);
        let send_w = lg(SEND_W);
        let hide = if showing {
            0.
        } else {
            crate::anim::mix(lg(HIDE_WAVE_OFFSET), 0., progress)
        };
        let grow = if showing { progress } else { 1. };
        let right_m = crate::anim::mix(delete_icon_left, send_w, grow);
        let left_m = crate::anim::mix(width - delete_icon_left - bg_full.3, remove_w, grow);
        let bg = (
            bg_full.0 + left_m - hide,
            bg_full.1,
            (bg_full.2 - left_m - right_m).max(0.),
            bg_full.3,
        );
        let radius = lg(WAVE_RADIUS);
        let wave_color = p.window_fg_active;
        let (play_progress, playing) = rec
            .listen
            .as_ref()
            .map_or((0., false), |(l, _)| (l.progress(), l.playing()));
        let waveform: Vec<u8> = rec
            .listen
            .as_ref()
            .map(|(_, v)| v.waveform.clone())
            .unwrap_or_default();
        let duration_ms = rec.listen.as_ref().map_or(0, |(_, v)| v.duration_ms);
        let f = scale::font(FONT);
        let duration = crate::present::duration_text(duration_ms / 1000);
        let duration_w =
            super::text_width(window, &duration, FONT, gpui::FontWeight::NORMAL).ceil();
        let center = (bg.0 + radius, bg.2 - 2. * radius);
        let wave_rect = (
            center.0 + lg(HANDLE_W),
            bg.1 + (bg.3 - lg(17.)) / 2.,
            (center.1 - 2. * lg(HANDLE_W)).max(0.),
            lg(17.),
        );
        // The center control (play/pause and the duration).
        let control_h = lg(CONTROL_H);
        let icon_only = 2. * lg(CONTROL_PADDING) + control_h;
        let full = icon_only + lg(CONTROL_TEXT_SKIP) + duration_w;
        let control_w = if center.1 - 2. * lg(5.) >= full {
            full
        } else {
            icon_only
        };
        let control_x = center.0 + (center.1 - control_w) / 2.;
        let control_y = bg.1 + (bg.3 - control_h) / 2.;
        let icon_left = control_x + lg(CONTROL_PADDING).min((control_w - control_h) / 2.);
        let play_side = 17. * 0.6;
        let play_image = play_pause_image(playing, wave_color, play_side);
        let wave_el = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let at = Bounds::new(
                    point(
                        bounds.origin.x + gpui::px(wave_rect.0),
                        bounds.origin.y + gpui::px(wave_rect.1),
                    ),
                    gpui::size(gpui::px(wave_rect.2), gpui::px(wave_rect.3)),
                );
                super::media::paint_waveform(
                    window,
                    at,
                    &waveform,
                    c(wave_color),
                    c(with_alpha(wave_color, WAVE_INACTIVE_ALPHA)),
                    play_progress,
                );
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let control = div()
            .id("record-listen-play")
            .absolute()
            .left(gpui::px(control_x))
            .top(gpui::px(control_y))
            .w(gpui::px(control_w))
            .h(gpui::px(control_h))
            .rounded(gpui::px(control_h / 2.))
            .bg(c(p.history_send_icon_fg))
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .left(gpui::px(
                        icon_left - control_x + (control_h - lg(play_side)) / 2.,
                    ))
                    .top(gpui::px((control_h - lg(play_side)) / 2.))
                    .children(play_image.map(|i| frame_element(i, 0, lg(play_side)))),
            )
            .when(control_w > icon_only, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(gpui::px(icon_left - control_x + control_h))
                        .top(gpui::px((control_h - f.height) / 2.))
                        .text_size(f.size)
                        .line_height(f.line_height())
                        .text_color(c(wave_color))
                        .child(duration),
                )
            })
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(rec) = &mut this.record.rec
                    && let Some((listen, _)) = &mut rec.listen
                {
                    listen.toggle();
                }
                cx.notify();
            }));
        let delete = div()
            .id("record-delete")
            .absolute()
            .left_0()
            .top_0()
            .w(gpui::px(remove_w))
            .h(gpui::px(bar_h))
            .cursor_pointer()
            .child(div().absolute().left(px(10.)).top(px(11.)).child(icon(
                Icon::RecordDelete,
                p.history_compose_icon_fg,
                window,
            )))
            .on_click(cx.listener(|this, _, _, cx| {
                this.record_stop(false, cx);
            }));
        div()
            .absolute()
            .size_full()
            .opacity(progress)
            .child(
                div()
                    .absolute()
                    .left(gpui::px(bg.0))
                    .top(gpui::px(bg.1))
                    .w(gpui::px(bg.2))
                    .h(gpui::px(bg.3))
                    .rounded(gpui::px(radius))
                    .bg(c(with_alpha(p.history_send_icon_fg, WAVE_OUTSIDE_ALPHA))),
            )
            .child(wave_el)
            .when(progress >= 1., |d| d.child(control).child(delete))
            .into_any_element()
    }

    /// `VoiceRecordButton`: the blobs and the circle over the send button,
    /// its icon (the voice or round icon, or Send once locked).
    fn render_record_level(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette();
        let scale_factor = window.scale_factor();
        let rec = self.record.rec.as_mut()?;
        let show = rec.show.value() * (1. - rec.listen_ratio());
        if show <= 0. {
            if let Some(old) = rec.level_image.take() {
                crate::video::replaced(old);
            }
            return None;
        }
        let color = mix_color(
            p.attention_button_fg,
            p.window_bg_active,
            rec.active_ratio(),
        );
        let side = scale::device(BLOB_MAX * 2.).max(1.);
        let mut pixmap = Pixmap::new(side as u32, side as u32)?;
        let s = scale::get();
        let center = Transform::from_scale(s, s).pre_translate(BLOB_MAX, BLOB_MAX);
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        paint.set_color(sk_color(color, BLOB_ALPHA));
        for blob in &rec.blobs.blobs {
            if let Some(path) = blob.path(show) {
                pixmap.fill_path(&path, &paint, FillRule::Winding, center, None);
            }
        }
        let radius = (MAIN_MIN + (MAIN_MAX - MAIN_MIN) * rec.blobs.level) * show;
        paint.set_color(sk_color(color, 1.));
        if let Some(circle) = PathBuilder::from_circle(0., 0., radius.max(0.1)) {
            pixmap.fill_path(&circle, &paint, FillRule::Winding, center, None);
        }
        let image = crate::vector::to_image(&pixmap);
        if let Some(old) = rec.level_image.replace(image.clone()) {
            crate::video::replaced(old);
        }
        // The icon: the state change scales it through zero (`kDuration`).
        let switch = rec.send_since.map_or(1., |t| {
            (t.elapsed().as_secs_f32() / (UNIVERSAL * 2).as_secs_f32()).min(1.)
        });
        let icon_scale = ((std::f32::consts::TAU * switch).cos() + 1.) * 0.5;
        let send = rec.send_since.is_some() && switch >= 0.5;
        let icon_el: AnyElement = if send {
            div()
                .relative()
                .left(px(2.))
                .child(icon(Icon::Send, p.window_fg_active, window))
                .into_any_element()
        } else {
            let to_round = !rec.video;
            match record_icon_frames(to_round, p.window_fg_active, scale_factor) {
                Some((image, _, side)) => frame_element(image, 0, side),
                None => icon(Icon::InputRecord, p.window_fg_active, window).into_any_element(),
            }
        };
        let full = lg(BLOB_MAX * 2.);
        let send_center_from_right = lg(SEND_W) / 2.;
        let locked = rec.locked();
        Some(
            div()
                .id("record-level")
                .absolute()
                .right(gpui::px(send_center_from_right - full / 2.))
                .bottom(gpui::px(lg(BAR_H) / 2. - full / 2.))
                .size(gpui::px(full))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let _ = window.paint_image(
                                bounds,
                                Corners::default(),
                                image.clone(),
                                0,
                                false,
                            );
                        },
                    )
                    .absolute()
                    .size_full(),
                )
                .child(
                    div()
                        .absolute()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(show)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(gpui::px(lg(26.) * icon_scale.max(0.01)))
                                .overflow_hidden()
                                .child(icon_el),
                        ),
                )
                .when(locked, |d| {
                    // A click in the circle sends (`setLevelAsSend`).
                    d.child(
                        div()
                            .id("record-level-send")
                            .absolute()
                            .left(gpui::px(full / 2. - lg(MAIN_MAX)))
                            .top(gpui::px(full / 2. - lg(MAIN_MAX)))
                            .size(gpui::px(lg(MAIN_MAX) * 2.))
                            .rounded_full()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.record_stop(true, cx);
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    /// `RecordLock` over the send button.
    fn render_record_lock(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette();
        let rec = self.record.rec.as_mut()?;
        let shown = rec.lock_shown.value()
            * if rec.closing.is_some() {
                rec.show.value()
            } else {
                1.
            };
        if shown <= 0. {
            return None;
        }
        let stop_state = rec.stop_state();
        let to_stop = rec.lock_to_stop.value();
        let progress = rec.lock.clamp(0., 1.);
        let pause_to_input = rec.listen_shown.value();
        // The widget: 133 tall, 48 once a pause button; the circle slides down.
        let h = if stop_state { LOCK_W } else { LOCK_H };
        let top_shift = if rec.locked() && !stop_state {
            crate::anim::mix(0., h - SHADOW_CAP * 2., to_stop)
        } else {
            0.
        };
        // `DrawLockCircle`, in style pixels from the widget's top.
        let top_margin = crate::anim::mix((h / 4.).floor(), 0., progress).round();
        let bottom_margin = crate::anim::mix(0., h - SHADOW_CAP * 2., progress).round();
        let full = (top_shift + top_margin, h - bottom_margin - top_margin);
        let inner = (full.0 + LOCK_MARGIN, full.1 - 2. * LOCK_MARGIN);
        let content = (inner.0 + CAP, (inner.1 - 2. * CAP).max(0.));
        let content_shadow = (full.0 + SHADOW_CAP, (full.1 - 2. * SHADOW_CAP).max(0.));
        let at = |y: f32| gpui::px(lg(y));
        let mut layers: Vec<AnyElement> = Vec::new();
        // The capsule (`historyRecordLockTop`, `...Body` stretched, `...Bottom`
        // over their shadows) drawn whole: stretched mask pieces leave seams.
        let _ = (content, content_shadow);
        layers.push(
            div()
                .absolute()
                .left(px(LOCK_MARGIN))
                .top(at(inner.0))
                .w(px(LOCK_W - 2. * LOCK_MARGIN))
                .h(at(inner.1.max(2. * CAP)))
                .rounded(px(CAP))
                .bg(c(p.history_to_down_bg))
                .shadow(vec![gpui::BoxShadow {
                    color: c(p.history_to_down_shadow).into(),
                    offset: gpui::point(gpui::px(0.), px(1.)),
                    blur_radius: px(4.),
                    spread_radius: gpui::px(0.),
                }])
                .into_any_element(),
        );
        if progress < 1. {
            layers.push(
                div()
                    .absolute()
                    .left(px(LOCK_MARGIN))
                    .w(px(LOCK_W - 2. * LOCK_MARGIN))
                    .top(at(content.0 + content.1 - 12.))
                    .h(px(24.))
                    .flex()
                    .justify_center()
                    .opacity(1. - progress)
                    .child(icon(Icon::RecordLockArrow, p.history_to_down_fg, window))
                    .into_any_element(),
            );
        }
        // The icon (an image while it changes).
        let key = ((progress * 1000.) as u64) << 32
            | ((to_stop * 1000.) as u64) << 16
            | (inner.1 * 4.) as u64;
        let image = match &rec.lock_image {
            Some((k, image)) if *k == key => Some(image.clone()),
            _ => {
                let image = lock_icon_image(
                    (LOCK_W - 2. * LOCK_MARGIN, inner.1.max(1.)),
                    progress,
                    to_stop,
                    p.history_to_down_fg,
                );
                if let Some(image) = &image
                    && let Some((_, old)) = rec.lock_image.replace((key, image.clone()))
                {
                    crate::video::replaced(old);
                }
                image
            }
        };
        if let Some(image) = image {
            let (w, h_img) = (lg(LOCK_W - 2. * LOCK_MARGIN), lg(inner.1.max(1.)));
            layers.push(
                div()
                    .absolute()
                    .left(px(LOCK_MARGIN))
                    .top(at(inner.0))
                    .w(gpui::px(w))
                    .h(gpui::px(h_img))
                    .opacity(1. - pause_to_input)
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let _ = window.paint_image(
                                    bounds,
                                    Corners::default(),
                                    image.clone(),
                                    0,
                                    false,
                                );
                            },
                        )
                        .size_full(),
                    )
                    .into_any_element(),
            );
        }
        if pause_to_input > 0. {
            // The resume icon over the pause bars (`historyRecordLockInput`).
            let glyph = if rec.video {
                Icon::RecordLockRound
            } else {
                Icon::Dictation
            };
            layers.push(
                div()
                    .absolute()
                    .left(px(LOCK_MARGIN))
                    .top(at(inner.0))
                    .w(px(LOCK_W - 2. * LOCK_MARGIN))
                    .h(px(CAP * 2.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(pause_to_input)
                    .child(icon(glyph, p.history_to_down_fg, window))
                    .into_any_element(),
            );
        }
        let right = crate::anim::mix(-LOCK_W, LOCK_RIGHT, shown);
        let listening = rec.listen.is_some();
        Some(
            div()
                .id("record-lock")
                .absolute()
                .right(px(right))
                .bottom(gpui::px(lg(BAR_H) + lg(LOCK_ABOVE)))
                .w(px(LOCK_W))
                .h(px(h))
                .when(stop_state, |d| d.cursor_pointer())
                .children(layers)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.record.rec.as_ref().is_some_and(Rec::stop_state) {
                        return;
                    }
                    if listening {
                        this.record_resume(cx);
                    } else {
                        this.record_pause(cx);
                    }
                }))
                .into_any_element(),
        )
    }

    /// The Play Once button above the lock (`TTLButton`) and its tip.
    fn render_record_ttl(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.palette();
        let Some(rec) = self.record.rec.as_ref() else {
            return Vec::new();
        };
        let Some(ttl) = &rec.ttl else {
            return Vec::new();
        };
        let value = if rec.closing.is_some() {
            rec.show.value()
        } else {
            rec.lock_to_stop.value()
        };
        if value <= 0. {
            return Vec::new();
        }
        let right = crate::anim::mix(-LOCK_W, LOCK_RIGHT, value);
        // `updateTTLGeometry`: down in the lock's place once it went.
        let lock_left = if rec.full { rec.lock_shown.value() } else { 1. };
        let bottom = lg(BAR_H) + lg(LOCK_ABOVE) + lg(LOCK_W) * lock_left;
        let a = ttl.active.value();
        let center = |glyph: Icon, color: Color, opacity: f32| {
            div()
                .absolute()
                .left(px(LOCK_MARGIN))
                .top(px(LOCK_MARGIN))
                .w(px(LOCK_W - 2. * LOCK_MARGIN))
                .h(px(LOCK_W - 2. * LOCK_MARGIN))
                .flex()
                .items_center()
                .justify_center()
                .opacity(opacity)
                .child(icon(glyph, color, window))
        };
        let button = div()
            .id("record-ttl")
            .absolute()
            .right(px(right))
            .bottom(gpui::px(bottom))
            .size(px(LOCK_W))
            .cursor_pointer()
            .child(div().absolute().left_0().top_0().child(icon(
                Icon::RecordLockTopShadow,
                p.history_to_down_shadow,
                window,
            )))
            .child(div().absolute().left_0().top(px(SHADOW_CAP)).child(icon(
                Icon::RecordLockBottomShadow,
                p.history_to_down_shadow,
                window,
            )))
            .child(
                div()
                    .absolute()
                    .left(px(LOCK_MARGIN))
                    .top(px(LOCK_MARGIN))
                    .child(icon(Icon::RecordLockTop, p.history_to_down_bg, window)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(LOCK_MARGIN))
                    .top(px(LOCK_MARGIN + CAP))
                    .child(icon(Icon::RecordLockBottom, p.history_to_down_bg, window)),
            )
            .child(center(
                Icon::VoiceOnceInactive,
                p.window_sub_text_fg,
                1. - a,
            ))
            .when(a > 0., |d| {
                d.child(center(Icon::VoiceOnceBg, p.history_send_icon_fg, a))
                    .child(center(Icon::VoiceOnceNumber, p.window_fg_active, a))
            })
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(rec) = &mut this.record.rec
                    && let Some(ttl) = &mut rec.ttl
                {
                    ttl.on = !ttl.on;
                    ttl.active.set(if ttl.on { 1. } else { 0. });
                    ttl.tip_until = ttl.on.then(|| Instant::now() + Duration::from_secs(3));
                    crate::device_settings::set_ttl_tip_hidden();
                }
                cx.notify();
            }));
        let mut out = vec![button.into_any_element()];
        // The tip left of it: the first one until clicked, then the active
        // one for 3 s after turning it on.
        let first = !crate::device_settings::ttl_tip_hidden();
        let active_tip = ttl.tip_until.is_some_and(|t| t > Instant::now());
        if (first || active_tip) && rec.listen.is_none() && value >= 1. {
            let (plain, bold) = if first {
                ("Click to set this message to ", Some("Play Once"))
            } else if rec.video {
                ("The recipient will be able to watch only once.", None)
            } else {
                ("The recipient will be able to listen only once.", None)
            };
            let f = scale::font(14.);
            out.push(
                div()
                    .absolute()
                    .right(gpui::px(lg(LOCK_W) + lg(LOCK_RIGHT) + lg(10.)))
                    .bottom(gpui::px(bottom + lg(8.) - lg(4.)))
                    .px(px(14.))
                    .py(px(9.))
                    .rounded(px(11.))
                    .bg(c(p.toast_bg))
                    .text_color(c(p.toast_fg))
                    .text_size(f.size)
                    .line_height(f.line_height())
                    .flex()
                    .whitespace_nowrap()
                    .child(plain)
                    .children(bold.map(|b| {
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(format!("{b}."))
                    }))
                    .into_any_element(),
            );
            if active_tip {
                crate::repaint::after_ms(200);
            }
        }
        out
    }

    /// `RoundVideoRecorder`'s preview: the round in the middle of the chat
    /// (title bar to the composer's bottom), its shadow, the white progress
    /// arc from the top; it grows from 0.7 as it fades in and out.
    fn render_round_preview(&mut self, composer_w: f32) -> Option<AnyElement> {
        let composer = self.record.composer.get()?;
        let p = self.palette();
        let rec = self.record.rec.as_mut()?;
        let round = rec.round.as_ref()?;
        let frame = round.frame();
        let progress = (round.duration_ms() as f32 / crate::round::MAX_MS as f32).min(1.);
        if let Some((serial, bgra)) = frame
            && rec.round_image.as_ref().is_none_or(|(s, _)| *s != serial)
            && let Some(buffer) = image::RgbaImage::from_raw(
                crate::round::SIDE,
                crate::round::SIDE,
                bgra.as_ref().clone(),
            )
        {
            let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
                buffer
            )]));
            if let Some((_, old)) = rec.round_image.replace((serial, image)) {
                crate::video::replaced(old);
            }
        }
        let image = rec.round_image.as_ref().map(|(_, i)| i.clone());
        // `kMinScale`, the opacity squared (`_fadeAnimation`).
        let shown = rec.show.value();
        let scale_now = 0.7 + 0.3 * shown;
        let side = lg(ROUND_SIDE) * scale_now;
        let stroke = lg(ROUND_STROKE);
        let top_in_window = crate::ui::TITLE_HEIGHT;
        let bottom_in_window = f32::from(composer.origin.y + composer.size.height);
        let center_y = (top_in_window + bottom_in_window) / 2. - f32::from(composer.origin.y);
        let center_x = composer_w / 2.;
        let left = center_x - side / 2.;
        let top = center_y - side / 2.;
        let placeholder = c(p.window_bg_over);
        Some(
            div()
                .absolute()
                .left(gpui::px(left))
                .top(gpui::px(top))
                .size(gpui::px(side))
                .opacity(shown * shown)
                .rounded_full()
                .bg(placeholder)
                .shadow(vec![gpui::BoxShadow {
                    color: gpui::hsla(0., 0., 0., 0.35),
                    offset: point(gpui::px(0.), gpui::px(0.)),
                    blur_radius: gpui::px(stroke * 8.),
                    spread_radius: gpui::px(0.),
                }])
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let side = f32::from(bounds.size.width);
                            if let Some(image) = &image {
                                let _ = window.paint_image(
                                    bounds,
                                    Corners::all(gpui::px(side / 2.)),
                                    image.clone(),
                                    0,
                                    false,
                                );
                            }
                            if progress > 0. {
                                // `drawArc(inner + add, full / 4 - length, length)`.
                                let add = stroke * 3. / 2.;
                                let size = side + 2. * add;
                                let at = Bounds::new(
                                    bounds.origin - point(gpui::px(add), gpui::px(add)),
                                    gpui::size(gpui::px(size), gpui::px(size)),
                                );
                                let length = (progress * 5760.).round();
                                super::chrome::paint_arc(
                                    at,
                                    size,
                                    stroke,
                                    (1440. - length, length),
                                    tdr_theme::Color(0xffffffff),
                                    window,
                                );
                            }
                        },
                    )
                    .size_full(),
                )
                .into_any_element(),
        )
    }
}
