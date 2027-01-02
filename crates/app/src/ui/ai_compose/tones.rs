//! A style's own menu and boxes: the context menu of a custom style
//! (`ComposeAiBox`'s `setContextMenuCallback`), the delete confirmation
//! (`ConfirmDeleteAiTone`), the preview of a style by its link
//! (`PreviewAiToneBox`, `t.me/addstyle/<slug>`), the toasts
//! (`ShowToneToast`, `ShowToneAddedToast`), and applying the bound style in
//! place with a hotkey (`Api::TriggerAiApplyInPlace`).
//!
//! tdesktop's "Set apply hotkey…" opens Settings → Shortcuts, which we don't
//! have yet: it opens a small box that records the keys instead.

use super::*;
use crate::popup_menu::{Entry, MenuAction, PopupMenu};
use crate::toast::Toast;
use crate::ui::AiLayer;
use gpui::{Keystroke, Modifiers, Pixels, Point};
use tdr_data::ai_compose::{Example, ToneRef};

/// `OptionAiApplyToneSlug` (`ai-apply-tone-slug`) and the keys of
/// `Shortcuts::Command::ComposeAiApplyInPlace` (`ctrl+shift+e`).
const APPLY_SLUG_PREF: &str = "ai-apply-tone-slug";
const APPLY_KEYS_PREF: &str = "ai_compose_apply_keys";
/// `kAiComposeToneToastDuration`.
const TONE_TOAST_MS: f32 = 4000.;
/// `aicompose_tone_examples_num`'s default.
const MAX_EXAMPLES: i32 = 3;
/// `RefreshSpinEmoji`: a turn (`easeOutBack`), then a rest while loading.
const SPIN_MS: f32 = 600.;
const WAIT_MS: f32 = 1000.;
/// `ShowToneRemovedToast` / `ShowComposeAiError`'s texts.
const TONE_INVALID: &str = "This style was deleted or the link is invalid.";
const SAVED_TOO_MANY: &str = "You have saved the maximum number of styles.";
/// The preview card's texts in the layout cache.
const BEFORE_KEY: i32 = i32::MIN + 40;
const AFTER_KEY: i32 = i32::MIN + 41;
// compose_ai_box.style: aiTonePreview*.
const PREVIEW_TITLE_FONT: f32 = 17.;
const PREVIEW_TITLE_MARGIN: [f32; 4] = [16., 6., 16., 0.];
const PREVIEW_ABOUT_MARGIN: [f32; 4] = [28., 6., 28., 6.];
const ATTRIBUTION_MARGIN: [f32; 4] = [16., 10., 16., 8.];
const EXAMPLE_PADDING: [f32; 4] = [14., 12., 16., 12.];
const EXAMPLE_SECTION_SKIP: f32 = 24.;
const EXAMPLE_TITLE_SKIP: f32 = 6.;
const EXAMPLE_MARGIN: [f32; 4] = [16., 6., 16., 0.];
const PREVIEW_BOTTOM_SKIP: f32 = 6.;
const ANOTHER_HEIGHT: f32 = 26.;
const ANOTHER_RADIUS: f32 = 8.;
const ANOTHER_PADDING: f32 = 6.;
const REFRESH_SIDE: f32 = 18.;
/// `aiToneAuthorCheckboxMargin`.
const CHECK_MARGIN: (f32, f32) = (12., 8.);
const HOTKEY_WIDTH: f32 = 320.;

/// The boxes' states (part of [`AiUi`]).
#[derive(Default)]
pub(in crate::ui) struct TonesUi {
    /// "Delete Style" / "Remove Style" asks about it; from the preview the
    /// preview closes with a toast.
    deleting: Option<(Tone, bool)>,
    /// A hotkey's request, applied to the field when it comes.
    in_place: Option<InPlace>,
    /// The hotkey box records the next keys.
    recording: bool,
    preview: Option<Preview>,
}

struct InPlace {
    serial: u64,
    peer: Option<PeerKey>,
    /// The selected bytes, or the whole text (the caret kept).
    selection: Option<Range<usize>>,
    cursor: usize,
}

/// `PreviewAiToneBox`: resolving its slug, then shown.
struct Preview {
    slug: String,
    tone: Option<Tone>,
    example: Option<Example>,
    examples: i32,
    serial: u64,
    requesting: bool,
    pending: bool,
    /// The refresh icon turns from here, until `spin_end` once loaded.
    spin_since: Option<Instant>,
    spin_end: Option<Instant>,
}

impl Preview {
    /// `RefreshSpinEmoji::angleDegrees`.
    fn angle(&self) -> Option<f32> {
        let since = self.spin_since?;
        let now = Instant::now();
        if !self.requesting && self.spin_end.is_none_or(|end| now >= end) {
            return None;
        }
        let ms = since.elapsed().as_secs_f32() * 1000.;
        let cycle = ms % (SPIN_MS + WAIT_MS);
        crate::repaint::after_ms(16);
        Some(if cycle < SPIN_MS {
            ease_out_back(cycle / SPIN_MS) * 360.
        } else {
            0.
        })
    }

    /// The request ended: the turn under way finishes.
    fn stop_spin(&mut self) {
        self.requesting = false;
        if let Some(since) = self.spin_since {
            let ms = since.elapsed().as_secs_f32() * 1000.;
            let cycle = ms % (SPIN_MS + WAIT_MS);
            self.spin_end = (cycle < SPIN_MS)
                .then(|| Instant::now() + Duration::from_secs_f32((SPIN_MS - cycle) / 1000.));
        }
    }
}

