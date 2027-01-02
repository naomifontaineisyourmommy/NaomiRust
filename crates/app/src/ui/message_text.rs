//! Message texts in the chat: their layouts (cached), selection, clicks on links,
//! code and spoilers, copying, and opening links (`HistoryInner`'s text handling,
//! `core/click_handler_types.cpp`, `Core::TryConvertUrlToLocal`).

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use gpui::{App, ClipboardItem, Context, Window};
use tdr_data::tdr_storage::PeerKey;

use super::MainView;
use crate::bridge::{Command, MessageItem};
use crate::rich_text::{
    ArticleColors, Hit, Layout, Link, Measured, TextColors, TextEntity, TextEvent, TextState, View,
};
use crate::toast::{Toast, ToastIcon};

/// A message of a chat.
pub(super) type TextKey = (PeerKey, i32);

/// Keep at most this many measured texts.
const CACHE_LIMIT: usize = 3000;
/// Above this many, texts not used for `CACHE_KEEP` are dropped (measured again
/// when scrolled back to: shaped glyphs take ~40 bytes a character).
const CACHE_SOFT_LIMIT: usize = 300;
const CACHE_KEEP: std::time::Duration = std::time::Duration::from_secs(30);

/// A layout's width, skip block (as bits), `flush_top` and what the reader
/// opened in it.
type LayoutKey = (u32, u32, u32, bool, View);

pub(super) struct RichEntry {
    text: String,
    entities: Vec<TextEntity>,
    scale: u32,
    measured: Rc<Measured>,
    /// The last layout: width, skip block and the lines.
    layout: Option<(LayoutKey, Rc<Layout>)>,
    used: Instant,
}

/// Selected text in one message.
#[derive(Clone, Debug)]
pub(super) struct TextSelection {
    key: TextKey,
    /// Where the drag started; a double click selects words around it.
    anchor: Range<usize>,
    range: Range<usize>,
    dragging: bool,
    words: bool,
}

/// A press on a link, a spoiler or a code block's header, acted on at release
/// over the same thing.
#[derive(Clone, Debug)]
pub(super) struct TextPress {
    key: TextKey,
    hit: Hit,
}

/// The text, from which to which width, and what it came to.
type Narrow = (Rc<Measured>, (u32, u32), f32);

#[derive(Default)]
pub(super) struct TextUi {
    /// How wide texts beside media that narrows them are (`narrow_width`).
    narrow: std::cell::RefCell<HashMap<TextKey, Narrow>>,
    pub(super) cache: std::cell::RefCell<HashMap<TextKey, RichEntry>>,
    selection: Option<TextSelection>,
    hover: Option<(TextKey, u16)>,
    pub(super) press: Option<TextPress>,
    /// Messages whose spoilers were clicked open (all of a text at once).
    pub(super) revealed: HashMap<TextKey, Instant>,
    /// Quotes and details opened or closed, tables moved sideways.
    pub(super) views: HashMap<TextKey, View>,
    /// The picture shown of a slideshow, by its paragraph; the one it came from.
    pub(super) slides: HashMap<(TextKey, usize), super::article::Slide>,
    /// Open this chat at the next frame (a resolved username; needs the window).
    pub(super) pending_open: Option<(PeerKey, Option<i32>)>,
    pub(super) toast: Option<Toast>,
    pub(super) menu: Option<super::menus::OpenMenu>,
    pub(super) code_hint: Option<super::menus::CodeHint>,
    /// The chat the revealed spoilers belong to.
    revealed_peer: Option<PeerKey>,
    /// The article photo the right button was pressed on, for the menu.
    pub(super) menu_photo: Option<(i32, tdr_data::media::PhotoRef)>,
    /// The press reaction on a link or code.
    ripple: Option<TextRipple>,
    /// Code just copied: its hint stays away until the mouse leaves that line.
    pub(super) code_suppressed: Option<(TextKey, gpui::Bounds<gpui::Pixels>)>,
    /// The field the open field menu acts on (`None`: the message field).
    pub(super) field_target: Option<gpui::Entity<crate::text_input::TextInput>>,
}

struct TextRipple {
    key: TextKey,
    rects: Vec<gpui::Bounds<gpui::Pixels>>,
    center: gpui::Point<gpui::Pixels>,
    start: Instant,
    released: Option<Instant>,
    mono: bool,
}

/// `defaultRippleAnimation`: spreads in 650 ms, fades in 200 ms once released.
const RIPPLE_SHOW_MS: f32 = 650.;
const RIPPLE_HIDE_MS: f32 = 200.;

