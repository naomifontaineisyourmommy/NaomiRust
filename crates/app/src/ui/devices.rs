//! The devices of "Speakers and Camera" (`settings_calls.cpp`): the lists
//! (enumerated off the UI thread every 2 s while the page is on screen, so a
//! device that goes away leaves the lists and the labels fall back to
//! "Default"), `ChooseMediaDeviceBox`, the microphone's level
//! (`AudioInputTester` polled every 100 ms, animated over 200 ms) and the
//! camera's preview (`Calls::VideoBubble`: mirrored, rounded, with the box
//! shadow). Everything stops when the page leaves the screen. The demo shows
//! made-up devices, a made-up level and picture: it never hears or films the
//! user.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, Corners, DevicePixels, InteractiveElement, IntoElement,
    MouseButton, ParentElement, RenderImage, StatefulInteractiveElement, Styled, Window, div,
    point, prelude::FluentBuilder, size,
};
use tdr_devices::{Camera, DEFAULT_ID, Device, Kind, LevelTester};

use super::dictation::static_id;
use super::layers::{LayerBox, box_shadow};
use super::settings::SKIP;
use super::{MainView, c};
use crate::device_settings;
use crate::one_line::one_line;
use crate::scale::{self, lg, px};

/// How often the devices are looked at while the page is shown.
const TICK: Duration = Duration::from_millis(25);
/// `kMicTestUpdateInterval`, `kMicTestAnimationDuration`.
const LEVEL_UPDATE: Duration = Duration::from_millis(100);
const LEVEL_ANIMATION: Duration = Duration::from_millis(200);
/// The lists are enumerated again this often (devices come and go).
const ENUMERATE_EVERY: Duration = Duration::from_secs(2);
/// The page wasn't drawn for this long: it left the screen.
const SHOWN_TIMEOUT: Duration = Duration::from_secs(1);
/// `defaultLevelMeter.lineCount`.
pub(super) const LEVEL_LINES: usize = 44;
/// `settingsButtonNoIcon.padding.left`, `boxRoundShadow.extend`,
/// `roundRadiusLarge`.
const BUBBLE_PADDING: f32 = 22.;
const BUBBLE_SHADOW: f32 = 10.;
const BUBBLE_RADIUS: f32 = 6.;
/// `ChooseMediaDeviceBox`: `boxWidth`, `boxPadding` left/right, the list's top
/// skip (`boxOptionListPadding.top` + `defaultBoxCheckbox.margin.top`),
/// `boxOptionListSkip`, `defaultRadio.diameter`, the text after the radio
/// (`defaultBoxCheckbox.textPosition`).
const BOX_WIDTH: f32 = 320.;
const BOX_PADDING: f32 = 24.;
const LIST_TOP: f32 = 8.;
const LIST_SKIP: f32 = 20.;
const RADIO: f32 = 22.;
const RADIO_LINE: f32 = 2.;
const RADIO_TEXT: (f32, f32) = (12., 1.);

#[derive(Default)]
struct Level {
    from: f32,
    to: f32,
    start: Option<Instant>,
    polled: Option<Instant>,
}

impl Level {
    fn value(&self, now: Instant) -> f32 {
        let Some(start) = self.start else {
            return self.to;
        };
        let t = (now - start).as_secs_f32() / LEVEL_ANIMATION.as_secs_f32();
        self.from + (self.to - self.from) * t.clamp(0., 1.)
    }
}

#[derive(Default)]
pub(super) struct DevicesUi {
    /// Playback, capture, camera as last enumerated (`None` before that).
    lists: Option<[Vec<Device>; 3]>,
    fresh: Arc<Mutex<Option<[Vec<Device>; 3]>>>,
    enumerating: Arc<AtomicBool>,
    enumerated_at: Option<Instant>,
    /// When the page was last drawn: the devices run while it is shown.
    shown_at: Cell<Option<Instant>>,
    running: Cell<bool>,
    tester: Option<(String, LevelTester)>,
    level: Level,
    /// The level meter's lit lines.
    lit: usize,
    camera: Option<(String, Camera)>,
    /// The camera list changed: an ended camera is tried again.
    camera_retry: bool,
    image: Option<(Arc<RenderImage>, (u32, u32))>,
    demo_started: Option<Instant>,
}

fn slot(kind: Kind) -> usize {
    match kind {
        Kind::Playback => 0,
        Kind::Capture => 1,
        Kind::Camera => 2,
    }
}

fn demo_device(id: &str, name: &str, inactive: bool) -> Device {
    Device {
        id: id.into(),
        name: name.into(),
        inactive,
    }
}