/// `anim::easeOutBack`.
fn ease_out_back(t: f32) -> f32 {
    let c1 = 1.70158;
    let c3 = c1 + 1.;
    let x = t - 1.;
    1. + c3 * x * x * x + c1 * x * x
}

/// The keys as the pref keeps them: `ctrl+alt+shift+win+<key>`.
fn keys_text(m: &Modifiers, key: &str) -> String {
    let mut out = String::new();
    for (on, name) in [
        (m.control, "ctrl+"),
        (m.alt, "alt+"),
        (m.shift, "shift+"),
        (m.platform, "win+"),
    ] {
        if on {
            out.push_str(name);
        }
    }
    out.push_str(&key.to_lowercase());
    out
}

/// `Shortcuts::ToDisplayString`: "Ctrl+Shift+E".
fn display_keys(keys: &str) -> String {
    let mut rest = keys;
    let mut parts = Vec::new();
    for (prefix, name) in [
        ("ctrl+", "Ctrl"),
        ("alt+", "Alt"),
        ("shift+", "Shift"),
        ("win+", "Win"),
    ] {
        if let Some(r) = rest.strip_prefix(prefix) {
            parts.push(name.to_string());
            rest = r;
        }
    }
    let mut chars = rest.chars();
    let key = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    };
    parts.push(key);
    parts.join("+")
}

/// The pref's display text, empty when no keys are set.
fn apply_shortcut_text() -> String {
    let keys = crate::device_settings::pref(APPLY_KEYS_PREF);
    if keys.is_empty() {
        String::new()
    } else {
        display_keys(&keys)
    }
}

/// `S::AllowWithoutModifiers`: function keys need no modifier.
fn allowed_alone(key: &str) -> bool {
    key.len() >= 2
        && key.starts_with('f')
        && key[1..].parse::<u32>().is_ok_and(|n| (1..=24).contains(&n))
}

/// The tags of `range` in a text, shifted to start at `at`.
fn tags_in(tags: &[TagSpan], range: Range<usize>, at: usize) -> Vec<TagSpan> {
    tags.iter()
        .filter_map(|t| {
            let start = t.range.start.max(range.start);
            let end = t.range.end.min(range.end);
            (start < end).then(|| TagSpan {
                range: start - range.start + at..end - range.start + at,
                tag: t.tag,
            })
        })
        .collect()
}

/// The refresh icon (`chat/refresh-18x18`) turned by `degrees`, tinted.
fn refresh_image(degrees: f32, color: Color, side: u32) -> Option<Arc<RenderImage>> {
    use resvg::tiny_skia::{Pixmap, Transform};
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    type Images = HashMap<(u32, u32, u32), Arc<RenderImage>>;
    static IMAGES: LazyLock<Mutex<Images>> = LazyLock::new(Default::default);
    let step = ((degrees.rem_euclid(360.) / 4.).round() as u32) % 90;
    let key = (step, color.rgba(), side);
    if let Some(image) = IMAGES.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Some(image.clone());
    }
    let svg = include_bytes!("../../../../../assets/tdesktop-icons/chat__refresh.svg");
    let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = Pixmap::new(side.max(1), side.max(1))?;
    let s = side as f32 / REFRESH_SIDE;
    let half = side as f32 / 2.;
    let transform = Transform::from_rotate_at(step as f32 * 4., half, half).pre_scale(s, s);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let rgba = color.rgba();
    let (r, g, b, a) = (
        (rgba >> 24) as u8,
        (rgba >> 16) as u8,
        (rgba >> 8) as u8,
        (rgba & 0xff) as f32 / 255.,
    );
    let mut out = image::RgbaImage::new(pixmap.width(), pixmap.height());
    for (px, p) in out.pixels_mut().zip(pixmap.pixels()) {
        px.0 = [b, g, r, (p.alpha() as f32 * a).round() as u8];
    }
    let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        out
    )]));
    IMAGES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, image.clone());
    Some(image)
}

impl MainView {
    // ----- The style's menu -----

    /// A custom style's context menu (`setContextMenuCallback`): the hotkey,
    /// "Edit Style" for its creator, "Share Style", delete or remove.
    pub(in crate::ui) fn open_style_menu(&mut self, index: usize, at: Point<Pixels>) {
        let Some(tone) = self.ai.tones.get(index).filter(|t| !t.is_default) else {
            return;
        };
        let key = tone.key();
        let mut entries = Vec::new();
        if !tone.slug.is_empty() {
            let keys = apply_shortcut_text();
            if keys.is_empty() {
                entries.push(Entry::action(
                    "Set apply hotkey…",
                    Icon::MenuShortcut,
                    MenuAction::Ai(ToneAct::SetHotkey),
                ));
            } else {
                let bound = crate::device_settings::pref(APPLY_SLUG_PREF) == tone.slug;
                entries.push(Entry::checked(
                    &format!("Apply with {keys}"),
                    Icon::MenuShortcut,
                    MenuAction::Ai(ToneAct::Bind(tone.slug.clone())),
                    bound,
                ));
            }
        }
        if tone.creator {
            entries.push(Entry::action(
                "Edit Style",
                Icon::MenuEdit,
                MenuAction::Ai(ToneAct::Edit(key.clone())),
            ));
        }
        entries.push(Entry::action(
            "Share Style",
            Icon::MenuShare,
            MenuAction::ShareLink(format!("https://t.me/addstyle/{}", tone.slug)),
        ));
        entries.push(Entry::attention(
            if tone.creator {
                "Delete Style"
            } else {
                "Remove Style"
            },
            Icon::MenuDelete,
            MenuAction::Ai(ToneAct::Delete(key)),
        ));
        self.open_popup(PopupMenu::new(entries, true, at));
    }

