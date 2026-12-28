//! Writing with AI (tdesktop's `ComposeAiBox`, `boxes/compose_ai_box.cpp`):
//! the AI button over a field of three lines (`ComposeAiButton`), the box
//! with its modes (Translate, Style, Fix), the styles strip
//! (`LabeledEmojiScrollTabs`), the preview card with the changes marked, the
//! language box (`ChooseLanguageBox` with the styles at its bottom), "New
//! Style" (`CreateAiToneBox`) with its icon list (`ChooseToneIconBox`), and
//! "Cocoon" (`AboutCocoonBox`). The live text's styles menu opens the same box.

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, AppContext, Bounds, Context, Corners, Entity, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, RenderImage,
    SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, point,
    prelude::FluentBuilder, size,
};
use tdr_data::OutEntity;
use tdr_data::ai_compose::{Composed, DiffKind, Request, Tone};
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;

use super::layers::{LayerBox, LinkTarget, Part};
use super::{MainView, c, text_width};
use crate::bridge::Command;
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::rich_text::{Kind, TextColors, TextEntity};
use crate::scale::{self, lg, px};
use crate::text_input::{Submit, Tag, TagSpan, TextInput};

mod tones;

/// `boxWideWidth`; the title (`boxTitlePosition`, `boxTitleHeight`).
const BOX_WIDTH: f32 = 364.;
const TITLE_HEIGHT: f32 = 48.;
const TITLE_POSITION: (f32, f32) = (24., 13.);
/// `aiComposeContentMargin`.
const MARGIN: f32 = 16.;
/// `aiComposeTabs*`: the modes row.
const TABS_HEIGHT: f32 = 58.;
const TABS_PADDING: f32 = 6.;
const TABS_SKIP: f32 = 4.;
const TABS_BOTTOM: f32 = 8.;
const TAB_ICON_TOP: f32 = 6.;
const TAB_LABEL_TOP: f32 = 26.;
const TAB_FONT: f32 = 12.;
/// `aiComposeStyleTabs*` (`labeled_emoji_tabs.style`).
const STYLES_HEIGHT: f32 = 64.;
const STYLES_RADIUS: f32 = 14.;
const STYLES_PADDING: f32 = 6.;
const STYLES_SKIP: f32 = 4.;
const STYLE_PADDING: f32 = 12.;
const STYLE_EMOJI_TOP: f32 = 5.;
const STYLE_LABEL_TOP: f32 = 30.;
/// `aiComposeButtonBgActiveOpacity`.
const ACTIVE_ALPHA: f32 = 0.1;
/// `aiComposeCard*`.
const CARD_RADIUS: f32 = 22.;
/// `aiComposeAuthorLabelTop`.
const AUTHOR_TOP: f32 = 8.;
const CARD_PADDING: [f32; 4] = [12., 16., 16., 16.];
const SECTION_SKIP: f32 = 12.;
/// `aiComposeCardTitle` (`defaultSubsectionTitle`: 14 px semibold, 22 px high).
const CARD_TITLE_FONT: f32 = 14.;
const CARD_TITLE_HEIGHT: f32 = 22.;
/// `aiComposeBodyLabel`: 13 px text in 22 px lines.
const BODY_FONT: f32 = 13.;
const BODY_LINE: f32 = 22.;
/// `aiComposeExpandButton` / `aiComposeCopyButton`.
const SMALL_BUTTON: f32 = 32.;
const SMALL_ICON: f32 = 5.;
/// `defaultCheck` as a `RoundCheckView`, `defaultBoxCheckbox`'s text skip.
const CHECK: f32 = 22.;
const CHECK_TEXT_SKIP: f32 = 12.;
/// `aiComposeBox.buttonPadding`; the button is as tall as the send circle
/// (`aiComposeSendButton`: the 24 px icon with 5 px around).
const BUTTON_PADDING: [f32; 4] = [16., 12., 16., 12.];
const BUTTON_HEIGHT: f32 = 34.;
const SEND_SIZE: f32 = 42.;
const SEND_SKIP: f32 = 8.;
const WITH_SEND_RIGHT: f32 = 66.;
/// `aiComposeAuthorLabelTop`.
const BOX_MARGIN: f32 = 20.;
/// `aiComposeBadge`: "x50".
const BADGE_HEIGHT: f32 = 16.;
const BADGE_FONT: f32 = 10.;
/// The AI button's stars (`kAnimationDuration`).
const STARS_DURATION: Duration = Duration::from_millis(640);
/// `SkeletonAnimation`: slide and wait, the base and middle alpha.
const SKELETON_SLIDE: f32 = 1.;
const SKELETON_FULL: f32 = 2.;

/// The language box: `boxWidth`, its list's height (`setMin/MaxHeight`), the
/// rows (`inviteLinkListItem` with `defaultSubsectionTitlePadding.left`).
const LANG_WIDTH: f32 = 320.;
const LANG_LIST: f32 = 320.;
const LANG_ROW: f32 = 52.;
const LANG_LEFT: f32 = 22.;
const LANG_NAME_TOP: f32 = 6.;
const LANG_STATUS_TOP: f32 = 26.;
const SELECT_HEIGHT: f32 = 44.;
const SELECT_ICON: (f32, f32) = (18., 15.);
const SELECT_FIELD: (f32, f32) = (46., 13.);

/// "New Style": `aiToneIconPreview*`, `aiToneField*`.
const ICON_OUTER: f32 = 80.;
const ICON_INNER: f32 = 54.;
const ICON_TOP: f32 = 4.;
const ICON_BOTTOM: f32 = 12.;
const FIELD_RADIUS: f32 = 12.;
const FIELD_PADDING: (f32, f32) = (16., 12.);
const FIELDS_SKIP: f32 = 8.;
const PROMPT_MIN: f32 = 140.;
const AUTHOR_MARGIN: (f32, f32) = (12., 8.);
/// The icon list: emoji cells.
const ICON_CELL: f32 = 42.;
const ICON_LIST: f32 = 360.;

/// "Cocoon": `cocoonLogo*`, `cocoonTitle*`, `cocoonSubtitle*`.
const COCOON_LOGO_TOP: f32 = 32.;
const COCOON_LOGO: f32 = 96.;
const COCOON_TITLE_FONT: f32 = 36.;
const COCOON_TITLE_TOP: f32 = 12.;
const COCOON_SUBTITLE_TOP: f32 = 8.;
const COCOON_SUBTITLE_BOTTOM: f32 = 16.;
const ROW_PADDING: f32 = 24.;
const COCOON_PARTICLES: usize = 50;

/// Text keys of the box's texts.
const ORIGINAL_KEY: i32 = i32::MIN + 30;
const RESULT_KEY: i32 = i32::MIN + 31;

/// Local animations shown as custom emoji (`GenerateLocalTgsSticker`).
pub(super) const WHITE_FLAG_EMOJI: i64 = -0x7a1_0001;
pub(super) const SPARKLES_EMOJI: i64 = -0x7a1_0002;

/// `TranslationLanguagesList`: the code, the English and the native name.
const LANGUAGES: &[(&str, &str, &str)] = &[
    ("en", "English", "English"),
    ("ar", "Arabic", "العربية"),
    ("be", "Belarusian", "Беларуская"),
    ("ca", "Catalan", "Català"),
    ("zh", "Chinese", "中文"),
    ("nl", "Dutch", "Nederlands"),
    ("fr", "French", "Français"),
    ("de", "German", "Deutsch"),
    ("id", "Indonesian", "Indonesia"),
    ("it", "Italian", "Italiano"),
    ("ja", "Japanese", "日本語"),
    ("ko", "Korean", "한국어"),
    ("pl", "Polish", "Polski"),
    ("pt", "Portuguese", "Português"),
    ("ru", "Russian", "Русский"),
    ("es", "Spanish", "Español"),
    ("uk", "Ukrainian", "Українська"),
    ("af", "Afrikaans", "Afrikaans"),
    ("sq", "Albanian", "Shqip"),
    ("am", "Amharic", "አማርኛ"),
    ("hy", "Armenian", "Հայերեն"),
    ("az", "Azerbaijani", "Azərbaycan"),
    ("eu", "Basque", "Euskara"),
    ("bs", "Bosnian", "Bosanski"),
    ("bg", "Bulgarian", "Български"),
    ("my", "Burmese", "မြန်မာ"),
    ("hr", "Croatian", "Hrvatski"),
    ("cs", "Czech", "Čeština"),
    ("da", "Danish", "Dansk"),
    ("eo", "Esperanto", "Esperanto"),
    ("et", "Estonian", "Eesti"),
    ("fi", "Finnish", "Suomi"),
    ("gd", "Gaelic", "Gàidhlig"),
    ("gl", "Galician", "Galego"),
    ("ka", "Georgian", "ქართული"),
    ("el", "Greek", "Ελληνικά"),
    ("guz", "Gusii", "Ekegusii"),
    ("ha", "Hausa", "Hausa"),
    ("he", "Hebrew", "עברית"),
    ("hu", "Hungarian", "Magyar"),
    ("is", "Icelandic", "Íslenska"),
    ("ig", "Igbo", "Igbo"),
    ("ga", "Irish", "Gaeilge"),
    ("kk", "Kazakh", "Қазақ тілі"),
    ("rw", "Kinyarwanda", "Kinyarwanda"),
    ("ku", "Kurdish", "Kurdî"),
    ("lo", "Lao", "ລາວ"),
    ("lv", "Latvian", "Latviešu"),
    ("lt", "Lithuanian", "Lietuvių"),
    ("lb", "Luxembourgish", "Lëtzebuergesch"),
    ("mk", "Macedonian", "Македонски"),
    ("mg", "Malagasy", "Malagasy"),
    ("ms", "Malay", "Melayu"),
    ("mt", "Maltese", "Malti"),
    ("mi", "Maori", "Māori"),
    ("mn", "Mongolian", "Монгол"),
    ("ne", "Nepali", "नेपाली"),
    ("ps", "Pashto", "پښتو"),
    ("fa", "Persian", "فارسی"),
    ("ro", "Romanian", "Română"),
    ("sr", "Serbian", "Српски"),
    ("sn", "Shona", "ChiShona"),
    ("sd", "Sindhi", "سنڌي"),
    ("si", "Sinhala", "සිංහල"),
    ("sk", "Slovak", "Slovenčina"),
    ("sl", "Slovenian", "Slovenščina"),
    ("so", "Somali", "Soomaali"),
    ("su", "Sundanese", "Basa Sunda"),
    ("sw", "Swahili", "Kiswahili"),
    ("sv", "Swedish", "Svenska"),
    ("tg", "Tajik", "Тоҷикӣ"),
    ("tt", "Tatar", "Татар"),
    ("teo", "Teso", "Kiteso"),
    ("th", "Thai", "ไทย"),
    ("tr", "Turkish", "Türkçe"),
    ("tk", "Turkmen", "Türkmen dili"),
    ("ur", "Urdu", "اردو"),
    ("uz", "Uzbek", "Oʻzbek"),
    ("vi", "Vietnamese", "Tiếng Việt"),
    ("cy", "Welsh", "Cymraeg"),
    ("fy", "Western Frisian", "Frysk"),
    ("xh", "Xhosa", "IsiXhosa"),
    ("yi", "Yiddish", "ייִדיש"),
];

/// `ComposeAiMode`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Mode {
    Translate,
    #[default]
    Style,
    Fix,
}

/// `CardState`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Card {
    Waiting,
    Loading,
    Ready,
    Failed,
}

/// Where "Apply" puts the result.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Target {
    /// The message field (`HistoryWidget::showAiComposeBox`).
    Field,
    /// The live text of a voice recording (`VoiceLiveText::showStylesBox`).
    Live,
}

/// The account's styles and the boxes' states.
#[derive(Default)]
pub(super) struct AiUi {
    pub(super) tones: Vec<Tone>,
    asked: bool,
    registered: bool,
    pub(super) editor: Option<Editor>,
    language: Option<LanguagePick>,
    new_style: Option<NewStyle>,
    /// The AI button over the field was shown at (its stars play once).
    button_shown: Option<Instant>,
    /// "Cocoon" was opened at (its particles).
    cocoon_since: Option<Instant>,
    cocoon_logo: Option<Arc<RenderImage>>,
    /// The first-time tooltip over the AI button (`AiTooltipManager`) and
    /// the button's place in the window.
    tip: super::important_tooltip::Tip,
    button_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<gpui::Pixels>>>>,
    /// "Choose Style" under the styles (`SetupStyleTooltip`), the styles'
    /// and the box's places.
    style_tip: super::important_tooltip::Tip,
    style_tip_once: bool,
    styles_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<gpui::Pixels>>>>,
    editor_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<gpui::Pixels>>>>,
    /// The style's menu, delete, preview and hotkey (`tones`).
    boxes: tones::TonesUi,
}

/// `Core::Settings` prefs of the tooltips.
const TOOLTIP_HIDDEN_PREF: &str = "ai_compose_tooltip_hidden";
const STYLE_TOOLTIP_HIDDEN_PREF: &str = "ai_compose_style_tooltip_hidden";

