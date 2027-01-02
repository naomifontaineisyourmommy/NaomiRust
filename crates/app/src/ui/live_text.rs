//! The live text over the record bar (tdesktop's `VoiceLiveText`): once a
//! voice recording is locked with "Transcribe while recording" on, a panel
//! above the bar shows what the recognizer hears. While recording: the
//! settings gear, the language pill (its menu picks the language) and "Send"
//! (sends the text instead of the voice message); the field glows along its
//! inner edge with the voice. Paused: "Enhance" (`messages.composeMessageWithAI`
//! in the `voice` tone) with its styles arrow, "Restore Original" after it,
//! and the send arrow in the field's corner. A click on the paused text
//! makes it a field (`startEditing`): the caret where it was clicked, typing,
//! Enter sends, the plain field menu.
//!
//! Ours: the text can't be trimmed with the waveform (see `docs/BACKLOG.md`).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, AppContext, Bounds, Context, Edges, Focusable, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Point, StatefulInteractiveElement, Styled, Window, canvas,
    div, point, prelude::FluentBuilder,
};
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;

use super::{MainView, c};
use crate::bridge::Command;
use crate::icons::{Icon, icon};
use crate::live::{Live, State};
use crate::popup_menu::{Entry, MenuAction, PopupMenu};
use crate::rich_text::TextColors;
use crate::scale::{self, lg, px};
use crate::text_input::{FieldMenu, Submit, TextInput};

/// `kMaxLines`.
const MAX_LINES: f32 = 6.;
/// `kAppearDuration` (the panel fades in and rises; tdesktop also scales it
/// from 0.94).
const APPEAR: Duration = Duration::from_millis(210);
/// `kHeightDuration`.
const HEIGHT: Duration = Duration::from_millis(320);
/// `kPillDuration`: the glow goes and comes back with a pause.
const PILL: Duration = Duration::from_millis(140);
/// `kStyleMinBusy`, `kStyleTimeout`.
const STYLE_MIN_BUSY: Duration = Duration::from_millis(900);
const STYLE_TIMEOUT: Duration = Duration::from_secs(25);
/// `historyRecordLiveSkip`, `historyRecordLiveButtonSkip`.
const SKIP: f32 = 12.;
const BUTTON_SKIP: f32 = 8.;
/// `historyRecordLiveSettings`: 34 x 34; the pills are as high.
const ROW: f32 = 34.;
/// `defaultRecordBarLive.radius`.
const RADIUS: f32 = 12.;
/// `historyAttach` with the send icon (`historySendSize`).
const FIELD_SEND: (f32, f32) = (44., 46.);
/// The record bar's height and the send button's width (`record_bar`).
const BAR_H: f32 = 46.;
const TRAILING: f32 = 48. + 1.;
/// `historyTextStyle`.
const TEXT_SIZE: f32 = 13.;
/// `kGlowRest`, `kGlowSteps`.
const GLOW_REST: f32 = 0.35;
const GLOW_STEPS: usize = 4;
/// The text's cache key.
const TEXT_KEY_ID: i32 = i32::MIN + 11;

pub(super) static SERIAL: AtomicU64 = AtomicU64::new(1);

/// The panel's state, kept while the recording goes.
pub(super) struct LivePanel {
    pub(super) live: Live,
    locked: bool,
    paused: bool,
    appeared: Option<Instant>,
    /// When the glow last turned on (`true`) or off.
    glow_switch: Option<(Instant, bool)>,
    /// The voice's level (0..=1), for the glow.
    pub(super) level: f32,
    /// The words of earlier pieces (before a pause).
    kept: String,
    /// The text replaced by "Enhance" (or kept as the head of a new piece).
    fixed: Option<String>,
    original: Option<String>,
    /// A running "Enhance": its serial and when it was asked.
    styling: Option<(u64, Instant)>,
    /// Its answer, shown once `STYLE_MIN_BUSY` passed.
    styled: Option<(String, String)>,
    /// The field's height animating (from, to, since).
    height: (f32, f32, Option<Instant>),
    /// The text as a field (`_field`), while paused, and its listeners.
    field: Option<gpui::Entity<TextInput>>,
    /// The text last put into the field (anything else was typed).
    field_set: String,
    field_subs: Vec<gpui::Subscription>,
    /// Where the text was painted (for the click that starts editing).
    text_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The words' fades and the sweep (`_effects`, `_rebuild`).
    effects: super::live_effects::Effects,
    /// The text's lines at the last frame (`RebuildDuration`).
    lines: usize,
}

impl LivePanel {
    pub(super) fn new(live: Live) -> LivePanel {
        LivePanel {
            live,
            locked: false,
            paused: false,
            appeared: None,
            glow_switch: None,
            level: 0.,
            kept: String::new(),
            fixed: None,
            original: None,
            styling: None,
            styled: None,
            height: (0., 0., None),
            field: None,
            field_set: String::new(),
            field_subs: Vec::new(),
            text_bounds: Rc::default(),
            effects: Default::default(),
            lines: 1,
        }
    }

    /// `_field = nullptr`.
    fn close_field(&mut self) {
        self.field = None;
        self.field_subs.clear();
    }

    /// `lockRecognizer`: recognition starts and the panel may show.
    pub(super) fn lock(&mut self) {
        if !self.locked {
            self.locked = true;
            self.live.lock();
        }
    }

    /// `VoiceLiveText::pause`.
    pub(super) fn pause(&mut self) {
        if self.paused {
            return;
        }
        self.live.stop();
        self.paused = true;
        self.glow_switch = Some((Instant::now(), false));
    }

