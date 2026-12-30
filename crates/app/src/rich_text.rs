//! Message text with formatting, laid out and drawn like tdesktop's `Ui::Text::String`
//! (`lib_ui/ui/text`): entities become styled spans, block quotes and code blocks
//! become paragraphs of their own (`BlockParser::ensureAtNewline`), lines wrap at
//! tdesktop's break points and every line is `lineHeight` tall. Drawn by our own
//! element, so selection, link clicks and spoilers work on the same geometry.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    App, Bounds, ContentMask, Corners, CursorStyle, Element, ElementId, FontStyle, FontWeight,
    GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId,
    LineLayout, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    SharedString, StrikethroughStyle, Style, TextRun, UnderlineStyle, Window, font, point, px,
    size,
};
use tdr_data::describe::BotButton;
use tdr_data::rich::{Block, BlockStyle, Frame, Marker, Object};
use tdr_theme::Color;

use crate::formula::Metrics;
use crate::scale;

mod article;
pub mod bidi;
pub(crate) use article::FORMULA_SCROLL;
pub use article::{ArticleColors, CARD_SEPARATOR, CARD_THUMB, CardLayout, Scroller};
use article::{Extra, Node, Tone};

const FONT_FAMILY: &str = "Open Sans";
const FONT_SIZE: f32 = 13.;

// chat_helpers.style: historyQuoteStyle and historyTextStyle's blockquote / pre.
const QUOTE_VERTICAL_SKIP: f32 = 4.;
const QUOTE_OUTLINE: f32 = 3.;
const QUOTE_RADIUS: f32 = 5.;
/// padding: left, top, right, bottom.
const BLOCKQUOTE_PADDING: [f32; 4] = [10., 2., 20., 2.];
const PRE_PADDING: [f32; 4] = [10., 2., 4., 2.];
const PRE_HEADER: f32 = 20.;
const PRE_HEADER_POSITION: (f32, f32) = (10., 2.);
/// `chat/mini_quote` at (4, 4) and `chat/mini_copy` at (4, 2) from the top right.
const BLOCKQUOTE_ICON_POSITION: (f32, f32) = (4., 4.);
const PRE_ICON_POSITION: (f32, f32) = (4., 2.);
/// Our code blocks say how to copy them on the right of the header (an intended
/// difference: tdesktop shows "copy" where the language goes and only an icon).
const PRE_COPY_HINT: &str = "click to copy";
/// Between the hint and the icon.
const PRE_COPY_HINT_SKIP: f32 = 4.;

// Articles (iv.style: messageMarkdown). Heading sizes and line heights.
const HEADINGS: [(f32, f32); 6] = [
    (19., 27.),
    (18., 26.),
    (17., 24.),
    (16., 23.),
    (15., 22.),
    (14., 21.),
];
const FOOTER: (f32, f32) = (12., 19.);
/// messageMarkdownList: markerWidth, markerSkip, bulletRadius.
const MARKER_WIDTH: f32 = 22.;
const MARKER_SKIP: f32 = 8.;
const BULLET_RADIUS: f32 = 2.;
/// `kQuoteCollapsedLines`.
const QUOTE_COLLAPSED_LINES: usize = 3;
/// A picture touching the bubble's name or the time under it
/// (`mediaInBubbleSkip`).
const MEDIA_IN_BUBBLE_SKIP: f32 = 5.;
/// A list task's circle (`defaultCheck`: diameter, thickness), the check in it
/// (`messageMarkdownTaskCheckIcon`).
const TASK_SIZE: f32 = 22.;
const TASK_THICKNESS: f32 = 2.;
const TASK_CHECK_POSITION: (f32, f32) = (4., 7.);
/// defaultMarkdownInlineButton.
const PILL_FONT: f32 = 12.;
const PILL_VERTICAL_PADDING: f32 = 2.;
const PILL_BG_OPACITY: f32 = 0.12;
const PILL_DISABLED_OPACITY: f32 = 0.55;

// Span flags (`TextBlockFlag`).
const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const UNDERLINE: u8 = 4;
const STRIKE: u8 = 8;
const MONO: u8 = 16;
const SPOILER: u8 = 32;
const MARK: u8 = 64;

/// An entity of the text, as a byte range of it.
#[derive(Debug, Clone, PartialEq)]
pub struct TextEntity {
    pub range: Range<usize>,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Bold,
    Italic,
    Underline,
    Strike,
    Spoiler,
    /// Inline code: a click copies it.
    Code,
    Pre(String),
    /// `collapsed`: three lines until it is clicked.
    Blockquote {
        collapsed: bool,
    },
    /// A link to this address (the text itself for plain links).
    Url(String),
    Email,
    Mention,
    MentionName(i64),
    Hashtag,
    Cashtag,
    BotCommand,
    Phone,
    BankCard,
    /// A date the server marked (`messageEntityFormattedDate`).
    Date(i32),
    /// A syntax color of code (1..=8, tdesktop's `Colorized` from libprisma).
    Syntax(u8),
    /// A custom emoji drawn in place of its text (its fallback emoji).
    CustomEmoji(i64),
    /// A block of an article (`tdr_data::rich`).
    Block(Block),
    /// What holds blocks of an article.
    Frame(Frame),
    /// `textMarked`.
    Marked,
    /// A formula over its [`tdr_data::rich::OBJECT`].
    Math(String),
    /// A button in an article's text; `link`: drawn as a link.
    Button {
        button: Box<BotButton>,
        link: bool,
    },
}