/// `ComposeAiContent`.
pub(super) struct Editor {
    peer: PeerKey,
    target: Target,
    text: String,
    entities: Vec<OutEntity>,
    mode: Mode,
    /// The chosen style's key (`Tone::key`), kept across list updates.
    style: Option<String>,
    emojify: bool,
    /// Into which language (an index of `LANGUAGES`), with which style
    /// (0 = "Neutral", else a style's index + 1).
    to: usize,
    translate_style: usize,
    expanded: bool,
    card: Card,
    serial: u64,
    result: Option<Composed>,
    /// `AICOMPOSE_FLOOD_PREMIUM` came: "Increase Limit".
    flooded: bool,
    styles_scroll: gpui::ScrollHandle,
    body_scroll: gpui::ScrollHandle,
    loading_since: Instant,
}

/// `ChooseLanguageBox` over the editor.
struct LanguagePick {
    search: Entity<TextInput>,
    query: String,
    order: Vec<usize>,
    filtered: Vec<usize>,
    hovered: Option<usize>,
    scroll: gpui::ScrollHandle,
    styles_scroll: gpui::ScrollHandle,
    focus_pending: bool,
}

/// `CreateAiToneBox`.
struct NewStyle {
    /// "Edit Style" (`EditAiToneBox`): the style changed.
    editing: Option<Tone>,
    name: Entity<TextInput>,
    prompt: Entity<TextInput>,
    emoji: i64,
    author: bool,
    pending: bool,
    focus_pending: bool,
    icons_scroll: gpui::ScrollHandle,
}

/// One button of a styles strip.
struct StyleTab {
    label: String,
    emoji: Option<i64>,
    icon: Option<Icon>,
}

impl Editor {
    fn tone<'a>(&self, tones: &'a [Tone]) -> Option<&'a Tone> {
        let key = self.style.as_ref()?;
        tones.iter().find(|t| &t.key() == key)
    }

    fn has_result(&self) -> bool {
        self.card == Card::Ready && self.result.is_some()
    }
}

/// A byte offset of `text` at `units` UTF-16 units.
fn byte_at(text: &str, units: i32) -> usize {
    let mut left = units.max(0) as usize;
    for (i, ch) in text.char_indices() {
        if left == 0 {
            return i;
        }
        left = left.saturating_sub(ch.len_utf16());
    }
    text.len()
}

/// The field's tags of a result (links behind text have no tag there).
pub(super) fn field_tags(text: &str, entities: &[OutEntity]) -> Vec<TagSpan> {
    use tdr_data::OutKind as O;
    entities
        .iter()
        .filter_map(|e| {
            let start = byte_at(text, e.offset);
            let end = byte_at(text, e.offset + e.length);
            let tag = match &e.kind {
                O::Bold => Tag::Bold,
                O::Italic => Tag::Italic,
                O::Underline => Tag::Underline,
                O::Strike => Tag::Strike,
                O::Code => Tag::Code,
                O::Pre(_) => Tag::Pre,
                O::Blockquote => Tag::Blockquote,
                O::Spoiler => Tag::Spoiler,
                O::CustomEmoji(id) => Tag::CustomEmoji(*id),
                O::TextUrl(_) => return None,
            };
            (start < end).then_some(TagSpan {
                range: start..end,
                tag,
            })
        })
        .collect()
}

/// Colored byte ranges of a text.
type Tints = Vec<(Range<usize>, Hsla)>;

/// `BuildDiffDisplay`: the text with what was removed struck out in red
/// before what came in, underlined in green.
fn diff_display(composed: &Composed, good: Hsla, bad: Hsla) -> (String, Vec<TextEntity>, Tints) {
    let Some(diff) = &composed.diff else {
        let (text, entities) = crate::bridge::out_text(&composed.text, &composed.entities);
        return (text, entities, Vec::new());
    };
    let source = &diff.text;
    let mut list = diff.entities.clone();
    list.sort_by_key(|e| e.offset);
    let mut text = String::new();
    let mut entities = Vec::new();
    let mut tints = Vec::new();
    let mut taken = 0;
    let mut mark = |text: &mut String, part: &str, kind: Kind, color: Hsla| {
        let start = text.len();
        text.push_str(part);
        if !part.is_empty() {
            entities.push(TextEntity {
                range: start..text.len(),
                kind,
            });
            tints.push((start..text.len(), color));
        }
    };
    for e in &list {
        let from = byte_at(source, e.offset).max(taken);
        let till = byte_at(source, e.offset + e.length).max(from);
        text.push_str(&source[taken..from]);
        let part = &source[from..till];
        match &e.kind {
            DiffKind::Insert => mark(&mut text, part, Kind::Underline, good),
            DiffKind::Replace(old) => {
                mark(&mut text, old, Kind::Strike, bad);
                mark(&mut text, part, Kind::Underline, good);
            }
            DiffKind::Delete => mark(&mut text, part, Kind::Strike, bad),
        }
        taken = till;
    }
    text.push_str(&source[taken..]);
    (text, entities, tints)
}

/// `Platform::Language::Recognize`, roughly: the script of most letters.
fn recognize(text: &str) -> &'static str {
    let mut counts = [0usize; 7];
    for ch in text.chars().filter(|c| c.is_alphabetic()) {
        let i = match ch as u32 {
            0x0400..=0x04ff => 1,
            0x0600..=0x06ff => 2,
            0x3040..=0x30ff => 3,
            0xac00..=0xd7af => 4,
            0x4e00..=0x9fff => 5,
            0x0590..=0x05ff => 6,
            _ => 0,
        };
        counts[i] += 1;
    }
    let best = (0..counts.len()).max_by_key(|&i| counts[i]).unwrap_or(0);
    ["en", "ru", "ar", "ja", "ko", "zh", "he"][best]
}

/// `DefaultAiTranslateTo`: the app's language (English) unless the text is
/// in it, then Spanish.
fn default_to(from: &str) -> usize {
    let code = if from == "en" { "es" } else { "en" };
    LANGUAGES.iter().position(|l| l.0 == code).unwrap_or(0)
}

/// `LabeledEmojiTabs::resizeForOuterWidth`: each button's width, the strip's
/// width (wider than `outer` when it scrolls; then the last button that fits
/// is cut in its middle).
fn fit_tabs(natural: &[f32], outer: f32) -> (Vec<f32>, f32) {
    let pad = lg(STYLES_PADDING);
    let skip = lg(STYLES_SKIP);
    let count = natural.len();
    if count == 0 {
        return (Vec::new(), outer);
    }
    let total: f32 = pad * 2. + natural.iter().sum::<f32>() + skip * (count - 1) as f32;
    let extra = if total > outer {
        let mut sum = pad;
        let mut fit = 0;
        while fit < count && sum + natural[fit] / 2. <= outer {
            sum += natural[fit] + skip;
            fit += 1;
        }
        if fit == 0 || fit == count {
            0.
        } else {
            let desired = sum - skip - natural[fit - 1] / 2.;
            ((outer - desired) / ((fit - 1) * 2 + 1) as f32)
                .floor()
                .max(0.)
        }
    } else {
        ((outer - total) / 2. / count as f32).floor()
    };
    let widths: Vec<f32> = natural.iter().map(|w| w + 2. * extra).collect();
    let full = pad * 2. + widths.iter().sum::<f32>() + skip * (count - 1) as f32;
    (widths, full.max(outer))
}

fn alpha(color: Color, a: f32) -> Hsla {
    let mut h = Hsla::from(c(color));
    h.a *= a;
    h
}

impl MainView {
    /// The styles are asked for once (`AiComposeTones::refresh`), and the
    /// local animations registered.
    pub(super) fn ai_ensure(&mut self) {
        if !self.ai.registered {
            self.ai.registered = true;
            for (id, bytes) in [
                (
                    WHITE_FLAG_EMOJI,
                    &include_bytes!(
                        "../../../../assets/tdesktop-animations/chat__white_flag_emoji.tgs"
                    )[..],
                ),
                (
                    SPARKLES_EMOJI,
                    &include_bytes!(
                        "../../../../assets/tdesktop-animations/chat__sparkles_emoji.tgs"
                    )[..],
                ),
            ] {
                crate::custom_emoji::loaded(
                    &tdr_data::emoji_sets::EmojiDocument {
                        id,
                        access_hash: 0,
                        file_reference: Vec::new(),
                        dc_id: 0,
                        size: bytes.len() as i64,
                        format: tdr_data::emoji_sets::EmojiFormat::Tgs,
                        alt: "✨".into(),
                        set: None,
                        text_color: false,
                        free: true,
                        sticker: false,
                        path: None,
                    },
                    bytes.to_vec(),
                );
            }
        }
        if !self.ai.asked {
            self.ai.asked = true;
            let _ = self.commands.send(Command::AiTones);
        }
    }

    /// `Update::AiTones`: the list changed; a chosen style stays chosen by
    /// its key (`ComposeAiContent::refreshTones`).
    pub(super) fn ai_tones_updated(&mut self, tones: Vec<Tone>, cx: &mut Context<Self>) {
        self.ai.tones = tones;
        let tones = &self.ai.tones;
        let mut again = false;
        if let Some(e) = &mut self.ai.editor {
            if e.style.is_some() && e.tone(tones).is_none() {
                e.style = None;
                again = e.mode == Mode::Style;
            }
            e.translate_style = e.translate_style.min(tones.len());
        }
        if again {
            self.ai_request(cx);
        }
        self.ai_demo_start();
        cx.notify();
    }

    /// Opens the AI Editor for the field's text (`showAiComposeBox`) or the
    /// live text's.
    pub(super) fn open_ai_editor(
        &mut self,
        target: Target,
        text: String,
        entities: Vec<OutEntity>,
        cx: &mut Context<Self>,
    ) {
        let Some(peer) = self.selected else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        self.ai_ensure();
        let from = recognize(&text);
        self.ai.editor = Some(Editor {
            peer,
            target,
            text,
            entities,
            mode: Mode::Style,
            style: None,
            emojify: false,
            to: default_to(from),
            translate_style: 0,
            expanded: false,
            card: Card::Waiting,
            serial: 0,
            result: None,
            flooded: false,
            styles_scroll: gpui::ScrollHandle::new(),
            body_scroll: gpui::ScrollHandle::new(),
            loading_since: Instant::now(),
        });
        self.layers.show_layer(LayerBox::AiCompose);
        self.ai_request(cx);
        cx.notify();
    }

    /// The AI button's click: the field's text with its formatting.
    fn open_ai_from_field(&mut self, cx: &mut Context<Self>) {
        self.ai_tooltip_hide_and_remember();
        let input = self.input.read(cx);
        let text = input.text();
        let entities = crate::text_input::out_entities(&text, &input.tags());
        self.open_ai_editor(Target::Field, text, entities, cx);
    }

    /// `ComposeAiContent::request`: what the mode and choices ask for, or
    /// waiting for a style.
    fn ai_request(&mut self, cx: &mut Context<Self>) {
        let tones = self.ai.tones.clone();
        let serial = super::live_text::SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(e) = &mut self.ai.editor else {
            return;
        };
        e.serial = serial;
        e.result = None;
        let tone = e.tone(&tones).cloned();
        if e.mode == Mode::Style && tone.is_none() && !e.emojify {
            e.card = Card::Waiting;
            cx.notify();
            return;
        }
        e.card = Card::Loading;
        e.loading_since = Instant::now();
        let mut request = Request {
            text: e.text.clone(),
            entities: e.entities.clone(),
            emojify: e.mode != Mode::Fix && e.emojify,
            ..Default::default()
        };
        match e.mode {
            Mode::Translate => {
                request.translate_to = Some(LANGUAGES[e.to].0.to_string());
                request.tone = e
                    .translate_style
                    .checked_sub(1)
                    .and_then(|i| tones.get(i))
                    .map(Tone::as_ref);
            }
            Mode::Style => request.tone = tone.as_ref().map(Tone::as_ref),
            Mode::Fix => request.proofread = true,
        }
        let _ = self.commands.send(Command::AiCompose { serial, request });
        cx.notify();
    }

    /// `Update::AiComposed`: the editor's answer, or the live text's.
    pub(super) fn ai_composed(
        &mut self,
        serial: u64,
        result: Result<Composed, String>,
        cx: &mut Context<Self>,
    ) {
        if self.live_styling_serial() == Some(serial) {
            self.live_composed(serial, result.map(|r| r.text), cx);
            return;
        }
        if self.ai_in_place_composed(serial, &result, cx) {
            return;
        }
        let Some(e) = &mut self.ai.editor else {
            return;
        };
        if e.serial != serial || e.card != Card::Loading {
            return;
        }
        let error = match result {
            Ok(r) if !r.text.is_empty() => {
                e.card = Card::Ready;
                e.result = Some(r);
                None
            }
            Ok(_) => Some(String::new()),
            Err(error) => Some(error),
        };
        if let Some(error) = error {
            e.card = Card::Failed;
            if error == "AICOMPOSE_FLOOD_PREMIUM" {
                e.flooded = true;
            }
            self.show_compose_ai_error(&error);
        }
        cx.notify();
    }