/// The demo's made-up devices.
fn demo_lists() -> [Vec<Device>; 3] {
    [
        vec![
            demo_device("demo-speakers", "Speakers (Demo Audio Device)", false),
            demo_device("demo-headphones", "Headphones (Demo USB Headset)", false),
            demo_device("demo-hdmi", "Display (Demo HDMI Audio)", true),
        ],
        vec![
            demo_device("demo-mic", "Microphone (Demo Audio Device)", false),
            demo_device(
                "demo-headset",
                "Headset Microphone (Demo USB Headset)",
                false,
            ),
            demo_device("demo-line", "Line In (Demo Audio Device)", true),
        ],
        vec![
            demo_device("demo-webcam", "Demo Webcam", false),
            demo_device("demo-virtual", "Demo Virtual Camera", false),
        ],
    ]
}

/// The demo's camera picture: a soft gradient with a round "face".
fn demo_frame() -> (Arc<RenderImage>, (u32, u32)) {
    let (w, h) = (640u32, 480u32);
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let (dx, dy) = (fx - 0.5, (fy - 0.48) * 0.75);
            let face = (dx * dx + dy * dy).sqrt() < 0.16;
            let (r, g, b) = if face {
                (222., 184., 160.)
            } else {
                (70. + 90. * fx, 110. + 60. * fy, 160. - 40. * fx)
            };
            bgra.extend_from_slice(&[b as u8, g as u8, r as u8, 255]);
        }
    }
    let image = image::RgbaImage::from_raw(w, h, bgra).unwrap_or_default();
    (
        Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            image
        )])),
        (w, h),
    )
}

impl MainView {
    /// The lists of a kind (empty before the first enumeration).
    fn device_list(&self, kind: Kind) -> &[Device] {
        self.devices
            .lists
            .as_ref()
            .map_or(&[], |lists| lists[slot(kind)].as_slice())
    }

    /// `DeviceNameValue`: the chosen device's name while it is there and
    /// active, else "Default".
    pub(super) fn device_label(&self, kind: Kind) -> String {
        let id = device_settings::id(kind);
        self.device_list(kind)
            .iter()
            .find(|d| d.id == id && !d.inactive)
            .map_or_else(|| "Default".to_string(), |d| d.name.clone())
    }

    /// `BuildCameraSection` shows the camera only when there is one.
    pub(super) fn has_camera(&self) -> bool {
        !self.device_list(Kind::Camera).is_empty()
    }

    /// The meter's lit lines.
    pub(super) fn level_lit(&self) -> usize {
        self.devices.lit
    }