/// What a click on a span does (tdesktop's click handlers).
#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    Url(String),
    /// Its text may not be its address (`HiddenUrlClickHandler`).
    HiddenUrl(String),
    Email(String),
    /// `@username` without the `@`.
    Mention(String),
    MentionName(i64),
    Hashtag(String),
    Cashtag(String),
    BotCommand(String),
    Phone(String),
    BankCard(String),
    /// `MonospaceClickHandler`: copies the code.
    Code(String),
    Date(i32),
    /// `pill`: drawn as a button.
    Button {
        button: Box<BotButton>,
        pill: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
struct Span {
    range: Range<usize>,
    flags: u8,
    link: Option<u16>,
    /// Syntax color of code (0: none).
    color: u8,
}

#[derive(Debug, Clone, PartialEq)]
struct Quote {
    pre: bool,
    /// The code block's header: its language (may be empty).
    header: String,
    /// What the header copies.
    code: String,
    collapsed: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Paragraph {
    /// Without the line feed.
    range: Range<usize>,
    quote: Option<usize>,
    /// The block of an article it is in, and whether it starts it.
    block: Option<(Rc<Block>, bool)>,
}

impl Paragraph {
    /// Its font size and line height in style pixels (0: the font's own).
    fn font(&self, size: f32) -> (f32, f32) {
        match self.style() {
            Some(BlockStyle::Heading(level)) => HEADINGS[usize::from(level.clamp(&1, &6) - 1)],
            Some(BlockStyle::Footer) => FOOTER,
            _ => (size, 0.),
        }
    }

    fn style(&self) -> Option<&BlockStyle> {
        self.block.as_ref().map(|(b, _)| &b.style)
    }

    fn object(&self) -> Option<&Arc<Object>> {
        match self.style() {
            Some(BlockStyle::Object(object)) => Some(object),
            _ => None,
        }
    }

    fn marker(&self) -> Option<&Marker> {
        let (block, first) = self.block.as_ref()?;
        block.marker.as_ref().filter(|_| *first)
    }
}

/// A text prepared for layout (`Ui::Text::String` after `BlockParser`).
#[derive(Debug, Clone, PartialEq)]
pub struct Rich {
    pub text: String,
    spans: Vec<Span>,
    paragraphs: Vec<Paragraph>,
    quotes: Vec<Quote>,
    /// What holds the paragraphs of an article, by the frames' numbers.
    frames: Vec<(Range<usize>, Frame)>,
    links: Vec<Link>,
    pub has_spoilers: bool,
    /// The emoji, drawn as images (`emoji`).
    pub emoji: Vec<(Range<usize>, crate::emoji::Glyph)>,
}

fn is_quote(kind: &Kind) -> bool {
    matches!(kind, Kind::Pre(_) | Kind::Blockquote { .. })
}

fn link_of(kind: &Kind, text: &str) -> Option<Link> {
    Some(match kind {
        Kind::Url(url) if url != text || crate::links::shown_asks(url) => {
            Link::HiddenUrl(url.clone())
        }
        Kind::Url(url) => Link::Url(url.clone()),
        Kind::Email => Link::Email(text.into()),
        Kind::Mention => Link::Mention(text.trim_start_matches('@').into()),
        Kind::MentionName(id) => Link::MentionName(*id),
        Kind::Hashtag => Link::Hashtag(text.into()),
        Kind::Cashtag => Link::Cashtag(text.into()),
        Kind::BotCommand => Link::BotCommand(text.into()),
        Kind::Phone => Link::Phone(text.into()),
        Kind::BankCard => Link::BankCard(text.into()),
        // tdesktop makes single-line code clickable only (`isSingleLine`).
        Kind::Code if !text.trim().is_empty() && !text.trim().contains('\n') => {
            Link::Code(text.trim().into())
        }
        Kind::Date(date) => Link::Date(*date),
        Kind::Button { button, link } => Link::Button {
            button: button.clone(),
            pill: !link,
        },
        _ => return None,
    })
}

/// Turns the text and its entities into spans and paragraphs. Block quotes and code
/// blocks start and end on their own lines: a line feed is inserted where the text
/// has none (`ensureAtNewline`, `_newlineAwaited`).
pub fn prepare(text: &str, entities: &[TextEntity]) -> Rich {
    let mut valid: Vec<&TextEntity> = entities
        .iter()
        .filter(|e| {
            e.range.start < e.range.end
                && e.range.end <= text.len()
                && text.is_char_boundary(e.range.start)
                && text.is_char_boundary(e.range.end)
        })
        .collect();
    valid.sort_by_key(|e| (e.range.start, std::cmp::Reverse(e.range.end)));
    // Quotes do not nest, links do not overlap: the first one wins.
    let mut quotes_in: Vec<&TextEntity> = Vec::new();
    let mut links_in: Vec<(&TextEntity, Link)> = Vec::new();
    let mut styles: Vec<(&TextEntity, u8)> = Vec::new();
    let mut colors: Vec<(&TextEntity, u8)> = Vec::new();
    // Where formulas start, and their TeX.
    let mut math_in: Vec<(usize, &String)> = Vec::new();
    let mut blocks_in: Vec<(Range<usize>, Rc<Block>)> = Vec::new();
    let mut frames_in: Vec<(Range<usize>, Frame)> = Vec::new();
    let custom_in: Vec<(Range<usize>, i64)> = valid
        .iter()
        .filter_map(|e| match e.kind {
            Kind::CustomEmoji(id) => Some((e.range.clone(), id)),
            _ => None,
        })
        .collect();
    // Where each character of `text` lands in `out` (line feeds may be inserted).
    let mut moved: Vec<(usize, usize)> = Vec::new();
    for e in valid {
        if let Kind::Syntax(c) = e.kind {
            colors.push((e, c));
            continue;
        }
        if let Kind::Math(tex) = &e.kind {
            math_in.push((e.range.start, tex));
            continue;
        }
        if let Kind::Block(block) = &e.kind {
            blocks_in.push((e.range.clone(), Rc::new(block.clone())));
            continue;
        }
        if let Kind::Frame(frame) = &e.kind {
            frames_in.push((e.range.clone(), frame.clone()));
            continue;
        }
        if is_quote(&e.kind) {
            if quotes_in
                .last()
                .is_none_or(|q| q.range.end <= e.range.start)
            {
                quotes_in.push(e);
            }
            continue;
        }
        let flag = match e.kind {
            Kind::Bold => BOLD,
            Kind::Italic => ITALIC,
            Kind::Underline => UNDERLINE,
            Kind::Strike => STRIKE,
            Kind::Spoiler => SPOILER,
            Kind::Code => MONO,
            Kind::Marked => MARK,
            Kind::Button { link: false, .. } => BOLD,
            _ => 0,
        };
        if flag != 0 {
            styles.push((e, flag));
        }
        if let Some(link) = link_of(&e.kind, &text[e.range.clone()])
            && links_in
                .last()
                .is_none_or(|(l, _)| l.range.end <= e.range.start)
        {
            links_in.push((e, link));
        }
    }

    let mut out = String::with_capacity(text.len() + 4);
    let mut spans: Vec<Span> = Vec::new();
    let mut para_quotes: Vec<Option<usize>> = vec![None];
    let mut quotes: Vec<Quote> = Vec::new();
    let mut links: Vec<Link> = Vec::new();
    let mut link_ids: Vec<Option<u16>> = vec![None; links_in.len()];
    // The open quote: its index, where it ends in `text`, where it starts in `out`.
    let mut open: Option<(usize, usize, usize)> = None;
    let mut next_quote = 0;
    let mut awaited = false;

    fn push(
        out: &mut String,
        spans: &mut Vec<Span>,
        ch: char,
        (flags, link, color): (u8, Option<u16>, u8),
    ) {
        let start = out.len();
        out.push(ch);
        let end = out.len();
        match spans.last_mut() {
            Some(last)
                if last.flags == flags
                    && last.link == link
                    && last.color == color
                    && last.range.end == start =>
            {
                last.range.end = end;
            }
            _ => spans.push(Span {
                range: start..end,
                flags,
                link,
                color,
            }),
        }
    }
    let close = |out: &String,
                 quotes: &mut Vec<Quote>,
                 para_quotes: &mut Vec<Option<usize>>,
                 awaited: &mut bool,
                 (q, _, from): (usize, usize, usize)| {
        if quotes[q].pre {
            quotes[q].code = out[from..].trim_end_matches('\n').to_string();
        }
        if out.ends_with('\n') {
            *para_quotes.last_mut().unwrap() = None;
        } else {
            *awaited = true;
        }
    };

    let mut formulas: Vec<(Range<usize>, crate::emoji::Glyph)> = Vec::new();
    let mut chars = text.char_indices().peekable();
    loop {
        let i = chars.peek().map_or(text.len(), |(i, _)| *i);
        if let Some(o) = open
            && o.1 <= i
        {
            close(&out, &mut quotes, &mut para_quotes, &mut awaited, o);
            open = None;
        }
        let Some((i, ch)) = chars.next() else { break };
        if let Some(q) = quotes_in.get(next_quote).filter(|q| q.range.start == i) {
            next_quote += 1;
            awaited = false;
            if !out.is_empty() && !out.ends_with('\n') {
                push(&mut out, &mut spans, '\n', (0, None, 0));
                para_quotes.push(None);
            }
            let (pre, header) = match &q.kind {
                Kind::Pre(language) => (true, language.clone()),
                _ => (false, String::new()),
            };
            quotes.push(Quote {
                pre,
                header,
                code: String::new(),
                collapsed: matches!(q.kind, Kind::Blockquote { collapsed: true }),
            });
            *para_quotes.last_mut().unwrap() = Some(quotes.len() - 1);
            open = Some((quotes.len() - 1, q.range.end, out.len()));
        }
        if awaited {
            awaited = false;
            if ch != '\n' {
                push(&mut out, &mut spans, '\n', (0, None, 0));
                para_quotes.push(None);
            }
        }
        let mut flags = if open.is_some_and(|(q, _, _)| quotes[q].pre) {
            MONO
        } else {
            0
        };
        for (e, flag) in &styles {
            if e.range.start <= i && i < e.range.end {
                flags |= flag;
            }
        }
        let mut link = None;
        for (k, (e, l)) in links_in.iter().enumerate() {
            if e.range.start <= i && i < e.range.end {
                let id = *link_ids[k].get_or_insert_with(|| {
                    links.push(l.clone());
                    (links.len() - 1) as u16
                });
                link = Some(id);
                break;
            }
        }
        if !custom_in.is_empty() || !blocks_in.is_empty() {
            moved.push((i, out.len()));
        }
        if ch == '\n' {
            push(&mut out, &mut spans, '\n', (0, None, 0));
            para_quotes.push(open.map(|(q, _, _)| q));
        } else {
            let color = colors
                .iter()
                .find(|(e, _)| e.range.start <= i && i < e.range.end)
                .map_or(0, |(_, c)| *c);
            let start = out.len();
            let formula = math_in.iter().find(|(at, _)| *at == i);
            match formula {
                // One with an error shows its source.
                Some((_, tex))
                    if crate::formula::inline(crate::formula::id(tex), 13.).is_none() =>
                {
                    for ch in tex.chars().map(|c| if c == '\n' { ' ' } else { c }) {
                        push(&mut out, &mut spans, ch, (flags, link, color));
                    }
                }
                _ => push(&mut out, &mut spans, ch, (flags, link, color)),
            }
            if let Some((_, tex)) = formula
                && out[start..].starts_with(tdr_data::rich::OBJECT)
            {
                let glyph = crate::emoji::Glyph::Formula(crate::formula::id(tex));
                formulas.push((start..out.len(), glyph));
            }
        }
    }

    let mut paragraphs = Vec::with_capacity(para_quotes.len());
    let mut start = 0;
    for (k, line) in out.split('\n').enumerate() {
        paragraphs.push(Paragraph {
            range: start..start + line.len(),
            quote: para_quotes.get(k).copied().flatten(),
            block: None,
        });
        start += line.len() + 1;
    }
    let has_spoilers = spans.iter().any(|s| s.flags & SPOILER != 0);
    let to_out = |i: usize| -> usize {
        match moved.binary_search_by_key(&i, |m| m.0) {
            Ok(k) => moved[k].1,
            Err(_) => out.len(),
        }
    };
    let mut at = 0;
    for (range, block) in &blocks_in {
        let (from, till) = (to_out(range.start), to_out(range.end));
        while let Some(p) = paragraphs.get_mut(at).filter(|p| p.range.start <= till) {
            if p.range.start >= from {
                p.block = Some((block.clone(), p.range.start == from));
            }
            at += 1;
        }
    }
    let mut frames: Vec<(Range<usize>, Frame)> = (frames_in.into_iter())
        .map(|(r, frame)| (to_out(r.start)..to_out(r.end), frame))
        .collect();
    frames.sort_by_key(|(_, frame)| frame.id);
    let custom: Vec<(Range<usize>, i64)> = custom_in
        .iter()
        .map(|(r, id)| (to_out(r.start)..to_out(r.end), *id))
        .filter(|(r, _)| {
            r.start < r.end && out.is_char_boundary(r.start) && out.is_char_boundary(r.end)
        })
        .collect();
    let mut emoji = crate::emoji::with_custom(crate::emoji::find_all(&out), &custom);
    if !formulas.is_empty() {
        emoji.extend(formulas);
        emoji.sort_by_key(|(r, _)| r.start);
    }
    Rich {
        text: out,
        spans,
        paragraphs,
        quotes,
        frames,
        links,
        has_spoilers,
        emoji,
    }
}

impl Rich {
    /// An article (`tdr_data::rich::article`): blocks across the whole width.
    fn is_article(&self) -> bool {
        self.paragraphs.iter().any(|p| p.block.is_some())
    }

    /// Copied text has the lists' markers, not the objects' characters.
    fn copied(&self, start: usize, end: usize, tags: &mut [(Range<usize>, String)]) -> String {
        // (where in the part, how many bytes go away, what comes instead)
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        let formulas = |edits: &mut Vec<(usize, usize, String)>, part: Range<usize>| {
            for (r, glyph) in &self.emoji {
                if let crate::emoji::Glyph::Formula(id) = glyph
                    && r.start >= part.start.max(start)
                    && r.end <= part.end.min(end)
                {
                    let source = crate::formula::source(*id).to_string();
                    edits.push((r.start - start, r.len(), source));
                }
            }
        };
        for p in &self.paragraphs {
            if p.range.start < start || p.range.start >= end {
                formulas(&mut edits, p.range.clone());
                continue;
            }
            if let Some(Object::Formula(tex)) = p.object().map(|o| o.as_ref()) {
                edits.push((p.range.start - start, p.range.len(), tex.clone()));
            } else if p.object().is_some_and(|o| **o == Object::Blank) {
                edits.push((
                    p.range.start - start,
                    p.range.end - p.range.start,
                    String::new(),
                ));
            } else if p.object().is_some() {
                let len = (p.range.end + 1).min(end) - p.range.start;
                edits.push((p.range.start - start, len, String::new()));
            } else if let Some(marker) = p.marker() {
                let marker = match marker {
                    Marker::Bullet => "• ".to_string(),
                    Marker::Number(n) => format!("{n} "),
                    Marker::Task(true) => "☑ ".to_string(),
                    Marker::Task(false) => "☐ ".to_string(),
                };
                edits.push((p.range.start - start, 0, marker));
            }
            if p.object().is_none() {
                formulas(&mut edits, p.range.clone());
            }
        }
        let part = &self.text[start..end];
        let mut out = String::with_capacity(part.len());
        let mut at = 0;
        for (from, len, insert) in &edits {
            out.push_str(&part[at..*from]);
            out.push_str(insert);
            at = from + len;
        }
        out.push_str(&part[at..]);
        for (range, _) in tags {
            // A tag starts after its paragraph's marker.
            let shift = |i: usize, after: bool| {
                let mut to = i;
                for (from, len, insert) in &edits {
                    if *from < i || (after && *from == i) {
                        to = to + insert.len() - (*len).min(i - from);
                    }
                }
                to
            };
            *range = shift(range.start, true)..shift(range.end, false);
        }
        out
    }

    pub fn link(&self, id: u16) -> Option<&Link> {
        self.links.get(id as usize)
    }

    /// The button a link is drawn as.
    fn pill(&self, id: u16) -> Option<&BotButton> {
        match self.link(id)? {
            Link::Button { button, pill: true } => Some(button),
            _ => None,
        }
    }

    /// The code a code block's header copies.
    pub fn quote_code(&self, quote: usize) -> Option<&str> {
        self.quotes.get(quote).map(|q| q.code.as_str())
    }

    /// Whether the spoiler at `index` (its run of spoiler characters) touches
    /// `shown`.
    fn spoiler_shown(&self, index: usize, shown: Option<&Range<usize>>) -> bool {
        let Some(shown) = shown else {
            return false;
        };
        let k = self.spans.partition_point(|s| s.range.end <= index);
        let is_spoiler = |k: usize| self.spans.get(k).is_some_and(|s| s.flags & SPOILER != 0);
        if !is_spoiler(k) {
            return false;
        }
        let (mut first, mut last) = (k, k);
        while first > 0
            && is_spoiler(first - 1)
            && self.spans[first - 1].range.end == self.spans[first].range.start
        {
            first -= 1;
        }
        while is_spoiler(last + 1) && self.spans[last].range.end == self.spans[last + 1].range.start
        {
            last += 1;
        }
        let (start, end) = (self.spans[first].range.start, self.spans[last].range.end);
        shown.start <= end && start <= shown.end
    }

    fn span_at(&self, index: usize) -> Option<&Span> {
        let k = self.spans.partition_point(|s| s.range.end <= index);
        self.spans.get(k).filter(|s| s.range.start <= index)
    }

    /// The selected text with tdesktop's tags (`toTextForMimeData` and
    /// `ConvertEntitiesToTextTags`): formatting, text links, quotes, code
    /// blocks and custom emoji, for the clipboard.
    pub fn selected_tagged(&self, range: Range<usize>) -> crate::clipboard::Tagged {
        let start = floor_boundary(&self.text, range.start.min(self.text.len()));
        let end = floor_boundary(&self.text, range.end.min(self.text.len()));
        let mut singles: Vec<(Range<usize>, String)> = Vec::new();
        let mut add = |r: Range<usize>, tag: String| {
            let (s, e) = (r.start.max(start), r.end.min(end));
            if s < e {
                singles.push((s - start..e - start, tag));
            }
        };
        let in_pre = |i: usize| {
            let k = self.paragraphs.partition_point(|p| p.range.end < i);
            self.paragraphs
                .get(k)
                .and_then(|p| p.quote)
                .is_some_and(|q| self.quotes[q].pre)
        };
        for span in &self.spans {
            for (flag, tag) in [
                (BOLD, "**"),
                (ITALIC, "__"),
                (UNDERLINE, "^^"),
                (STRIKE, "~~"),
                (SPOILER, "||"),
                (MONO, "`"),
            ] {
                if span.flags & flag != 0 && !(flag == MONO && in_pre(span.range.start)) {
                    add(span.range.clone(), tag.to_string());
                }
            }
            // Text links (`CustomUrl`); plain addresses are found again.
            if let Some(Link::Url(url) | Link::HiddenUrl(url)) =
                span.link.and_then(|id| self.link(id))
                && self.text.get(span.range.clone()) != Some(url.as_str())
            {
                add(span.range.clone(), url.clone());
            }
        }
        // Quotes and code blocks over their paragraphs.
        let mut k = 0;
        while k < self.paragraphs.len() {
            let Some(q) = self.paragraphs[k].quote else {
                k += 1;
                continue;
            };
            let from = self.paragraphs[k].range.start;
            let mut till = self.paragraphs[k].range.end;
            while self
                .paragraphs
                .get(k + 1)
                .is_some_and(|p| p.quote == Some(q))
            {
                k += 1;
                till = self.paragraphs[k].range.end;
            }
            let quote = &self.quotes[q];
            let tag = match (quote.pre, quote.header.as_str()) {
                (true, "") => "```".to_string(),
                (true, language)
                    if language
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '+') =>
                {
                    format!("```{language}")
                }
                (true, _) => "```".to_string(),
                (false, _) => ">".to_string(),
            };
            add(from..till, tag);
            k += 1;
        }
        for (r, glyph) in &self.emoji {
            if let crate::emoji::Glyph::Custom(id) = glyph {
                add(r.clone(), crate::clipboard::custom_emoji_link(*id));
            }
        }
        let text = if self.is_article() && start < end {
            let text = self.copied(start, end, &mut singles);
            singles.retain(|(r, _)| r.start < r.end);
            text
        } else {
            self.text[start..end].to_string()
        };
        crate::clipboard::Tagged {
            text,
            tags: crate::clipboard::combine(&singles),
        }
    }

    /// The word around `index` (a double click selects it).
    pub fn word_at(&self, index: usize) -> Range<usize> {
        use unicode_segmentation::UnicodeSegmentation;
        for (start, word) in self.text.split_word_bound_indices() {
            let end = start + word.len();
            if index < end || end == self.text.len() {
                if word.trim().is_empty() && word.contains('\n') {
                    return index..index;
                }
                return start..end;
            }
        }
        index..index
    }
}

fn floor_boundary(text: &str, mut i: usize) -> usize {
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// The monospace family tdesktop picks on Windows (`ManualMonospaceFont`).
pub fn mono_family(window: &Window) -> SharedString {
    static FAMILY: std::sync::OnceLock<SharedString> = std::sync::OnceLock::new();
    FAMILY
        .get_or_init(|| {
            let names = window.text_system().all_font_names();
            [
                "Cascadia Mono",
                "Consolas",
                "Liberation Mono",
                "Menlo",
                "Courier",
            ]
            .into_iter()
            .find(|f| names.iter().any(|n| n == f))
            .unwrap_or("Consolas")
            .into()
        })
        .clone()
}

fn run_font(flags: u8, mono: &SharedString) -> gpui::Font {
    if flags & MONO != 0 {
        return font(mono.clone());
    }
    let mut f = font(FONT_FAMILY);
    if flags & BOLD != 0 {
        f.weight = FontWeight::SEMIBOLD;
    }
    if flags & ITALIC != 0 {
        f.style = FontStyle::Italic;
    }
    f
}

fn quote_padding(quote: &Quote) -> [f32; 4] {
    // `String::quotePadding`: the style's padding plus the header and the skips.
    let [l, t, r, b] = if quote.pre {
        PRE_PADDING
    } else {
        BLOCKQUOTE_PADDING
    };
    let header = if quote.pre { PRE_HEADER } else { 0. };
    [
        scale::lg(l),
        scale::lg(t) + scale::lg(header) + scale::lg(QUOTE_VERTICAL_SKIP),
        scale::lg(r),
        scale::lg(b) + scale::lg(QUOTE_VERTICAL_SKIP),
    ]
}

/// Icon sizes in style pixels (`chat/mini_quote` 16x12, `chat/mini_copy` 16x16).
fn quote_icon_size(pre: bool) -> (f32, f32) {
    if pre { (16., 16.) } else { (16., 12.) }
}

/// `String::quoteMinWidth`: room for the header, the copy hint and the icon.
fn quote_min_width(quote: &Quote, mono_header_width: f32, hint_width: f32) -> f32 {
    let [l, _, r, _] = if quote.pre {
        PRE_PADDING
    } else {
        BLOCKQUOTE_PADDING
    };
    let (iw, ih) = quote_icon_size(quote.pre);
    let position = if quote.pre {
        PRE_ICON_POSITION
    } else {
        BLOCKQUOTE_ICON_POSITION
    };
    let header = if quote.pre { PRE_HEADER } else { 0. };
    let iconsize = scale::lg(iw + position.0).max(scale::lg(ih + position.1));
    let corner = scale::lg(header)
        .max(scale::lg(QUOTE_RADIUS))
        .max(scale::lg(QUOTE_OUTLINE))
        .max(iconsize);
    let top = scale::lg(l)
        + if quote.pre && mono_header_width > 0. {
            mono_header_width + scale::lg(PRE_HEADER_POSITION.0)
        } else {
            0.
        }
        + if quote.pre {
            hint_width + scale::lg(PRE_COPY_HINT_SKIP)
        } else {
            0.
        }
        + scale::lg(r).max(scale::lg(position.0) + scale::lg(iw));
    top.max(2. * corner)
}

/// A paragraph shaped as one line: widths and positions for wrapping and hit tests.
#[derive(Clone)]
struct ShapedParagraph {
    layout: Arc<LineLayout>,
    /// Allowed line starts (byte offsets in the paragraph), ascending, with its end.
    breaks: Vec<usize>,
    /// Some of it is read from right to left.
    bidi: bool,
    /// All of it is: its lines start at the right.
    rtl: bool,
    /// Bytes before the text in `layout` ([`bidi::MARK`]).
    lead: usize,
    /// Where formulas stand, and their sizes.
    formulas: Vec<(usize, Metrics)>,
}

impl ShapedParagraph {
    /// How much a line with this part of the text needs over and under the
    /// usual one (`font`'s ascent and descent) for its formulas.
    fn formula_room(&self, part: &Range<usize>, (ascent, descent): (f32, f32)) -> (f32, f32) {
        (self.formulas.iter())
            .filter(|(at, _)| part.contains(at))
            .fold((0., 0.), |(over, under), (_, m)| {
                (
                    (m.ascent - ascent).ceil().max(over),
                    (m.descent - descent).ceil().max(under),
                )
            })
    }

    /// Shapes `display`, what is drawn for `text`. `rtl`: the page is read
    /// from right to left, else the text's first letter decides.
    fn new(
        text: &str,
        mut display: String,
        size: Pixels,
        runs: &mut [TextRun],
        rtl: bool,
        formulas: Vec<(usize, Metrics)>,
        window: &Window,
    ) -> Self {
        let rtl = rtl || bidi::is_rtl(text);
        let mut lead = 0;
        if rtl && let Some(first) = runs.first_mut() {
            lead = bidi::MARK.len();
            first.len += lead;
            display.insert_str(0, bidi::MARK);
        }
        let mut layout = (window.text_system()).layout_line(&display, size, runs, None);
        if !formulas.is_empty() {
            let wide: Vec<(usize, Pixels)> = (formulas.iter())
                .map(|(at, m)| (at + lead, px(m.width)))
                .collect();
            let mut wider = LineLayout::clone(&layout);
            wider.set_advances(&wide);
            layout = Arc::new(wider);
        }
        let mut breaks = break_points(text);
        if !formulas.is_empty() {
            // A formula stays with the punctuation beside it.
            let object = tdr_data::rich::OBJECT;
            breaks.retain(|&b| {
                let before = text[..b].chars().next_back();
                b == text.len()
                    || before.is_some_and(char::is_whitespace)
                    || !(before == Some(object) || text[b..].starts_with(object))
            });
        }
        Self {
            layout,
            breaks,
            formulas,
            bidi: rtl || bidi::has_rtl(text),
            rtl,
            lead,
        }
    }

    /// The longest part that doesn't break.
    fn widest_word(&self) -> f32 {
        let mut start = 0;
        let mut widest: f32 = 0.;
        for &b in &self.breaks {
            widest = widest.max(self.x(b) - self.x(start));
            start = b;
        }
        widest
    }

    fn x(&self, index: usize) -> f32 {
        if self.bidi {
            return f32::from(self.layout.width_before(index + self.lead));
        }
        f32::from(self.layout.x_for_index(index))
    }
}

/// What the reader changed in a text: collapsed quotes and details opened or
/// closed (by the quote's or the frame's number), tables moved sideways.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub toggled: Vec<u16>,
    pub scroll: Vec<(u16, f32)>,
}

/// The text measured once (fonts and break points); laid out at any width.
#[derive(Clone)]
pub struct Measured {
    pub rich: Rc<Rich>,
    /// The font size in style pixels (13 for messages; labels choose theirs).
    size: f32,
    /// Logical pixels added to every line, the text centered in it (a
    /// style's `lineHeight` taller than its font).
    pub extra: f32,
    paragraphs: Vec<ShapedParagraph>,
    /// Natural width of each paragraph (trailing spaces left out).
    natural: Vec<f32>,
    /// `quote->maxWidth`: the widest paragraph of each quote plus its minimum width.
    quote_max: Vec<f32>,
    quote_min: Vec<f32>,
    article: bool,
    /// An article read from right to left: its lists and details are mirrored.
    rtl: bool,
    /// Where each paragraph's text starts (its lists' markers).
    indents: Vec<f32>,
    frame_indents: Vec<f32>,
    /// An article's blocks.
    nodes: Vec<Node>,
    /// The texts of related articles, by their paragraphs.
    cards: std::collections::HashMap<usize, article::Card>,
}

/// GPUI 0.2.2's `layout_line` keeps the font of the previous run while color,
/// underline and strikethrough stay the same (it checks the font only when the
/// decoration changes): a bold word after regular text of the same color would be
/// shaped regular. A run whose font differs gets an unnoticeably different alpha.
pub fn separate_fonts(runs: &mut [TextRun]) {
    for k in 1..runs.len() {
        let (before, after) = runs.split_at_mut(k);
        let (prev, run) = (&before[k - 1], &mut after[0]);
        if prev.font != run.font
            && prev.color == run.color
            && prev.underline == run.underline
            && prev.strikethrough == run.strikethrough
        {
            run.color.a = if run.color.a > 0.5 {
                run.color.a - 1. / 512.
            } else {
                run.color.a + 1. / 512.
            };
        }
    }
}

fn runs_for(rich: &Rich, range: Range<usize>, mono: &SharedString) -> Vec<TextRun> {
    let mut runs = Vec::new();
    let mut k = rich.spans.partition_point(|s| s.range.end <= range.start);
    let mut at = range.start;
    while at < range.end {
        let (end, flags) = match rich.spans.get(k) {
            Some(s) if s.range.start <= at => (s.range.end.min(range.end), s.flags),
            _ => (range.end, 0),
        };
        runs.push(TextRun {
            len: end - at,
            font: run_font(flags, mono),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
        at = end;
        k += 1;
    }
    separate_fonts(&mut runs);
    runs
}

fn trim_end(text: &str, start: usize, mut end: usize) -> usize {
    while end > start {
        let ch = text[..end].chars().next_back().unwrap();
        if ch == ' ' || ch == '\t' || ch == '\u{3000}' {
            end -= ch.len_utf8();
        } else {
            break;
        }
    }
    end
}

/// tdesktop's break points: Unicode line breaks, except after '/' or '.' in the
/// middle of a word (`WordParser::isLineBreak`), never at a no-break space.
fn break_points(text: &str) -> Vec<usize> {
    unicode_linebreak::linebreaks(text)
        .filter(|(i, _)| {
            *i == text.len() || {
                let prev = text[..*i].chars().next_back();
                !matches!(prev, Some('/') | Some('.'))
            }
        })
        .map(|(i, _)| i)
        .collect()
}

/// The formulas of a paragraph at a text's size (logical pixels).
fn formulas_in(rich: &Rich, range: &Range<usize>, size: f32) -> Vec<(usize, Metrics)> {
    (rich.emoji.iter())
        .filter(|(r, _)| range.contains(&r.start))
        .filter_map(|(r, glyph)| match glyph {
            crate::emoji::Glyph::Formula(id) => {
                let metrics = crate::formula::inline(*id, size).unwrap_or_default();
                Some((r.start - range.start, metrics))
            }
            _ => None,
        })
        .collect()
}

impl Measured {
    pub fn new(rich: Rc<Rich>, window: &Window) -> Self {
        Self::with_size(rich, FONT_SIZE, window)
    }

    /// Shaped at `font_size` style pixels (`FlatLabel`s with their own font).
    pub fn with_size(rich: Rc<Rich>, font_size: f32, window: &Window) -> Self {
        let mono = mono_family(window);
        let size = scale::font(font_size).size;
        let text_system = window.text_system();
        let mut paragraphs = Vec::with_capacity(rich.paragraphs.len());
        let mut natural = Vec::with_capacity(rich.paragraphs.len());
        let mut indents = Vec::with_capacity(rich.paragraphs.len());
        let marker_width = |marker: Option<&Marker>| match marker {
            Some(Marker::Number(n)) => {
                f32::from(shape_marker(n, size, gpui::black(), window).width)
            }
            _ => 0.,
        };
        let rtl = (rich.paragraphs.iter()).any(|p| p.block.as_ref().is_some_and(|(b, _)| b.rtl));
        for p in &rich.paragraphs {
            let text = &rich.text[p.range.clone()];
            let size = scale::font(p.font(font_size).0).size;
            let depth = p.block.as_ref().map_or(0, |(b, _)| b.depth);
            indents.push(article::indent(depth, marker_width(p.marker())));
            let runs = runs_for(&rich, p.range.clone(), &mono);
            let (display, mut runs) =
                crate::emoji::shape_text(text, p.range.start, &rich.emoji, runs, size);
            // Code goes from left to right in any page.
            let rtl = rtl && p.quote.is_none();
            let formulas = formulas_in(&rich, &p.range, f32::from(size));
            let shaped =
                ShapedParagraph::new(text, display, size, &mut runs, rtl, formulas, window);
            let own = match p.object() {
                Some(object) => crate::ui::article::natural_width(object, window),
                None => shaped.x(trim_end(text, 0, text.len())),
            };
            natural.push(own);
            paragraphs.push(shaped);
        }
        let mono_font = font(mono.clone());
        let mono_header_widths: Vec<f32> = rich
            .quotes
            .iter()
            .map(|q| {
                if !q.pre {
                    return 0.;
                }
                let run = TextRun {
                    len: q.header.len(),
                    font: mono_font.clone(),
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                if q.header.is_empty() {
                    return 0.;
                }
                f32::from(text_system.layout_line(&q.header, size, &[run], None).width)
            })
            .collect();
        let hint_width = {
            let run = TextRun {
                len: PRE_COPY_HINT.len(),
                font: mono_font.clone(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            f32::from(
                text_system
                    .layout_line(PRE_COPY_HINT, size, &[run], None)
                    .width,
            )
            .ceil()
        };
        let quote_min: Vec<f32> = rich
            .quotes
            .iter()
            .zip(&mono_header_widths)
            .map(|(q, w)| quote_min_width(q, *w, hint_width))
            .collect();
        let mut quote_max = quote_min.clone();
        for (p, w) in rich.paragraphs.iter().zip(&natural) {
            if let Some(q) = p.quote {
                quote_max[q] = quote_max[q].max(quote_min[q] + w);
            }
        }
        let frame_indents = (rich.frames.iter())
            .map(|(_, f)| article::indent(f.depth, marker_width(f.marker.as_ref())))
            .collect();
        let article = rich.is_article();
        let nodes = if article {
            let starts: Vec<usize> = rich.paragraphs.iter().map(|p| p.range.start).collect();
            article::tree(&starts, &rich.frames)
        } else {
            Vec::new()
        };
        let cards = (rich.paragraphs.iter().enumerate())
            .filter_map(|(k, p)| match p.object().map(|o| o.as_ref()) {
                Some(Object::Related(card)) => Some((k, article::Card::new(card, window))),
                _ => None,
            })
            .collect();
        Self {
            article,
            rtl,
            cards,
            indents,
            frame_indents,
            nodes,
            rich,
            size: font_size,
            paragraphs,
            natural,
            quote_max,
            quote_min,
            extra: 0.,
        }
    }

    fn ends_with_quote(&self) -> bool {
        self.rich
            .paragraphs
            .last()
            .is_some_and(|p| p.quote.is_some())
    }

    /// `String::maxWidth` with the date's skip block at the end.
    pub fn natural_width(&self, skip_width: f32) -> f32 {
        if self.article {
            return self.natural_nodes(&self.nodes).max(skip_width);
        }
        let mut max: f32 = 0.;
        let last = self.rich.paragraphs.len().saturating_sub(1);
        for (k, (p, w)) in self.rich.paragraphs.iter().zip(&self.natural).enumerate() {
            let mut width = w + self.indents[k] + p.quote.map_or(0., |q| self.quote_min[q]);
            if k == last && p.quote.is_none() && !self.paragraphs[k].rtl {
                width += skip_width;
            }
            max = max.max(width);
        }
        if self.ends_with_quote() {
            max = max.max(skip_width);
        }
        max
    }

    /// Lines at `width` (`Renderer::enumerate`), with the skip block placed after
    /// the last line or on a line of its own.
    pub fn layout(self: &Rc<Self>, width: f32, skip: (f32, f32)) -> Layout {
        self.layout_flush(width, skip, false, &View::default())
    }

    /// [`Self::layout`]; with `flush_top` a picture that comes first goes over
    /// the bubble's top padding (`MarkdownArticleBubbleEdges::top`).
    pub fn layout_flush(
        self: &Rc<Self>,
        width: f32,
        skip: (f32, f32),
        flush_top: bool,
        view: &View,
    ) -> Layout {
        if self.article {
            return self.layout_article(width, skip, flush_top, view);
        }
        let mut lines: Vec<Line> = Vec::new();
        let mut boxes = Vec::new();
        let mut y = 0.;
        let mut current: Option<usize> = None;
        let mut quote_top = 0.;
        let mut box_width = 0.;
        // Lines of a collapsed quote.
        let mut quote_lines = 0;
        let open = |q: usize| view.toggled.contains(&(q as u16));
        let skip_v = scale::lg(QUOTE_VERTICAL_SKIP);
        let close = |q: usize,
                     y: &mut f32,
                     (quote_top, box_width, quote_lines): (f32, f32, usize),
                     boxes: &mut Vec<QuoteBox>| {
            *y += quote_padding(&self.rich.quotes[q])[3];
            boxes.push(QuoteBox {
                quote: q,
                bounds: Bounds::new(
                    point(px(0.), px(quote_top + skip_v)),
                    size(px(box_width), px(*y - skip_v - (quote_top + skip_v))),
                ),
                fold: (self.rich.quotes[q].collapsed && quote_lines > QUOTE_COLLAPSED_LINES)
                    .then(|| open(q)),
            });
        };
        for (k, p) in self.rich.paragraphs.iter().enumerate() {
            if p.quote != current {
                if let Some(q) = current {
                    close(q, &mut y, (quote_top, box_width, quote_lines), &mut boxes);
                }
                current = p.quote;
                quote_lines = 0;
                if let Some(q) = p.quote {
                    quote_top = y;
                    y += quote_padding(&self.rich.quotes[q])[1];
                    box_width = width.min(self.quote_max[q]);
                }
            }
            let (x0, avail) = match p.quote {
                Some(q) => {
                    let [l, _, r, _] = quote_padding(&self.rich.quotes[q]);
                    (l, (box_width - l - r).max(1.))
                }
                None => (0., width),
            };
            let cut = p
                .quote
                .is_some_and(|q| self.rich.quotes[q].collapsed && !open(q));
            let height = scale::font(self.size).height;
            let shaped = &self.paragraphs[k];
            let text = &self.rich.text[p.range.clone()];
            for range in wrap(text, shaped, avail) {
                quote_lines += 1;
                if cut && quote_lines > QUOTE_COLLAPSED_LINES {
                    continue;
                }
                let line_width = shaped.x(range.end) - shaped.x(range.start);
                let lead = if shaped.rtl {
                    (avail - line_width).max(0.)
                } else {
                    0.
                };
                lines.push(Line {
                    paragraph: k,
                    range: p.range.start + range.start..p.range.start + range.end,
                    x: x0 + lead,
                    y: y + self.extra / 2.,
                    width: line_width,
                    avail: avail - lead,
                    lead,
                    rise: 0.,
                    quote: p.quote,
                    height,
                    tone: Tone::Text,
                    clip: None,
                });
                y += height + self.extra;
            }
        }
        if let Some(q) = current {
            close(q, &mut y, (quote_top, box_width, quote_lines), &mut boxes);
        }
        let (skip_w, skip_h) = skip;
        let skip_inline = !self.ends_with_quote()
            && !self.paragraphs.last().is_some_and(|p| p.rtl)
            && lines
                .last()
                .is_some_and(|l| l.quote.is_none() && l.x + l.width + skip_w <= width);
        if !skip_inline {
            y += skip_h;
        }
        // `String::countSize`: the widest line, the skip block counted where
        // it goes; quotes take their box.
        let mut real_width: f32 = 0.;
        for l in &lines {
            real_width = real_width.max(match l.quote {
                Some(_) => boxes
                    .iter()
                    .map(|b| f32::from(b.bounds.size.width))
                    .fold(0., f32::max),
                None => l.x - l.lead + l.width,
            });
        }
        if let Some(last) = lines.last() {
            real_width = real_width.max(if skip_inline {
                last.x + last.width + skip_w
            } else {
                skip_w
            });
        }
        let toggles = (boxes.iter())
            .filter(|b| b.fold.is_some())
            .map(|b| (b.bounds, b.quote as u16))
            .collect();
        Layout {
            measured: self.clone(),
            width,
            real_width: real_width.min(width),
            height: y,
            lines,
            boxes,
            extra: Extra {
                toggles,
                ..Default::default()
            },
        }
    }
}

fn shape_marker(text: &str, size: Pixels, color: Hsla, window: &Window) -> gpui::ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: font(FONT_FAMILY),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text.to_string().into(), size, &[run], None)
}

/// A list item's marker before its first line at `at` (`PaintBulletMarker`,
/// the numbers at the marker's right edge).
fn paint_marker(
    marker: &Marker,
    (at, mirrored): (Point<Pixels>, bool),
    height: Pixels,
    (size, baseline): (Pixels, Pixels),
    (color, colors): (Hsla, &TextColors),
    window: &mut Window,
    cx: &mut App,
) {
    let right = at.x - px(scale::lg(MARKER_SKIP));
    match marker {
        Marker::Bullet => {
            // `bulletLeft`: under the middle of "8.".
            let digit = f32::from(shape_marker("8.", size, color, window).width);
            let mut center = point(right - px((digit.ceil() + 1.) / 2.), at.y + height / 2.);
            if mirrored {
                center.x = at.x + (at.x - center.x);
            }
            let r = px(scale::lg(BULLET_RADIUS));
            let dot = Bounds::from_corners(
                point(center.x - r, center.y - r),
                point(center.x + r, center.y + r),
            );
            window.paint_quad(gpui::fill(dot, color).corner_radii(Corners::all(r)));
        }
        Marker::Number(n) => {
            // On the baseline of the text's line (`paint_lines`).
            let line = shape_marker(n, size, color, window);
            let y = baseline - (height + line.ascent - line.descent) / 2.;
            let x = if mirrored {
                at.x + px(scale::lg(MARKER_SKIP))
            } else {
                right - line.width
            };
            let _ = line.paint(point(x, y), height, window, cx);
        }
        Marker::Task(done) => {
            // `RoundCheckbox` with `defaultCheck`: at the item's left and top.
            let side = px(scale::lg(TASK_SIZE));
            let left = if mirrored {
                at.x + px(scale::lg(MARKER_SKIP) + scale::lg(MARKER_WIDTH)) - side
            } else {
                right - px(scale::lg(MARKER_WIDTH))
            };
            let area = Bounds::new(point(left, at.y), gpui::size(side, side));
            let round = Corners::all(side / 2.);
            if !*done {
                let mut quad = gpui::outline(area, hsla(colors.spoiler), Default::default());
                quad.corner_radii = round;
                quad.border_widths = gpui::Edges::all(px(scale::lg(TASK_THICKNESS)));
                window.paint_quad(quad);
                return;
            }
            let (bg, fg) = colors.article.done;
            window.paint_quad(gpui::fill(area, bg).corner_radii(round));
            let icon = crate::icons::Icon::CheckboxCheck;
            let check = Color(color_to_u32(fg));
            if let Some((image, w, h, pad)) =
                crate::icons::tinted_image(icon, check, window.scale_factor())
            {
                let (x, y) = TASK_CHECK_POSITION;
                let bounds = Bounds::new(
                    area.origin + point(px(scale::lg(x) - pad), px(scale::lg(y) - pad)),
                    gpui::size(px(w + 2. * pad), px(h + 2. * pad)),
                );
                let _ = window.paint_image(bounds, Corners::default(), image, 0, false);
            }
        }
    }
}

/// Greedy wrapping at the break points; a word longer than the line is cut at
/// grapheme boundaries (tdesktop's "unfinished" words).
fn wrap(text: &str, shaped: &ShapedParagraph, avail: f32) -> Vec<Range<usize>> {
    use unicode_segmentation::UnicodeSegmentation;
    let mut out = Vec::new();
    if text.is_empty() {
        out.push(0..0);
        return out;
    }
    let mut start = 0;
    while start < text.len() {
        let mut fit = None;
        for &b in shaped.breaks.iter().filter(|b| **b > start) {
            let end = trim_end(text, start, b);
            if shaped.x(end) - shaped.x(start) <= avail + 0.01 || end == start {
                fit = Some(b);
            } else {
                break;
            }
        }
        match fit {
            Some(b) => {
                out.push(start..trim_end(text, start, b));
                start = b;
            }
            None => {
                let mut end = start;
                for (i, g) in text[start..].grapheme_indices(true) {
                    let next = start + i + g.len();
                    if end > start && shaped.x(next) - shaped.x(start) > avail + 0.01 {
                        break;
                    }
                    end = next;
                }
                out.push(start..end);
                start = end;
            }
        }
    }
    out
}

#[derive(Clone)]
pub struct Line {
    paragraph: usize,
    /// Bytes of `Rich::text`, trailing spaces left out.
    pub range: Range<usize>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    /// The width the line may take (a selection to its end fills it).
    pub avail: f32,
    /// What is free at its left (the text stands at the right or in the middle).
    lead: f32,
    /// Added over the text for a tall formula.
    rise: f32,
    quote: Option<usize>,
    pub height: f32,
    tone: Tone,
    /// Shown only inside of this part (`Extra::clips`).
    clip: Option<usize>,
}

pub struct QuoteBox {
    quote: usize,
    bounds: Bounds<Pixels>,
    /// A collapsed quote longer than it is shown: whether it is open.
    fold: Option<bool>,
}

/// The text laid out at one width.
pub struct Layout {
    measured: Rc<Measured>,
    pub width: f32,
    /// The widest line with the skip block (`textRealWidth`).
    pub real_width: f32,
    pub height: f32,
    pub lines: Vec<Line>,
    boxes: Vec<QuoteBox>,
    extra: Extra,
}

impl Layout {
    /// The tables that can be moved sideways.
    pub fn scrollers(&self) -> &[Scroller] {
        &self.extra.scrollers
    }

    /// A related article's card, by its paragraph.
    pub fn card(&self, paragraph: usize) -> Option<&CardLayout> {
        let found = (self.extra.cards.iter()).find(|(k, _)| *k == paragraph)?;
        Some(&found.1)
    }

    /// The pictures of embedded posts' authors.
    pub fn avatars(&self) -> &[(Arc<tdr_data::media::MediaView>, Bounds<Pixels>)] {
        &self.extra.avatars
    }

    /// The same lines at a narrower `width` that still holds them all (the
    /// bubble shrunk to `real_width`); `None` with quotes, whose boxes span
    /// the width.
    pub fn narrowed(&self, width: f32) -> Option<Layout> {
        if !self.boxes.is_empty() || self.measured.article || width < self.real_width {
            return None;
        }
        Some(Layout {
            measured: self.measured.clone(),
            width,
            real_width: self.real_width,
            height: self.height,
            lines: self
                .lines
                .iter()
                .map(|l| {
                    let rtl = self.measured.paragraphs[l.paragraph].rtl;
                    let lead = if rtl { width - l.width } else { 0. };
                    Line {
                        x: lead,
                        avail: width - lead,
                        lead,
                        ..l.clone()
                    }
                })
                .collect(),
            boxes: Vec::new(),
            extra: Extra::default(),
        })
    }

    /// The pictures and buttons of an article and where they are, relative to
    /// the text's top left.
    pub fn objects(&self) -> impl Iterator<Item = (&Arc<Object>, Bounds<Pixels>, usize)> {
        self.lines.iter().filter_map(|l| {
            let object = self.rich().paragraphs[l.paragraph].object()?;
            let bounds = Bounds::new(point(px(l.x), px(l.y)), size(px(l.width), px(l.height)));
            Some((object, bounds, l.paragraph))
        })
    }

    /// Hidden text: one rectangle per line and selection state, relative to the
    /// text's top left (`pushSpoilerRange`, `fillRectsFromRanges`).
    pub fn spoiler_rects(
        &self,
        selection: Option<&Range<usize>>,
        shown: Option<&Range<usize>>,
    ) -> Vec<(Bounds<Pixels>, bool)> {
        let rich = self.rich();
        let mut out: Vec<(Bounds<Pixels>, bool)> = Vec::new();
        for line in &self.lines {
            let mut cuts = vec![line.range.start, line.range.end];
            if let Some(s) = selection {
                cuts.extend(
                    [s.start, s.end]
                        .into_iter()
                        .filter(|c| line.range.contains(c)),
                );
            }
            for s in &rich.spans {
                for c in [s.range.start, s.range.end] {
                    if line.range.contains(&c) {
                        cuts.push(c);
                    }
                }
            }
            cuts.sort_unstable();
            cuts.dedup();
            for w in cuts.windows(2) {
                let (a, b) = (w[0], w[1]);
                if a >= b
                    || rich.span_at(a).is_none_or(|s| s.flags & SPOILER == 0)
                    || rich.spoiler_shown(a, shown)
                {
                    continue;
                }
                let selected = selection.is_some_and(|s| s.start <= a && b <= s.end);
                for (from, till) in self.spans(line, a, b) {
                    let rect = Bounds::from_corners(
                        point(px(line.x + from), px(line.y)),
                        point(px(line.x + till), px(line.y + line.height)),
                    );
                    match out.last_mut() {
                        Some((last, sel))
                            if *sel == selected
                                && last.origin.y == rect.origin.y
                                && (last.right() - rect.origin.x).abs() < px(0.5) =>
                        {
                            last.size.width = rect.right() - last.origin.x;
                        }
                        _ => out.push((rect, selected)),
                    }
                }
            }
        }
        out
    }
}

/// What is under the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Hit {
    /// The nearest position between characters (for selection).
    pub index: usize,
    /// Over a character (not beside the text).
    pub over_text: bool,
    pub link: Option<u16>,
    pub spoiler: bool,
    /// Over a code block's header: copies its code.
    pub pre_header: Option<usize>,
    /// Over one-line code: its part on this line, relative to the text.
    pub code: Option<Bounds<Pixels>>,
    /// Over a long quote or the title of details: a click opens or closes it.
    pub toggle: Option<u16>,
}

impl Layout {
    /// The rectangles of a link on its lines, widened by `linkRipplePadding`.
    pub fn link_rects(&self, link: u16) -> Vec<Bounds<Pixels>> {
        let rich = self.rich();
        let pad = scale::lg(3.);
        let mut out: Vec<Bounds<Pixels>> = Vec::new();
        for line in &self.lines {
            let mut from: Option<usize> = None;
            let mut till = 0;
            for s in &rich.spans {
                if s.link != Some(link) {
                    continue;
                }
                let a = s.range.start.max(line.range.start);
                let b = s.range.end.min(line.range.end);
                if a < b {
                    from = Some(from.map_or(a, |f| f.min(a)));
                    till = till.max(b);
                }
            }
            if let Some(a) = from {
                for (from, till) in self.spans(line, a, till) {
                    out.push(Bounds::from_corners(
                        point(px(line.x + from - pad), px(line.y)),
                        point(px(line.x + till + pad), px(line.y + line.height)),
                    ));
                }
            }
        }
        out
    }

    /// Where a part of the text is on its lines.
    pub fn range_rects(&self, range: &Range<usize>) -> Vec<Bounds<Pixels>> {
        (self.lines.iter())
            .flat_map(|line| {
                let from = range.start.max(line.range.start);
                let till = range.end.min(line.range.end);
                (self.spans(line, from, till).into_iter()).map(|(from, till)| {
                    Bounds::from_corners(
                        point(px(line.x + from), px(line.y)),
                        point(px(line.x + till), px(line.y + line.height)),
                    )
                })
            })
            .collect()
    }

    /// A code block's header (it copies the code).
    pub fn pre_header_rect(&self, quote: usize) -> Option<Bounds<Pixels>> {
        let b = self.boxes.iter().find(|b| b.quote == quote)?;
        Some(Bounds::new(
            b.bounds.origin,
            size(b.bounds.size.width, px(scale::lg(PRE_HEADER))),
        ))
    }

    /// Where the caret goes before `index`, relative to the text's top left: on the
    /// line that holds it (at a wrap, the start of the next line).
    pub fn point_for_index(&self, index: usize) -> Point<f32> {
        let rich = self.rich();
        let mut found = None;
        for line in &self.lines {
            let pstart = rich.paragraphs[line.paragraph].range.start;
            let pend = rich.paragraphs[line.paragraph].range.end;
            if line.range.start <= index && pstart <= index && index <= pend {
                found = Some(line);
            }
        }
        match found {
            Some(line) => {
                let pend = rich.paragraphs[line.paragraph].range.end;
                point(line.x + self.caret(line, index.min(pend)), line.y)
            }
            None => point(0., 0.),
        }
    }

    pub fn rich(&self) -> &Rich {
        &self.measured.rich
    }

    fn line_x(&self, line: &Line, index: usize) -> f32 {
        let shaped = &self.measured.paragraphs[line.paragraph];
        let start = self.rich().paragraphs[line.paragraph].range.start;
        shaped.x(index - start) - shaped.x(line.range.start - start)
    }

    /// An article's line at a point: cells of a table stand side by side.
    fn nearest_line(&self, at: Point<Pixels>) -> usize {
        let zone = (self.extra.zones.iter()).find(|(b, _)| b.contains(&at));
        let lines = zone.map_or(0..self.lines.len(), |(_, lines)| lines.clone());
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let away = |from: f32, till: f32, v: f32| (from - v).max(v - till).max(0.);
        lines
            .map(|k| {
                let l = &self.lines[k];
                let dy = away(l.y, l.y + l.height, y);
                (k, (dy, away(l.x - l.lead, l.x + l.avail, x)))
            })
            .min_by(|(_, a), (_, b)| a.partial_cmp(b).unwrap())
            .map_or(0, |(k, _)| k)
    }

    /// Hit test at `p`, relative to the text's top left.
    pub fn hit(&self, p: Point<f32>) -> Hit {
        let rich = self.rich();
        let mut hit = Hit::default();
        for b in &self.boxes {
            let q = &rich.quotes[b.quote];
            let o = b.bounds.origin;
            if q.pre
                && p.x >= f32::from(o.x)
                && p.x < f32::from(o.x + b.bounds.size.width)
                && p.y >= f32::from(o.y)
                && p.y < f32::from(o.y) + scale::lg(PRE_HEADER)
            {
                hit.pre_header = Some(b.quote);
            }
        }
        let at = point(px(p.x), px(p.y));
        // The innermost one: a quote may be inside of details.
        hit.toggle = (self.extra.toggles.iter())
            .filter(|(b, _)| b.contains(&at))
            .min_by(|(a, _), (b, _)| a.size.height.partial_cmp(&b.size.height).unwrap())
            .map(|(_, id)| *id);
        let Some(first) = self.lines.first() else {
            return hit;
        };
        if p.y < first.y && !self.measured.article {
            hit.index = first.range.start;
            return hit;
        }
        // The line at that height, or the last one above it (between quote lines).
        let k = if self.measured.article {
            self.nearest_line(at)
        } else {
            self.lines.partition_point(|l| l.y <= p.y).saturating_sub(1)
        };
        let line = &self.lines[k];
        if p.y >= line.y + line.height && k + 1 == self.lines.len() {
            hit.index = rich.text.len();
            return hit;
        }
        let local = p.x - line.x;
        if rich.paragraphs[line.paragraph].object().is_some() {
            let first = p.y < line.y + line.height / 2.;
            hit.index = if first {
                line.range.start
            } else {
                line.range.end
            };
            return hit;
        }
        let inside_y = p.y < line.y + line.height;
        let shaped = &self.measured.paragraphs[line.paragraph];
        let pstart = rich.paragraphs[line.paragraph].range.start;
        let base = shaped.x(line.range.start - pstart);
        if local <= 0. || local >= line.width {
            hit.index = if (local <= 0.) != shaped.rtl {
                line.range.start
            } else {
                line.range.end
            };
        } else {
            let (under, ix) = if shaped.bidi {
                self.character_at(line, local)
                    .unwrap_or((line.range.start, line.range.start))
            } else {
                let at = px(base + local);
                let under = shaped.layout.index_for_x(at).unwrap_or(0);
                (
                    under + pstart,
                    shaped.layout.closest_index_for_x(at) + pstart,
                )
            };
            hit.index = crate::emoji::snap(&rich.emoji, ix.clamp(line.range.start, line.range.end));
            if inside_y && let Some(span) = rich.span_at(under) {
                hit.over_text = true;
                hit.link = span.link;
                hit.spoiler = span.flags & SPOILER != 0;
                if let Some(Link::Code(_)) = span.link.and_then(|l| rich.link(l)) {
                    let a = span.range.start.max(line.range.start);
                    let b = span.range.end.min(line.range.end);
                    hit.code = (self.spans(line, a, b).iter())
                        .find(|(from, till)| (*from..*till).contains(&local))
                        .map(|(from, till)| {
                            Bounds::from_corners(
                                point(px(line.x + from), px(line.y)),
                                point(px(line.x + till), px(line.y + line.height)),
                            )
                        });
                }
            }
        }
        hit
    }
}

/// Colors of a message's text (`TextPalette`, quote and pre caches).
#[derive(Clone, Copy, Debug)]
pub struct TextColors {
    pub fg: Color,
    pub link: Color,
    pub mono: Color,
    pub select_bg: Color,
    pub select_fg: Color,
    pub select_link: Color,
    pub select_mono: Color,
    pub spoiler: Color,
    pub select_spoiler: Color,
    /// The block quote's color (`ColorIndexValues::name`): outline, background and
    /// icon derive from it, links inside take it.
    pub quote: Color,
    /// Dark themes draw code blocks on black (`preBgOverride`).
    pub dark: bool,
    pub article: ArticleColors,
    /// `SyntaxHighlightColors`: the eight code colors.
    pub syntax: [Color; 8],
    /// Code blocks say "click to copy" (messages; not the message field).
    pub copy_hint: bool,
    /// A selection going on below fills its line to the end
    /// (`fullWidthSelection`, messages); else, as Qt's `QTextEdit`, it covers
    /// the line's text and a space for its line break.
    pub full_width_selection: bool,
}

fn hsla(color: Color) -> Hsla {
    gpui::rgba(color.rgba()).into()
}

/// A reply's box (`Ui::Text::FillQuotePaint` with `messageQuoteStyle`): the tinted
/// rounded box, its outline on the left, the quote icon in the corner of a quote.
pub fn paint_quote_box(r: Bounds<Pixels>, color: Color, quote_icon: bool, window: &mut Window) {
    paint_quote(r, color, quote_icon, true, window);
}

/// [`paint_quote_box`], without its background unless `filled` (a reply beside
/// media without a bubble).
pub fn paint_quote(
    r: Bounds<Pixels>,
    color: Color,
    quote_icon: bool,
    filled: bool,
    window: &mut Window,
) {
    let radius = px(scale::lg(QUOTE_RADIUS));
    let outline = px(scale::lg(QUOTE_OUTLINE));
    paint_quote_sized(r, color, (radius, outline), filled, window);
    if quote_icon
        && let Some((image, w, h, pad)) =
            crate::icons::tinted_image(crate::icons::Icon::MiniQuote, color, window.scale_factor())
    {
        let left = r.right() - px(w) - px(scale::lg(BLOCKQUOTE_ICON_POSITION.0));
        let top = r.origin.y + px(scale::lg(BLOCKQUOTE_ICON_POSITION.1));
        let image_bounds = Bounds::new(
            point(left - px(pad), top - px(pad)),
            size(px(w + 2. * pad), px(h + 2. * pad)),
        );
        let _ = window.paint_image(image_bounds, Corners::default(), image, 0, false);
    }
}

/// The box of [`paint_quote`] alone, with its corners' radius and outline.
pub fn paint_quote_sized(
    r: Bounds<Pixels>,
    color: Color,
    (radius, outline): (Pixels, Pixels),
    filled: bool,
    window: &mut Window,
) {
    let rounded = |c: Hsla| gpui::fill(r, c).corner_radii(Corners::all(radius));
    window.with_content_mask(
        Some(ContentMask {
            bounds: Bounds::from_corners(point(r.origin.x + outline, r.origin.y), r.bottom_right()),
        }),
        |window| {
            if filled {
                window.paint_quad(rounded(with_alpha(color, 0.12)));
            }
        },
    );
    window.with_content_mask(
        Some(ContentMask {
            bounds: Bounds::from_corners(r.origin, point(r.origin.x + outline, r.bottom())),
        }),
        |window| window.paint_quad(rounded(with_alpha(color, 0.9))),
    );
}

fn with_alpha(color: Color, alpha: f32) -> Hsla {
    let mut c = hsla(color);
    c.a = alpha;
    c
}

/// Colors over byte ranges of a text (`TextState::tints`).
pub type Tints = Vec<(Range<usize>, Hsla)>;

/// The state the view keeps for one text.
#[derive(Clone, Debug, Default)]
pub struct TextState {
    pub selection: Option<Range<usize>>,
    pub hovered_link: Option<u16>,
    pub pressed_link: Option<u16>,
    /// When the spoilers were revealed (a click on one shows all, 200 ms fade).
    pub revealed: Option<Instant>,
    /// The "click to copy" highlight under one-line code: where (relative to the
    /// text, it may be on its way from another line) and how much it is shown.
    pub code_highlight: Option<(Bounds<Pixels>, f32)>,
    /// The press reaction on a link, code or a code block's header.
    pub ripple: Option<PressRipple>,
    /// The message field: spoilers touching the caret or the selection are shown
    /// (`refreshSpoilerShown`).
    pub shown_spoilers: Option<Range<usize>>,
    /// Colors (with their alpha) over ranges of the text, instead of the
    /// spans' own (the live text's word fades).
    pub tints: Option<std::rc::Rc<Tints>>,
    /// The found words of a message opened from the search.
    pub found: Option<FoundPart>,
}

/// `ChatPaintHighlight` of a text's part: the message's highlight gathers
/// (`collapsion`, 0..1) into the part and fades with `opacity`.
#[derive(Clone, Debug)]
pub struct FoundPart {
    pub range: Range<usize>,
    pub collapsion: f32,
    pub opacity: f32,
}

/// `Message::_linkRipple`: a ripple from the press point, inside the pressed link's
/// rectangles, in the link's color at a tenth (code: the code color).
#[derive(Clone, Debug)]
pub struct PressRipple {
    pub rects: Vec<Bounds<Pixels>>,
    pub center: Point<Pixels>,
    /// How far it has spread (0..1) and how much is left of it.
    pub shown: f32,
    pub opacity: f32,
    pub mono: bool,
}

/// The code highlight reaches this far beside the code, rounded like small buttons
/// (`roundRadiusSmall`).
const CODE_HIGHLIGHT_PAD: f32 = 3.;
const CODE_HIGHLIGHT_RADIUS: f32 = 3.;

/// Spoiler reveal fade (`st::fadeWrapDuration`).
const SPOILER_REVEAL_MS: f32 = 200.;

/// Mouse input over a text, for the view to act on.
pub enum TextEvent {
    Down {
        hit: Hit,
        click_count: usize,
        shift: bool,
        /// Relative to the text.
        position: Point<Pixels>,
    },
    /// The mouse moved over the text (or anywhere while it is being dragged).
    Move {
        hit: Hit,
        inside: bool,
        pressed: bool,
        /// The text's top left in the window.
        origin: Point<Pixels>,
    },
    Up {
        hit: Hit,
        inside: bool,
    },
    /// The left button went down outside this text.
    DownOutside,
    /// The right button went down over the text: its menu.
    Context {
        hit: Hit,
        position: Point<Pixels>,
    },
}

type Handler = Rc<dyn Fn(TextEvent, &mut Window, &mut App)>;

/// The text element.
pub struct RichText {
    id: ElementId,
    layout: Rc<Layout>,
    colors: TextColors,
    state: TextState,
    /// This text is being dragged over (selection): moves outside it still count.
    dragging: bool,
    handler: Handler,
}

impl RichText {
    /// Paints a layout with no mouse handling (the message field's text).
    pub fn paint_at(
        layout: Rc<Layout>,
        colors: TextColors,
        state: TextState,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let text = Self {
            id: ElementId::Name("field-text".into()),
            layout: layout.clone(),
            colors,
            state,
            dragging: false,
            handler: Rc::new(|_, _, _| {}),
        };
        text.paint_quotes(bounds, window, cx);
        text.paint_lines(bounds, window, cx);
        // Spoilers stay hidden in the field, under their particles.
        let rects = layout.spoiler_rects(
            text.state.selection.as_ref(),
            text.state.shown_spoilers.as_ref(),
        );
        if !rects.is_empty() {
            let frame = crate::spoiler::current_frame();
            for (r, selected) in rects {
                let rect = Bounds::new(bounds.origin + r.origin, r.size);
                let color = if selected {
                    colors.select_spoiler
                } else {
                    colors.spoiler
                };
                crate::spoiler::fill(rect, bounds.origin, color, frame, window);
            }
            crate::spoiler::schedule();
        }
    }

    pub fn new(
        id: impl Into<ElementId>,
        layout: Rc<Layout>,
        colors: TextColors,
        state: TextState,
        dragging: bool,
        handler: impl Fn(TextEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            layout,
            colors,
            state,
            dragging,
            handler: Rc::new(handler),
        }
    }
}

impl IntoElement for RichText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for RichText {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = px(self.layout.width).into();
        style.size.height = px(self.layout.height).into();
        style.flex_shrink = 0.;
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Hitbox {
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _timer = crate::profile::Timer::new("RichText::paint");
        let origin = bounds.origin;
        let layout = self.layout.clone();
        let local =
            move |p: Point<Pixels>| point(f32::from(p.x - origin.x), f32::from(p.y - origin.y));

        // The cursor: a hand over links, spoilers and code headers, a beam over text.
        if hitbox.is_hovered(window) {
            let hit = layout.hit(local(window.mouse_position()));
            let hidden_spoiler = hit.spoiler && self.reveal_progress() < 1.;
            let hand = hit.link.is_some()
                || hidden_spoiler
                || hit.pre_header.is_some()
                || hit.toggle.is_some();
            let cursor = if hand {
                CursorStyle::PointingHand
            } else {
                CursorStyle::IBeam
            };
            window.set_cursor_style(cursor, hitbox);
        } else if self.dragging {
            window.set_cursor_style(CursorStyle::IBeam, hitbox);
        }

        self.paint_quotes(bounds, window, cx);
        if let Some(found) = &self.state.found {
            let color = with_alpha(self.colors.link, 0.25 * found.collapsion * found.opacity);
            let whole = Bounds::new(point(px(0.), px(0.)), bounds.size);
            let t = found.collapsion;
            let between = |a: Pixels, b: Pixels| a + (b - a) * t;
            for r in self.layout.range_rects(&found.range) {
                let r = Bounds::from_corners(
                    point(
                        bounds.origin.x + between(whole.left(), r.left()),
                        bounds.origin.y + between(whole.top(), r.top()),
                    ),
                    point(
                        bounds.origin.x + between(whole.right(), r.right()),
                        bounds.origin.y + between(whole.bottom(), r.bottom()),
                    ),
                );
                window.paint_quad(gpui::fill(r, color));
                if t < 1. {
                    // All of its lines come from the same place.
                    break;
                }
            }
        }
        // "Click to copy" under one-line code: a soft rounded band (ours).
        if let Some((rect, level)) = self.state.code_highlight
            && level > 0.
        {
            let pad = px(scale::lg(CODE_HIGHLIGHT_PAD));
            let r = Bounds::from_corners(
                point(
                    bounds.origin.x + rect.origin.x - pad,
                    bounds.origin.y + rect.origin.y,
                ),
                point(
                    bounds.origin.x + rect.right() + pad,
                    bounds.origin.y + rect.bottom(),
                ),
            );
            let mut color = if self.colors.dark {
                gpui::hsla(0., 0., 0., 0.25)
            } else {
                with_alpha(self.colors.mono, 0.12)
            };
            color.a *= level;
            window.paint_quad(
                gpui::fill(r, color)
                    .corner_radii(Corners::all(px(scale::lg(CODE_HIGHLIGHT_RADIUS)))),
            );
        }
        if let Some(r) = &self.state.ripple {
            let base = if r.mono {
                self.colors.mono
            } else {
                self.colors.link
            };
            let color = with_alpha(base, 0.1 * r.opacity);
            let center = bounds.origin + r.center;
            let reach = r
                .rects
                .iter()
                .flat_map(|b| [b.origin, b.top_right(), b.bottom_left(), b.bottom_right()])
                .map(|p| {
                    let d = bounds.origin + p - center;
                    (f32::from(d.x).powi(2) + f32::from(d.y).powi(2)).sqrt()
                })
                .fold(0., f32::max);
            let radius = px(reach * r.shown);
            for rect in &r.rects {
                let clip = Bounds::new(bounds.origin + rect.origin, rect.size);
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    window.paint_quad(
                        gpui::fill(
                            Bounds::from_corners(
                                point(center.x - radius, center.y - radius),
                                point(center.x + radius, center.y + radius),
                            ),
                            color,
                        )
                        .corner_radii(Corners::all(radius)),
                    );
                });
            }
            window.request_animation_frame();
        }
        self.paint_lines(bounds, window, cx);

        let handler = self.handler.clone();
        let hb = hitbox.clone();
        let l = layout.clone();
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            if e.button == MouseButton::Right {
                if hb.is_hovered(window) {
                    cx.stop_propagation();
                    let hit = l.hit(local(e.position));
                    handler(
                        TextEvent::Context {
                            hit,
                            position: e.position,
                        },
                        window,
                        cx,
                    );
                }
                return;
            }
            if e.button != MouseButton::Left {
                return;
            }
            if hb.is_hovered(window) {
                let hit = l.hit(local(e.position));
                handler(
                    TextEvent::Down {
                        hit,
                        click_count: e.click_count,
                        shift: e.modifiers.shift,
                        position: e.position - origin,
                    },
                    window,
                    cx,
                );
            } else {
                handler(TextEvent::DownOutside, window, cx);
            }
        });
        let handler = self.handler.clone();
        let hb = hitbox.clone();
        let l = layout.clone();
        let dragging = self.dragging;
        let hovered = self.state.hovered_link.is_some() || self.state.code_highlight.is_some();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            let inside = hb.is_hovered(window);
            if !inside && !dragging && !hovered {
                return;
            }
            let hit = l.hit(local(e.position));
            handler(
                TextEvent::Move {
                    hit,
                    inside,
                    pressed: e.pressed_button == Some(MouseButton::Left),
                    origin,
                },
                window,
                cx,
            );
        });
        let handler = self.handler.clone();
        let hb = hitbox.clone();
        let l = layout;
        let pressed = self.state.pressed_link.is_some();
        window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
            if !phase.bubble() || e.button != MouseButton::Left {
                return;
            }
            let inside = hb.is_hovered(window);
            if !inside && !dragging && !pressed {
                return;
            }
            let hit = l.hit(local(e.position));
            handler(TextEvent::Up { hit, inside }, window, cx);
        });
    }
}