fn ordered(a: usize, b: usize) -> Range<usize> {
    a.min(b)..a.max(b)
}

/// A t.me link that tdesktop opens inside (`TryConvertUrlToLocal`).
#[derive(Debug, PartialEq)]
enum LocalLink {
    Username {
        name: String,
        post: Option<i32>,
    },
    /// `t.me/c/<channel>/<post>`: a message of a channel or supergroup by its id.
    Channel {
        id: i64,
        post: Option<i32>,
    },
    /// `t.me/addemoji/<name>`, `t.me/addstickers/<name>`: a set's box.
    EmojiSet(String),
    /// `t.me/addstyle/<slug>`: an AI style's preview (`PreviewAiToneBox`).
    AiStyle(String),
    /// `t.me/nft/<slug>`: a collectible gift (`ResolveUniqueGift`).
    Gift(String),
}

/// `addstyle`'s or `nft`'s slug in its original case (`[a-zA-Z0-9._-]+`).
fn slug_of(url: &str, what: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    let at = if let Some(query) = lower
        .strip_prefix("tg://")
        .and_then(|rest| rest.strip_prefix(what))
        .and_then(|rest| rest.strip_prefix('/').unwrap_or(rest).strip_prefix('?'))
    {
        let offset = url.len() - query.len();
        let start = (query.match_indices("slug=").map(|(i, _)| i))
            .find(|i| *i == 0 || query.as_bytes()[i - 1] == b'&')?;
        start + offset + "slug=".len()
    } else {
        let marker = &format!("/{what}/");
        let rest = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))
            .unwrap_or(&lower);
        let rest = rest.strip_prefix("www.").unwrap_or(rest);
        if !["t.me", "telegram.me", "telegram.dog"]
            .iter()
            .any(|host| rest.starts_with(&format!("{host}{marker}")))
        {
            return None;
        }
        lower.find(marker)? + marker.len()
    };
    let slug: String = url[at..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    (!slug.is_empty()).then_some(slug)
}

fn is_username(s: &str) -> bool {
    s.len() >= 4
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
}

fn local_link(url: &str) -> Option<LocalLink> {
    if let Some(slug) = slug_of(url, "addstyle") {
        return Some(LocalLink::AiStyle(slug));
    }
    if let Some(slug) = slug_of(url, "nft") {
        return Some(LocalLink::Gift(slug));
    }
    let lower = url.to_ascii_lowercase();
    let set =
        (lower.strip_prefix("tg://addemoji?")).or_else(|| lower.strip_prefix("tg://addstickers?"));
    if let Some(query) = set {
        return query
            .split('&')
            .find_map(|pair| pair.strip_prefix("set="))
            .filter(|n| !n.is_empty())
            .map(|n| LocalLink::EmojiSet(n.to_string()));
    }
    if let Some(query) = lower.strip_prefix("tg://resolve?") {
        let mut name = None;
        let mut post = None;
        for pair in query.split('&') {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            match k {
                "domain" => name = Some(v.to_string()),
                "post" => post = v.parse().ok(),
                _ => {}
            }
        }
        return name
            .filter(|n| is_username(n))
            .map(|name| LocalLink::Username { name, post });
    }
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(&lower);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    if !matches!(host, "t.me" | "telegram.me" | "telegram.dog") {
        return None;
    }
    // The original case of the username (resolving ignores it anyway).
    let path = path.split(['?', '#']).next().unwrap_or("");
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        ["addemoji" | "addstickers", name, ..] => Some(LocalLink::EmojiSet(name.to_string())),
        ["c", id, post, ..] => Some(LocalLink::Channel {
            id: id.parse().ok()?,
            post: post.parse().ok(),
        }),
        [name, rest @ ..] if is_username(name) && !RESERVED.contains(name) => {
            Some(LocalLink::Username {
                name: name.to_string(),
                post: rest.first().and_then(|p| p.parse().ok()),
            })
        }
        _ => None,
    }
}

/// Paths of t.me that are not usernames.
const RESERVED: &[&str] = &[
    "joinchat",
    "addstickers",
    "addemoji",
    "addstyle",
    "nft",
    "addtheme",
    "addlist",
    "share",
    "proxy",
    "socks",
    "setlanguage",
    "login",
    "confirmphone",
    "invoice",
    "boost",
    "giftcode",
    "contact",
    "iv",
    "bg",
    "msg",
];