    /// `ShowComposeAiError`.
    pub(super) fn show_compose_ai_error(&mut self, error: &str) {
        match error {
            "AICOMPOSE_FLOOD_PREMIUM" => {
                let text = "Get Telegram Premium for 50x more AI text transformations per day.";
                let bold = text.find("50x").map(|at| at..at + 3);
                self.show_premium_toast(text, bold, "Telegram Premium", 4000.);
            }
            "INPUT_TEXT_TOO_LONG" => self.show_toast("Sorry, this text is too long.", None),
            "" => self.show_toast("AI request failed.", None),
            other => self.show_toast(other, None),
        }
    }

    fn ai_set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        let Some(e) = &mut self.ai.editor else {
            return;
        };
        if e.mode == mode {
            return;
        }
        if mode != Mode::Style {
            e.style = None;
        }
        e.mode = mode;
        self.ai_request(cx);
    }

    fn ai_choose_style(&mut self, key: String, cx: &mut Context<Self>) {
        let Some(e) = &mut self.ai.editor else {
            return;
        };
        if e.style.as_ref() == Some(&key) {
            return;
        }
        e.style = Some(key);
        // `ComposeTooltipManager`: a chosen style hides "Choose Style" for good.
        crate::device_settings::set_pref(STYLE_TOOLTIP_HIDDEN_PREF, "1");
        self.ai
            .style_tip
            .toggle(false, &super::important_tooltip::RECORD);
        self.ai_request(cx);
    }

    fn ai_toggle_emojify(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &mut self.ai.editor else {
            return;
        };
        e.emojify = !e.emojify;
        if e.mode != Mode::Fix {
            self.ai_request(cx);
        }
        cx.notify();
    }

    /// "Apply": the result into the field (or the live text), the box closes.
    fn ai_apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = &self.ai.editor else {
            return;
        };
        let Some(result) = e.result.clone().filter(|_| e.has_result()) else {
            return;
        };
        let target = e.target;
        self.layers.hide_layer();
        match target {
            Target::Field => {
                let tags = field_tags(&result.text, &result.entities);
                self.input.update(cx, |i, cx| {
                    i.set_text_with_tags(result.text.clone(), tags, cx);
                    let end = result.text.len();
                    i.set_cursor(end, cx);
                });
                window.focus(&self.input.focus_handle(cx));
            }
            Target::Live => self.live_styled_from_box(result.text, cx),
        }
        cx.notify();
    }

    /// The send button: the result goes as a message, the field empties.
    fn ai_send(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.ai.editor else {
            return;
        };
        let Some(result) = e.result.clone().filter(|_| e.has_result()) else {
            return;
        };
        let peer = e.peer;
        let target = e.target;
        self.layers.hide_layer();
        if Some(peer) != self.selected {
            return;
        }
        if target == Target::Field {
            self.input.update(cx, |i, cx| i.set_text(String::new(), cx));
            self.drafts.insert(peer, None);
            self.draft_tags.remove(&peer);
            self.input_text.clear();
        } else {
            self.record_stop(false, cx);
        }
        self.send_text_with(peer, result.text, result.entities, cx);
    }

    fn ai_copy(&mut self, cx: &mut Context<Self>) {
        let Some(result) = self.ai.editor.as_ref().and_then(|e| e.result.clone()) else {
            return;
        };
        let singles: Vec<(Range<usize>, String)> = field_tags(&result.text, &result.entities)
            .into_iter()
            .map(|t| (t.range, crate::text_input::tag_mime(t.tag)))
            .collect();
        crate::clipboard::copy(
            crate::clipboard::Tagged {
                text: result.text.clone(),
                tags: crate::clipboard::combine(&singles),
            },
            cx,
        );
        self.show_toast(
            "Text copied to clipboard.",
            Some(crate::toast::ToastIcon::Copy),
        );
        cx.notify();
    }

    // ----- The AI button -----

    /// `ComposeAiButton`: the letters, two stars that blink once when it
    /// shows, at the field's top left (`historyAiComposeButtonPosition`).
    /// `None` when the field has less than three lines (`HasEnoughLinesForAi`).
    pub(super) fn render_ai_button(
        &mut self,
        size: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let lines = {
            let input = self.input.read(cx);
            input.shown_lines() >= 3 && input.has_text()
        };
        if lines {
            // The styles are asked for when the button may show first.
            self.ai_ensure();
        }
        let shown = lines && !self.ai.tones.is_empty() && !self.record.active();
        // `ComposeTooltipManager::updateVisibility`.
        let tip = shown && !crate::device_settings::flag(TOOLTIP_HIDDEN_PREF);
        self.ai
            .tip
            .toggle(tip, &super::important_tooltip::AI_COMPOSE);
        if !shown {
            self.ai.button_shown = None;
            return None;
        }
        let bounds_cell = self.ai.button_bounds.clone();
        let started = *self.ai.button_shown.get_or_insert_with(Instant::now);
        let progress = (started.elapsed().as_secs_f32() / STARS_DURATION.as_secs_f32()).min(1.);
        if progress < 1. {
            crate::repaint::after_ms(16);
        }
        let (star1, star2) = if progress < 0.25 {
            (1. - progress / 0.25, 1.)
        } else if progress < 0.5 {
            (0., 1. - (progress - 0.25) / 0.25)
        } else if progress < 0.75 {
            ((progress - 0.5) / 0.25, 0.)
        } else {
            (1., (progress - 0.75) / 0.25)
        };
        let p = self.palette();
        let colors = (p.history_compose_icon_fg, p.history_compose_icon_fg_over);
        let over = self
            .button_hovered
            .as_ref()
            .is_some_and(|h| h.as_ref() == "compose-ai");
        let color = if over { colors.1 } else { colors.0 };
        let star = |glyph, opacity: f32| {
            div()
                .absolute()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .opacity(opacity)
                .child(icon(glyph, color, window))
        };
        Some(
            self.icon_button(
                "compose-ai",
                Icon::AiLetters,
                (size, size),
                None,
                ((0., 0.), size),
                colors,
                window,
                cx,
                |this, _, cx| this.open_ai_from_field(cx),
            )
            .child(star(Icon::AiStar1, star1))
            .child(star(Icon::AiStar2, star2))
            .child(
                canvas(move |b, _, _| bounds_cell.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            ),
        )
    }

    /// "Choose Style" under the styles, centered in the box.
    fn render_style_tooltip(&self, window: &Window) -> Option<AnyElement> {
        use super::important_tooltip as tt;
        let wrap = self.ai.styles_bounds.get()?;
        let frame = self.ai.editor_bounds.get()?;
        let p = self.palette();
        let fg = Hsla::from(c(p.toast_fg));
        let (lines, label_w) =
            tt::nice_lines(window, "Choose Style", tt::LABEL_FONT, lg(tt::LABEL_MAX));
        let line_h = f32::from(scale::font(tt::LABEL_FONT).line_height());
        let pad = lg(tt::RECORD.padding);
        let w = label_w + 2. * pad;
        let h = lines.len() as f32 * line_h + 2. * pad;
        let content = div()
            .pl(gpui::px(pad))
            .pt(gpui::px(pad))
            .child(tt::label(lines, tt::LABEL_FONT, fg))
            .into_any_element();
        let (box_x, box_w) = (f32::from(frame.origin.x), f32::from(frame.size.width));
        let (wx, wy) = (f32::from(wrap.origin.x), f32::from(wrap.origin.y));
        let (ww, wh) = (f32::from(wrap.size.width), f32::from(wrap.size.height));
        let arrow = lg(tt::RECORD.arrow);
        let skip = lg(TABS_BOTTOM);
        let position = move |tw: f32, _th: f32| {
            let left = (wx - box_x + (ww - tw) / 2.).min(box_w - tw).max(0.);
            (
                (box_x + left).round(),
                (wy + wh - arrow - skip / 2.).round(),
            )
        };
        tt::render(
            &tt::RECORD,
            &self.ai.style_tip,
            tt::Placement {
                area: wrap,
                parent: frame,
                side: tt::Side::Bottom,
                left: false,
                position: Some(Box::new(position)),
            },
            content,
            (w, h),
            p.toast_bg,
            window,
        )
    }

    /// `ComposeTooltipManager::hideAndRemember`.
    fn ai_tooltip_hide_and_remember(&mut self) {
        if !crate::device_settings::flag(TOOLTIP_HIDDEN_PREF) {
            crate::device_settings::set_pref(TOOLTIP_HIDDEN_PREF, "1");
        }
        self.ai
            .tip
            .toggle(false, &super::important_tooltip::AI_COMPOSE);
    }

    /// The AI button's first tooltip ("Rewrite, translate, or correct your
    /// text using AI." with a cross), over the button (`pointAt` of the
    /// button grown by `historyAiComposeTooltipSkip`).
    pub(super) fn render_ai_tooltip(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use super::important_tooltip as tt;
        let button = self.ai.button_bounds.get()?;
        let parent = self.record.composer.get()?;
        let p = self.palette();
        let fg = Hsla::from(c(p.toast_fg));
        let (lines, label_w) = tt::nice_lines(
            window,
            "Rewrite, translate, or correct your text using AI.",
            tt::LABEL_FONT,
            lg(tt::LABEL_MAX),
        );
        let line_h = f32::from(scale::font(tt::LABEL_FONT).line_height());
        let [pl, pt, _, pb] = tt::WITH_CLOSE_PADDING.map(lg);
        let hide_w = lg(tt::HIDE_WIDTH);
        let w = pl + label_w + hide_w;
        let h = pt + lines.len() as f32 * line_h + pb;
        let content = div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .child(
                div()
                    .absolute()
                    .left(gpui::px(pl))
                    .top(gpui::px(pt))
                    .child(tt::label(lines, tt::LABEL_FONT, fg)),
            )
            .child(
                div()
                    .id("ai-tooltip-hide")
                    .absolute()
                    .top_0()
                    .right_0()
                    .w(gpui::px(hide_w))
                    .h(gpui::px(h))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::VideoTooltip, p.toast_fg, window))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ai_tooltip_hide_and_remember();
                        cx.notify();
                    })),
            )
            .into_any_element();
        let skip = lg(8.);
        let area = Bounds::new(
            point(button.origin.x, button.origin.y - gpui::px(skip)),
            size(button.size.width, button.size.height + gpui::px(2. * skip)),
        );
        tt::render(
            &tt::AI_COMPOSE,
            &self.ai.tip,
            tt::Placement {
                area,
                parent,
                side: tt::Side::Top,
                left: true,
                position: None,
            },
            content,
            (w, h),
            p.toast_bg,
            window,
        )
    }

    // ----- The AI Editor -----

    /// `ComposeAiBox`.
    pub(super) fn render_ai_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let Some(e) = &self.ai.editor else {
            return div().into_any_element();
        };
        let mode = e.mode;
        let card = e.card;
        let flooded = e.flooded;
        let has_result = e.has_result();
        let has_style = e.tone(&self.ai.tones).is_some();
        // `setAuthorId`: a ready Style result names the style's author.
        let author = e
            .tone(&self.ai.tones)
            .filter(|t| t.author_id != 0 && !t.author_name.is_empty())
            .filter(|_| mode == Mode::Style && card == Card::Ready)
            .map(|t| (t.author_id, t.author_name.clone()));
        let width = lg(BOX_WIDTH);
        let inner = width - 2. * lg(MARGIN);

        // The title with the sparkles while loading, (i) and the cross.
        let title_font = scale::font(16.);
        let loading = card == Card::Loading && !flooded;
        let sparkle = custom_emoji_canvas(
            SPARKLES_EMOJI,
            crate::custom_emoji::size_normal(),
            Hsla::from(c(p.box_title_fg)),
        );
        let title = div()
            .flex_none()
            .h(px(TITLE_HEIGHT))
            .pl(px(TITLE_POSITION.0))
            .pt(px(TITLE_POSITION.1))
            .flex()
            .items_start()
            .text_size(title_font.size)
            .line_height(title_font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(p.box_title_fg))
            .child("AI Editor")
            .when(loading, |d| {
                let side = crate::custom_emoji::size_normal() as f32 / scale::get();
                d.child(div().w(gpui::px(text_width(window, " ", 16., FontWeight::SEMIBOLD))))
                    .child(
                        div()
                            .w(gpui::px(side))
                            .h(title_font.line_height())
                            .child(sparkle),
                    )
            });
        let close = self.icon_button(
            "ai-close",
            Icon::BoxButtonClose,
            (TITLE_HEIGHT, TITLE_HEIGHT),
            None,
            ((4., 4.), 40.),
            (p.box_title_close_fg, p.box_title_close_fg_over),
            window,
            cx,
            |this, _, _| this.layers.close_box(),
        );
        let info = self.icon_button(
            "ai-info",
            Icon::MenuInfo,
            (TITLE_HEIGHT, TITLE_HEIGHT),
            None,
            ((4., 4.), 40.),
            (p.box_title_close_fg, p.box_title_close_fg_over),
            window,
            cx,
            |this, _, _| this.open_cocoon(),
        );

        let tabs = self.render_ai_modes(mode, inner, window, cx);
        let styles = (mode == Mode::Style).then(|| self.render_ai_styles(inner, window, cx));
        let card_el = self.render_ai_card(inner, window, cx);
        let author_el = author.map(|(id, name)| {
            let font = scale::font(12.);
            let over = self.hovered_button("ai-author");
            div()
                .flex_none()
                .pt(px(AUTHOR_TOP))
                .flex()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(p.window_sub_text_fg))
                .child("Style by ")
                .child(
                    div()
                        .id("ai-author")
                        .cursor_pointer()
                        .text_color(c(p.window_active_text_fg))
                        .when(over, |d| d.underline())
                        .child(name)
                        .on_hover(cx.listener(|this, h: &bool, _, cx| {
                            this.set_button_hover("ai-author", *h);
                            cx.notify();
                        }))
                        // tdesktop shows the profile; profiles come later, the
                        // chat opens (as mentions in messages do).
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.layers.close_box();
                            this.go_to_original(PeerKey::user(id), None, window, cx);
                        })),
                )
        });

        // The body scrolls when the window is too low.
        let window_h = f32::from(window.viewport_size().height) - lg(super::TITLE_HEIGHT);
        let fixed = lg(TITLE_HEIGHT)
            + lg(TABS_HEIGHT + TABS_BOTTOM)
            + if mode == Mode::Style {
                lg(STYLES_HEIGHT + TABS_BOTTOM)
            } else {
                0.
            }
            + lg(BUTTON_PADDING[1] + BUTTON_HEIGHT + BUTTON_PADDING[3]);
        let max_body = (window_h - 2. * lg(BOX_MARGIN) - fixed).max(lg(100.));
        let scroll = self
            .ai
            .editor
            .as_ref()
            .map(|e| e.body_scroll.clone())
            .unwrap_or_default();
        let body = div()
            .id("ai-body")
            .flex_none()
            .max_h(gpui::px(max_body))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px(px(MARGIN))
            .child(card_el)
            .children(author_el);

        let buttons =
            self.render_ai_buttons(mode, has_result, has_style, flooded, loading, window, cx);

        // `SetupStyleTooltip`: shown in Style mode until a style is chosen
        // once; the first time without the animation.
        let want = mode == Mode::Style && !crate::device_settings::flag(STYLE_TOOLTIP_HIDDEN_PREF);
        if want != self.ai.style_tip.visible() {
            if want && !self.ai.style_tip_once {
                self.ai.style_tip_once = true;
                self.ai.style_tip.toggle_fast(true);
            } else {
                self.ai
                    .style_tip
                    .toggle(want, &super::important_tooltip::RECORD);
            }
        }
        let style_tooltip = self.render_style_tooltip(window);
        let (styles_cell, box_cell) =
            (self.ai.styles_bounds.clone(), self.ai.editor_bounds.clone());

        div()
            .id("layer-box")
            .occlude()
            .relative()
            .w(gpui::px(width))
            .flex()
            .flex_col()
            .bg(c(p.box_divider_bg))
            .rounded(px(super::layers::BOX_RADIUS))
            .shadow(super::layers::box_shadow())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(title)
            .child(
                div()
                    .flex_none()
                    .px(px(MARGIN))
                    .pb(px(TABS_BOTTOM))
                    .child(tabs),
            )
            .children(styles.map(|s| {
                div()
                    .relative()
                    .flex_none()
                    .px(px(MARGIN))
                    .pb(px(TABS_BOTTOM))
                    .child(s)
                    .child(
                        canvas(move |b, _, _| styles_cell.set(Some(b)), |_, _, _, _| {})
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                    )
            }))
            .child(body)
            .child(buttons)
            .child(
                canvas(move |b, _, _| box_cell.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
            .children(style_tooltip)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .flex()
                    .child(info)
                    .child(close),
            )
            .into_any_element()
    }

    /// `ComposeAiModeTabs`: three equal pills.
    fn render_ai_modes(
        &self,
        mode: Mode,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.palette();
        let pad = lg(TABS_PADDING);
        let skip = lg(TABS_SKIP);
        let h = lg(TABS_HEIGHT) - 2. * pad;
        let each = ((width - 2. * pad - 2. * skip) / 3.).floor();
        let font = scale::font(TAB_FONT);
        let mut row = div()
            .flex_none()
            .w(gpui::px(width))
            .h(px(TABS_HEIGHT))
            .p(gpui::px(pad))
            .flex()
            .gap(gpui::px(skip))
            .rounded(px(TABS_HEIGHT / 2.))
            .bg(c(p.box_bg));
        for (i, (m, label, glyph)) in [
            (Mode::Translate, "Translate", Icon::MenuTranslate),
            (Mode::Style, "Style", Icon::MenuEditStars),
            (Mode::Fix, "Fix", Icon::MenuSearchCheck),
        ]
        .into_iter()
        .enumerate()
        {
            let active = m == mode;
            let fg = if active {
                p.window_active_text_fg
            } else {
                p.window_bold_fg
            };
            let id = ["ai-mode-0", "ai-mode-1", "ai-mode-2"][i];
            row = row.child(
                div()
                    .id(id)
                    .relative()
                    .flex_none()
                    .w(gpui::px(each))
                    .h(gpui::px(h))
                    .rounded(gpui::px(h / 2.))
                    .overflow_hidden()
                    .when(active, |d| {
                        d.bg(alpha(p.window_active_text_fg, ACTIVE_ALPHA))
                    })
                    .cursor_pointer()
                    .children(self.ripple_layer_rgba(id, each, h, alpha(fg, 0.1).into(), false))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(TAB_ICON_TOP))
                            .flex()
                            .justify_center()
                            .child(icon(glyph, fg, window)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(TAB_LABEL_TOP))
                            .flex()
                            .justify_center()
                            .text_size(font.size)
                            .line_height(font.line_height())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(fg))
                            .child(label),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            let _ = ev;
                            this.press_button(id.into(), (each / 2., h / 2.));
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
                        this.ai_set_mode(m, cx);
                    })),
            );
        }
        row
    }

    /// A `LabeledEmojiScrollTabs` strip: the buttons fill the width or the
    /// strip scrolls with the last one cut in half.
    #[allow(clippy::too_many_arguments)]
    fn render_style_strip(
        &self,
        id: &'static str,
        tabs: Vec<StyleTab>,
        active: Option<usize>,
        width: f32,
        scroll: &gpui::ScrollHandle,
        window: &Window,
        cx: &mut Context<Self>,
        on_pick: impl Fn(&mut Self, usize, &mut Context<Self>) + Clone + 'static,
    ) -> gpui::Div {
        let p = self.palette();
        let emoji_box = (crate::emoji::size_large() as f32 / scale::get()).floor();
        let natural: Vec<f32> = tabs
            .iter()
            .map(|t| {
                let label = text_width(window, &t.label, TAB_FONT, FontWeight::SEMIBOLD);
                (2. * lg(STYLE_PADDING) + label.max(emoji_box)).ceil()
            })
            .collect();
        let (widths, full) = fit_tabs(&natural, width);
        let pad = lg(STYLES_PADDING);
        let h = lg(STYLES_HEIGHT) - 2. * pad;
        let font = scale::font(TAB_FONT);
        let side = crate::custom_emoji::size_large();
        let mut strip = div()
            .flex_none()
            .w(gpui::px(full))
            .h(px(STYLES_HEIGHT))
            .p(gpui::px(pad))
            .flex()
            .gap(px(STYLES_SKIP));
        for (i, (tab, w)) in tabs.into_iter().zip(widths).enumerate() {
            let selected = active == Some(i);
            let fg = if selected {
                p.window_active_text_fg
            } else {
                p.window_bold_fg
            };
            let button_id = super::dictation::static_id(format!("{id}-{i}"));
            let over = self.hovered_button(button_id);
            let picture: AnyElement = if let Some(emoji) = tab.emoji {
                custom_emoji_canvas(emoji, side, Hsla::from(c(fg))).into_any_element()
            } else if let Some(glyph) = tab.icon {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(
                        glyph,
                        if over { p.window_active_text_fg } else { fg },
                        window,
                    ))
                    .into_any_element()
            } else {
                div().into_any_element()
            };
            let on_pick = on_pick.clone();
            strip = strip.child(
                div()
                    .id(button_id)
                    .relative()
                    .flex_none()
                    .w(gpui::px(w))
                    .h(gpui::px(h))
                    .rounded(px(STYLES_RADIUS))
                    .overflow_hidden()
                    .when(selected, |d| {
                        d.bg(alpha(p.window_active_text_fg, ACTIVE_ALPHA))
                    })
                    .cursor_pointer()
                    .children(self.ripple_layer_rgba(button_id, w, h, alpha(fg, 0.1).into(), false))
                    .child(
                        div()
                            .absolute()
                            .left(gpui::px(((w - emoji_box) / 2.).floor()))
                            .top(if tab.icon.is_some() {
                                px(0.)
                            } else {
                                px(STYLE_EMOJI_TOP)
                            })
                            .w(gpui::px(emoji_box))
                            .h(if tab.icon.is_some() {
                                px(STYLE_LABEL_TOP)
                            } else {
                                gpui::px(emoji_box)
                            })
                            .child(picture),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(STYLE_LABEL_TOP))
                            .flex()
                            .justify_center()
                            .text_size(font.size)
                            .line_height(font.line_height())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(fg))
                            .whitespace_nowrap()
                            .child(tab.label),
                    )
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.set_button_hover(button_id, *hovered);
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.press_button(button_id.into(), (w / 2., h / 2.));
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
                        on_pick(this, i, cx);
                        cx.notify();
                    }))
                    // The editor's custom styles have a menu.
                    .when(id == "ai-style", |d| {
                        d.on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                                this.open_style_menu(i, e.position);
                                cx.notify();
                            }),
                        )
                    }),
            );
        }
        let p_bg = p.box_bg;
        div()
            .flex_none()
            .w(gpui::px(width))
            .h(px(STYLES_HEIGHT))
            .rounded(px(STYLES_RADIUS))
            .bg(c(p_bg))
            .overflow_hidden()
            .child(
                div()
                    .id(id)
                    .size_full()
                    .overflow_x_scroll()
                    .track_scroll(scroll)
                    .child(strip),
            )
    }

    /// The styles under the modes in Style mode, with "Create" at the end.
    fn render_ai_styles(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let Some(e) = &self.ai.editor else {
            return div();
        };
        let tones = &self.ai.tones;
        let active = e
            .style
            .as_ref()
            .and_then(|key| tones.iter().position(|t| &t.key() == key));
        let mut tabs: Vec<StyleTab> = tones
            .iter()
            .map(|t| StyleTab {
                label: t.title.clone(),
                emoji: (t.emoji_id != 0).then_some(t.emoji_id),
                icon: None,
            })
            .collect();
        tabs.push(StyleTab {
            label: "Create".into(),
            emoji: None,
            icon: Some(Icon::MenuEditStarsAdd),
        });
        let count = tones.len();
        let scroll = e.styles_scroll.clone();
        self.render_style_strip(
            "ai-style",
            tabs,
            active,
            width,
            &scroll,
            window,
            cx,
            move |this, i, cx| {
                if i == count {
                    this.open_new_style(cx);
                } else if let Some(key) = this.ai.tones.get(i).map(Tone::key) {
                    this.ai_choose_style(key, cx);
                }
            },
        )
    }

    /// A text of the card in `aiComposeBodyLabel`'s look.
    #[allow(clippy::too_many_arguments)]
    fn ai_body_text(
        &self,
        key: i32,
        peer: PeerKey,
        text: &str,
        entities: &[TextEntity],
        tints: Option<Vec<(Range<usize>, Hsla)>>,
        width: f32,
        skip: (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, f32) {
        let p = self.palette();
        let key = (peer, key);
        let measured =
            self.rich_measured_lined(key, text, entities, (BODY_FONT, BODY_LINE), window);
        let layout = self.rich_layout(key, &measured, width, skip);
        let height = layout.height.max(lg(BODY_LINE));
        let (mut state, dragging) = self.text_state(key);
        if let Some(tints) = tints.filter(|t| !t.is_empty()) {
            state.tints = Some(std::rc::Rc::new(tints));
        }
        let fg = p.window_fg;
        let colors = TextColors {
            fg,
            link: p.window_active_text_fg,
            mono: fg,
            select_bg: p.msg_in_bg_selected,
            select_fg: fg,
            select_link: p.window_active_text_fg,
            select_mono: fg,
            spoiler: fg,
            select_spoiler: fg,
            quote: p.window_active_text_fg,
            dark: self.dark,
            syntax: [fg; 8],
            copy_hint: false,
            full_width_selection: false,
        };
        let view = cx.entity().downgrade();
        let handler_layout = layout.clone();
        let el = crate::rich_text::view(
            SharedString::from(format!("ai-text-{}", key.1)),
            layout,
            colors,
            state,
            dragging,
            move |event, window, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.on_text_event(key, &handler_layout, event, window, cx)
                });
            },
        )
        .into_any_element();
        (el, height)
    }

    /// `ComposeAiPreviewCard`.
    fn render_ai_card(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.palette();
        let Some(e) = &self.ai.editor else {
            return div();
        };
        let [pl, pt, pr, pb] = CARD_PADDING.map(lg);
        let content = width - pl - pr;
        let title_font = scale::font(CARD_TITLE_FONT);
        let card_title = |text: AnyElement| {
            div()
                .h(px(CARD_TITLE_HEIGHT))
                .flex()
                .items_center()
                .text_size(title_font.size)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(p.window_fg))
                .child(text)
        };
        let (original, original_entities) = crate::bridge::out_text(&e.text, &e.entities);
        let has_result = matches!(e.card, Card::Loading | Card::Ready);
        let peer = e.peer;
        let mut col = div()
            .w(gpui::px(width))
            .flex()
            .flex_col()
            .rounded(px(CARD_RADIUS))
            .bg(c(p.box_bg))
            .pl(gpui::px(pl))
            .pr(gpui::px(pr))
            .pt(gpui::px(pt))
            .pb(gpui::px(pb));

        if has_result {
            // "Original", one line of it unless expanded, the divider.
            let (body, full_h) = self.ai_body_text(
                ORIGINAL_KEY,
                peer,
                &original,
                &original_entities,
                None,
                content,
                (0., 0.),
                window,
                cx,
            );
            let line = lg(BODY_LINE);
            let expandable = full_h > line + 0.5;
            let expanded = e.expanded;
            let toggle = expandable.then(|| {
                self.icon_button(
                    "ai-expand",
                    if expanded {
                        Icon::ExpandArrowSmall
                    } else {
                        Icon::ExpandArrowSmallDown
                    },
                    (SMALL_BUTTON, SMALL_BUTTON),
                    Some((SMALL_ICON, SMALL_ICON)),
                    ((0., 0.), SMALL_BUTTON),
                    (p.window_active_text_fg, p.window_active_text_fg),
                    window,
                    cx,
                    |this, _, cx| {
                        if let Some(e) = &mut this.ai.editor {
                            e.expanded = !e.expanded;
                        }
                        cx.notify();
                    },
                )
            });
            let toggle_skip = (lg(SMALL_BUTTON) - lg(CARD_TITLE_HEIGHT)) / 2.;
            col = col
                .child(
                    div()
                        .relative()
                        .h(gpui::px(lg(CARD_TITLE_HEIGHT) + toggle_skip.max(0.)))
                        .child(card_title("Original".into_any_element()))
                        .children(toggle.map(|t| {
                            div()
                                .absolute()
                                .right_0()
                                .top(gpui::px(-toggle_skip))
                                .child(t)
                        })),
                )
                .child(
                    div()
                        .h(gpui::px(if expanded { full_h } else { full_h.min(line) }))
                        .overflow_hidden()
                        .child(body),
                )
                .child(div().h(px(SECTION_SKIP)))
                .child(div().h(px(1.)).bg(alpha(p.window_sub_text_fg, 0.3)))
                .child(div().h(px(SECTION_SKIP)));
        }

        // The result's title: "Result", "Original" while waiting, or "To
        // {language}" (a link to the language box) when translating.
        let title_el: AnyElement = if has_result && e.mode == Mode::Translate {
            let (_, english, _) = LANGUAGES[e.to];
            let name = match e
                .translate_style
                .checked_sub(1)
                .and_then(|i| self.ai.tones.get(i))
            {
                Some(t) => format!("{english} ({})", t.title),
                None => english.to_string(),
            };
            let over = self.hovered_button("ai-to-language");
            div()
                .flex()
                .child("To ")
                .child(
                    div()
                        .id("ai-to-language")
                        .cursor_pointer()
                        .text_color(c(p.window_active_text_fg))
                        .when(over, |d| d.underline())
                        .child(name)
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            this.set_button_hover("ai-to-language", *hovered);
                            cx.notify();
                        }))
                        .on_click(cx.listener(|this, _, _, cx| this.open_ai_language(cx))),
                )
                .into_any_element()
        } else if has_result {
            "Result".into_any_element()
        } else {
            "Original".into_any_element()
        };
        let emojify_shown = (has_result && e.mode != Mode::Fix)
            || (!has_result && e.mode == Mode::Style && e.style.is_none());
        let emojify = emojify_shown.then(|| {
            self.ai_round_check(
                "ai-emojify",
                "emojify",
                e.emojify,
                window,
                cx,
                |this, cx| this.ai_toggle_emojify(cx),
            )
        });
        col = col.child(
            div()
                .relative()
                .child(card_title(title_el))
                .children(emojify.map(|e| {
                    div()
                        .absolute()
                        .right(gpui::px(-pr + pl - lg(8.) + lg(8.)))
                        .top_0()
                        .child(e)
                })),
        );

        // The body: the result (with the changes marked), the original
        // while waiting, its lines as a skeleton while loading.
        let good = Hsla::from(c(p.box_text_fg_good));
        let bad = Hsla::from(c(p.attention_button_fg));
        match (e.card, &e.result) {
            (Card::Ready, Some(result)) => {
                let (text, entities, tints) = diff_display(result, good, bad);
                let skip = (lg(SMALL_BUTTON), lg(BODY_LINE));
                let (body, h) = self.ai_body_text(
                    RESULT_KEY,
                    peer,
                    &text,
                    &entities,
                    Some(tints),
                    content,
                    skip,
                    window,
                    cx,
                );
                let copy = self.icon_button(
                    "ai-copy",
                    Icon::MenuCopy,
                    (SMALL_BUTTON, SMALL_BUTTON),
                    Some((SMALL_ICON - 1., SMALL_ICON - 1.)),
                    ((0., 0.), SMALL_BUTTON),
                    (p.window_active_text_fg, p.window_active_text_fg),
                    window,
                    cx,
                    |this, _, cx| this.ai_copy(cx),
                );
                col = col.child(
                    div().relative().h(gpui::px(h)).child(body).child(
                        div()
                            .absolute()
                            .right(gpui::px(-lg(8.)))
                            .top(gpui::px(h - lg(BODY_LINE) - lg(5.)))
                            .child(copy),
                    ),
                );
            }
            (Card::Loading, _) => {
                let key = (peer, RESULT_KEY);
                let measured = self.rich_measured_lined(
                    key,
                    &original,
                    &original_entities,
                    (BODY_FONT, BODY_LINE),
                    window,
                );
                let layout = self.rich_layout(key, &measured, content, (0., 0.));
                let widths: Vec<f32> = layout.lines.iter().map(|l| l.width).collect();
                let h = (widths.len().max(1) as f32) * lg(BODY_LINE);
                let since = e.loading_since;
                let base = alpha(p.window_sub_text_fg, 0.5);
                let middle = alpha(p.window_sub_text_fg, 0.2);
                let thickness = (scale::font(BODY_FONT).height / 2.).floor();
                crate::repaint::after_ms(16);
                col = col.child(
                    canvas(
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
                    .h(gpui::px(h)),
                );
            }
            _ => {
                let (body, h) = self.ai_body_text(
                    RESULT_KEY,
                    peer,
                    &original,
                    &original_entities,
                    None,
                    content,
                    (0., 0.),
                    window,
                    cx,
                );
                col = col.child(div().h(gpui::px(h)).child(body));
            }
        }
        col
    }

    /// A `RoundCheckView` checkbox with its label (`aiComposeEmojifyCheckbox`).
    #[allow(clippy::too_many_arguments)]
    fn ai_round_check(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        window: &Window,
        cx: &mut Context<Self>,
        on_toggle: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let font = scale::font(14.);
        let label_w = text_width(window, label, 14., FontWeight::NORMAL);
        let check = div()
            .absolute()
            .left_0()
            .top_0()
            .size(px(CHECK))
            .rounded_full()
            .border(px(2.))
            .border_color(c(if checked {
                p.window_bg_active
            } else {
                p.checkbox_fg
            }))
            .when(checked, |d| {
                d.bg(c(p.window_bg_active)).child(
                    div()
                        .absolute()
                        .left(px(4. - 2.))
                        .top(px(7. - 2.))
                        .child(icon(
                            Icon::CheckboxCheck,
                            p.overview_check_fg_active,
                            window,
                        )),
                )
            });
        div()
            .id(id)
            .relative()
            .w(gpui::px(lg(CHECK + CHECK_TEXT_SKIP) + label_w.ceil()))
            .h(px(CHECK))
            .cursor_pointer()
            .child(check)
            .child(
                div()
                    .absolute()
                    .left(px(CHECK + CHECK_TEXT_SKIP))
                    .top(px(1.))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .whitespace_nowrap()
                    .child(label),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                on_toggle(this, cx);
                cx.notify();
            }))
    }

    /// The box's buttons (`rebuildButtons`).
    #[allow(clippy::too_many_arguments)]
    fn render_ai_buttons(
        &self,
        mode: Mode,
        has_result: bool,
        has_style: bool,
        flooded: bool,
        loading: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.palette();
        let [bl, bt, br, bb] = BUTTON_PADDING;
        let with_send = has_result && !flooded;
        let right = if with_send { WITH_SEND_RIGHT } else { br };
        let w = lg(BOX_WIDTH) - lg(bl) - lg(right);
        let h = lg(BUTTON_HEIGHT);
        let (label, enabled): (&str, bool) = if flooded {
            ("Increase Limit", true)
        } else if mode == Mode::Style && !has_style && !has_result {
            ("Select Style", false)
        } else if mode == Mode::Style {
            ("Apply Style", has_result)
        } else {
            ("Apply", has_result)
        };
        let id = "ai-apply";
        let over = enabled && self.hovered_button(id);
        let fg = if enabled {
            Hsla::from(c(p.active_button_fg))
        } else {
            // `anim::color(activeButtonBg, activeButtonFg, 0.5)`.
            let a = c(p.active_button_bg);
            let b = c(p.active_button_fg);
            Hsla::from(gpui::Rgba {
                r: (a.r + b.r) / 2.,
                g: (a.g + b.g) / 2.,
                b: (a.b + b.b) / 2.,
                a: (a.a + b.a) / 2.,
            })
        };
        let font = scale::font(13.);
        let content: AnyElement = if loading {
            let since = self
                .ai
                .editor
                .as_ref()
                .map_or_else(Instant::now, |e| e.loading_since);
            let color = Hsla::from(c(p.active_button_fg));
            crate::repaint::after_ms(16);
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    paint_spinner(bounds, since.elapsed().as_secs_f32(), color, window);
                },
            )
            .size(px(20.))
            .into_any_element()
        } else {
            let badge = flooded.then(|| {
                let bf = scale::font(BADGE_FONT);
                div()
                    .ml(px(4.))
                    .mt(px(2.))
                    .h(px(BADGE_HEIGHT))
                    .px(px(4.))
                    .rounded(px(4.))
                    .bg(c(p.active_button_fg))
                    .text_color(c(p.active_button_bg))
                    .text_size(bf.size)
                    .line_height(px(BADGE_HEIGHT))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("x50")
            });
            div()
                .flex()
                .items_center()
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(label)
                .children(badge)
                .into_any_element()
        };
        let button = div()
            .id(id)
            .relative()
            .flex_none()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .rounded(gpui::px(h / 2.))
            .overflow_hidden()
            .bg(c(if over {
                p.active_button_bg_over
            } else {
                p.active_button_bg
            }))
            .when(enabled, |d| d.cursor_pointer())
            .children(self.ripple_layer(id, w, h, p.active_button_bg_ripple, false))
            .child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(content),
            )
            .when(enabled, |d| {
                d.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    this.set_button_hover(id, *hovered);
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        let left = ((this.window_w - lg(BOX_WIDTH)) / 2.).floor() + lg(bl);
                        this.press_button(id.into(), (f32::from(e.position.x) - left, h / 2.));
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
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.release_buttons();
                    if flooded {
                        this.layers.close_box();
                        this.show_premium();
                    } else {
                        this.ai_apply(window, cx);
                    }
                    cx.notify();
                }))
            });
        // `aiComposeSendButton`: the plane in a circle beside "Apply".
        let send = with_send.then(|| {
            let sid = "ai-send";
            let size = lg(SEND_SIZE);
            let circle = lg(24. + 10.);
            div()
                .id(sid)
                .relative()
                .flex_none()
                .ml(px(SEND_SKIP))
                .mt(gpui::px((h - size) / 2.))
                .size(gpui::px(size))
                .cursor_pointer()
                .child(
                    div()
                        .absolute()
                        .left(gpui::px((size - circle) / 2.))
                        .top(gpui::px((size - circle) / 2.))
                        .size(gpui::px(circle))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(c(p.window_bg_active))
                        .children(self.ripple_layer_rgba(
                            sid,
                            circle,
                            circle,
                            alpha(p.window_fg_active, 0.1).into(),
                            true,
                        ))
                        .child(
                            div()
                                .absolute()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon(Icon::InputSendRound, p.window_fg_active, window)),
                        ),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.press_button(sid.into(), (circle / 2., circle / 2.));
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
                    this.ai_send(cx);
                    cx.notify();
                }))
        });
        div()
            .flex_none()
            .flex()
            .items_start()
            .pl(px(bl))
            .pt(px(bt))
            .pb(px(bb))
            .child(button)
            .children(send)
    }

    // ----- The language box -----

    /// `ComposeAiContent::chooseLanguage`.
    fn open_ai_language(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.ai.editor else {
            return;
        };
        if e.mode != Mode::Translate {
            return;
        }
        let to = e.to;
        let palette = self.palette();
        let search = cx.new(|cx| {
            let mut field = TextInput::new("Search", palette, cx);
            field.set_single_line(true);
            field
        });
        cx.observe(&search, |this: &mut Self, _, cx| this.ai_language_query(cx))
            .detach();
        cx.subscribe(&search, |this: &mut Self, _, _: &Submit, cx| {
            let first = this
                .ai
                .language
                .as_ref()
                .and_then(|l| l.filtered.first().copied());
            if let Some(i) = first {
                this.ai_pick_language(i, None, cx);
            }
        })
        .detach();
        // The app's language first, then the chosen one (`stable_partition`).
        let mut order: Vec<usize> = (0..LANGUAGES.len()).collect();
        order.retain(|&i| i != to);
        order.insert(0, to);
        self.ai.language = Some(LanguagePick {
            search,
            query: String::new(),
            filtered: order.clone(),
            order,
            hovered: None,
            scroll: gpui::ScrollHandle::new(),
            styles_scroll: gpui::ScrollHandle::new(),
            focus_pending: true,
        });
        self.layers.show_layer(LayerBox::AiLanguage);
        cx.notify();
    }

    fn ai_language_query(&mut self, cx: &mut Context<Self>) {
        let Some(l) = &mut self.ai.language else {
            return;
        };
        let query = l.search.read(cx).text().trim().to_lowercase();
        if query == l.query {
            return;
        }
        l.query = query.clone();
        l.filtered = l
            .order
            .iter()
            .copied()
            .filter(|&i| {
                let (_, english, native) = LANGUAGES[i];
                english.to_lowercase().starts_with(&query)
                    || native.to_lowercase().starts_with(&query)
            })
            .collect();
        l.scroll.set_offset(point(gpui::px(0.), gpui::px(0.)));
        cx.notify();
    }

    /// A language (and maybe a style) picked: back to the editor, asked again.
    fn ai_pick_language(&mut self, index: usize, style: Option<usize>, cx: &mut Context<Self>) {
        if let Some(e) = &mut self.ai.editor {
            e.to = index;
            if let Some(style) = style {
                e.translate_style = style;
            }
        }
        self.ai.language = None;
        self.layers.hide_layer();
        self.ai_request(cx);
    }

    /// `ChooseLanguageBox` with the translation styles pinned at its bottom.
    pub(super) fn render_ai_language(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let Some(l) = &mut self.ai.language else {
            return div().into_any_element();
        };
        if std::mem::take(&mut l.focus_pending) {
            window.focus(&l.search.focus_handle(cx));
        }
        let width = lg(LANG_WIDTH);
        let search = l.search.clone();
        let filtered = l.filtered.clone();
        let hovered = l.hovered;
        let scroll = l.scroll.clone();
        let styles_scroll = l.styles_scroll.clone();
        let name_font = scale::font(14.);
        let status_font = scale::font(13.);
        let mut rows = div()
            .id("ai-languages")
            .h(px(LANG_LIST))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .flex()
            .flex_col();
        if filtered.is_empty() {
            rows = rows.child(
                div()
                    .h(px(100.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(status_font.size)
                    .text_color(c(p.window_sub_text_fg))
                    .child("No languages found."),
            );
        }
        for (row, &i) in filtered.iter().enumerate() {
            let (_, english, native) = LANGUAGES[i];
            let over = hovered == Some(row);
            rows = rows.child(
                div()
                    .id(("ai-language", row))
                    .relative()
                    .flex_none()
                    .h(px(LANG_ROW))
                    .bg(c(if over { p.window_bg_over } else { p.window_bg }))
                    .cursor_pointer()
                    .child(
                        div()
                            .absolute()
                            .left(px(LANG_LEFT))
                            .right(px(LANG_LEFT))
                            .top(px(LANG_NAME_TOP))
                            .text_size(name_font.size)
                            .line_height(name_font.line_height())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.window_bold_fg))
                            .child(one_line(native)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(LANG_LEFT))
                            .right(px(LANG_LEFT))
                            .top(px(LANG_STATUS_TOP))
                            .text_size(status_font.size)
                            .line_height(status_font.line_height())
                            .text_color(c(if over {
                                p.window_sub_text_fg_over
                            } else {
                                p.window_sub_text_fg
                            }))
                            .child(one_line(english)),
                    )
                    .on_hover(cx.listener(move |this, h: &bool, _, cx| {
                        if let Some(l) = &mut this.ai.language {
                            if *h {
                                l.hovered = Some(row);
                            } else if l.hovered == Some(row) {
                                l.hovered = None;
                            }
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ai_pick_language(i, None, cx);
                    })),
            );
        }
        let select = div()
            .flex_none()
            .relative()
            .h(px(SELECT_HEIGHT))
            .bg(c(p.box_search_bg))
            .cursor(gpui::CursorStyle::IBeam)
            .child(
                div()
                    .absolute()
                    .left(px(SELECT_ICON.0))
                    .top(px(SELECT_ICON.1))
                    .child(icon(Icon::BoxSearch, p.menu_icon_fg, window)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(SELECT_FIELD.0))
                    .top(px(SELECT_FIELD.1))
                    .right(px(10.))
                    .child(search.clone()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, window, cx| {
                    window.focus(&search.focus_handle(cx));
                }),
            );
        // The styles: "Neutral" (a white flag), then every style.
        let mut tabs = vec![StyleTab {
            label: "Neutral".into(),
            emoji: Some(WHITE_FLAG_EMOJI),
            icon: None,
        }];
        tabs.extend(self.ai.tones.iter().map(|t| StyleTab {
            label: t.title.clone(),
            emoji: (t.emoji_id != 0).then_some(t.emoji_id),
            icon: None,
        }));
        let active = self.ai.editor.as_ref().map(|e| e.translate_style);
        let strip_left = lg(LANG_LEFT) - lg(STYLES_PADDING);
        let strip = self.render_style_strip(
            "ai-lang-style",
            tabs,
            active,
            width - 2. * strip_left,
            &styles_scroll,
            window,
            cx,
            |this, i, cx| {
                let to = this.ai.editor.as_ref().map_or(0, |e| e.to);
                this.ai_pick_language(to, Some(i), cx);
            },
        );
        let title_font = scale::font(16.);
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(TITLE_HEIGHT))
                    .pl(px(TITLE_POSITION.0))
                    .pt(px(TITLE_POSITION.1))
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.box_title_fg))
                    .child("Language"),
            )
            .child(select)
            .child(rows)
            .child(
                div()
                    .flex_none()
                    .pt(px(8.))
                    .pl(gpui::px(strip_left))
                    .child(strip),
            );
        let cancel = self.box_button(
            "ai-lang-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| {
                this.ai.language = None;
                this.layers.hide_layer();
            },
        );
        self.box_frame(LANG_WIDTH, body, vec![cancel])
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    this.ai.language = None;
                }
                let _ = cx;
            }))
            .into_any_element()
    }

    // ----- New Style -----

    fn open_new_style(&mut self, cx: &mut Context<Self>) {
        self.open_style_box(None, cx);
    }

    /// "New Style", or "Edit Style" filled with the style's fields.
    fn open_style_box(&mut self, editing: Option<Tone>, cx: &mut Context<Self>) {
        let palette = self.palette();
        let name = cx.new(|cx| {
            let mut field = TextInput::new("Style Name (for example, \"Pirate\")", palette, cx);
            field.set_single_line(true);
            field
        });
        let prompt = cx.new(|cx| {
            TextInput::new(
                "Instructions (for example \"write in bold, nautical tone, light slang (aye, \
                 matey), vivid sea imagery, playful swagger, rhythmic phrasing, and \
                 adventurous mood\")",
                palette,
                cx,
            )
        });
        cx.observe(&name, |_: &mut Self, _, cx| cx.notify())
            .detach();
        cx.observe(&prompt, |_: &mut Self, _, cx| cx.notify())
            .detach();
        if let Some(tone) = &editing {
            name.update(cx, |f, cx| f.set_text(tone.title.clone(), cx));
            prompt.update(cx, |f, cx| f.set_text(tone.prompt.clone(), cx));
        }
        self.ensure_emoji_sets();
        let (emoji, author) = editing
            .as_ref()
            .map_or((0, false), |t| (t.emoji_id, t.author_id != 0));
        self.ai.new_style = Some(NewStyle {
            editing,
            name,
            prompt,
            emoji,
            author,
            pending: false,
            focus_pending: true,
            icons_scroll: gpui::ScrollHandle::new(),
        });
        self.layers.show_layer(LayerBox::AiNewStyle);
        cx.notify();
    }

    /// `SetupToneBox`'s `save`: the icon, the name and the instructions are
    /// all needed.
    fn ai_create_style(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &mut self.ai.new_style else {
            return;
        };
        if s.pending {
            return;
        }
        let name = s.name.read(cx).text().trim().to_string();
        let prompt = s.prompt.read(cx).text().trim().to_string();
        let warning = if s.emoji == 0 {
            Some("Please choose an icon.")
        } else if name.is_empty() {
            Some("Please choose a name.")
        } else if prompt.is_empty() {
            Some("Please enter instructions.")
        } else {
            None
        };
        if let Some(text) = warning {
            self.show_toast(text, None);
            return;
        }
        s.pending = true;
        if let Some(tone) = s.editing.clone() {
            let _ = self.commands.send(Command::AiUpdateTone {
                tone,
                title: name.chars().take(12).collect(),
                prompt: prompt.chars().take(1024).collect(),
                emoji_id: s.emoji,
                display_author: s.author,
            });
            return;
        }
        let _ = self.commands.send(Command::AiCreateTone {
            title: name.chars().take(12).collect(),
            prompt: prompt.chars().take(1024).collect(),
            emoji_id: s.emoji,
            display_author: s.author,
        });
    }

    /// `Update::AiToneCreated`: the box closes with "{title} Style Created!",
    /// the editor picks the new style.
    pub(super) fn ai_tone_created(&mut self, result: Result<Tone, String>, cx: &mut Context<Self>) {
        match result {
            Ok(tone) => {
                if self.ai.new_style.take().is_some()
                    && self.layers.current() == Some(LayerBox::AiNewStyle)
                {
                    self.layers.hide_layer();
                }
                if !self.ai.tones.iter().any(|t| t.key() == tone.key()) {
                    self.ai.tones.push(tone.clone());
                }
                self.show_tone_toast(&tone, true);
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
                if error == "TONES_SAVED_TOO_MANY" {
                    self.show_toast("You have saved the maximum number of styles.", None);
                } else if !error.is_empty() {
                    self.show_toast(&error, None);
                } else {
                    self.show_toast("AI request failed.", None);
                }
            }
        }
        cx.notify();
    }

    /// A field in a rounded box (`aiToneNameField`, `aiTonePromptField`).
    fn ai_tone_field(
        &self,
        field: &Entity<TextInput>,
        min_h: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.palette();
        let focus = field.clone();
        div()
            .flex_none()
            .mx(px(MARGIN))
            .min_h(px(min_h))
            .px(px(FIELD_PADDING.0))
            .py(px(FIELD_PADDING.1))
            .rounded(px(FIELD_RADIUS))
            .bg(c(p.box_bg))
            .cursor(gpui::CursorStyle::IBeam)
            .child(field.clone())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, window, cx| {
                    window.focus(&focus.focus_handle(cx));
                }),
            )
    }

    /// `CreateAiToneBox`.
    pub(super) fn render_ai_new_style(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let Some(s) = &mut self.ai.new_style else {
            return div().into_any_element();
        };
        if std::mem::take(&mut s.focus_pending) {
            window.focus(&s.name.focus_handle(cx));
        }
        let (name, prompt, emoji, author, pending) = (
            s.name.clone(),
            s.prompt.clone(),
            s.emoji,
            s.author,
            s.pending,
        );
        let editing = s.editing.clone();
        let width = lg(BOX_WIDTH);
        let title_font = scale::font(16.);
        // The icon: a circle with the chosen emoji or the placeholder.
        let side = crate::custom_emoji::size_large();
        let preview: AnyElement = if emoji != 0 {
            let inner = lg(ICON_INNER);
            let side = (inner * scale::get()).round() as u32;
            custom_emoji_canvas(emoji, side, Hsla::from(c(p.window_fg))).into_any_element()
        } else {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(Icon::AiStyleTone, p.window_sub_text_fg, window))
                .into_any_element()
        };
        let _ = side;
        let icon_button = div()
            .id("ai-tone-icon")
            .flex_none()
            .mt(px(ICON_TOP))
            .mb(px(ICON_BOTTOM))
            .mx_auto()
            .size(px(ICON_OUTER))
            .rounded_full()
            .bg(c(p.box_bg))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .child(div().size(px(ICON_INNER)).child(preview))
            .on_click(cx.listener(|this, _, _, cx| {
                this.ensure_emoji_sets();
                this.layers.show_layer(LayerBox::AiToneIcon);
                cx.notify();
            }));
        let check = self.ai_round_check(
            "ai-tone-author",
            "Add a link to my account",
            author,
            window,
            cx,
            |this, _| {
                if let Some(s) = &mut this.ai.new_style {
                    s.author = !s.author;
                }
            },
        );
        let body = div()
            .flex()
            .flex_col()
            .w(gpui::px(width))
            .child(
                div()
                    .h(px(TITLE_HEIGHT))
                    .pl(px(TITLE_POSITION.0))
                    .pt(px(TITLE_POSITION.1))
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.box_title_fg))
                    .child(if editing.is_some() {
                        "Edit Style"
                    } else {
                        "New Style"
                    }),
            )
            .child(icon_button)
            .child(self.ai_tone_field(&name, 44., cx))
            .child(div().h(px(FIELDS_SKIP)))
            .child(self.ai_tone_field(&prompt, PROMPT_MIN, cx))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_center()
                    .pt(px(AUTHOR_MARGIN.0))
                    .pb(px(AUTHOR_MARGIN.1))
                    .child(check),
            )
            // `aiToneDeleteButton` under the check while editing.
            .children(editing.map(|tone| {
                let w = width - 2. * lg(MARGIN);
                div()
                    .flex_none()
                    .px(px(MARGIN))
                    .pt(px(8.))
                    .child(self.ai_wide_button(
                        "ai-tone-delete",
                        "Delete Style",
                        true,
                        w,
                        cx,
                        move |this, _| this.ai_ask_delete_tone(tone.clone()),
                    ))
            }));
        let [bl, bt, br, bb] = BUTTON_PADDING;
        let bw = width - lg(bl) - lg(br);
        let h = lg(42.);
        let id = "ai-tone-create";
        let s_editing = self
            .ai
            .new_style
            .as_ref()
            .is_some_and(|s| s.editing.is_some());
        let over = self.hovered_button(id);
        let font = scale::font(13.);
        let create = div()
            .id(id)
            .relative()
            .w(gpui::px(bw))
            .h(gpui::px(h))
            .rounded(gpui::px(h / 2.))
            .overflow_hidden()
            .bg(c(if over {
                p.active_button_bg_over
            } else {
                p.active_button_bg
            }))
            .cursor_pointer()
            .children(self.ripple_layer(id, bw, h, p.active_button_bg_ripple, false))
            .child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(font.size)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.active_button_fg))
                    .child(if pending {
                        "…"
                    } else if s_editing {
                        "Save"
                    } else {
                        "Create"
                    }),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.set_button_hover(id, *hovered);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                    let left = ((this.window_w - lg(BOX_WIDTH)) / 2.).floor() + lg(bl);
                    this.press_button(id.into(), (f32::from(e.position.x) - left, h / 2.));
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
                this.ai_create_style(cx);
                cx.notify();
            }));
        let close = self.icon_button(
            "ai-tone-close",
            Icon::BoxButtonClose,
            (TITLE_HEIGHT, TITLE_HEIGHT),
            None,
            ((4., 4.), 40.),
            (p.box_title_close_fg, p.box_title_close_fg_over),
            window,
            cx,
            |this, _, _| {
                this.ai.new_style = None;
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
            .rounded(px(super::layers::BOX_RADIUS))
            .shadow(super::layers::box_shadow())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(body)
            .child(div().pl(px(bl)).pt(px(bt)).pb(px(bb)).child(create))
            .child(div().absolute().top_0().right_0().child(close))
            .into_any_element()
    }

    /// `ChooseToneIconBox`: the custom emoji of the user's sets.
    pub(super) fn render_ai_tone_icon(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let width = lg(BOX_WIDTH);
        let title_font = scale::font(16.);
        let section_font = scale::font(13.);
        let per_row = ((width - 2. * lg(MARGIN)) / lg(ICON_CELL)).floor().max(1.) as usize;
        let side = crate::custom_emoji::size_large();
        let color = Hsla::from(c(p.window_fg));
        let mut list = div()
            .id("ai-tone-icons")
            .h(px(ICON_LIST))
            .overflow_y_scroll()
            .px(px(MARGIN))
            .flex()
            .flex_col();
        if let Some(s) = &self.ai.new_style {
            list = list.track_scroll(&s.icons_scroll);
        }
        let mut any = false;
        for (si, set) in self.emoji_panel.sets.iter().enumerate().take(40) {
            if set.emoji.is_empty() {
                continue;
            }
            any = true;
            list = list.child(
                div()
                    .flex_none()
                    .pt(px(8.))
                    .pb(px(4.))
                    .text_size(section_font.size)
                    .line_height(section_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_sub_text_fg))
                    .child(one_line(set.title().to_string())),
            );
            for (ri, chunk) in set.emoji.chunks(per_row).enumerate() {
                let mut row = div().flex_none().flex();
                for (ci, &id) in chunk.iter().enumerate() {
                    let cell = ("ai-tone-icon-cell", si * 100_000 + ri * 100 + ci);
                    row = row.child(
                        div()
                            .id(cell)
                            .size(px(ICON_CELL))
                            .rounded(px(6.))
                            .hover(|d| d.bg(c(p.window_bg_over)))
                            .cursor_pointer()
                            .child(custom_emoji_canvas(id, side, color))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(s) = &mut this.ai.new_style {
                                    s.emoji = id;
                                }
                                this.layers.show_layer(LayerBox::AiNewStyle);
                                cx.notify();
                            })),
                    );
                }
                list = list.child(row);
            }
        }
        if !any {
            list = list.child(
                div()
                    .h(px(100.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(section_font.size)
                    .text_color(c(p.window_sub_text_fg))
                    .child("Loading…"),
            );
        }
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(TITLE_HEIGHT))
                    .pl(px(TITLE_POSITION.0))
                    .pt(px(TITLE_POSITION.1))
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.box_title_fg))
                    .child("Style Icon"),
            )
            .child(list);
        let cancel = self.box_button(
            "ai-icon-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| {
                this.layers.show_layer(LayerBox::AiNewStyle);
            },
        );
        self.box_frame(BOX_WIDTH, body, vec![cancel])
            .into_any_element()
    }

    // ----- Cocoon -----

    fn open_cocoon(&mut self) {
        self.ai.cocoon_since = Some(Instant::now());
        self.layers.show_layer(LayerBox::Cocoon);
    }

    /// `AboutCocoonBox`: the cover (the egg in its particles on the night
    /// gradient, the gradient title), the features, the join line.
    pub(super) fn render_cocoon(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let width = lg(BOX_WIDTH);
        let inner = width - 2. * lg(ROW_PADDING);
        let edge = gpui::rgb(0x061129);
        let center = gpui::rgb(0x091643);
        let left = gpui::rgb(0x68c9ff);
        let right = gpui::rgb(0xcb57ff);
        let text_color = gpui::rgb(0xb8c9ef);
        let logo = self
            .ai
            .cocoon_logo
            .get_or_insert_with(|| {
                let bytes = include_bytes!("../../../../assets/tdesktop-art/cocoon.webp");
                let img = image::load_from_memory(bytes)
                    .map(|i| i.to_rgba8())
                    .unwrap_or_else(|_| image::RgbaImage::new(1, 1));
                let mut img =
                    image::imageops::resize(&img, 256, 256, image::imageops::FilterType::Triangle);
                for px in img.pixels_mut() {
                    px.0.swap(0, 2);
                }
                Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
                    img
                )]))
            })
            .clone();
        let since = *self.ai.cocoon_since.get_or_insert_with(Instant::now);
        crate::repaint::at(Instant::now() + Duration::from_millis(33));
        let title_top = lg(COCOON_LOGO_TOP + COCOON_LOGO + COCOON_TITLE_TOP);
        let title_font = scale::font(COCOON_TITLE_FONT);
        let subtitle_top = title_top + title_font.height + lg(COCOON_SUBTITLE_TOP);
        // The title in its left-to-right gradient, a letter at a time.
        let title = "Cocoon";
        let count = title.chars().count().max(2) as f32;
        let mut title_row = div()
            .absolute()
            .left_0()
            .right_0()
            .top(gpui::px(title_top))
            .flex()
            .justify_center()
            .text_size(title_font.size)
            .line_height(title_font.line_height())
            .font_weight(FontWeight::BOLD);
        for (i, ch) in title.chars().enumerate() {
            let t = i as f32 / (count - 1.);
            let color = gpui::Rgba {
                r: left.r + (right.r - left.r) * t,
                g: left.g + (right.g - left.g) * t,
                b: left.b + (right.b - left.b) * t,
                a: 1.,
            };
            title_row = title_row.child(div().text_color(color).child(ch.to_string()));
        }
        // "**Cocoon** (**Co**nfidential **Co**mpute **O**pen **N**etwork)
        // handles AI tasks **safely** and **efficiently**."
        let subtitle =
            "Cocoon (Confidential Compute Open Network) handles AI tasks safely and efficiently.";
        let mut bold = Vec::new();
        for word in ["Cocoon", "Co", "Co", "O", "N", "safely", "efficiently"] {
            let from = bold.last().map_or(0, |r: &Range<usize>| r.end);
            if let Some(at) = subtitle[from..].find(word) {
                bold.push(from + at..from + at + word.len());
            }
        }
        // "Co"nfidential: after "Cocoon (".
        let highlights: Vec<_> = bold
            .into_iter()
            .map(|r| {
                (
                    r,
                    gpui::HighlightStyle {
                        color: Some(gpui::rgb(0xffffff).into()),
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                )
            })
            .collect();
        let text_font = scale::font(13.);
        let subtitle_el = div()
            .absolute()
            .left(px(ROW_PADDING))
            .top(gpui::px(subtitle_top))
            .w(gpui::px(inner))
            .text_center()
            .text_size(text_font.size)
            .line_height(text_font.line_height())
            .text_color(text_color)
            .child(gpui::StyledText::new(subtitle).with_highlights(highlights));
        let subtitle_lines = 2.;
        let cover_h = subtitle_top + subtitle_lines * text_font.height + lg(COCOON_SUBTITLE_BOTTOM);
        let particles = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                paint_particles(bounds, since.elapsed().as_secs_f32(), (left, right), window);
            },
        )
        .absolute()
        .size_full();
        let logo_left = ((width - lg(COCOON_LOGO)) / 2.).floor();
        let logo_el = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let _ = window.paint_image(bounds, Corners::default(), logo.clone(), 0, false);
            },
        )
        .absolute()
        .left(gpui::px(logo_left))
        .top(px(COCOON_LOGO_TOP))
        .size(px(COCOON_LOGO));
        let radius = px(super::layers::BOX_RADIUS);
        let half = gpui::px(width / 2.);
        let cover =
            div()
                .relative()
                .flex_none()
                .w(gpui::px(width))
                .h(gpui::px(cover_h))
                .rounded_t(radius)
                .overflow_hidden()
                .bg(edge)
                // `CreateTopBgGradient`: lighter in the middle.
                .child(div().absolute().left_0().top_0().w(half).h_full().bg(
                    gpui::linear_gradient(
                        90.,
                        gpui::linear_color_stop(edge, 0.),
                        gpui::linear_color_stop(center, 1.),
                    ),
                ))
                .child(div().absolute().left(half).top_0().w(half).h_full().bg(
                    gpui::linear_gradient(
                        90.,
                        gpui::linear_color_stop(center, 0.),
                        gpui::linear_color_stop(edge, 1.),
                    ),
                ))
                .child(div().absolute().size_full().bg(gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(gpui::Rgba { a: 0., ..edge }, 0.4),
                    gpui::linear_color_stop(edge, 1.),
                )))
                .child(particles)
                .child(logo_el)
                .child(title_row)
                .child(subtitle_el);

        let features: [(Icon, &str, Vec<Part>); 3] = [
            (
                Icon::MenuLock,
                "Private",
                vec![
                    Part::Text("No third party can access any data, such as translations, inside "),
                    Part::Link(
                        "@cocoon".into(),
                        LinkTarget::Url("https://t.me/cocoon".into()),
                    ),
                    Part::Text("."),
                ],
            ),
            (
                Icon::MenuStats,
                "Efficient",
                vec![Part::Text(
                    "Cocoon has allowed Telegram to reduce translation costs by 6x.",
                )],
            ),
            (
                Icon::MenuGiftPremium,
                "For Everyone",
                vec![
                    Part::Text("Any developer can use Cocoon for AI features. Learn more at "),
                    Part::Link(
                        "cocoon.org".into(),
                        LinkTarget::Url("https://cocoon.org".into()),
                    ),
                    Part::Text("."),
                ],
            ),
        ];
        let mut body = div().flex().flex_col().child(cover).child(div().h(px(8.)));
        for (i, (glyph, title, about)) in features.into_iter().enumerate() {
            let id = ["cocoon-f0", "cocoon-f1", "cocoon-f2"][i];
            let text_w = inner - lg(46.);
            body = body.child(
                div()
                    .relative()
                    .pl(px(ROW_PADDING))
                    .pt(px(8.))
                    .pb(px(6.))
                    .child(
                        div()
                            .absolute()
                            .left(px(ROW_PADDING + 3.))
                            .top(px(8. + 7.))
                            .child(icon(glyph, p.menu_icon_fg, window)),
                    )
                    .child(
                        div()
                            .pl(px(46.))
                            .child(
                                div()
                                    .text_size(text_font.size)
                                    .line_height(text_font.line_height())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c(p.window_bold_fg))
                                    .child(title),
                            )
                            .child(div().h(px(2.)))
                            .child(self.linked_label(
                                id,
                                about,
                                Some(text_w),
                                13.,
                                None,
                                FontWeight::NORMAL,
                                (p.window_sub_text_fg, p.window_active_text_fg),
                                cx,
                            )),
                    ),
            );
        }
        // `cocoonJoinSeparatorPadding`, `cocoonJoinLabel`.
        body = body
            .child(
                div()
                    .mx(px(24.))
                    .mt(px(4.))
                    .mb(px(12.))
                    .h(px(1.))
                    .bg(c(p.shadow_fg)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .text_size(scale::font(12.).size)
                    .line_height(scale::font(12.).line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .child("Want to integrate Cocoon into your projects?")
                    .child(self.linked_label(
                        "cocoon-join",
                        vec![
                            Part::Text("Reach out at "),
                            Part::Link(
                                "t.me/cocoon?direct".into(),
                                LinkTarget::Url("https://t.me/cocoon?direct".into()),
                            ),
                        ],
                        None,
                        12.,
                        None,
                        FontWeight::NORMAL,
                        (p.window_sub_text_fg, p.window_active_text_fg),
                        cx,
                    )),
            );
        // `stakeBox`: one wide "Understood".
        let id = "cocoon-understood";
        let over = self.hovered_button(id);
        let bw = width - 2. * lg(ROW_PADDING);
        let bh = lg(42.);
        let understood = div()
            .id(id)
            .relative()
            .w(gpui::px(bw))
            .h(gpui::px(bh))
            .rounded(px(4.))
            .overflow_hidden()
            .bg(c(if over {
                p.active_button_bg_over
            } else {
                p.active_button_bg
            }))
            .cursor_pointer()
            .children(self.ripple_layer(id, bw, bh, p.active_button_bg_ripple, false))
            .child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::Understood, p.active_button_fg, window))
                    .child(div().w(px(4.)))
                    .child(
                        div()
                            .text_size(text_font.size)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.active_button_fg))
                            .child("Understood"),
                    ),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.set_button_hover(id, *hovered);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                    let left = ((this.window_w - lg(BOX_WIDTH)) / 2.).floor() + lg(ROW_PADDING);
                    this.press_button(id.into(), (f32::from(e.position.x) - left, bh / 2.));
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
            }));
        body = body.child(
            div()
                .pl(px(ROW_PADDING))
                .pt(px(12.))
                .pb(px(ROW_PADDING))
                .child(understood),
        );
        let close = self.icon_button(
            "cocoon-close",
            Icon::BoxButtonClose,
            (TITLE_HEIGHT, TITLE_HEIGHT),
            None,
            ((4., 4.), 40.),
            (p.video_play_icon_fg, p.video_play_icon_fg),
            window,
            cx,
            |this, _, _| this.layers.hide_layer(),
        );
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

    // ----- Small helpers -----

    /// The AI boxes' states go once none of them is shown or fading out.
    pub(super) fn ai_layers_settled(&mut self) {
        let ai = |b: Option<LayerBox>| {
            matches!(
                b,
                Some(
                    LayerBox::AiCompose
                        | LayerBox::AiLanguage
                        | LayerBox::AiNewStyle
                        | LayerBox::AiToneIcon
                        | LayerBox::Cocoon
                        | LayerBox::AiDeleteTone
                        | LayerBox::AiHotkey
                        | LayerBox::AiPreviewTone
                )
            )
        };
        if !ai(self.layers.current()) && !ai(self.layers.drawn()) {
            self.ai_tones_settled();
            self.ai.editor = None;
            self.ai.language = None;
            self.ai.new_style = None;
            self.ai.cocoon_since = None;
        }
        self.layers.ai_editor_open = self.ai.editor.is_some();
    }

    pub(super) fn hovered_button(&self, id: &str) -> bool {
        self.button_hovered
            .as_ref()
            .is_some_and(|h| h.as_ref() == id)
    }

    pub(super) fn set_button_hover(&mut self, id: &'static str, hovered: bool) {
        if hovered {
            self.button_hovered = Some(id.into());
        } else if self.hovered_button(id) {
            self.button_hovered = None;
        }
    }
}