impl RichText {
    fn reveal_progress(&self) -> f32 {
        self.state.revealed.map_or(0., |t| {
            (t.elapsed().as_secs_f32() * 1000. / SPOILER_REVEAL_MS).min(1.)
        })
    }

    /// Block quotes and code blocks (`FillQuotePaint`): a rounded box, the outline
    /// on its left, the header of a code block, the icon in the top right corner.
    fn paint_quotes(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let rich = self.layout.rich();
        let colors = &self.colors;
        let radius = px(scale::lg(QUOTE_RADIUS));
        let outline = px(scale::lg(QUOTE_OUTLINE));
        article::paint_decor(&self.layout.extra, bounds.origin, colors, window);
        for b in &self.layout.boxes {
            let q = &rich.quotes[b.quote];
            let r = Bounds::new(bounds.origin + b.bounds.origin, b.bounds.size);
            // `EnsurePreCache` / `EnsureBlockquoteCache` with the default opacities.
            let (bg, line, header, icon) = if q.pre {
                let bg = if colors.dark {
                    gpui::hsla(0., 0., 0., 192. / 255.)
                } else {
                    with_alpha(colors.mono, 0.12)
                };
                (
                    bg,
                    with_alpha(colors.mono, 0.9),
                    with_alpha(colors.mono, 0.3),
                    with_alpha(colors.mono, 0.9 * 0.6),
                )
            } else {
                let c = hsla(colors.quote);
                (
                    with_alpha(colors.quote, 0.12),
                    with_alpha(colors.quote, 0.9),
                    c,
                    c,
                )
            };
            let rounded = |color: Hsla| gpui::fill(r, color).corner_radii(Corners::all(radius));
            let header_h = if q.pre {
                px(scale::lg(PRE_HEADER))
            } else {
                px(0.)
            };
            // Body: right of the outline, below the header.
            window.with_content_mask(
                Some(ContentMask {
                    bounds: Bounds::from_corners(
                        point(r.origin.x + outline, r.origin.y + header_h),
                        r.bottom_right(),
                    ),
                }),
                |window| window.paint_quad(rounded(bg)),
            );
            if q.pre {
                window.with_content_mask(
                    Some(ContentMask {
                        bounds: Bounds::from_corners(
                            point(r.origin.x + outline, r.origin.y),
                            point(r.right(), r.origin.y + header_h),
                        ),
                    }),
                    |window| window.paint_quad(rounded(header)),
                );
            }
            window.with_content_mask(
                Some(ContentMask {
                    bounds: Bounds::from_corners(r.origin, point(r.origin.x + outline, r.bottom())),
                }),
                |window| window.paint_quad(rounded(line)),
            );
            // The icon.
            let (kind, position) = if q.pre {
                (crate::icons::Icon::MiniCopy, PRE_ICON_POSITION)
            } else {
                (crate::icons::Icon::MiniQuote, BLOCKQUOTE_ICON_POSITION)
            };
            let icon_color = Color(color_to_u32(icon));
            if let Some((image, w, h, pad)) =
                crate::icons::tinted_image(kind, icon_color, window.scale_factor())
            {
                let left = r.right() - px(w) - px(scale::lg(position.0));
                let top = r.origin.y + px(scale::lg(position.1));
                let image_bounds = Bounds::new(
                    point(left - px(pad), top - px(pad)),
                    size(px(w + 2. * pad), px(h + 2. * pad)),
                );
                let _ = window.paint_image(image_bounds, Corners::default(), image, 0, false);
            }
            if let Some(open) = b.fold {
                article::paint_fold_icon(r, colors.quote, open, window);
            }
            // The header: the language (`fillParagraphBg`) and our copy hint.
            if q.pre && colors.copy_hint {
                let mono = mono_family(window);
                let font_size = scale::font(FONT_SIZE).size;
                let hint_run = TextRun {
                    len: PRE_COPY_HINT.len(),
                    font: font(mono.clone()),
                    color: icon,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let hint = window.text_system().shape_line(
                    PRE_COPY_HINT.into(),
                    font_size,
                    &[hint_run],
                    None,
                );
                let lh = px(scale::font(FONT_SIZE).height);
                let (iw, _) = quote_icon_size(true);
                let right = r.right()
                    - px(scale::lg(PRE_ICON_POSITION.0))
                    - px(scale::lg(iw))
                    - px(scale::lg(PRE_COPY_HINT_SKIP));
                let baseline = r.origin.y + px(scale::lg(PRE_HEADER_POSITION.1)) + hint.ascent;
                let top = baseline - (lh + hint.ascent - hint.descent) / 2.;
                let _ = hint.paint(point(right - hint.width, top), lh, window, cx);
            }
            if q.pre && !q.header.is_empty() {
                let mono = mono_family(window);
                let font_size = scale::font(FONT_SIZE).size;
                let run = TextRun {
                    len: q.header.len(),
                    font: font(mono),
                    color: hsla(colors.mono),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(
                    q.header.clone().into(),
                    font_size,
                    &[run],
                    None,
                );
                let lh = px(scale::font(FONT_SIZE).height);
                let ascent = shaped.ascent;
                let descent = shaped.descent;
                let baseline = r.origin.y + px(scale::lg(PRE_HEADER_POSITION.1)) + ascent;
                let top = baseline - (lh + ascent - descent) / 2.;
                let _ = shaped.paint(
                    point(r.origin.x + px(scale::lg(PRE_HEADER_POSITION.0)), top),
                    lh,
                    window,
                    cx,
                );
            }
        }
    }

    fn paint_lines(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        for (k, line) in self.layout.lines.iter().enumerate() {
            let mask = line.clip.map(|c| ContentMask {
                bounds: article::moved(self.layout.extra.clips[c], bounds.origin),
            });
            window.with_content_mask(mask, |window| {
                self.paint_line(k, line, bounds, window, cx);
            });
        }
        // The hidden text fades in while a spoiler is revealed.
        let revealing = self.state.revealed.is_some() && self.reveal_progress() < 1.;
        if self.layout.rich().has_spoilers && revealing {
            window.request_animation_frame();
        }
    }

    fn paint_line(
        &self,
        index: usize,
        line: &Line,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let rich = self.layout.rich();
        let colors = self.colors;
        let mono = mono_family(window);
        let article = self.layout.measured.article;
        let reveal = if rich.has_spoilers {
            self.reveal_progress()
        } else {
            1.
        };
        let selection = self.state.selection.clone().filter(|s| s.start < s.end);
        let text_len = rich.text.len();
        let content = window.content_mask().bounds;
        let paragraph = &rich.paragraphs[line.paragraph];
        let f = scale::font(paragraph.font(self.layout.measured.size).0);
        let lh = px(line.height);
        let top = bounds.origin.y + px(line.y);
        if top > content.bottom() || top + lh < content.origin.y {
            return;
        }
        let left = bounds.origin.x + px(line.x);
        let range = line.range.clone();
        let (fg, select_fg) = match line.tone {
            Tone::Supplementary => (colors.spoiler, colors.select_spoiler),
            Tone::Quote => (colors.quote, colors.quote),
            Tone::Text => (colors.fg, colors.select_fg),
        };
        let first = line.range.start == paragraph.range.start;
        let mirrored = self.layout.measured.rtl;
        // Beside the text's start: its left, or its right.
        let beside = if mirrored {
            line.x + line.avail
        } else {
            line.x
        };
        let own = (paragraph.marker().filter(|_| first)).map(|m| (m, beside));
        let whole = (top, lh);
        let rise = px(line.rise);
        let marks = (self.layout.extra.marks.iter())
            .filter(|(at, ..)| *at == index)
            .map(|(_, m, x)| (m, *x));
        for (marker, x) in own.into_iter().chain(marks) {
            let usual = scale::font(self.layout.measured.size);
            let height = lh.min(px(usual.height));
            let top = top + rise;
            let at = point(bounds.origin.x + px(x), top);
            let ascent = if paragraph.object().is_some() {
                usual.ascent
            } else {
                f.ascent
            };
            let font = (usual.size, top + px(ascent));
            paint_marker(
                marker,
                (at, mirrored),
                height,
                font,
                (hsla(colors.fg), &colors),
                window,
                cx,
            );
        }
        if let Some(object) = paragraph.object() {
            let area = Bounds::new(point(left, top), size(px(line.width), lh));
            if **object != Object::Blank
                && selection
                    .as_ref()
                    .is_some_and(|s| s.start <= range.start && range.end <= s.end)
            {
                window.paint_quad(gpui::fill(area, hsla(colors.select_bg)));
            }
            if **object == Object::Rule {
                window.paint_quad(gpui::fill(area, colors.article.divider));
            }
            return;
        }
        // Runs split at spans and the selection.
        let mut cuts = vec![range.start, range.end];
        if let Some(s) = &selection {
            cuts.extend([s.start, s.end].into_iter().filter(|c| range.contains(c)));
        }
        for s in &rich.spans {
            if s.range.start > range.start && s.range.start < range.end {
                cuts.push(s.range.start);
            }
        }
        let tints = self.state.tints.as_deref().map_or(&[][..], Vec::as_slice);
        for (r, _) in tints {
            cuts.extend(
                [r.start, r.end]
                    .into_iter()
                    .filter(|c| *c > range.start && *c < range.end),
            );
        }
        cuts.sort_unstable();
        cuts.dedup();
        let mut runs = Vec::new();
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if a >= b {
                continue;
            }
            let span = rich.span_at(a);
            let flags = span.map_or(0, |s| s.flags);
            let link = span.and_then(|s| s.link);
            let selected = selection
                .as_ref()
                .is_some_and(|s| s.start <= a && b <= s.end);
            let is_mono = flags & MONO != 0;
            let in_quote_link =
                link.is_some() && !article && line.quote.is_some_and(|q| !rich.quotes[q].pre);
            let syntax = span.map_or(0, |s| s.color);
            let pill = link.is_some_and(|l| rich.pill(l).is_some());
            let color = match (selected, is_mono, link.is_some()) {
                // Its label is painted over it.
                _ if pill => gpui::transparent_black(),
                (_, true, _) if syntax > 0 => hsla(colors.syntax[usize::from(syntax - 1)]),
                (false, true, _) => hsla(colors.mono),
                (true, true, _) => hsla(colors.select_mono),
                (_, false, true) if in_quote_link => hsla(colors.quote),
                (false, false, true) => hsla(colors.link),
                (true, false, true) => hsla(colors.select_link),
                (false, false, false) => hsla(fg),
                (true, false, false) => hsla(select_fg),
            };
            let spoiler = flags & SPOILER != 0
                && reveal < 1.
                && !rich.spoiler_shown(a, self.state.shown_spoilers.as_ref());
            let color = if spoiler {
                let mut c = color;
                c.a *= reveal;
                c
            } else {
                color
            };
            let color = tints
                .iter()
                .find(|(r, _)| r.start <= a && b <= r.end)
                .map_or(color, |(_, tint)| *tint);
            let underline_on = !is_mono
                && (flags & UNDERLINE != 0 || (link.is_some() && self.state.hovered_link == link));
            let thickness = px(scale::lg(1.));
            runs.push(TextRun {
                len: b - a,
                font: run_font(flags, &mono),
                color,
                background_color: None,
                underline: underline_on.then_some(UnderlineStyle {
                    thickness,
                    color: Some(color),
                    wavy: false,
                }),
                strikethrough: (!is_mono && flags & STRIKE != 0).then_some(StrikethroughStyle {
                    thickness,
                    color: Some(color),
                }),
            });
        }
        separate_fonts(&mut runs);
        let (mut display, mut runs) = crate::emoji::shape_text(
            &rich.text[range.clone()],
            range.start,
            &rich.emoji,
            runs,
            f.size,
        );
        let shaped_paragraph = &self.layout.measured.paragraphs[line.paragraph];
        if shaped_paragraph.rtl
            && let Some(first) = runs.first_mut()
        {
            first.len += bidi::MARK.len();
            display.insert_str(0, bidi::MARK);
        }
        let text: SharedString = display.into();
        let shaped = if text.is_empty() {
            None
        } else {
            let shaped = window.text_system().shape_line(text, f.size, &runs, None);
            let lead = shaped_paragraph.lead;
            let wide: Vec<(usize, Pixels)> = (shaped_paragraph.formulas.iter())
                .map(|(at, m)| (at + paragraph.range.start, m))
                .filter(|(at, _)| range.contains(at))
                .map(|(at, m)| (at - range.start + lead, px(m.width)))
                .collect();
            Some(if wide.is_empty() {
                shaped
            } else {
                shaped.with_advances(&wide)
            })
        };
        let mixed = shaped_paragraph.bidi;
        let x_of = |i: usize| -> Pixels {
            if mixed {
                return px(self.layout.caret(line, i));
            }
            shaped
                .as_ref()
                .map_or(px(0.), |s| s.x_for_index(i - range.start))
        };
        // Where a part of the line stands: one piece unless directions mix.
        let spans = |a: usize, b: usize| -> Vec<(Pixels, Pixels)> {
            if mixed {
                let spans = self.layout.spans(line, a, b);
                return spans.iter().map(|(a, b)| (px(*a), px(*b))).collect();
            }
            vec![(x_of(a), x_of(b))]
        };
        // Highlighted text and buttons, under the letters.
        for s in &rich.spans {
            let (a, b) = (s.range.start.max(range.start), s.range.end.min(range.end));
            if a < b && s.flags & MARK != 0 {
                for (from, till) in spans(a, b) {
                    let area =
                        Bounds::from_corners(point(left + from, top), point(left + till, top + lh));
                    window.paint_quad(gpui::fill(area, colors.article.mark));
                }
            }
        }
        // Selection: under the selected characters, to the line's end when it goes
        // on, from its start when it came from above (`fullWidthSelection`).
        if let Some(s) = &selection {
            let from = s.start.max(range.start);
            let till = s.end.min(range.end);
            let till_end = s.end > range.end && range.end < text_len && s.start <= range.end;
            if mixed {
                let mut parts = spans(from, till.max(from));
                // On to the line's end, where the text is read to.
                let space = f.size * (532. / 2048.);
                let full = colors.full_width_selection;
                if till_end && shaped_paragraph.rtl {
                    let from = if full { px(-line.lead) } else { -space };
                    parts.push((from, px(0.)));
                } else if till_end {
                    let width = px(line.width);
                    let till = if full { px(line.avail) } else { width + space };
                    parts.push((width, till));
                }
                for (a, b) in parts {
                    window.paint_quad(gpui::fill(
                        Bounds::from_corners(point(left + a, top), point(left + b, top + lh)),
                        hsla(colors.select_bg),
                    ));
                }
            }
            let span = if mixed {
                None
            } else if till_end && colors.full_width_selection {
                Some((x_of(from.min(range.end)), px(line.avail)))
            } else if till_end {
                let end = shaped.as_ref().map_or(px(0.), |s| s.width);
                // Open Sans' space: 532 / 2048 of the size.
                let space = f.size * (532. / 2048.);
                Some((x_of(from.min(range.end)).min(end), end + space))
            } else if from < till {
                Some((x_of(from), x_of(till)))
            } else {
                None
            };
            if let Some((a, b)) = span
                && b > a
            {
                window.paint_quad(gpui::fill(
                    Bounds::from_corners(point(left + a, top), point(left + b, top + lh)),
                    hsla(colors.select_bg),
                ));
            }
        }
        if let Some(shaped) = &shaped {
            let ascent = shaped.ascent;
            let descent = shaped.descent;
            let baseline = top + rise + px(f.ascent);
            let origin_y = baseline - (lh + ascent - descent) / 2.;
            if !crate::profile::off("text") {
                let _ = shaped.paint(point(left, origin_y), lh, window, cx);
            }
            // The emoji over their spaces; hidden spoilers keep theirs hidden.
            for (r, glyph) in &rich.emoji {
                if r.start < range.start || r.end > range.end {
                    continue;
                }
                let link = rich.span_at(r.start).and_then(|s| s.link);
                if link.is_some_and(|l| rich.pill(l).is_some()) {
                    continue;
                }
                let hidden = rich
                    .span_at(r.start)
                    .is_some_and(|s| s.flags & SPOILER != 0)
                    && reveal < 0.5
                    && !rich.spoiler_shown(r.start, self.state.shown_spoilers.as_ref());
                if hidden {
                    continue;
                }
                let x = left + spans(r.start, r.end).first().map_or(px(0.), |s| s.0);
                if let crate::emoji::Glyph::Formula(id) = glyph {
                    let color = match line.tone {
                        _ if link.is_some() => colors.link,
                        Tone::Supplementary => colors.spoiler,
                        Tone::Quote => colors.quote,
                        Tone::Text => colors.fg,
                    };
                    let at = (x, baseline);
                    crate::formula::paint_inline(*id, f32::from(f.size), at, hsla(color), window);
                    continue;
                }
                let (top, lh) = if line.rise > 0. {
                    (top + rise, px(f.height))
                } else {
                    whole
                };
                crate::emoji::paint_glyph(*glyph, x, top, lh, hsla(colors.fg), window);
            }
        }
        let mut painted: Option<u16> = None;
        for s in &rich.spans {
            let (a, b) = (s.range.start.max(range.start), s.range.end.min(range.end));
            let Some(link) = s.link.filter(|l| a < b && painted != Some(*l)) else {
                continue;
            };
            if let Some(button) = rich.pill(link) {
                painted = Some(link);
                let end = (rich.spans.iter())
                    .filter(|s| s.link == Some(link))
                    .map(|s| s.range.end.min(range.end))
                    .max();
                let (x, till) = (spans(a, end.unwrap_or(b)).into_iter())
                    .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
                    .unwrap_or_default();
                let area = Bounds::from_corners(point(left + x, top), point(left + till, top + lh));
                paint_pill(button, area, &colors.article, window, cx);
            }
        }
    }
}

/// `InlineButtonObject::paint`: a tinted pill with its label.
fn paint_pill(
    button: &BotButton,
    area: Bounds<Pixels>,
    colors: &ArticleColors,
    window: &mut Window,
    cx: &mut App,
) {
    use tdr_data::describe::{BotAction, ButtonColor};
    let label_font = scale::font(PILL_FONT);
    let height = (label_font.height + 2. * scale::lg(PILL_VERTICAL_PADDING))
        .min(f32::from(area.size.height));
    let (bg, mut fg) = match button.color {
        ButtonColor::Primary => colors.primary,
        other => {
            let color = match other {
                ButtonColor::Success => colors.tints[1],
                ButtonColor::Danger => colors.tints[2],
                _ => colors.tints[0],
            };
            (color.opacity(PILL_BG_OPACITY), color)
        }
    };
    if button.action == BotAction::Disabled {
        fg.a *= PILL_DISABLED_OPACITY;
    }
    let top = area.origin.y + (area.size.height - px(height)) / 2.;
    let pill = Bounds::new(point(area.origin.x, top), size(area.size.width, px(height)));
    window.paint_quad(gpui::fill(pill, bg).corner_radii(Corners::all(px(height / 2.))));
    let emoji = crate::emoji::find_all(&button.text);
    let emoji = crate::emoji::with_custom(emoji, &[]);
    let run = TextRun {
        len: button.text.len(),
        font: run_font(BOLD, &FONT_FAMILY.into()),
        color: fg,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let (text, runs) =
        crate::emoji::shape_text(&button.text, 0, &emoji, vec![run], label_font.size);
    let line = (window.text_system()).shape_line(text.into(), label_font.size, &runs, None);
    let lh = px(label_font.height);
    let x = pill.origin.x + (pill.size.width - line.width).max(px(0.)) / 2.;
    let y = pill.origin.y + (pill.size.height - lh) / 2.;
    let mask = ContentMask { bounds: pill };
    window.with_content_mask(Some(mask), |window| {
        let _ = line.paint(point(x, y), lh, window, cx);
        for (r, glyph) in &emoji {
            crate::emoji::paint_glyph(
                *glyph,
                x + crate::one_line::left_of(&line, r),
                y,
                lh,
                fg,
                window,
            );
        }
    });
}

/// The text with its spoilers: the particles are a layer above it that fades out
/// while the hidden text fades in (`_spoilerOpacity`).
pub fn view(
    id: impl Into<ElementId>,
    layout: Rc<Layout>,
    colors: TextColors,
    state: TextState,
    dragging: bool,
    handler: impl Fn(TextEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    use gpui::{ParentElement, Styled};
    let (w, h) = (layout.width, layout.height);
    let reveal = state.revealed.map_or(0., |t| {
        (t.elapsed().as_secs_f32() * 1000. / SPOILER_REVEAL_MS).min(1.)
    });
    let spoilers = (layout.rich().has_spoilers && reveal < 1.)
        .then(|| layout.spoiler_rects(state.selection.as_ref(), None))
        .filter(|r| !r.is_empty());
    let text = RichText::new(id, layout, colors, state, dragging, handler);
    let mut root = gpui::div()
        .relative()
        .flex_none()
        .w(px(w))
        .h(px(h))
        .child(text);
    if let Some(rects) = spoilers {
        let (normal, selected) = (colors.spoiler, colors.select_spoiler);
        root = root.child(
            gpui::div()
                .absolute()
                .top_0()
                .left_0()
                .w(px(w))
                .h(px(h))
                .opacity(1. - reveal)
                .child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let frame = crate::spoiler::current_frame();
                            for (r, sel) in &rects {
                                let rect = Bounds::new(bounds.origin + r.origin, r.size);
                                let color = if *sel { selected } else { normal };
                                crate::spoiler::fill(rect, bounds.origin, color, frame, window);
                            }
                            crate::spoiler::schedule();
                        },
                    )
                    .w(px(w))
                    .h(px(h)),
                ),
        );
    }
    root.into_any_element()
}