impl ArticleColors {
    /// `messageMarkdown` and its outgoing variant.
    pub(super) fn of(out: bool, p: &tdr_theme::Palette) -> Self {
        use super::c;
        let with = |color, alpha: f32| {
            let mut color = c(color);
            color.a *= alpha;
            color.into()
        };
        let (accent, primary) = if out {
            let bar = p.msg_out_reply_bar_color;
            (bar, (with(bar, 1.), with(p.msg_out_bg, 1.)))
        } else {
            let bg = with(p.active_button_bg, 1.);
            (p.window_active_text_fg, (bg, with(p.active_button_fg, 1.)))
        };
        let tints = [
            with(accent, 1.),
            with(p.history_peer2_name_fg, 1.),
            with(p.history_peer1_name_fg, 1.),
        ];
        if out {
            Self {
                cell: with(p.msg_out_reply_bar_color, 0.12),
                border: with(p.msg_out_reply_bar_color, 0.36),
                divider: with(p.msg_out_date_fg, 0.5),
                accent: with(accent, 1.),
                mark: with(p.msg_out_reply_bar_color, 0.12),
                done: (with(p.msg_file_out_bg, 1.), with(p.msg_out_bg, 1.)),
                tints,
                primary,
            }
        } else {
            Self {
                cell: with(p.window_bg_over, 1.),
                border: with(p.input_border_fg, 1.),
                divider: with(p.box_divider_bg, 1.),
                accent: with(accent, 1.),
                mark: with(p.msg_in_reply_bar_color, 0.12),
                done: (
                    with(p.msg_file_in_bg, 1.),
                    with(p.history_file_in_icon_fg, 1.),
                ),
                tints,
                primary,
            }
        }
    }
}

impl MainView {
    /// The measured text of a message (cached until its text or the scale changes).
    pub(super) fn rich_measured(
        &self,
        key: TextKey,
        text: &str,
        entities: &[TextEntity],
        window: &Window,
    ) -> Rc<Measured> {
        self.rich_measured_sized(key, text, entities, 13., window)
    }

    /// [`Self::rich_measured`] at another font size (selectable labels).
    pub(super) fn rich_measured_sized(
        &self,
        key: TextKey,
        text: &str,
        entities: &[TextEntity],
        size: f32,
        window: &Window,
    ) -> Rc<Measured> {
        let scale = window.scale_factor().to_bits();
        let mut cache = self.text_ui.cache.borrow_mut();
        if let Some(e) = cache.get_mut(&key)
            && e.scale == scale
            && e.text == text
            && e.entities == entities
        {
            e.used = Instant::now();
            return e.measured.clone();
        }
        if cache.len() > CACHE_LIMIT {
            cache.clear();
        }
        let rich = Rc::new(crate::rich_text::prepare(text, entities));
        let measured = Rc::new(Measured::with_size(rich, size, window));
        cache.insert(
            key,
            RichEntry {
                text: text.to_string(),
                entities: entities.to_vec(),
                scale,
                measured: measured.clone(),
                layout: None,
                used: Instant::now(),
            },
        );
        measured
    }

    /// [`Self::rich_measured_sized`] with lines `line` style pixels tall
    /// (`TextStyle::lineHeight`).
    pub(super) fn rich_measured_lined(
        &self,
        key: TextKey,
        text: &str,
        entities: &[TextEntity],
        (size, line): (f32, f32),
        window: &Window,
    ) -> Rc<Measured> {
        let measured = self.rich_measured_sized(key, text, entities, size, window);
        let extra = (crate::scale::lg(line) - crate::scale::font(size).height).max(0.);
        if measured.extra == extra {
            return measured;
        }
        let mut lined = Measured::clone(&measured);
        lined.extra = extra;
        let lined = Rc::new(lined);
        if let Some(e) = self.text_ui.cache.borrow_mut().get_mut(&key) {
            e.measured = lined.clone();
            e.layout = None;
        }
        lined
    }

    pub(super) fn rich_layout(
        &self,
        key: TextKey,
        measured: &Rc<Measured>,
        width: f32,
        skip: (f32, f32),
    ) -> Rc<Layout> {
        self.rich_layout_flush(key, measured, width, skip, false)
    }