    /// `VoiceLiveText::resume`: what was said stays, a new piece goes on.
    pub(super) fn resume(&mut self) {
        if !self.paused {
            return;
        }
        self.kept = self.shown();
        self.close_field();
        self.fixed = None;
        self.original = None;
        self.styling = None;
        self.styled = None;
        self.paused = false;
        self.live.resume();
        self.glow_switch = Some((Instant::now(), true));
    }

    /// `composed`: the kept words, then the current piece's.
    pub(super) fn shown(&self) -> String {
        if let Some(fixed) = &self.fixed {
            return fixed.clone();
        }
        let text = self.live.text();
        let join = self.live.units().first().is_some_and(|u| u.join);
        let mut out = self.kept.clone();
        if !out.is_empty() && !text.is_empty() && !join && !out.ends_with(char::is_whitespace) {
            out.push(' ');
        }
        out.push_str(&text);
        out
    }

    /// `refresh`'s visibility: shown with a model on disk while there is text
    /// or it is listening.
    fn visible(&self) -> bool {
        if !self.locked || !self.live.downloaded() {
            return false;
        }
        let content =
            self.fixed.is_some() || !self.kept.is_empty() || !self.live.units().is_empty();
        content || (!self.paused && self.live.state() == State::Listening)
    }

    /// The glow's strength (`_glow` times its fade).
    fn glow(&self) -> f32 {
        let on = match self.glow_switch {
            Some((at, on)) => {
                let t = (at.elapsed().as_secs_f32() / PILL.as_secs_f32()).min(1.);
                if on { t } else { 1. - t }
            }
            None => 1.,
        };
        (GLOW_REST + (1. - GLOW_REST) * self.level) * on
    }

    /// The field's height now, moving towards `to` (`currentExtent`).
    fn height_to(&mut self, to: f32) -> f32 {
        let (from, current_to, since) = self.height;
        let now = self.current_height();
        if current_to == 0. {
            self.height = (to, to, None);
            return to;
        }
        if (current_to - to).abs() > 0.1 {
            self.height = (now, to, Some(Instant::now()));
        } else if since.is_none() {
            self.height = (from, to, None);
        }
        self.current_height()
    }

    fn current_height(&self) -> f32 {
        let (from, to, since) = self.height;
        match since {
            Some(at) if at.elapsed() < HEIGHT => {
                let t = at.elapsed().as_secs_f32() / HEIGHT.as_secs_f32();
                // `anim::easeOutCubic`.
                let t = 1. - (1. - t).powi(3);
                from + (to - from) * t
            }
            _ => to,
        }
    }

    fn animating(&self) -> bool {
        self.appeared.is_some_and(|a| a.elapsed() < APPEAR)
            || self.height.2.is_some_and(|a| a.elapsed() < HEIGHT)
            || self.glow_switch.is_some_and(|(a, _)| a.elapsed() < PILL)
    }
}