/// A custom emoji centered in its element.
fn custom_emoji_canvas(id: i64, side: u32, color: Hsla) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let s = side as f32 / scale::get();
            let at = point(
                bounds.origin.x + (bounds.size.width - gpui::px(s)) / 2.,
                bounds.origin.y + (bounds.size.height - gpui::px(s)) / 2.,
            );
            crate::custom_emoji::paint(id, at, side, color, window);
        },
    )
    .size_full()
}

/// `SkeletonAnimation::paint`: a rounded bar per line, a lighter band
/// sliding through them for a second, then a second of rest.
fn paint_skeleton(
    bounds: Bounds<gpui::Pixels>,
    widths: &[f32],
    line: f32,
    thickness: f32,
    time: f32,
    (base, middle): (Hsla, Hsla),
    window: &mut Window,
) {
    let o = bounds.origin;
    let text_w = f32::from(bounds.size.width);
    let period = time % SKELETON_FULL;
    let band = (period < SKELETON_SLIDE).then(|| {
        let progress = period / SKELETON_SLIDE;
        let start = -text_w + (2. * text_w) * progress;
        (start, start + text_w / 2., start + text_w)
    });
    let radius = thickness / 2.;
    for (i, &w) in widths.iter().enumerate() {
        if w <= 0. {
            continue;
        }
        let top = i as f32 * line + ((line - thickness) / 2.).floor();
        let piece = |from: f32, till: f32, bg: gpui::Background, window: &mut Window| {
            let (from, till) = (from.max(0.), till.min(w));
            if till <= from {
                return;
            }
            let r = |edge: bool| gpui::px(if edge { radius } else { 0. });
            let corners = Corners {
                top_left: r(from <= 0.),
                bottom_left: r(from <= 0.),
                top_right: r(till >= w),
                bottom_right: r(till >= w),
            };
            window.paint_quad(
                gpui::fill(
                    Bounds::new(
                        point(o.x + gpui::px(from), o.y + gpui::px(top)),
                        size(gpui::px(till - from), gpui::px(thickness)),
                    ),
                    bg,
                )
                .corner_radii(corners),
            );
        };
        match band {
            None => piece(0., w, base.into(), window),
            Some((a, m, b)) => {
                piece(0., a, base.into(), window);
                // The gradient's stops are of the band's whole width: each
                // half is cut where the bar ends.
                let half = |from: f32, till: f32, c0: Hsla, c1: Hsla, window: &mut Window| {
                    let (f, t) = (from.max(0.), till.min(w));
                    if t <= f {
                        return;
                    }
                    let mix = |x: f32| {
                        let k = ((x - from) / (till - from)).clamp(0., 1.);
                        Hsla {
                            a: c0.a + (c1.a - c0.a) * k,
                            ..c0
                        }
                    };
                    piece(
                        f,
                        t,
                        gpui::linear_gradient(
                            90.,
                            gpui::linear_color_stop(mix(f), 0.),
                            gpui::linear_color_stop(mix(t), 1.),
                        ),
                        window,
                    );
                };
                half(a, m, base, middle, window);
                half(m, b, middle, base, window);
                piece(b, w, base.into(), window);
            }
        }
    }
}