    /// [`Self::rich_layout`] of a message: `flush_top` when nothing in the
    /// bubble is over the text (`Measured::layout_flush`).
    /// `Message::bubbleTextualWidth`: from `least` up to `full`, the narrowest the text
    /// can be with no more than six lines; `full` when it is a longer one.
    pub(super) fn narrow_width(
        &self,
        key: TextKey,
        measured: &Rc<Measured>,
        (least, full): (f32, f32),
    ) -> f32 {
        if least >= full {
            return full;
        }
        let mut cache = self.text_ui.narrow.borrow_mut();
        let size = (least.to_bits(), full.to_bits());
        if let Some((m, s, width)) = cache.get(&key)
            && Rc::ptr_eq(m, measured)
            && *s == size
        {
            return *width;
        }
        let view = View::default();
        let most = 6. * crate::scale::font(super::FONT_SIZE).height + 0.5;
        let fits = |w: f32| measured.layout_flush(w, (0., 0.), true, &view).height <= most;
        let width = if !fits(full) {
            full
        } else {
            let (mut left, mut right) = (least.ceil() as i32, full.ceil() as i32);
            while left < right {
                let middle = left + (right - left) / 2;
                if fits(middle as f32) {
                    right = middle;
                } else {
                    left = middle + 1;
                }
            }
            (right as f32).min(full)
        };
        if cache.len() > 200 {
            cache.clear();
        }
        cache.insert(key, (measured.clone(), size, width));
        width
    }

    pub(super) fn rich_layout_flush(
        &self,
        key: TextKey,
        measured: &Rc<Measured>,
        width: f32,
        skip: (f32, f32),
        flush_top: bool,
    ) -> Rc<Layout> {
        let view = self.text_ui.views.get(&key).cloned().unwrap_or_default();
        let size = (
            width.to_bits(),
            skip.0.to_bits(),
            skip.1.to_bits(),
            flush_top,
            view.clone(),
        );
        let mut cache = self.text_ui.cache.borrow_mut();
        if let Some(e) = cache.get_mut(&key)
            && Rc::ptr_eq(&e.measured, measured)
        {
            if let Some((s, layout)) = &e.layout
                && *s == size
            {
                return layout.clone();
            }
            let layout = Rc::new(measured.layout_flush(width, skip, flush_top, &view));
            e.layout = Some((size, layout.clone()));
            return layout;
        }
        Rc::new(measured.layout_flush(width, skip, flush_top, &view))
    }

    /// Drops the measured texts not used lately once there are many.
    pub(super) fn trim_text_cache(&self) {
        let mut cache = self.text_ui.cache.borrow_mut();
        if cache.len() > CACHE_SOFT_LIMIT {
            cache.retain(|_, e| e.used.elapsed() < CACHE_KEEP);
        }
    }

    /// `TextPalette` of a message (`inTextPalette` / `outTextPalette`) and its quote
    /// color: the outgoing bar color, or the (original) sender's name color.
    pub(super) fn text_colors(&self, item: &MessageItem, caption_only: bool) -> TextColors {
        let content_color = item
            .forwarded
            .as_ref()
            .and_then(|f| f.author.as_ref().map(|a| a.color))
            .unwrap_or(item.author.color);
        self.text_colors_of(item.out, content_color, caption_only)
    }

    pub(super) fn text_colors_of(
        &self,
        out: bool,
        content_color: u8,
        caption_only: bool,
    ) -> TextColors {
        let p = self.palette();
        let article = ArticleColors::of(out, p);
        // `SyntaxHighlightColors`.
        let syntax = [
            p.statistics_chart_line_lightblue,
            p.statistics_chart_line_red,
            p.statistics_chart_line_red,
            p.statistics_chart_line_orange,
            p.statistics_chart_line_red,
            p.statistics_chart_line_blue,
            p.statistics_chart_line_purple,
            p.statistics_chart_line_green,
        ];
        if out {
            TextColors {
                fg: if caption_only {
                    p.msg_out_date_fg
                } else {
                    p.history_text_out_fg
                },
                link: p.history_link_out_fg,
                mono: p.msg_out_mono_fg,
                select_bg: p.msg_out_bg_selected,
                select_fg: p.history_text_out_fg_selected,
                select_link: p.history_link_out_fg_selected,
                select_mono: p.msg_out_mono_fg_selected,
                spoiler: p.msg_out_date_fg,
                select_spoiler: p.msg_out_date_fg_selected,
                quote: p.msg_out_reply_bar_color,
                dark: self.dark,
                syntax,
                article,
                copy_hint: true,
                full_width_selection: true,
            }
        } else {
            TextColors {
                fg: if caption_only {
                    p.msg_in_date_fg
                } else {
                    p.history_text_in_fg
                },
                link: p.history_link_in_fg,
                mono: p.msg_in_mono_fg,
                select_bg: p.msg_in_bg_selected,
                select_fg: p.history_text_in_fg_selected,
                select_link: p.history_link_in_fg_selected,
                select_mono: p.msg_in_mono_fg_selected,
                spoiler: p.msg_in_date_fg,
                select_spoiler: p.msg_in_date_fg_selected,
                quote: super::name_color(p, content_color),
                dark: self.dark,
                syntax,
                article,
                copy_hint: true,
                full_width_selection: true,
            }
        }
    }