    /// "Apply with {keys}": the style becomes the hotkey's, or stops being it.
    pub(in crate::ui) fn ai_toggle_bind(&mut self, slug: &str) {
        if crate::device_settings::pref(APPLY_SLUG_PREF) == slug {
            crate::device_settings::set_pref(APPLY_SLUG_PREF, "");
        } else {
            crate::device_settings::set_pref(APPLY_SLUG_PREF, slug);
        }
    }

    /// "Edit Style" (`EditAiToneBox`): the New Style box, filled.
    pub(in crate::ui) fn open_edit_style(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(tone) = self.ai.tones.iter().find(|t| t.key() == key).cloned() else {
            return;
        };
        self.open_style_box(Some(tone), cx);
    }

    /// `ConfirmDeleteAiTone` for a style of the list.
    pub(in crate::ui) fn ai_ask_delete(&mut self, key: &str) {
        let Some(tone) = self.ai.tones.iter().find(|t| t.key() == key).cloned() else {
            return;
        };
        self.ai.boxes.deleting = Some((tone, false));
        self.layers.show_layer(LayerBox::Ai(AiLayer::DeleteTone));
    }

    /// "Delete Style" in "Edit Style".
    pub(super) fn ai_ask_delete_tone(&mut self, tone: Tone) {
        self.ai.boxes.deleting = Some((tone, false));
        self.layers.show_layer(LayerBox::Ai(AiLayer::DeleteTone));
    }