    /// The page is drawn: the devices run (until it isn't for a while).
    pub(super) fn devices_shown(&self, cx: &mut Context<Self>) {
        self.devices.shown_at.set(Some(Instant::now()));
        if self.devices.running.replace(true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                match this.update(cx, |this, cx| this.devices_tick(cx)) {
                    Ok(true) => {}
                    _ => break,
                }
            }
        })
        .detach();
    }

    /// Opens `ChooseMediaDeviceBox` for a kind (the lists enumerated anew).
    pub(super) fn open_device_box(&mut self, kind: Kind) {
        self.devices.enumerated_at = None;
        self.layers.show_layer(LayerBox::ChooseDevice(kind));
    }

    fn choose_device(&mut self, kind: Kind, id: &str) {
        device_settings::set(kind, id);
        self.layers.hide_layer();
    }

    /// Stops the tester and the camera.
    fn devices_stop(&mut self) {
        let d = &mut self.devices;
        d.running.set(false);
        d.tester = None;
        d.camera = None;
        d.level = Level::default();
        d.lit = 0;
        d.demo_started = None;
        if let Some((image, _)) = d.image.take() {
            crate::video::replaced(image);
        }
    }

    /// One look at the devices; `false` when the page left the screen.
    fn devices_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        let shown = self
            .devices
            .shown_at
            .get()
            .is_some_and(|at| now.duration_since(at) < SHOWN_TIMEOUT);
        if !shown {
            self.devices_stop();
            return false;
        }
        let demo = device_settings::demo();
        let mut changed = self.enumerate_devices(demo, now);
        changed |= self.update_level(demo, now);
        changed |= self.update_camera(demo);
        if changed {
            cx.notify();
        }
        true
    }

    /// Starts an enumeration when due, takes a finished one.
    fn enumerate_devices(&mut self, demo: bool, now: Instant) -> bool {
        let d = &mut self.devices;
        let due = d
            .enumerated_at
            .is_none_or(|at| now.duration_since(at) >= ENUMERATE_EVERY);
        if due && !d.enumerating.load(Ordering::Relaxed) {
            d.enumerated_at = Some(now);
            if demo {
                *d.fresh.lock().unwrap_or_else(|e| e.into_inner()) = Some(demo_lists());
            } else {
                d.enumerating.store(true, Ordering::Relaxed);
                let (fresh, flag) = (d.fresh.clone(), d.enumerating.clone());
                let spawned = std::thread::Builder::new()
                    .name("devices".into())
                    .spawn(move || {
                        let lists = [
                            tdr_devices::devices(Kind::Playback),
                            tdr_devices::devices(Kind::Capture),
                            tdr_devices::devices(Kind::Camera),
                        ];
                        *fresh.lock().unwrap_or_else(|e| e.into_inner()) = Some(lists);
                        flag.store(false, Ordering::Relaxed);
                    });
                if spawned.is_err() {
                    d.enumerating.store(false, Ordering::Relaxed);
                }
            }
        }
        let Some(lists) = d.fresh.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return false;
        };
        if d.lists.as_ref() == Some(&lists) {
            return false;
        }
        let cameras_changed = d.lists.as_ref().is_none_or(|old| old[2] != lists[2]);
        d.camera_retry |= cameras_changed;
        d.lists = Some(lists);
        true
    }

    /// Polls the tester every 100 ms; `true` when the lit lines change.
    fn update_level(&mut self, demo: bool, now: Instant) -> bool {
        let d = &mut self.devices;
        let id = device_settings::id(Kind::Capture);
        if !demo && d.tester.as_ref().is_none_or(|(at, _)| *at != id) {
            d.tester = Some((id.clone(), LevelTester::start(&id)));
        }
        let due = d
            .level
            .polled
            .is_none_or(|at| now.duration_since(at) >= LEVEL_UPDATE);
        if due {
            let level = if demo {
                let t = d.demo_started.get_or_insert(now).elapsed().as_secs_f32();
                ((t * 2.1).sin() * (t * 0.7).sin()).abs() * 0.8
            } else {
                d.tester.as_ref().map_or(0., |(_, t)| t.take_level())
            };
            d.level = Level {
                from: d.level.value(now),
                to: level.clamp(0., 1.),
                start: Some(now),
                polled: Some(now),
            };
        }
        let value = d.level.value(now);
        // `LevelMeter::paintEvent`: a line is lit while its share is reached.
        let lit = (0..LEVEL_LINES)
            .take_while(|i| (*i + 1) as f32 / LEVEL_LINES as f32 <= value)
            .count();
        let changed = lit != d.lit;
        d.lit = lit;
        changed
    }

    /// Keeps the chosen camera filming; `true` when the picture changes.
    fn update_camera(&mut self, demo: bool) -> bool {
        let has_camera = self.has_camera();
        let d = &mut self.devices;
        if !has_camera {
            d.camera = None;
            return match d.image.take() {
                Some((image, _)) => {
                    crate::video::replaced(image);
                    true
                }
                None => false,
            };
        }
        if demo {
            if d.image.is_none() {
                d.image = Some(demo_frame());
                return true;
            }
            return false;
        }
        let id = device_settings::id(Kind::Camera);
        let restart = match &d.camera {
            None => true,
            Some((at, camera)) => *at != id || (camera.ended() && d.camera_retry),
        };
        if restart {
            d.camera_retry = false;
            d.camera = Some((id.clone(), Camera::start(&id, true, Box::new(|| {}))));
        }
        let Some((_, camera)) = &d.camera else {
            return false;
        };
        if let Some(frame) = camera.take_frame() {
            let size = (frame.width, frame.height);
            let Some(image) = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra)
            else {
                return false;
            };
            let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
                image
            )]));
            if let Some((old, _)) = d.image.replace((image, size)) {
                crate::video::replaced(old);
            }
            return true;
        }
        if camera.ended()
            && let Some((old, _)) = d.image.take()
        {
            crate::video::replaced(old);
            return true;
        }
        false
    }

    /// `Calls::VideoBubble` under the camera's row while it films: the row's
    /// width less the paddings, at most 4:3, the frame cropped to fill it.
    pub(super) fn camera_preview(&self, width: f32) -> Option<gpui::Div> {
        let (image, (fw, fh)) = self.devices.image.clone()?;
        let padding = lg(BUBBLE_PADDING);
        let use_w = (width - 2. * padding).floor();
        if use_w <= 1. || fw == 0 || fh == 0 {
            return None;
        }
        let use_h = (use_w * fh as f32 / fw as f32)
            .min(use_w * 480. / 640.)
            .floor();
        let shadow = lg(BUBBLE_SHADOW);
        let radius = lg(BUBBLE_RADIUS);
        // The part of the frame with the bubble's proportions.
        let (fw_f, fh_f) = (fw as f32, fh as f32);
        let (sw, sh) = if fw_f / fh_f > use_w / use_h {
            (fh_f * use_w / use_h, fh_f)
        } else {
            (fw_f, fw_f * use_h / use_w)
        };
        let source = Bounds {
            origin: point(
                DevicePixels(((fw_f - sw) / 2.) as i32),
                DevicePixels(((fh_f - sh) / 2.) as i32),
            ),
            size: size(DevicePixels(sw as i32), DevicePixels(sh as i32)),
        };
        Some(
            div()
                .flex_none()
                .relative()
                .h(gpui::px(shadow + use_h + shadow))
                .child(
                    div()
                        .absolute()
                        .left(gpui::px(padding))
                        .top(gpui::px(shadow))
                        .w(gpui::px(use_w))
                        .h(gpui::px(use_h))
                        .rounded(gpui::px(radius))
                        .shadow(box_shadow())
                        .child(
                            gpui::canvas(
                                |_, _, _| (),
                                move |bounds, _, window, _| {
                                    let _ = window.paint_image_cropped(
                                        bounds,
                                        Corners::all(gpui::px(radius)),
                                        image.clone(),
                                        0,
                                        source,
                                    );
                                },
                            )
                            .size_full(),
                        ),
                ),
        )
    }

    /// A `Ui::Radiobutton` of the box (`defaultBoxCheckbox`, `defaultRadio`).
    #[allow(clippy::too_many_arguments)]
    fn device_radio(
        &self,
        id: &'static str,
        text: String,
        checked: bool,
        disabled: bool,
        window: &Window,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let _ = window;
        let p = self.palette();
        let font = scale::font(14.);
        let ring = if checked {
            p.window_bg_active
        } else {
            p.checkbox_fg
        };
        let radio = div()
            .absolute()
            .left(px(BOX_PADDING))
            .top_0()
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
            .when(checked, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(px(6.))
                        .top(px(6.))
                        .size(px(RADIO - 12.))
                        .rounded_full()
                        .bg(c(p.window_bg_active)),
                )
            });
        let text_left = BOX_PADDING + RADIO + RADIO_TEXT.0;
        let text_w = lg(BOX_WIDTH) - lg(text_left) - lg(BOX_PADDING);
        let ripple = RADIO + 16.;
        let row = div()
            .id(id)
            .relative()
            .flex_none()
            .h(px(RADIO))
            .mb(px(LIST_SKIP))
            .when(disabled, |d| d.opacity(0.5))
            .child(
                div()
                    .absolute()
                    .left(px(BOX_PADDING - 8.))
                    .top(px(-8.))
                    .size(px(ripple))
                    .children(self.ripple_layer(
                        id,
                        lg(ripple),
                        lg(ripple),
                        p.window_bg_over,
                        true,
                    )),
            )
            .child(radio)
            .child(
                div()
                    .absolute()
                    .left(px(text_left))
                    .top(px(RADIO_TEXT.1))
                    .w(gpui::px(text_w))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(p.window_fg))
                    .child(one_line(text)),
            );
        if disabled {
            return row;
        }
        row.cursor_pointer()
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

    /// `ChooseMediaDeviceBox`: "Default" and the active devices (a click
    /// chooses and closes), the chosen device under "Unavailable" while it is
    /// not active, "OK".
    pub(super) fn render_device_box(
        &self,
        kind: Kind,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = match kind {
            Kind::Playback => "Output device",
            Kind::Capture => "Input device",
            Kind::Camera => "Camera",
        };
        let key = slot(kind);
        let list = self.device_list(kind).to_vec();
        let current = device_settings::id(kind);
        let active: Vec<&Device> = list.iter().filter(|d| !d.inactive).collect();
        let chosen = active
            .iter()
            .position(|d| d.id == current)
            .map_or(0, |i| i + 1);
        let unavailable = (current != DEFAULT_ID && chosen == 0)
            .then(|| list.iter().find(|d| d.id == current))
            .flatten();
        let mut body = div()
            .flex()
            .flex_col()
            .child(self.box_title(title))
            .child(div().flex_none().h(px(LIST_TOP)))
            .child(self.device_radio(
                static_id(format!("device-{key}-0")),
                "Default".into(),
                chosen == 0,
                false,
                window,
                cx,
                move |this| this.choose_device(kind, DEFAULT_ID),
            ));
        for (i, device) in active.iter().enumerate() {
            let id = device.id.clone();
            body = body.child(self.device_radio(
                static_id(format!("device-{key}-{}", i + 1)),
                device.name.clone(),
                chosen == i + 1,
                false,
                window,
                cx,
                move |this| this.choose_device(kind, &id),
            ));
        }
        if let Some(device) = unavailable {
            body = body
                .child(div().flex_none().h(px(SKIP)))
                .child(self.subsection_title("Unavailable"))
                .child(self.device_radio(
                    static_id(format!("device-{key}-unavailable")),
                    device.name.clone(),
                    true,
                    true,
                    window,
                    cx,
                    |_| {},
                ));
        }
        let ok = self.box_button("device-box-ok", "OK", false, window, cx, |this, _, _| {
            this.layers.hide_layer();
        });
        self.box_frame(BOX_WIDTH, body, vec![ok]).into_any_element()
    }
}