impl MainView {
    /// `VoiceLiveText::place` + `paintEvent`: the panel in the composer's
    /// coordinates, its bottom `SKIP` over the bar.
    pub(super) fn render_live_text(
        &mut self,
        composer_w: f32,
        show: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette();
        let dark = self.dark;
        let peer = self.selected?;
        let panel = self.record.live.as_mut()?;
        if !panel.visible() || show <= 0. {
            return None;
        }
        let appeared = *panel.appeared.get_or_insert_with(Instant::now);
        let appear = {
            let t = (appeared.elapsed().as_secs_f32() / APPEAR.as_secs_f32()).min(1.);
            // `anim::sineInOut`.
            -((std::f32::consts::PI * t).cos() - 1.) / 2.
        };
        let paused = panel.paused;
        let shown = panel.shown();
        let has_text = !shown.trim().is_empty();
        let styling = panel.styling.is_some();
        // A finished "Enhance" waits for `STYLE_MIN_BUSY`.
        if let Some((_, asked)) = panel.styling
            && asked.elapsed() >= STYLE_MIN_BUSY
            && let Some((text, source)) = panel.styled.take()
        {
            if panel.original.is_none() {
                panel.original = Some(source);
            }
            let old = panel.shown();
            panel
                .effects
                .start_rebuild(old, panel.lines, Instant::now());
            panel.fixed = Some(text);
            panel.styling = None;
        }
        // `changes`: an edited field fixes the text; while it isn't edited,
        // late words still come into it (`refresh`).
        if let Some(field) = panel.field.clone() {
            let typed = field.read(cx).text();
            if typed != panel.field_set {
                panel.field_set = typed.clone();
                panel.fixed = Some(typed);
            } else if panel.fixed.is_none() && typed != panel.shown() {
                let text = panel.shown();
                panel.field_set = text.clone();
                field.update(cx, |f, cx| {
                    let at = f.cursor();
                    f.set_text(text.clone(), cx);
                    f.set_cursor(at.min(text.len()), cx);
                });
            }
        }
        let editing = panel.field.clone();
        let text_bounds = panel.text_bounds.clone();
        let shown = panel.shown();
        let language = if panel.live.language().is_empty() {
            "Detecting…".to_string()
        } else {
            let base = panel.live.language();
            let variants = crate::speech::box_state()
                .rows
                .iter()
                .find(|r| r.base == base)
                .map_or(0, |r| r.variants.len());
            if variants > 1 {
                crate::speech::variant_name(&panel.live.variant())
            } else {
                crate::speech::language_name(&base)
            }
        };
        let width = composer_w - lg(TRAILING) - 2. * lg(SKIP);
        if width < lg(100.) {
            return None;
        }
        let f = scale::font(TEXT_SIZE);
        let line = f.height;
        let padding = ((lg(BAR_H) - line) / 2.).floor();
        let field_send = (lg(FIELD_SEND.0), lg(FIELD_SEND.1));
        let inner = width - lg(SKIP) - if paused { field_send.0 } else { lg(SKIP) };
        let (text, fg) = if shown.is_empty() {
            ("Listening…".to_string(), p.window_sub_text_fg)
        } else {
            (shown.clone(), p.history_compose_area_fg)
        };
        let key = (peer, TEXT_KEY_ID);
        let measured = self.rich_measured_sized(key, &text, &[], TEXT_SIZE, window);
        let layout = self.rich_layout(key, &measured, inner.max(1.), (0., 0.));
        let text_h = layout.height.max(line);
        let content = text_h.min(MAX_LINES * line);
        let mut field_h = content + 2. * padding;
        if paused {
            field_h = field_h.max(field_send.1);
        }
        let panel = self.record.live.as_mut()?;
        let field_h = panel.height_to(field_h);
        let scroll = (text_h - (field_h - 2. * padding)).max(0.);
        // `animateText`: the words that came fade in.
        let now = Instant::now();
        panel.lines = layout.lines.len().max(1);
        if editing.is_some() {
            panel.effects.settle(&shown);
        } else {
            let animate = !crate::profile::off("reveal") && appear >= 1.;
            panel.effects.update(&shown, animate, now);
        }
        if panel.effects.tick(now) {
            crate::repaint::after_ms(16);
        }
        let text_fg = gpui::Hsla::from(c(fg));
        let accent = gpui::Hsla::from(c(p.history_send_icon_fg));
        let soft = lg(super::live_effects::SOFT);
        let sweep = super::live_effects::Sweep {
            w: width,
            h: field_h,
            origin: (lg(SKIP), padding - scroll),
            line,
        };
        let replacing = panel
            .effects
            .replacing(now)
            .map(|(old, left)| (old.to_string(), left));
        let rebuilding = panel.effects.rebuild().map(|r| r.old.clone());
        let word_tints = panel.effects.tints(now, text_fg, accent);
        let glow = panel.glow();
        let original = panel.original.is_some();
        let animating = panel.animating();
        if animating {
            crate::repaint::after_ms(16);
        }
        let row = lg(ROW);
        let rise = crate::anim::mix(lg(SKIP), 0., appear);
        let total_h = row + lg(SKIP) + field_h;
        let bottom = lg(BAR_H) + lg(SKIP) - rise;
        let colors = TextColors {
            fg,
            link: fg,
            mono: fg,
            select_bg: p.msg_in_bg_selected,
            select_fg: fg,
            select_link: fg,
            select_mono: fg,
            spoiler: fg,
            select_spoiler: fg,
            quote: fg,
            dark,
            syntax: [fg; 8],
            copy_hint: false,
            article: Default::default(),
            full_width_selection: false,
        };
        let (mut state, _) = self.text_state(key);
        // The replaced or swept-away text over the new one.
        let mut old_el = None;
        let mut overlay = None;
        let old_text = rebuilding
            .clone()
            .or_else(|| replacing.as_ref().map(|r| r.0.clone()));
        if let Some(old) = old_text.filter(|t| !t.is_empty()) {
            let old_key = (peer, TEXT_KEY_ID + 1);
            let old_measured = self.rich_measured_sized(old_key, &old, &[], TEXT_SIZE, window);
            let old_layout = self.rich_layout(old_key, &old_measured, inner.max(1.), (0., 0.));
            let (mut old_state, _) = self.text_state(old_key);
            let tints = if rebuilding.is_some() {
                let panel = self.record.live.as_mut()?;
                let rebuild = panel.effects.rebuild()?;
                rebuild.prepare(sweep, (&old_layout, &old), (&layout, &shown), soft, lg(1.));
                state.tints = Some(Rc::new(
                    rebuild.fresh_tints(&layout, &shown, text_fg, accent, soft, now),
                ));
                overlay = Some(rebuild.overlay(soft, lg(3.), now));
                rebuild.old_tints(&old_layout, &old, text_fg, soft, now)
            } else {
                let left = replacing.as_ref().map_or(0., |r| r.1);
                let mut faded = text_fg;
                faded.a *= left;
                vec![(0..old.len(), faded)]
            };
            old_state.tints = Some(Rc::new(tints));
            old_el = Some(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .child(crate::rich_text::view(
                        gpui::SharedString::from("live-text-old"),
                        old_layout,
                        colors,
                        old_state,
                        false,
                        |_, _, _| {},
                    )),
            );
        }
        if rebuilding.is_none()
            && let Some(tints) = word_tints
        {
            state.tints = Some(Rc::new(tints));
        }
        let text_el = crate::rich_text::view(
            gpui::SharedString::from("live-text"),
            layout,
            colors,
            state,
            false,
            |_, _, _| {},
        );
        // `LiveTextRebuild::paint`'s light and grains over the field.
        let overlay_el = overlay.map(|overlay| {
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let o = bounds.origin;
                    for (x, w, parts) in &overlay.light {
                        for &(top, bottom, a0, a1) in parts {
                            let r = Bounds::from_corners(
                                o + point(gpui::px(*x), gpui::px(top)),
                                o + point(gpui::px(x + w), gpui::px(bottom)),
                            );
                            let mut c0 = accent;
                            c0.a *= a0;
                            let mut c1 = accent;
                            c1.a *= a1;
                            window.paint_quad(gpui::fill(
                                r,
                                gpui::linear_gradient(
                                    180.,
                                    gpui::linear_color_stop(c0, 0.),
                                    gpui::linear_color_stop(c1, 1.),
                                ),
                            ));
                        }
                    }
                    let size = gpui::px(lg(1.));
                    for &(x, y, opacity) in &overlay.grains {
                        let mut color = accent;
                        color.a *= opacity;
                        window.paint_quad(gpui::fill(
                            Bounds::new(
                                o + point(gpui::px(x), gpui::px(y)),
                                gpui::size(size, size),
                            ),
                            color,
                        ));
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        // The field: its background, the glow inside its edge, the text.
        // `PaintGlow`: four 1 px lines inside the edge in the accent color
        // (`historyRecordCancelActive`), fading inwards.
        let glow_color = c(p.history_send_icon_fg);
        let glow_el = (glow > 0.01 && !crate::profile::off("shadows")).then(|| {
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let color = glow_color;
                    let line = lg(1.);
                    for i in 0..GLOW_STEPS {
                        let inset = gpui::px(line * i as f32);
                        let alpha = color.a * glow * (GLOW_STEPS - i) as f32 / GLOW_STEPS as f32;
                        let r = Bounds::new(
                            bounds.origin + point(inset, inset),
                            gpui::size(
                                bounds.size.width - inset * 2.,
                                bounds.size.height - inset * 2.,
                            ),
                        );
                        window.paint_quad(gpui::quad(
                            r,
                            gpui::px((lg(RADIUS) - line * i as f32).max(0.)),
                            gpui::transparent_black(),
                            Edges::all(gpui::px(line)),
                            gpui::Rgba { a: alpha, ..color },
                            gpui::BorderStyle::Solid,
                        ));
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        if glow > 0.01 && !paused {
            // The level moves the glow.
            crate::repaint::after_ms(33);
        }
        let field = div()
            .id("live-text-field")
            .absolute()
            .left_0()
            .top(gpui::px(row + lg(SKIP)))
            .w(gpui::px(width))
            .h(gpui::px(field_h))
            .rounded(gpui::px(lg(RADIUS)))
            .bg(c(p.history_compose_area_bg))
            .shadow(vec![gpui::BoxShadow {
                color: gpui::hsla(0., 0., 0., 0.08),
                offset: point(gpui::px(0.), gpui::px(lg(1.))),
                blur_radius: gpui::px(lg(4.)),
                spread_radius: gpui::px(0.),
            }])
            .children(glow_el)
            .children(overlay_el)
            .child(
                div()
                    .absolute()
                    .left(px(SKIP))
                    .top(gpui::px(padding))
                    .w(gpui::px(inner))
                    .h(gpui::px((field_h - 2. * padding).max(0.)))
                    .overflow_hidden()
                    .when_some(editing.clone(), |d, field| d.child(field))
                    .when(editing.is_none(), |d| {
                        d.child(
                            div()
                                .relative()
                                .top(gpui::px(-scroll))
                                .child(text_el)
                                .children(old_el)
                                .child(
                                    canvas(
                                        move |bounds, _, _| text_bounds.set(Some(bounds)),
                                        |_, _, _, _| {},
                                    )
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .size_full(),
                                ),
                        )
                    })
                    .when(paused && !styling && has_text && editing.is_none(), |d| {
                        d.cursor(gpui::CursorStyle::IBeam).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.live_start_editing(e.position, window, cx);
                            }),
                        )
                    }),
            )
            .when(paused && has_text, |d| {
                d.child(if styling {
                    self.render_live_loading(field_send)
                } else {
                    div()
                        .absolute()
                        .right_0()
                        .bottom_0()
                        .child(self.icon_button(
                            "live-text-send",
                            Icon::Send,
                            FIELD_SEND,
                            None,
                            ((0., 1.), FIELD_SEND.0),
                            (p.history_send_icon_fg, p.history_send_icon_fg_over),
                            window,
                            cx,
                            |this, _, cx| this.live_send_text(cx),
                        ))
                        .into_any_element()
                })
            });
        // The row: the gear, then the language and Send, or Enhance.
        let gear = div()
            .absolute()
            .left_0()
            .top_0()
            .size(px(ROW))
            .rounded_full()
            .bg(c(p.history_compose_area_bg))
            .child(self.icon_button(
                "live-text-settings",
                Icon::MenuSettings,
                (ROW, ROW),
                None,
                ((0., 0.), ROW),
                (p.history_compose_icon_fg, p.history_compose_icon_fg_over),
                window,
                cx,
                |this, _, cx| {
                    this.open_transcription_box();
                    cx.notify();
                },
            ));
        let left = lg(ROW) + lg(BUTTON_SKIP);
        let pills = if paused {
            self.render_live_enhance_row(
                has_text || original || styling,
                original && !styling,
                window,
                cx,
            )
        } else {
            self.render_live_language_row(&language, has_text, width - left, window, cx)
        };
        Some(
            div()
                .id("live-text")
                .absolute()
                .left(px(SKIP))
                .bottom(gpui::px(bottom))
                .w(gpui::px(width))
                .h(gpui::px(total_h))
                .opacity(appear * show)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .child(gear)
                .child(
                    div()
                        .absolute()
                        .left(gpui::px(left))
                        .top_0()
                        .h(px(ROW))
                        .flex()
                        .children(pills),
                )
                .child(field)
                .into_any_element(),
        )
    }

    /// The spinner in place of the send arrow while enhancing
    /// (`historyRecordLiveLoading`).
    fn render_live_loading(&self, (w, h): (f32, f32)) -> AnyElement {
        let p = self.palette();
        let size = h / 2.;
        let started = self
            .record
            .live
            .as_ref()
            .and_then(|l| l.styling.map(|(_, at)| at))
            .unwrap_or_else(Instant::now);
        crate::repaint::after_ms(16);
        div()
            .absolute()
            .right_0()
            .bottom_0()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let at = Bounds::new(
                            bounds.origin
                                + point(
                                    (bounds.size.width - gpui::px(size)) / 2.,
                                    (bounds.size.height - gpui::px(size)) / 2.,
                                ),
                            gpui::size(gpui::px(size), gpui::px(size)),
                        );
                        super::chrome::paint_radial(
                            at,
                            size,
                            lg(2.),
                            started.elapsed().as_secs_f32() * 1000.,
                            p.history_send_icon_fg,
                            window,
                        );
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }

    /// A pill of the row (`RoundButton` with `historyRecordLiveLanguage`):
    /// its icon at the left, the text, more after it.
    #[allow(clippy::too_many_arguments)]
    fn live_pill(
        &self,
        id: &'static str,
        glyphs: &[Icon],
        icon_top: f32,
        text: &str,
        fg: Color,
        icon_fg: Color,
        corners: (bool, bool),
        trailing: Option<AnyElement>,
        window: &Window,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let f = scale::font(TEXT_SIZE);
        let icon_w = if glyphs.is_empty() { 0. } else { lg(24.) };
        let mut layers = div().relative().flex_none().w(gpui::px(icon_w)).h(px(ROW));
        for glyph in glyphs {
            layers = layers.child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(icon_top))
                    .w(gpui::px(icon_w))
                    .flex()
                    .justify_center()
                    .child(icon(*glyph, icon_fg, window)),
            );
        }
        let r = gpui::px(lg(ROW) / 2.);
        let zero = gpui::px(0.);
        div()
            .id(id)
            .flex_none()
            .h(px(ROW))
            .flex()
            .items_center()
            .pl(px(if glyphs.is_empty() { 12. } else { 8. }))
            .pr(px(if text.is_empty() { 4. } else { 12. }))
            .rounded_tl(if corners.0 { r } else { zero })
            .rounded_bl(if corners.0 { r } else { zero })
            .rounded_tr(if corners.1 { r } else { zero })
            .rounded_br(if corners.1 { r } else { zero })
            .bg(c(p.history_compose_area_bg))
            .hover(|s| s.bg(c(p.history_compose_button_bg_over)))
            .cursor_pointer()
            .when(!glyphs.is_empty(), |d| d.child(layers))
            .when(!text.is_empty(), |d| {
                d.child(
                    div()
                        .pl(px(if glyphs.is_empty() { 0. } else { 4. }))
                        .text_size(f.size)
                        .line_height(f.line_height())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(c(fg))
                        .whitespace_nowrap()
                        .child(text.to_string()),
                )
            })
            .children(trailing)
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
    }

    /// While recording: the language (its menu) and "Send" (`setRowText`).
    fn render_live_language_row(
        &mut self,
        language: &str,
        has_text: bool,
        available: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.palette();
        let f = scale::font(TEXT_SIZE);
        let semibold = gpui::FontWeight::SEMIBOLD;
        let pill_w = |text: &str, window: &Window| {
            lg(8.)
                + lg(24.)
                + lg(4.)
                + super::text_width(window, text, TEXT_SIZE, semibold)
                + lg(12.)
        };
        let send_w = lg(BUTTON_SKIP) + pill_w("Send", window);
        let chevron_w = lg(16.);
        // Too narrow: the chevron and "Send"'s text go, then the name is cut.
        let mut chevron = true;
        let mut send_text = "Send";
        let mut name = language.to_string();
        let need = |name: &str, chevron: bool, send: bool, window: &Window| {
            pill_w(name, window)
                + if chevron { chevron_w } else { 0. }
                + if send && has_text { send_w } else { 0. }
        };
        if need(&name, chevron, true, window) > available {
            chevron = false;
            send_text = "";
        }
        while name.chars().count() > 1
            && need(&name, chevron, !send_text.is_empty(), window) > available
        {
            name.pop();
            name = format!("{}…", name.trim_end_matches('…').trim_end());
            if name.chars().count() <= 2 {
                break;
            }
        }
        let _ = f;
        let chevron_el = chevron.then(|| {
            div()
                .flex_none()
                .relative()
                .left(px(-2.))
                .top(px(-1.))
                .child(icon(
                    Icon::ExpandArrowSmall,
                    p.history_compose_area_fg,
                    window,
                ))
                .into_any_element()
        });
        let language_pill = self
            .live_pill(
                "live-text-language",
                &[Icon::SettingsLanguage],
                5.,
                &name,
                p.history_compose_area_fg,
                p.history_compose_icon_fg,
                (true, true),
                chevron_el,
                window,
            )
            .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                this.open_live_language_menu(e.position());
                cx.notify();
            }));
        let mut out = vec![language_pill.into_any_element()];
        if has_text {
            out.push(
                self.live_pill(
                    "live-text-send-text",
                    &[Icon::MenuChatBubble],
                    5.,
                    send_text,
                    p.history_send_icon_fg,
                    p.history_send_icon_fg,
                    (true, true),
                    None,
                    window,
                )
                .ml(px(BUTTON_SKIP))
                .on_click(cx.listener(|this, _, _, cx| this.live_send_text(cx)))
                .into_any_element(),
            );
        }
        out
    }

    /// Paused: "Enhance" with the styles arrow, "Restore Original".
    fn render_live_enhance_row(
        &mut self,
        enhance: bool,
        reset: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if !enhance {
            return Vec::new();
        }
        let p = self.palette();
        let styling = self
            .record
            .live
            .as_ref()
            .is_some_and(|l| l.styling.is_some());
        let label = if styling { "Enhancing…" } else { "Enhance" };
        let left = self
            .live_pill(
                "live-text-enhance",
                &[Icon::AiLetters, Icon::AiStar1, Icon::AiStar2],
                7.,
                label,
                p.history_compose_area_fg,
                p.history_compose_icon_fg,
                (true, false),
                None,
                window,
            )
            .on_click(cx.listener(|this, _, _, cx| this.live_enhance(None, cx)));
        let right = div()
            .id("live-text-styles")
            .flex_none()
            .w(px(ROW))
            .h(px(ROW))
            .rounded_tr(gpui::px(lg(ROW) / 2.))
            .rounded_br(gpui::px(lg(ROW) / 2.))
            .bg(c(p.history_compose_area_bg))
            .hover(|s| s.bg(c(p.history_compose_button_bg_over)))
            .cursor_pointer()
            .child(div().absolute().left(px(5.)).top(px(5.)).child(icon(
                Icon::ExpandArrowSmall,
                p.history_compose_area_fg,
                window,
            )))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                this.open_live_styles_menu(e.position());
                cx.notify();
            }));
        let mut out = vec![left.into_any_element(), right.into_any_element()];
        if reset {
            out.push(
                div()
                    .ml(px(BUTTON_SKIP))
                    .size(px(ROW))
                    .rounded_full()
                    .bg(c(p.history_compose_area_bg))
                    .child(self.icon_button(
                        "live-text-reset",
                        Icon::TabsUndo,
                        (ROW, ROW),
                        None,
                        ((0., 0.), ROW),
                        (p.history_compose_icon_fg, p.history_compose_icon_fg_over),
                        window,
                        cx,
                        |this, _, cx| this.live_reset(cx),
                    ))
                    .into_any_element(),
            );
        }
        out
    }

    /// `showMenu`: "Auto-Detect" and the languages with a model (variants
    /// in submenus), the current one checked.
    fn open_live_language_menu(&mut self, at: Point<Pixels>) {
        let Some(panel) = &self.record.live else {
            return;
        };
        let automatic = panel.live.automatic();
        let current = if automatic {
            String::new()
        } else {
            panel.live.language()
        };
        let variant = panel.live.variant();
        let check = |on: bool| on.then_some(Icon::PlayerCheck);
        let mut entries = vec![Entry::Action {
            label: "Auto-Detect".into(),
            icon: check(automatic),
            action: MenuAction::Live(LiveAct::AutoDetect),
            attention: false,
            check: None,
            shortcut: None,
            submenu: None,
        }];
        for row in crate::speech::box_state().rows {
            let base = row.base.clone();
            if row.variants.len() < 2 {
                entries.push(Entry::Action {
                    label: crate::speech::language_name(&base).into(),
                    icon: check(base == current),
                    action: MenuAction::Live(LiveAct::Pick(base.clone(), None)),
                    attention: false,
                    check: None,
                    shortcut: None,
                    submenu: None,
                });
                continue;
            }
            let sub = row
                .variants
                .iter()
                .map(|code| Entry::Action {
                    label: crate::speech::variant_name(code).into(),
                    icon: check(base == current && code.eq_ignore_ascii_case(&variant)),
                    action: MenuAction::Live(LiveAct::Pick(base.clone(), Some(code.clone()))),
                    attention: false,
                    check: None,
                    shortcut: None,
                    submenu: None,
                })
                .collect();
            entries.push(Entry::Action {
                label: crate::speech::language_name(&base).into(),
                icon: check(base == current),
                action: MenuAction::None,
                attention: false,
                check: None,
                shortcut: None,
                submenu: Some(sub),
            });
        }
        // `RecordBarLive.menu`: maxHeight 400px, unrolled from the bottom left.
        let mut menu = PopupMenu::new(entries, true, at).bottom_left_origin();
        menu.max_height = 400.;
        self.open_popup(menu);
    }

    /// `showStyles`: the styles (only the default one here) and "Enhance".
    fn open_live_styles_menu(&mut self, at: Point<Pixels>) {
        let Some(panel) = &self.record.live else {
            return;
        };
        if panel.styling.is_some() || !panel.paused {
            return;
        }
        // "All Styles", every style with its emoji, "Enhance".
        let mut entries = vec![Entry::item(
            "All Styles",
            None,
            true,
            MenuAction::Live(LiveAct::AllStyles),
        )];
        for tone in self.ai.tones.iter().filter(|t| !t.title.is_empty()) {
            entries.push(
                Entry::item(
                    &tone.title,
                    None,
                    true,
                    MenuAction::Live(LiveAct::Tone(tone.key())),
                )
                .with_emoji((tone.emoji_id != 0).then_some(tone.emoji_id)),
            );
        }
        entries.push(Entry::item(
            "Enhance",
            None,
            true,
            MenuAction::Live(LiveAct::Enhance),
        ));
        self.open_popup(PopupMenu::new(entries, false, at).bottom_left_origin());
    }

    /// The language menu's choice.
    pub(super) fn live_pick(&mut self, base: Option<(String, Option<String>)>) {
        let Some(panel) = &mut self.record.live else {
            return;
        };
        match base {
            None => {
                crate::speech::set_enabled_languages(Vec::new());
                panel.live.detect();
            }
            Some((base, variant)) => {
                if let Some(code) = variant {
                    crate::speech::set_variant(&base, &code);
                }
                crate::speech::set_enabled_languages(vec![base.clone()]);
                panel.live.pick(&base);
            }
        }
    }

    /// `sendText`: the text goes as a message instead of the voice one
    /// (`CanSendLiveText`: only with an empty field).
    fn live_send_text(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &self.record.live else {
            return;
        };
        if panel.styling.is_some() {
            return;
        }
        let text = panel.shown().trim().to_string();
        let Some(peer) = self.selected else {
            return;
        };
        if text.is_empty() || self.input.read(cx).has_text() {
            return;
        }
        self.record_stop(false, cx);
        self.send_plain_text(peer, text, cx);
    }

    /// `ApiWrap::sendMessage` of a bot's command or keyboard button: in the
    /// history at once (the clock), the field and its reply stay as they are.
    pub(super) fn send_command_text(&mut self, peer: PeerKey, text: String, reply: Option<i32>) {
        let root = self.thread.as_ref().and_then(|t| t.root);
        if self.newer_available {
            self.jump_to_latest();
        } else if self.thread.is_none() && self.selected == Some(peer) {
            let draft = reply.and_then(|id| {
                let m = self.messages.iter().find(|m| m.id == id)?;
                Some(super::ReplyDraft {
                    msg_id: id,
                    name: (m.sender.as_ref()).map_or_else(String::new, |s| s.0.clone()),
                    text: super::FieldLine::plain(crate::bridge::without_objects(&m.text)),
                    quote: None,
                })
            });
            self.stick_to_bottom = true;
            self.unread_bar = None;
            self.echo_sent(peer, &text, &[], draft);
        }
        self.stick_to_bottom = true;
        let _ = self.commands.send(Command::Send {
            peer,
            text,
            entities: Vec::new(),
            reply_to: reply.or(root).map(|msg_id| tdr_data::OutReply {
                msg_id,
                top_id: root,
                quote: None,
            }),
            typed: false,
        });
    }

    /// A text message from here (not the field): echoed, then sent.
    pub(super) fn send_plain_text(&mut self, peer: PeerKey, text: String, cx: &mut Context<Self>) {
        self.send_text_with(peer, text, Vec::new(), cx);
    }

    /// A text with its entities from here (the live text, the AI Editor).
    pub(super) fn send_text_with(
        &mut self,
        peer: PeerKey,
        text: String,
        entities: Vec<tdr_data::OutEntity>,
        cx: &mut Context<Self>,
    ) {
        let reply = self.reply_line_for_echo(peer);
        let reply_to = self.take_reply_for_send(peer);
        self.stick_to_bottom = true;
        if self.thread.is_none() && !self.newer_available {
            self.echo_sent(peer, &text, &entities, reply);
        }
        let _ = self.commands.send(Command::Send {
            peer,
            text,
            entities,
            reply_to,
            typed: true,
        });
        cx.notify();
    }

    /// The running style request's serial (its answer comes as
    /// `Update::AiComposed`).
    pub(super) fn live_styling_serial(&self) -> Option<u64> {
        self.record.live.as_ref()?.styling.map(|(s, _)| s)
    }

    /// "All Styles" applied a text (`VoiceLiveText::showStylesBox`'s
    /// `styled`): it is swapped in as an "Enhance" result.
    pub(super) fn live_styled_from_box(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.record.live else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        let source = panel.original.clone().unwrap_or_else(|| panel.shown());
        panel.close_field();
        let asked = Instant::now()
            .checked_sub(STYLE_MIN_BUSY)
            .unwrap_or_else(Instant::now);
        panel.styling = Some((0, asked));
        panel.styled = Some((text, source));
        crate::repaint::after_ms(0);
        cx.notify();
    }

    /// "All Styles": the AI Editor with the live text (`showStylesBox`).
    pub(super) fn live_all_styles(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &self.record.live else {
            return;
        };
        if panel.styling.is_some() || !panel.paused {
            return;
        }
        let source = panel.original.clone().unwrap_or_else(|| panel.shown());
        self.open_ai_editor(super::ai_compose::Target::Live, source, Vec::new(), cx);
    }

    /// `applyStyle`: the text rewritten by the server's AI in a style, or
    /// "Enhance" (`voice`).
    pub(super) fn live_enhance(
        &mut self,
        tone: Option<tdr_data::ai_compose::ToneRef>,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &mut self.record.live else {
            return;
        };
        let source = panel.original.clone().unwrap_or_else(|| panel.shown());
        if panel.styling.is_some() || !panel.paused || source.trim().is_empty() {
            return;
        }
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        panel.close_field();
        panel.styling = Some((serial, Instant::now()));
        panel.styled = None;
        let _ = self.commands.send(Command::AiCompose {
            serial,
            request: tdr_data::ai_compose::Request {
                text: source,
                tone: Some(
                    tone.unwrap_or_else(|| tdr_data::ai_compose::ToneRef::Default("voice".into())),
                ),
                ..Default::default()
            },
        });
        // `kStyleTimeout`: no answer, no wait.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STYLE_TIMEOUT).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(panel) = &mut this.record.live
                    && panel.styling.is_some_and(|(s, _)| s == serial)
                    && panel.styled.is_none()
                {
                    panel.styling = None;
                    this.show_toast("AI request failed.", None);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// `Update::ComposedAi`.
    pub(super) fn live_composed(
        &mut self,
        serial: u64,
        result: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &mut self.record.live else {
            return;
        };
        if panel.styling.is_none_or(|(s, _)| s != serial) {
            return;
        }
        match result {
            Ok(text) if !text.trim().is_empty() => {
                let source = panel.original.clone().unwrap_or_else(|| panel.shown());
                panel.styled = Some((text, source));
                crate::repaint::after_ms(0);
            }
            Ok(_) => {
                panel.styling = None;
                self.show_toast("AI request failed.", None);
            }
            Err(error) => {
                panel.styling = None;
                // `ShowComposeAiError`.
                match error.as_str() {
                    "AICOMPOSE_FLOOD_PREMIUM" => {
                        let text =
                            "Get Telegram Premium for 50x more AI text transformations per day.";
                        let bold = text.find("50x").map(|at| at..at + 3);
                        self.show_premium_toast(text, bold, "Telegram Premium", 4000.);
                    }
                    "INPUT_TEXT_TOO_LONG" => self.show_toast("Sorry, this text is too long.", None),
                    "" => self.show_toast("AI request failed.", None),
                    other => self.show_toast(other, None),
                }
            }
        }
        cx.notify();
    }

    /// `startEditing`: the paused text becomes a field, the caret where it
    /// was clicked.
    fn live_start_editing(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(peer) = self.selected else {
            return;
        };
        let palette = self.palette();
        let Some(panel) = &self.record.live else {
            return;
        };
        let shown = panel.shown();
        if !panel.paused || panel.styling.is_some() || shown.is_empty() || panel.field.is_some() {
            return;
        }
        // The caret's place from the text as it is drawn.
        let index = match panel.text_bounds.get() {
            Some(bounds) => {
                let key = (peer, TEXT_KEY_ID);
                let measured = self.rich_measured_sized(key, &shown, &[], TEXT_SIZE, window);
                let width = f32::from(bounds.size.width).max(1.);
                let layout = self.rich_layout(key, &measured, width, (0., 0.));
                let local = at - bounds.origin;
                layout
                    .hit(gpui::point(f32::from(local.x), f32::from(local.y)))
                    .index
            }
            None => shown.len(),
        };
        let line = scale::font(TEXT_SIZE).height;
        let field = cx.new(|cx| {
            let mut field = TextInput::new("", palette, cx);
            field.set_max_height(MAX_LINES * line);
            field.enable_spelling();
            field.set_text(shown.clone(), cx);
            field.set_cursor(index, cx);
            field
        });
        let menu = cx.subscribe(&field, |this: &mut Self, field, FieldMenu(at), cx| {
            this.open_field_menu_for(Some(field), *at, cx);
        });
        let submit = cx.subscribe(&field, |this: &mut Self, field, Submit { text, .. }, cx| {
            if let Some(panel) = &mut this.record.live {
                panel.fixed = Some(text.clone());
            }
            this.live_send_text(cx);
            // Not sent (the message field has text): the text stays.
            if let Some(panel) = &this.record.live
                && panel.field.is_some()
            {
                let text = text.clone();
                field.update(cx, |f, cx| f.set_text(text, cx));
            }
        });
        window.focus(&field.focus_handle(cx));
        if let Some(panel) = &mut self.record.live {
            panel.field_set = shown;
            panel.effects.clear();
            panel.field = Some(field);
            panel.field_subs = vec![menu, submit];
        }
        cx.notify();
    }

    /// `reset`: the text before "Enhance".
    fn live_reset(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.record.live else {
            return;
        };
        if panel.styling.is_some() {
            return;
        }
        panel.close_field();
        if let Some(original) = panel.original.take() {
            let old = panel.shown();
            panel
                .effects
                .start_rebuild(old, panel.lines, Instant::now());
            panel.fixed = Some(original);
        }
        cx.notify();
    }
}

/// The live text's menus: the language, the styles.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LiveAct {
    /// The live text's language menu: "Auto-Detect", a language (and its
    /// variant); its styles menu's "Enhance".
    AutoDetect,
    Pick(String, Option<String>),
    Enhance,
    /// The live text's "All Styles" (the AI Editor).
    AllStyles,
    /// The live text in a style (its key).
    Tone(String),
}

impl MainView {
    pub(in crate::ui) fn live_act(
        &mut self,
        act: LiveAct,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            LiveAct::AutoDetect => self.live_pick(None),
            LiveAct::Pick(base, variant) => self.live_pick(Some((base, variant))),
            LiveAct::Enhance => self.live_enhance(None, cx),
            LiveAct::AllStyles => self.live_all_styles(cx),
            LiveAct::Tone(key) => {
                let tone = self
                    .ai
                    .tones
                    .iter()
                    .find(|t| t.key() == key)
                    .map(tdr_data::ai_compose::Tone::as_ref);
                if tone.is_some() {
                    self.live_enhance(tone, cx);
                }
            }
        }
    }
}