    pub(super) fn text_state(&self, key: TextKey) -> (TextState, bool) {
        let t = &self.text_ui;
        // Text and whole messages are never shown selected together.
        let selection = t
            .selection
            .as_ref()
            .filter(|s| s.key == key && !self.select.active());
        (
            TextState {
                selection: selection.map(|s| s.range.clone()),
                hovered_link: t.hover.filter(|(k, _)| *k == key).map(|(_, l)| l),
                pressed_link: t
                    .press
                    .as_ref()
                    .filter(|p| p.key == key)
                    .and_then(|p| p.hit.link),
                revealed: t.revealed.get(&key).copied(),
                shown_spoilers: None,
                tints: None,
                found: None,
                code_highlight: self.code_highlight(key),
                ripple: t.ripple.as_ref().filter(|r| r.key == key).map(|r| {
                    let t = (r.start.elapsed().as_secs_f32() * 1000. / RIPPLE_SHOW_MS).min(1.) - 1.;
                    crate::rich_text::PressRipple {
                        rects: r.rects.clone(),
                        center: r.center,
                        // easeOutQuint
                        shown: t * t * t * t * t + 1.,
                        opacity: r.released.map_or(1., |at| {
                            1. - (at.elapsed().as_secs_f32() * 1000. / RIPPLE_HIDE_MS).min(1.)
                        }),
                        mono: r.mono,
                    }
                }),
            },
            selection.is_some_and(|s| s.dragging),
        )
    }