    /// `ConfirmDeleteAiTone`: "Delete Style" (ours, for everyone) or
    /// "Remove Style" (another's, from our list).
    pub(in crate::ui) fn render_ai_delete_tone(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((tone, _)) = &self.ai.boxes.deleting else {
            return div().into_any_element();
        };
        let p = self.palette();
        let creator = tone.creator;
        let font = scale::font(14.);
        let text = if creator {
            "Are you sure you want to delete this style? It will be removed for everyone who \
             installed it."
        } else {
            "Are you sure you want to remove this style?"
        };
        let body = div()
            .flex()
            .flex_col()
            .when(creator, |d| d.child(self.box_title("Delete Style")))
            .child(
                div()
                    .pt(px(if creator { 0. } else { 10. + 14. }))
                    .pl(px(24.))
                    .pr(px(24.))
                    .pb(px(8.))
                    .text_size(font.size)
                    .line_height(px(22.))
                    .text_color(c(p.box_text_fg))
                    .child(text),
            );
        let confirm = self.box_button(
            "ai-tone-delete-confirm",
            if creator { "Delete" } else { "Remove" },
            creator,
            window,
            cx,
            |this, _, cx| this.ai_delete_confirmed(cx),
        );
        let cancel = self.box_button(
            "ai-tone-delete-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| {
                this.ai.boxes.deleting = None;
                this.layers.hide_layer();
            },
        );
        self.box_frame(320., body, vec![confirm, cancel])
            .into_any_element()
    }

    fn ai_delete_confirmed(&mut self, cx: &mut Context<Self>) {
        let Some((tone, from_preview)) = self.ai.boxes.deleting.take() else {
            return;
        };
        let key = tone.key();
        let creator = tone.creator;
        let _ = self.commands.send(Command::AiRemoveTone(tone));
        let mut tones = self.ai.tones.clone();
        tones.retain(|t| t.key() != key);
        self.ai_tones_updated(tones, cx);
        if from_preview {
            self.ai.boxes.preview = None;
            self.layers.close_box();
            // `ShowToneRemovedToast`.
            self.show_toast(
                if creator {
                    "Style deleted."
                } else {
                    "Style removed."
                },
                None,
            );
        } else {
            self.layers.hide_layer();
        }
        cx.notify();
    }

    // ----- Toasts -----

    /// `ShowToneToast`: "{title} Style Created!" / "... Updated!".
    pub(super) fn show_tone_toast(&mut self, tone: &Tone, created: bool) {
        let title = if created {
            format!("{} Style Created!", tone.title)
        } else {
            format!("{} Style Updated!", tone.title)
        };
        self.text_ui.toast = Some(Toast::titled(
            title,
            "Right click the style to edit or share the link.",
            Some(tone.emoji_id),
            TONE_TOAST_MS,
        ));
    }

    /// `Update::AiToneUpdated`: "Edit Style" closes, the editor picks it.
    pub(in crate::ui) fn ai_tone_updated(
        &mut self,
        result: Result<Tone, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(tone) => {
                if self.ai.new_style.take().is_some()
                    && self.layers.current() == Some(LayerBox::Ai(AiLayer::NewStyle))
                {
                    self.layers.hide_layer();
                }
                for t in &mut self.ai.tones {
                    if t.key() == tone.key() {
                        *t = tone.clone();
                    }
                }
                self.show_tone_toast(&tone, false);
                if let Some(e) = &mut self.ai.editor
                    && e.mode == Mode::Style
                {
                    e.style = Some(tone.key());
                    self.ai_request(cx);
                }
            }
            Err(error) => {
                if let Some(s) = &mut self.ai.new_style {
                    s.pending = false;
                }
                self.show_toast(
                    if error.is_empty() {
                        "AI request failed."
                    } else {
                        &error
                    },
                    None,
                );
            }
        }
        cx.notify();
    }

    // ----- The hotkey -----

    /// "Set apply hotkey…": the box records the keys at once.
    pub(in crate::ui) fn ai_open_hotkey(&mut self) {
        self.ai.boxes.recording = true;
        self.layers.show_layer(LayerBox::Ai(AiLayer::Hotkey));
    }

    /// Keys before anything else sees them: the hotkey box records them,
    /// the field applies the bound style. True when they were used.
    pub(in crate::ui) fn ai_hotkey_key(
        &mut self,
        e: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Keystroke { modifiers, key, .. } = &e.keystroke;
        if self.layers.current() == Some(LayerBox::Ai(AiLayer::Hotkey)) {
            if !self.ai.boxes.recording {
                return false;
            }
            if matches!(
                key.as_str(),
                "shift" | "control" | "ctrl" | "alt" | "platform" | "win" | "cmd" | "function"
            ) {
                return true;
            }
            let any = modifiers.control || modifiers.alt || modifiers.shift || modifiers.platform;
            if !any && matches!(key.as_str(), "backspace" | "delete") {
                crate::device_settings::set_pref(APPLY_KEYS_PREF, "");
            } else if any || allowed_alone(key) {
                crate::device_settings::set_pref(APPLY_KEYS_PREF, &keys_text(modifiers, key));
            }
            self.ai.boxes.recording = false;
            cx.notify();
            return true;
        }
        let keys = crate::device_settings::pref(APPLY_KEYS_PREF);
        if keys.is_empty()
            || keys != keys_text(modifiers, key)
            || self.layers.any()
            || self.selected.is_none()
            || !self.input.focus_handle(cx).is_focused(window)
        {
            return false;
        }
        self.ai_apply_in_place(cx);
        true
    }

    /// The hotkey box (our own, see the module's comment).
    pub(in crate::ui) fn render_ai_hotkey(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let recording = self.ai.boxes.recording;
        let keys = apply_shortcut_text();
        let font = scale::font(14.);
        let over = self.hovered_button("ai-hotkey-row");
        let value = if recording {
            "Recording...".to_string()
        } else {
            keys
        };
        let row = div()
            .id("ai-hotkey-row")
            .flex_none()
            .h(px(48.))
            .px(px(24.))
            .flex()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .when(over, |d| d.bg(c(p.window_bg_over)))
            .text_size(font.size)
            .line_height(font.line_height())
            .child(
                div()
                    .text_color(c(p.window_bold_fg))
                    .child("Apply AI style to text"),
            )
            .child(
                div()
                    .text_color(c(if recording {
                        p.window_active_text_fg
                    } else {
                        p.window_sub_text_fg
                    }))
                    .child(value),
            )
            .on_hover(cx.listener(|this, h: &bool, _, cx| {
                this.set_button_hover("ai-hotkey-row", *h);
                cx.notify();
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                this.ai.boxes.recording = !this.ai.boxes.recording;
                cx.notify();
            }));
        let small = scale::font(13.);
        let body = div()
            .flex()
            .flex_col()
            .child(self.box_title("Set apply hotkey"))
            .child(row)
            .child(
                div()
                    .px(px(24.))
                    .pt(px(8.))
                    .pb(px(8.))
                    .text_size(small.size)
                    .line_height(small.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .child(
                        "Press a key combination with Ctrl, Alt or Shift. Backspace removes the \
                         hotkey.",
                    ),
            );
        let done = self.box_button("ai-hotkey-done", "Done", false, window, cx, |this, _, _| {
            this.ai.boxes.recording = false;
            this.layers.hide_layer();
        });
        self.box_frame(HOTKEY_WIDTH, body, vec![done])
            .into_any_element()
    }

    /// `TriggerAiApplyInPlace`: the selection (or the whole field) in the
    /// bound style, put back in its place.
    fn ai_apply_in_place(&mut self, cx: &mut Context<Self>) {
        let slug = crate::device_settings::pref(APPLY_SLUG_PREF);
        if slug.is_empty() {
            self.show_toast(
                "No style bound to this shortcut. Open a style and toggle 'Apply with hotkey'.",
                None,
            );
            cx.notify();
            return;
        }
        let input = self.input.read(cx);
        let full = input.text();
        let tags = input.tags();
        let selection = input.selection();
        let cursor = input.cursor();
        let (text, entities) = if selection.is_empty() {
            let entities = crate::text_input::out_entities(&full, &tags);
            (full, entities)
        } else {
            let part = full[selection.clone()].to_string();
            let part_tags = tags_in(&tags, selection.clone(), 0);
            let entities = crate::text_input::out_entities(&part, &part_tags);
            (part, entities)
        };
        if text.is_empty() {
            self.show_toast("Type something first.", None);
            cx.notify();
            return;
        }
        let serial =
            crate::ui::live_text::SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.ai.boxes.in_place = Some(InPlace {
            serial,
            peer: self.selected,
            selection: (!selection.is_empty()).then_some(selection),
            cursor,
        });
        let request = Request {
            text,
            entities,
            tone: Some(ToneRef::Slug(slug)),
            ..Default::default()
        };
        let _ = self.commands.send(Command::AiCompose { serial, request });
    }

    /// The hotkey's answer: true when `serial` was its.
    pub(super) fn ai_in_place_composed(
        &mut self,
        serial: u64,
        result: &Result<Composed, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .ai
            .boxes
            .in_place
            .as_ref()
            .is_none_or(|p| p.serial != serial)
        {
            return false;
        }
        let Some(place) = self.ai.boxes.in_place.take() else {
            return true;
        };
        if place.peer != self.selected {
            return true;
        }
        match result {
            Ok(r) if !r.text.is_empty() => {
                let replacement = field_tags(&r.text, &r.entities);
                let new_text = r.text.clone();
                self.input.update(cx, |i, cx| {
                    let full = i.text();
                    let tags = i.tags();
                    let (text, tags, cursor) = match place.selection {
                        Some(sel) => {
                            let len = full.len();
                            let mut from = sel.start.min(len);
                            while !full.is_char_boundary(from) {
                                from -= 1;
                            }
                            let mut till = sel.end.clamp(from, len);
                            while !full.is_char_boundary(till) {
                                till -= 1;
                            }
                            let after_at = from + new_text.len();
                            let mut out = tags_in(&tags, 0..from, 0);
                            out.extend(replacement.iter().map(|t| TagSpan {
                                range: t.range.start + from..t.range.end + from,
                                tag: t.tag,
                            }));
                            out.extend(tags_in(&tags, till..len, after_at));
                            let text = format!("{}{}{}", &full[..from], new_text, &full[till..]);
                            (text, out, after_at)
                        }
                        None => {
                            let cursor = place.cursor.min(new_text.len());
                            (new_text, replacement, cursor)
                        }
                    };
                    i.set_text_with_tags(text, tags, cx);
                    i.set_cursor(cursor, cx);
                });
            }
            Ok(_) => self.show_toast("AI request failed.", None),
            Err(error) => {
                if matches!(
                    error.as_str(),
                    "AICOMPOSE_TONE_SLUG_INVALID" | "AICOMPOSE_TONE_INVALID" | "TONE_NOT_FOUND"
                ) {
                    crate::device_settings::set_pref(APPLY_SLUG_PREF, "");
                    self.show_toast(TONE_INVALID, None);
                } else {
                    self.show_compose_ai_error(error);
                }
            }
        }
        cx.notify();
        true
    }

    // ----- The preview by link -----

    /// `t.me/addstyle/<slug>`: the style is resolved, then shown
    /// (`ResolveAiTone`).
    pub(in crate::ui) fn open_ai_tone_preview(&mut self, slug: String) {
        self.ai_ensure();
        self.ai.boxes.preview = Some(Preview {
            slug: slug.clone(),
            tone: None,
            example: None,
            examples: 0,
            serial: 0,
            requesting: false,
            pending: false,
            spin_since: None,
            spin_end: None,
        });
        let _ = self.commands.send(Command::AiResolveTone(slug));
    }

    /// `Update::AiToneResolved`.
    pub(in crate::ui) fn ai_tone_resolved(
        &mut self,
        slug: String,
        result: Result<Option<Tone>, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = &mut self.ai.boxes.preview else {
            return;
        };
        if preview.slug != slug || preview.tone.is_some() {
            return;
        }
        match result {
            Ok(Some(tone)) => {
                preview.examples = i32::from(tone.example.is_some());
                preview.example = tone.example.clone();
                preview.tone = Some(tone);
                if preview.example.is_none() {
                    self.ai_another_example();
                }
                self.layers.show_layer(LayerBox::Ai(AiLayer::PreviewTone));
            }
            Ok(None) => {
                self.ai.boxes.preview = None;
                self.show_toast(TONE_INVALID, None);
            }
            Err(error) => {
                self.ai.boxes.preview = None;
                self.show_toast(&error, None);
            }
        }
        cx.notify();
    }

    /// "Another example" (`getToneExample` with the next number).
    fn ai_another_example(&mut self) {
        let serial =
            crate::ui::live_text::SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(preview) = &mut self.ai.boxes.preview else {
            return;
        };
        let Some(tone) = preview.tone.clone() else {
            return;
        };
        if preview.requesting {
            return;
        }
        preview.requesting = true;
        preview.serial = serial;
        if preview.spin_end.is_none_or(|end| Instant::now() >= end) {
            preview.spin_since = Some(Instant::now());
        }
        preview.spin_end = None;
        let _ = self.commands.send(Command::AiToneExample {
            serial,
            tone,
            num: preview.examples,
        });
    }

    /// `Update::AiToneExample`.
    pub(in crate::ui) fn ai_tone_example(
        &mut self,
        serial: u64,
        result: Result<Example, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = &mut self.ai.boxes.preview else {
            return;
        };
        if preview.serial != serial || !preview.requesting {
            return;
        }
        preview.stop_spin();
        match result {
            Ok(example) => {
                preview.examples += 1;
                preview.example = Some(example);
            }
            Err(error) => self.show_toast(&error, None),
        }
        cx.notify();
    }

    /// "Add Style".
    fn ai_save_previewed(&mut self) {
        let Some(preview) = &mut self.ai.boxes.preview else {
            return;
        };
        let Some(tone) = preview.tone.clone() else {
            return;
        };
        if preview.pending {
            return;
        }
        preview.pending = true;
        let _ = self.commands.send(Command::AiSaveTone(tone));
    }

    /// `Update::AiToneSaved`: the box closes with "Style Added".
    pub(in crate::ui) fn ai_tone_saved(
        &mut self,
        result: Result<Tone, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(tone) => {
                if self.layers.current() == Some(LayerBox::Ai(AiLayer::PreviewTone)) {
                    self.layers.close_box();
                }
                self.ai.boxes.preview = None;
                if !self.ai.tones.iter().any(|t| t.key() == tone.key()) {
                    self.ai.tones.push(tone.clone());
                }
                // `ShowToneAddedToast`.
                self.text_ui.toast = Some(Toast::titled(
                    "Style Added",
                    format!(
                        "Tap \"AI\" → \"{}\" when typing your next long message.",
                        tone.title
                    ),
                    Some(tone.emoji_id),
                    TONE_TOAST_MS,
                ));
            }
            Err(error) => {
                if let Some(preview) = &mut self.ai.boxes.preview {
                    preview.pending = false;
                }
                if error == "TONES_SAVED_TOO_MANY" {
                    self.show_toast(SAVED_TOO_MANY, None);
                } else if !error.is_empty() {
                    self.show_toast(&error, None);
                }
            }
        }
        cx.notify();
    }

    /// `PreviewAiToneBox`: the icon, the title, the example card, who made
    /// it, the hotkey and "Add Style" (or delete / remove when it is ours).
    pub(in crate::ui) fn render_ai_preview_tone(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(preview) = &self.ai.boxes.preview else {
            return div().into_any_element();
        };
        let Some(tone) = preview.tone.clone() else {
            return div().into_any_element();
        };
        let p = self.palette();
        let width = lg(BOX_WIDTH);
        let installed = (!tone.is_default)
            .then(|| {
                self.ai
                    .tones
                    .iter()
                    .find(|t| !t.is_default && t.id == tone.id)
            })
            .flatten()
            .cloned();

        // The icon in its circle (`AddAiToneIconPreview`).
        let inner = lg(ICON_INNER);
        let side = (inner * scale::get()).round() as u32;
        let icon_el = div()
            .flex_none()
            .mt(px(4. * super::super::layers::LIST_SKIP))
            .mx_auto()
            .size(px(ICON_OUTER))
            .rounded_full()
            .bg(c(p.box_bg))
            .flex()
            .items_center()
            .justify_center()
            .child(div().size(px(ICON_INNER)).child(custom_emoji_canvas(
                tone.emoji_id,
                side,
                Hsla::from(c(p.window_fg)),
            )));
        let title_font = scale::font(PREVIEW_TITLE_FONT);
        let about_font = scale::font(14.);
        let title = div()
            .flex_none()
            .pl(px(PREVIEW_TITLE_MARGIN[0]))
            .pt(px(PREVIEW_TITLE_MARGIN[1]))
            .pr(px(PREVIEW_TITLE_MARGIN[2]))
            .flex()
            .justify_center()
            .text_size(title_font.size)
            .line_height(title_font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(p.window_fg))
            .child(one_line(tone.title.clone()));
        let about = div()
            .flex_none()
            .pl(px(PREVIEW_ABOUT_MARGIN[0]))
            .pt(px(PREVIEW_ABOUT_MARGIN[1]))
            .pr(px(PREVIEW_ABOUT_MARGIN[2]))
            .pb(px(PREVIEW_ABOUT_MARGIN[3]))
            .text_size(about_font.size)
            .line_height(about_font.line_height())
            .text_color(c(p.window_sub_text_fg))
            .text_center()
            .child("Add this style to instantly rewrite your messages.");

        let card = self.render_preview_card(width - 2. * lg(MARGIN), window, cx);

        // "Used by N people. Created by {user}".
        let used = (tone.installs > 0).then(|| {
            if tone.installs == 1 {
                "Used by 1 person.".to_string()
            } else {
                format!("Used by {} people.", tone.installs)
            }
        });
        let author = (tone.author_id != 0 && !tone.author_name.is_empty())
            .then(|| (tone.author_id, tone.author_name.clone()));
        let attribution = (used.is_some() || author.is_some()).then(|| {
            let font = scale::font(12.);
            let over = self.hovered_button("ai-preview-author");
            let mut lead = used.clone().unwrap_or_default();
            if author.is_some() {
                if !lead.is_empty() {
                    lead.push(' ');
                }
                lead.push_str("Created by ");
            }
            div()
                .flex_none()
                .pl(px(ATTRIBUTION_MARGIN[0]))
                .pt(px(ATTRIBUTION_MARGIN[1]))
                .pr(px(ATTRIBUTION_MARGIN[2]))
                .pb(px(ATTRIBUTION_MARGIN[3]))
                .flex()
                .justify_center()
                .whitespace_nowrap()
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(p.window_sub_text_fg))
                .child(lead)
                .children(author.map(|(id, name)| {
                    div()
                        .id("ai-preview-author")
                        .cursor_pointer()
                        .text_color(c(p.window_active_text_fg))
                        .when(over, |d| d.underline())
                        .child(name)
                        .on_hover(cx.listener(|this, h: &bool, _, cx| {
                            this.set_button_hover("ai-preview-author", *h);
                            cx.notify();
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.ai.boxes.preview = None;
                            this.layers.close_box();
                            this.go_to_original(PeerKey::user(id), None, window, cx);
                        }))
                }))
        });

        // "Apply with {keys}" once a hotkey is set.
        let keys = apply_shortcut_text();
        let check = (!tone.slug.is_empty() && !keys.is_empty()).then(|| {
            let bound = crate::device_settings::pref(APPLY_SLUG_PREF) == tone.slug;
            let label = super::super::dictation::static_id(format!("Apply with {keys}"));
            let slug = tone.slug.clone();
            div()
                .flex_none()
                .flex()
                .justify_center()
                .pt(px(CHECK_MARGIN.0))
                .pb(px(CHECK_MARGIN.1))
                .child(self.ai_round_check(
                    "ai-preview-bind",
                    label,
                    bound,
                    window,
                    cx,
                    move |this, _| this.ai_toggle_bind(&slug),
                ))
        });

        let [bl, bt, br, bb] = BUTTON_PADDING;
        let bw = width - lg(bl) - lg(br);
        let button = match &installed {
            Some(mine) => {
                let mine = mine.clone();
                self.ai_wide_button(
                    "ai-preview-delete",
                    if mine.creator {
                        "Delete Style"
                    } else {
                        "Remove Style"
                    },
                    true,
                    bw,
                    cx,
                    move |this, _| {
                        this.ai.boxes.deleting = Some((mine.clone(), true));
                        this.layers.show_layer(LayerBox::Ai(AiLayer::DeleteTone));
                    },
                )
            }
            None => self.ai_wide_button(
                "ai-preview-add",
                if preview.pending { "…" } else { "Add Style" },
                false,
                bw,
                cx,
                |this, _| this.ai_save_previewed(),
            ),
        };
        let close = self.icon_button(
            "ai-preview-close",
            Icon::BoxButtonClose,
            (TITLE_HEIGHT, TITLE_HEIGHT),
            None,
            ((4., 4.), 40.),
            (p.box_title_close_fg, p.box_title_close_fg_over),
            window,
            cx,
            |this, _, _| {
                this.ai.boxes.preview = None;
                this.layers.hide_layer();
            },
        );
        div()
            .id("layer-box")
            .occlude()
            .relative()
            .w(gpui::px(width))
            .flex()
            .flex_col()
            .bg(c(p.box_divider_bg))
            .rounded(px(super::super::layers::BOX_RADIUS))
            .shadow(super::super::layers::box_shadow())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(icon_el)
            .child(title)
            .child(about)
            .child(
                div()
                    .flex_none()
                    .pl(px(EXAMPLE_MARGIN[0]))
                    .pt(px(EXAMPLE_MARGIN[1]))
                    .child(card),
            )
            .children(attribution)
            .children(check)
            .child(div().h(px(PREVIEW_BOTTOM_SKIP)))
            .child(div().pl(px(bl)).pt(px(bt)).pb(px(bb)).child(button))
            .child(div().absolute().top_0().right_0().child(close))
            .into_any_element()
    }

    /// `PreviewAiToneExampleCard`: "Before" and "After" with their texts (or
    /// skeletons while loading) and "Another example" at the right.
    fn render_preview_card(
        &self,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.palette();
        let Some(preview) = &self.ai.boxes.preview else {
            return div();
        };
        let [pl, pt, pr, pb] = EXAMPLE_PADDING.map(lg);
        let content = width - pl - pr;
        let title_font = scale::font(CARD_TITLE_FONT);
        let card_title = |text: &'static str| {
            div()
                .h(px(CARD_TITLE_HEIGHT))
                .flex()
                .items_center()
                .text_size(title_font.size)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(p.window_fg))
                .child(text)
        };
        let peer = self.selected.unwrap_or(PeerKey::user(0));
        let since = preview.spin_since.unwrap_or_else(Instant::now);
        let loading = preview.requesting;
        let body = |key: i32, text: Option<&(String, Vec<OutEntity>)>, cx: &mut Context<Self>| {
            let (text, entities) = text
                .map(|(t, e)| crate::bridge::out_text(t, e))
                .unwrap_or_default();
            if loading || text.is_empty() {
                let widths: Vec<f32> = if text.is_empty() {
                    vec![content, content * 0.8, content * 0.55]
                } else {
                    let measured = self.rich_measured_lined(
                        (peer, key),
                        &text,
                        &entities,
                        (BODY_FONT, BODY_LINE),
                        window,
                    );
                    let layout = self.rich_layout((peer, key), &measured, content, (0., 0.));
                    layout.lines.iter().map(|l| l.width).collect()
                };
                let h = (widths.len().max(1) as f32) * lg(BODY_LINE);
                let base = alpha(p.window_sub_text_fg, 0.5);
                let middle = alpha(p.window_sub_text_fg, 0.2);
                let thickness = (scale::font(BODY_FONT).height / 2.).floor();
                crate::repaint::after_ms(16);
                return canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        paint_skeleton(
                            bounds,
                            &widths,
                            lg(BODY_LINE),
                            thickness,
                            since.elapsed().as_secs_f32(),
                            (base, middle),
                            window,
                        );
                    },
                )
                .w(gpui::px(content))
                .h(gpui::px(h))
                .into_any_element();
            }
            let (el, h) = self.ai_body_text(
                key,
                peer,
                &text,
                &entities,
                None,
                content,
                (0., 0.),
                window,
                cx,
            );
            div().h(gpui::px(h)).child(el).into_any_element()
        };
        let example = preview.example.as_ref();
        let before = body(BEFORE_KEY, example.map(|e| &e.from), cx);
        let after = body(AFTER_KEY, example.map(|e| &e.to), cx);
        let another = (preview.examples < MAX_EXAMPLES).then(|| {
            let id = "ai-preview-another";
            let over = self.hovered_button(id);
            let font = scale::font(12.);
            let fg = p.light_button_fg;
            let side = scale::device(REFRESH_SIDE).max(1.) as u32;
            let angle = preview.angle().unwrap_or(0.);
            let image = refresh_image(angle, fg, side);
            let label = "Another example";
            let label_w = text_width(window, label, 12., FontWeight::SEMIBOLD);
            let w = (2. * lg(ANOTHER_PADDING) + lg(REFRESH_SIDE) + lg(4.) + label_w).ceil();
            let h = lg(ANOTHER_HEIGHT);
            div()
                .id(id)
                .absolute()
                .top(gpui::px(pt + (lg(CARD_TITLE_HEIGHT) - h) / 2.))
                .right(gpui::px(pl))
                .w(gpui::px(w))
                .h(gpui::px(h))
                .rounded(px(ANOTHER_RADIUS))
                .overflow_hidden()
                .when(over, |d| d.bg(c(p.light_button_bg_over)))
                .cursor_pointer()
                .children(self.ripple_layer(id, w, h, p.light_button_bg_ripple, false))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    if let Some(image) = &image {
                                        let _ = window.paint_image(
                                            bounds,
                                            Corners::default(),
                                            image.clone(),
                                            0,
                                            false,
                                        );
                                    }
                                },
                            )
                            .flex_none()
                            .mt(px(1.))
                            .mr(px(4.))
                            .size(px(REFRESH_SIDE)),
                        )
                        .child(
                            div()
                                .text_size(font.size)
                                .line_height(font.line_height())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c(fg))
                                .child(label),
                        ),
                )
                .on_hover(cx.listener(move |this, h: &bool, _, cx| {
                    this.set_button_hover(id, *h);
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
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
                .on_click(cx.listener(|this, _, _, cx| {
                    this.release_buttons();
                    this.ai_another_example();
                    cx.notify();
                }))
        });
        let line = alpha(p.window_sub_text_fg, 0.3);
        div()
            .relative()
            .w(gpui::px(width))
            .flex()
            .flex_col()
            .rounded(px(CARD_RADIUS))
            .bg(c(p.box_bg))
            .pl(gpui::px(pl))
            .pr(gpui::px(pr))
            .pt(gpui::px(pt))
            .pb(gpui::px(pb))
            .child(card_title("Before"))
            .child(div().h(px(EXAMPLE_TITLE_SKIP)))
            .child(before)
            .child(div().h(px(EXAMPLE_SECTION_SKIP / 2.)))
            .child(div().h(gpui::px(1.)).bg(line))
            .child(div().h(px(EXAMPLE_SECTION_SKIP / 2.)))
            .child(card_title("After"))
            .child(div().h(px(EXAMPLE_TITLE_SKIP)))
            .child(after)
            .children(another)
    }

    /// A round button over the box's width (`setFullRadius`): active, or
    /// `aiToneDeleteButton` (attention text on the box's background).
    pub(super) fn ai_wide_button(
        &self,
        id: &'static str,
        label: &'static str,
        attention: bool,
        width: f32,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let h = lg(42.);
        let over = self.hovered_button(id);
        let font = scale::font(13.);
        let (bg, fg, ripple) = if attention {
            (
                p.box_bg,
                p.attention_button_fg,
                p.attention_button_bg_ripple,
            )
        } else if over {
            (
                p.active_button_bg_over,
                p.active_button_fg,
                p.active_button_bg_ripple,
            )
        } else {
            (
                p.active_button_bg,
                p.active_button_fg,
                p.active_button_bg_ripple,
            )
        };
        div()
            .id(id)
            .relative()
            .w(gpui::px(width))
            .h(gpui::px(h))
            .rounded(gpui::px(h / 2.))
            .overflow_hidden()
            .bg(c(bg))
            .cursor_pointer()
            .children(self.ripple_layer(id, width, h, ripple, false))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(font.size)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(fg))
                    .child(label),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.set_button_hover(id, *hovered);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.press_button(id.into(), (width / 2., h / 2.));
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
                on_click(this, cx);
                cx.notify();
            }))
    }

    /// `--demo --addstyle=<slug>`: the preview of a style's link at once.
    pub(super) fn ai_demo_start(&mut self) {
        use std::sync::atomic::{AtomicBool, Ordering};
        static DONE: AtomicBool = AtomicBool::new(false);
        if DONE.swap(true, Ordering::Relaxed) || !std::env::args().any(|a| a == "--demo") {
            return;
        }
        if let Some(slug) =
            std::env::args().find_map(|a| a.strip_prefix("--addstyle=").map(str::to_string))
        {
            self.open_ai_tone_preview(slug);
        }
    }

    /// The boxes' states go with the AI layers.
    pub(super) fn ai_tones_settled(&mut self) {
        self.ai.boxes.deleting = None;
        self.ai.boxes.recording = false;
        self.ai.boxes.preview = None;
    }
}