fn color_to_u32(c: Hsla) -> u32 {
    let rgba = gpui::Rgba::from(c);
    let b = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    (b(rgba.r) << 24) | (b(rgba.g) << 16) | (b(rgba.b) << 8) | b(rgba.a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(range: Range<usize>, kind: Kind) -> TextEntity {
        TextEntity { range, kind }
    }

    #[test]
    fn quotes_get_their_own_paragraphs() {
        // "ab" + quote "cd" in the middle of a line + "ef".
        let r = prepare("abcdef", &[e(2..4, Kind::Blockquote { collapsed: false })]);
        assert_eq!(r.text, "ab\ncd\nef");
        let quotes: Vec<_> = r.paragraphs.iter().map(|p| p.quote).collect();
        assert_eq!(quotes, [None, Some(0), None]);
        // Line feeds already there are kept, none added.
        let r = prepare(
            "ab\ncd\nef",
            &[e(3..5, Kind::Blockquote { collapsed: false })],
        );
        assert_eq!(r.text, "ab\ncd\nef");
        let quotes: Vec<_> = r.paragraphs.iter().map(|p| p.quote).collect();
        assert_eq!(quotes, [None, Some(0), None]);
        // A quote that takes the line feed after it ends there.
        let r = prepare(
            "ab\ncd\nef",
            &[e(3..6, Kind::Blockquote { collapsed: false })],
        );
        assert_eq!(r.text, "ab\ncd\nef");
        let quotes: Vec<_> = r.paragraphs.iter().map(|p| p.quote).collect();
        assert_eq!(quotes, [None, Some(0), None]);
        // Several lines in one quote.
        let r = prepare("x\ny\nz", &[e(0..3, Kind::Blockquote { collapsed: false })]);
        let quotes: Vec<_> = r.paragraphs.iter().map(|p| p.quote).collect();
        assert_eq!(quotes, [Some(0), Some(0), None]);
    }

    #[test]
    fn code_blocks_keep_their_code() {
        let r = prepare(
            "see\nfn main() {}\nok",
            &[e(4..16, Kind::Pre("rust".into()))],
        );
        assert_eq!(r.quotes[0].header, "rust");
        assert_eq!(r.quotes[0].code, "fn main() {}");
        assert!(r.spans.iter().any(|s| s.flags & MONO != 0));
        let r = prepare("x", &[e(0..1, Kind::Pre(String::new()))]);
        assert_eq!(r.quotes[0].header, "");
    }

    #[test]
    fn spans_and_links() {
        let r = prepare(
            "bold link code",
            &[
                e(0..4, Kind::Bold),
                e(5..9, Kind::Url("https://a.b".into())),
                e(10..14, Kind::Code),
                e(0..2, Kind::Italic),
            ],
        );
        assert_eq!(r.span_at(0).unwrap().flags, BOLD | ITALIC);
        assert_eq!(r.span_at(2).unwrap().flags, BOLD);
        let link = r.span_at(6).unwrap().link.unwrap();
        assert_eq!(r.link(link), Some(&Link::HiddenUrl("https://a.b".into())));
        let code = r.span_at(11).unwrap();
        assert_eq!(code.flags, MONO);
        assert_eq!(r.link(code.link.unwrap()), Some(&Link::Code("code".into())));
        // Overlapping links: the first wins.
        let r = prepare(
            "abcd",
            &[e(0..3, Kind::Mention), e(1..4, Kind::Url("u".into()))],
        );
        assert_eq!(r.links, [Link::Mention("abc".into())]);
    }

    #[test]
    fn breaks_skip_slashes_and_dots() {
        let b = break_points("a b/c.d e");
        // After "a " and "e" end; not after '/' or '.'.
        assert!(b.contains(&2));
        assert!(!b.contains(&4));
        assert!(!b.contains(&6));
        assert!(b.contains(&9));
    }
}