    pub(super) fn on_text_event(
        &mut self,
        key: TextKey,
        layout: &Layout,
        event: TextEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let revealed = self.text_ui.revealed.contains_key(&key);
        match event {
            TextEvent::Down {
                hit,
                click_count,
                shift,
                position,
            } => {
                let hidden_spoiler = hit.spoiler && !revealed;
                // The press reaction: links, code and a code block's header.
                if !hidden_spoiler {
                    let rich = layout.rich();
                    let target = match (hit.pre_header, hit.link) {
                        (Some(q), _) => layout.pre_header_rect(q).map(|r| (vec![r], true)),
                        (None, Some(l)) => Some((
                            layout.link_rects(l),
                            matches!(rich.link(l), Some(Link::Code(_))),
                        )),
                        _ => None,
                    };
                    if let Some((rects, mono)) = target.filter(|(r, _)| !r.is_empty()) {
                        self.text_ui.ripple = Some(TextRipple {
                            key,
                            rects,
                            center: position,
                            start: Instant::now(),
                            released: None,
                            mono,
                        });
                    }
                }
                if hidden_spoiler
                    || hit.link.is_some()
                    || hit.pre_header.is_some()
                    || (hit.toggle.is_some() && !shift && click_count == 1)
                {
                    self.text_ui.press = Some(TextPress { key, hit });
                    cx.notify();
                    return;
                }
                let rich = layout.rich();
                let selection = match self.text_ui.selection.take() {
                    Some(s) if shift && s.key == key => TextSelection {
                        range: ordered(s.anchor.start, hit.index),
                        dragging: true,
                        ..s
                    },
                    // The third click takes the paragraph
                    // (`TextSelectType::Paragraphs`).
                    _ if click_count == 3 => {
                        let text = &rich.text;
                        let at = hit.index.min(text.len());
                        let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
                        let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
                        TextSelection {
                            key,
                            anchor: start..end,
                            range: start..end,
                            dragging: true,
                            words: true,
                        }
                    }
                    _ if click_count >= 2 => {
                        let word = rich.word_at(hit.index);
                        TextSelection {
                            key,
                            anchor: word.clone(),
                            range: word,
                            dragging: true,
                            words: true,
                        }
                    }
                    _ => TextSelection {
                        key,
                        anchor: hit.index..hit.index,
                        range: hit.index..hit.index,
                        dragging: true,
                        words: false,
                    },
                };
                self.text_ui.selection = Some(selection);
                cx.notify();
            }
            TextEvent::Move {
                hit,
                inside,
                pressed,
                origin,
            } => {
                let code = hit.code.filter(|_| inside && !pressed);
                let code_changed = self.code_hover(key, code, origin);
                let hover = if inside && !(hit.spoiler && !revealed) {
                    hit.link.map(|l| (key, l))
                } else {
                    None
                };
                let mut changed = code_changed;
                let mine = self.text_ui.hover.is_some_and(|(k, _)| k == key);
                if hover.is_some() || mine {
                    changed |= self.text_ui.hover != hover;
                    self.text_ui.hover = hover;
                }
                // A press on a link that moves becomes a selection.
                if pressed
                    && let Some(press) = &self.text_ui.press
                    && press.key == key
                    && press.hit.index != hit.index
                {
                    let from = press.hit.index;
                    self.text_ui.press = None;
                    self.release_ripple();
                    self.text_ui.selection = Some(TextSelection {
                        key,
                        anchor: from..from,
                        range: ordered(from, hit.index),
                        dragging: true,
                        words: false,
                    });
                    changed = true;
                }
                if let Some(s) = &mut self.text_ui.selection
                    && s.key == key
                    && s.dragging
                {
                    if pressed {
                        let range = if s.words {
                            let word = layout.rich().word_at(hit.index);
                            s.anchor.start.min(word.start)..s.anchor.end.max(word.end)
                        } else {
                            ordered(s.anchor.start, hit.index)
                        };
                        if range != s.range {
                            s.range = range;
                            changed = true;
                        }
                    } else {
                        s.dragging = false;
                        changed = true;
                    }
                }
                if changed {
                    cx.notify();
                }
            }
            TextEvent::Up { hit, inside } => {
                self.release_ripple();
                if let Some(press) = self.text_ui.press.take()
                    && press.key == key
                    && inside
                {
                    if press.hit.spoiler && !revealed {
                        if hit.spoiler {
                            self.text_ui.revealed.insert(key, Instant::now());
                        }
                    } else if let Some(quote) = press.hit.pre_header {
                        if hit.pre_header == Some(quote)
                            && let Some(code) = layout.rich().quote_code(quote)
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
                            self.show_toast("Code copied to clipboard.", Some(ToastIcon::Copy));
                        }
                    } else if let Some(link) = press.hit.link
                        && hit.link == Some(link)
                        && let Some(link) = layout.rich().link(link).cloned()
                    {
                        self.activate_link(key, link, &hit, layout, window, cx);
                    } else if let Some(id) = press.hit.toggle.filter(|t| hit.toggle == Some(*t)) {
                        self.toggle_text_part(key, id);
                    }
                }
                if let Some(s) = &mut self.text_ui.selection
                    && s.key == key
                {
                    s.dragging = false;
                    if s.range.is_empty() {
                        self.text_ui.selection = None;
                    }
                }
                cx.notify();
            }
            TextEvent::Context { hit, position } => {
                self.text_ui.press = None;
                self.open_message_menu(key, Some(&hit), Some(layout.rich()), position);
                cx.notify();
            }
            TextEvent::DownOutside => {
                if self
                    .text_ui
                    .selection
                    .as_ref()
                    .is_some_and(|s| s.key == key && !s.dragging)
                {
                    self.text_ui.selection = None;
                    cx.notify();
                }
            }
        }
    }

    /// Opens or closes a long quote or details (`toggleDetails`).
    fn toggle_text_part(&mut self, key: TextKey, id: u16) {
        let toggled = &mut self.text_ui.views.entry(key).or_default().toggled;
        match toggled.iter().position(|t| *t == id) {
            Some(at) => {
                toggled.remove(at);
            }
            None => toggled.push(id),
        }
        self.text_ui.selection = None;
        self.text_ui.hover = None;
    }

    /// A text is being selected with the mouse.
    pub(super) fn text_selecting(&self) -> bool {
        self.text_ui.selection.as_ref().is_some_and(|s| s.dragging)
    }

    /// The last layout of a message's text.
    pub(super) fn text_layout(&self, key: TextKey) -> Option<Rc<Layout>> {
        let cache = self.text_ui.cache.borrow();
        cache.get(&key)?.layout.as_ref().map(|(_, l)| l.clone())
    }

    /// The text selected now (its key), if any.
    pub(super) fn text_ui_selection_key(&self) -> Option<TextKey> {
        self.text_ui
            .selection
            .as_ref()
            .filter(|s| !s.range.is_empty())
            .map(|s| s.key)
    }

    pub(super) fn show_toast(&mut self, text: &str, icon: Option<ToastIcon>) {
        self.text_ui.toast = Some(Toast::new(text.to_string(), icon));
    }

    /// A wide toast of several lines (`windowArchiveToast`) for `duration_ms`.
    pub(super) fn show_long_toast(&mut self, text: &str, duration_ms: f32) {
        self.text_ui.toast = Some(Toast::wide(text.to_string(), duration_ms));
    }

    /// A wide toast whose `link` (a part of `text`) opens Telegram Premium
    /// (`ShowPremiumPromoToast`); `bold` parts are semibold.
    pub(super) fn show_premium_toast(
        &mut self,
        text: &str,
        bold: Option<std::ops::Range<usize>>,
        link: &str,
        duration_ms: f32,
    ) {
        let link = text.rfind(link).map(|at| at..at + link.len());
        let bold = bold.into_iter().collect();
        self.text_ui.toast = Some(Toast::rich(text.to_string(), bold, link, duration_ms));
    }

    /// Ctrl+C with selected message text. `false` when nothing is selected.
    pub(super) fn copy_selected_text(&mut self, cx: &mut App) -> bool {
        let Some(s) = &self.text_ui.selection else {
            return false;
        };
        if s.range.is_empty() {
            return false;
        }
        let cache = self.text_ui.cache.borrow();
        let Some(entry) = cache.get(&s.key) else {
            return false;
        };
        let tagged = entry.measured.rich.selected_tagged(s.range.clone());
        crate::clipboard::copy(tagged, cx);
        true
    }

    fn release_ripple(&mut self) {
        if let Some(r) = &mut self.text_ui.ripple {
            r.released.get_or_insert_with(Instant::now);
        }
    }

    /// Drops a ripple that has faded; true while one animates.
    pub(super) fn tick_ripple(&mut self) -> bool {
        if self.text_ui.ripple.as_ref().is_some_and(|r| {
            r.released
                .is_some_and(|t| t.elapsed().as_secs_f32() * 1000. >= RIPPLE_HIDE_MS)
        }) {
            self.text_ui.ripple = None;
        }
        self.text_ui.ripple.is_some()
    }

    /// The selected range of this message's text, if any.
    pub(super) fn text_selection_range(&self, key: TextKey) -> Option<Range<usize>> {
        self.text_ui
            .selection
            .as_ref()
            .filter(|s| s.key == key && !s.range.is_empty())
            .map(|s| s.range.clone())
    }

    /// A message's shown text ("Copy Text").
    /// A message's whole text with its tags (`TextForMimeData`).
    pub(super) fn message_text(&self, key: TextKey) -> Option<crate::clipboard::Tagged> {
        let cache = self.text_ui.cache.borrow();
        cache.get(&key).map(|e| {
            let rich = &e.measured.rich;
            rich.selected_tagged(0..rich.text.len())
        })
    }

    /// `Data::Session::hideShownSpoilers`: showing another chat hides every spoiler
    /// that was clicked open.
    pub(super) fn hide_spoilers_on_chat_change(&mut self) {
        if self.text_ui.revealed_peer != self.selected {
            self.text_ui.revealed_peer = self.selected;
            self.text_ui.revealed.clear();
        }
    }

    /// Esc: a selection goes first.
    pub(super) fn clear_text_selection(&mut self) -> bool {
        self.text_ui.selection.take().is_some()
    }

    pub(super) fn activate_link(
        &mut self,
        key: TextKey,
        link: Link,
        hit: &Hit,
        layout: &Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.info_link(key, &link, window, cx) {
            return;
        }
        let at = window.mouse_position();
        match link {
            Link::Code(code) => {
                cx.write_to_clipboard(ClipboardItem::new_string(code));
                self.show_toast("Text copied to clipboard.", Some(ToastIcon::Copy));
                // Copied: the hint goes until the mouse leaves this line (ours).
                self.dismiss_code_hint(key);
            }
            Link::Url(url) => self.open_url(&url, window, cx),
            Link::HiddenUrl(url) => self.open_hidden_url(&url, window, cx),
            // tdesktop opens the mail app; we show the menu the right button shows
            // (an intended difference).
            Link::Email(_) => self.open_message_menu(key, Some(hit), Some(layout.rich()), at),
            Link::Mention(username) => {
                let _ = self.commands.send(Command::OpenUsername {
                    username,
                    post: None,
                    mention: true,
                });
            }
            // `MentionNameClickHandler`.
            Link::MentionName(user) => self.show_peer_info(PeerKey::user(user), cx),
            Link::BotCommand(command) => {
                self.send_command_text(key.0, command, None);
            }
            Link::Date(date) => self.open_date_menu(date, at),
            Link::Button { button, .. } => {
                self.press_bot_button(key.0, key.1, &button.action, window, cx);
            }
            Link::Phone(phone) => self.open_phone_menu(phone, at),
            Link::BankCard(card) => self.open_card_menu(card, at),
            // Search by hashtag comes later.
            Link::Hashtag(_) | Link::Cashtag(_) => {}
        }
        cx.notify();
    }

    /// `HiddenUrlClickHandler::Open`: a link that doesn't show its address asks
    /// before it leaves for the browser (not with Ctrl held, and not at all
    /// with "Open links without warning").
    pub(super) fn open_hidden_url(
        &mut self,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if local_link(url).is_none()
            && !window.modifiers().control
            && !crate::app_settings::open_links_silently()
            && crate::links::hidden_asks(url)
        {
            self.layers.open_link = Some(url.to_string());
            self.layers.show_layer(super::layers::LayerBox::OpenLink);
            cx.notify();
        } else {
            self.open_url(url, window, cx);
        }
    }

    /// A link: t.me links open here (`TryConvertUrlToLocal`), the rest in the browser.
    pub(super) fn open_url(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        match local_link(url) {
            Some(LocalLink::Username { name, post }) => {
                let _ = self.commands.send(Command::OpenUsername {
                    username: name,
                    post,
                    mention: false,
                });
            }
            Some(LocalLink::Channel { id, post }) => {
                self.go_to_original(PeerKey::channel(id), post, window, cx);
            }
            Some(LocalLink::EmojiSet(name)) => {
                self.open_emoji_set_box(tdr_data::emoji_sets::SetRef::ShortName(name));
            }
            Some(LocalLink::AiStyle(slug)) => self.open_ai_tone_preview(slug),
            Some(LocalLink::Gift(slug)) => {
                let chat = self.selected.unwrap_or(PeerKey::user(0));
                self.ask_gift(slug, chat);
            }
            None if !crate::links::allowed(url) => {
                self.show_toast("Telegram can't open this link.", None);
                cx.notify();
            }
            None => {
                cx.open_url(&crate::links::with_scheme(url));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sticker_set_links() {
        for url in [
            "https://t.me/addstickers/Cats_by_bot",
            "tg://addstickers?set=Cats_by_bot",
            "t.me/addemoji/cats_by_bot",
        ] {
            let set = LocalLink::EmojiSet("cats_by_bot".into());
            assert_eq!(local_link(url), Some(set), "{url}");
        }
    }

    #[test]
    fn style_links_keep_their_case() {
        assert_eq!(
            local_link("https://t.me/addstyle/PirAte_1?x=1"),
            Some(LocalLink::AiStyle("PirAte_1".into()))
        );
        assert_eq!(
            local_link("tg://addstyle?slug=Zen.2&foo"),
            Some(LocalLink::AiStyle("Zen.2".into()))
        );
        assert_eq!(local_link("https://example.com/addstyle/x"), None);
        for url in [
            "https://t.me/nft/SwagBag-12?x",
            "tg://nft?slug=SwagBag-12&y=1",
        ] {
            assert_eq!(local_link(url), Some(LocalLink::Gift("SwagBag-12".into())));
        }
        assert_eq!(local_link("https://t.me/nft/"), None);
    }

    #[test]
    fn telegram_links_open_inside() {
        assert_eq!(
            local_link("https://t.me/durov"),
            Some(LocalLink::Username {
                name: "durov".into(),
                post: None
            })
        );
        assert_eq!(
            local_link("t.me/telegram/123?single"),
            Some(LocalLink::Username {
                name: "telegram".into(),
                post: Some(123)
            })
        );
        assert_eq!(
            local_link("https://t.me/c/1234567/89"),
            Some(LocalLink::Channel {
                id: 1234567,
                post: Some(89)
            })
        );
        assert_eq!(
            local_link("tg://resolve?domain=durov&post=5"),
            Some(LocalLink::Username {
                name: "durov".into(),
                post: Some(5)
            })
        );
        assert_eq!(local_link("https://t.me/joinchat/abc"), None);
        assert_eq!(local_link("https://t.me/+abcdef"), None);
        assert_eq!(local_link("https://example.com/durov"), None);
    }
}