/// `InfiniteRadialAnimationWidget` in the button: an arc going round.
fn paint_spinner(bounds: Bounds<gpui::Pixels>, time: f32, color: Hsla, window: &mut Window) {
    let size_px = f32::from(bounds.size.width);
    let cx = f32::from(bounds.origin.x) + size_px / 2.;
    let cy = f32::from(bounds.origin.y) + size_px / 2.;
    let r = size_px / 2. - lg(1.5);
    let start = time * std::f32::consts::TAU * 1.2;
    let sweep = std::f32::consts::PI * (1.1 + 0.4 * (time * 2.).sin());
    let points: Vec<(f32, f32)> = (0..=24)
        .map(|i| {
            let a = start + sweep * i as f32 / 24.;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    crate::vector::paint_strokes(
        &[points.as_slice()],
        crate::vector::Stroke::new(lg(2.)).cap(crate::vector::Cap::Round),
        gpui::Rgba::from(color),
        window,
    );
}

/// `StarParticles` (`RadialInside`): stars drifting out of the egg.
fn paint_particles(
    bounds: Bounds<gpui::Pixels>,
    time: f32,
    (left, right): (gpui::Rgba, gpui::Rgba),
    window: &mut Window,
) {
    let w = f32::from(bounds.size.width);
    let center = (
        f32::from(bounds.origin.x) + w / 2.,
        f32::from(bounds.origin.y) + lg(COCOON_LOGO_TOP + COCOON_LOGO / 2.),
    );
    let reach = lg(COCOON_LOGO / 2. + COCOON_LOGO_TOP * 1.2);
    for i in 0..COCOON_PARTICLES {
        // A fixed pseudo-random angle, speed, phase and size per star.
        let h = |k: u32| {
            let x = (i as u32)
                .wrapping_mul(2_654_435_761)
                .wrapping_add(k.wrapping_mul(40_503));
            ((x ^ (x >> 13)).wrapping_mul(1_274_126_177) % 10_000) as f32 / 10_000.
        };
        let angle = h(1) * std::f32::consts::TAU;
        let speed = 0.05 + h(2) * 0.1;
        let phase = (h(3) + time * speed) % 1.;
        let dist = lg(COCOON_LOGO * 0.3) + (reach - lg(COCOON_LOGO * 0.3)) * phase;
        let fade = (phase * 4.).min(1.) * (1. - phase);
        let t = h(4);
        let color = gpui::Rgba {
            r: left.r + (right.r - left.r) * t,
            g: left.g + (right.g - left.g) * t,
            b: left.b + (right.b - left.b) * t,
            a: fade,
        };
        let s = lg(1. + h(5) * 1.5);
        let (x, y) = (
            center.0 + dist * angle.cos(),
            center.1 + dist * angle.sin() * 0.8,
        );
        window.paint_quad(
            gpui::fill(
                Bounds::new(
                    point(gpui::px(x - s / 2.), gpui::px(y - s / 2.)),
                    size(gpui::px(s), gpui::px(s)),
                ),
                color,
            )
            .corner_radii(gpui::px(s / 2.)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_marks_replaced_words() {
        let composed = Composed {
            text: "Hello world".into(),
            entities: Vec::new(),
            diff: Some(tdr_data::ai_compose::Diff {
                text: "Hello world".into(),
                entities: vec![tdr_data::ai_compose::DiffEntity {
                    offset: 6,
                    length: 5,
                    kind: DiffKind::Replace("wrld".into()),
                }],
            }),
        };
        let good = Hsla::default();
        let (text, entities, tints) = diff_display(&composed, good, good);
        assert_eq!(text, "Hello wrldworld");
        assert_eq!(entities.len(), 2);
        assert_eq!(entities[0].range, 6..10);
        assert_eq!(entities[1].range, 10..15);
        assert_eq!(tints.len(), 2);
    }

    #[test]
    fn tabs_fill_or_cut() {
        scale::set(1.);
        let (w, full) = fit_tabs(&[50., 50.], 200.);
        assert_eq!(full, 200.);
        assert!(w[0] > 50.);
        let (_, full) = fit_tabs(&[80.; 6], 200.);
        assert!(full > 200.);
    }

    #[test]
    fn utf16_offsets() {
        assert_eq!(byte_at("aé😀b", 2), 3);
        assert_eq!(byte_at("aé😀b", 4), 7);
        assert_eq!(byte_at("ab", 10), 2);
    }
}