/// A writing style's menu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ToneAct {
    /// A style's menu (`ai_compose::tones`): "Set apply hotkey…", "Apply
    /// with {keys}" (its slug), "Edit Style" and delete / remove (its key).
    SetHotkey,
    Bind(String),
    Edit(String),
    Delete(String),
}

impl MainView {
    pub(in crate::ui) fn tone_act(
        &mut self,
        act: ToneAct,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            ToneAct::SetHotkey => self.ai_open_hotkey(),
            ToneAct::Bind(slug) => self.ai_toggle_bind(&slug),
            ToneAct::Edit(key) => self.open_edit_style(&key, cx),
            ToneAct::Delete(key) => self.ai_ask_delete(&key),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_to_display() {
        let m = Modifiers {
            control: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(keys_text(&m, "E"), "ctrl+shift+e");
        assert_eq!(display_keys("ctrl+shift+e"), "Ctrl+Shift+E");
        assert_eq!(display_keys("alt+f5"), "Alt+F5");
        assert_eq!(display_keys("ctrl++"), "Ctrl++");
        assert!(allowed_alone("f12") && !allowed_alone("f") && !allowed_alone("e"));
    }

    #[test]
    fn tags_are_cut_and_shifted() {
        let tags = vec![TagSpan {
            range: 2..8,
            tag: Tag::Bold,
        }];
        let cut = tags_in(&tags, 4..10, 1);
        assert_eq!(cut.len(), 1);
        assert_eq!(cut[0].range, 1..5);
        assert!(tags_in(&tags, 8..12, 0).is_empty());
    }
}
