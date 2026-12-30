//! The layout of articles (`iv/markdown/iv_markdown_article_layout_*`): quotes,
//! details, tables and embedded posts hold other blocks, so the paragraphs are
//! laid out as a tree. What stands around the text (boxes, borders, arrows) is
//! kept as [`Decor`] and painted under it.

use std::ops::Range;
use std::sync::Arc;

use gpui::{Bounds, Corners, Hsla, Pixels, Window, point, px, size};
use tdr_data::media::MediaView;
use tdr_data::rich::{Align, BlockStyle, Frame, FrameKind, Marker, Object, Table};

use super::{
    BLOCKQUOTE_PADDING, Layout, Line, MARKER_SKIP, MARKER_WIDTH, MEDIA_IN_BUBBLE_SKIP, Measured,
    QUOTE_COLLAPSED_LINES, QUOTE_RADIUS, QUOTE_VERTICAL_SKIP, ShapedParagraph, TASK_SIZE,
    TextColors, View, with_alpha, wrap,
};
use crate::icons::Icon;
use crate::scale;

/// messageMarkdownPullquote.
const PULL_PADDING: f32 = 8.;
const PULL_MAX_WIDTH: f32 = 280.;
/// `PullquoteIconReserveWidth`: the icon and its position.
const PULL_ICON: (f32, f32) = (16., 12.);
const PULL_ICON_POSITION: (f32, f32) = (4., 4.);
/// messageMarkdownDetails.
const DETAILS_PADDING_Y: f32 = 11.;
const DETAILS_PADDING_X: f32 = 4.;
const DETAILS_ICON: f32 = 18.;
const DETAILS_ICON_SKIP: f32 = 8.;
/// messageMarkdownTable.
const CELL_PADDING: (f32, f32) = (6., 8.);
const TABLE_BORDER: f32 = 1.;
const TABLE_RADIUS: f32 = 6.;
const TABLE_CAPTION_SKIP: f32 = 6.;
const TABLE_MIN_COLUMN: f32 = 96.;
const TABLE_OVERFLOW: f32 = 3.;
const SCROLLBAR_SKIP: f32 = 3.;
const SCROLLBAR_HEIGHT: f32 = 10.;
const SCROLLBAR_MIN_THUMB: f32 = 20.;
/// A quote's author, a table's header.
const AUTHOR_LINE: f32 = 20.;
/// defaultMarkdownEmbedPost.
const POST_ACCENT: f32 = 3.;
const POST_ACCENT_SKIP: f32 = 12.;
const POST_PADDING: f32 = 8.;
const POST_AVATAR: f32 = 40.;
const POST_HEADER_GAP: f32 = 10.;

/// The scrolls of formulas (by their paragraphs) among those of tables (by
/// their frames).
pub(crate) const FORMULA_SCROLL: u16 = 1 << 15;

/// What color a line has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tone {
    #[default]
    Text,
    /// Captions and footers: `supplementaryTextColor`, the date's.
    Supplementary,
    /// A quote's author.
    Quote,
}

pub(super) enum Decor {
    /// `fold`: it can be shown whole (`Some(false)`) or cut again.
    Quote {
        bounds: Bounds<Pixels>,
        fold: Option<bool>,
    },
    Pull(Bounds<Pixels>),
    Divider(Bounds<Pixels>),
    /// The arrow of details in this box.
    Arrow {
        bounds: Bounds<Pixels>,
        open: bool,
    },
    /// A header's or a striped cell.
    Cell(Bounds<Pixels>, Corners<Pixels>),
    /// A table's outline and the lines between its cells.
    Grid(Bounds<Pixels>, Vec<Bounds<Pixels>>),
    /// More of the table is hidden there.
    Overflow(Bounds<Pixels>),
    Scrollbar(Bounds<Pixels>, Bounds<Pixels>),
    Bar(Bounds<Pixels>),
}

/// A table wider than the message.
#[derive(Clone, Debug)]
pub struct Scroller {
    pub id: u16,
    pub viewport: Bounds<Pixels>,
    pub track: Bounds<Pixels>,
    pub thumb: Bounds<Pixels>,
    pub at: f32,
    pub max: f32,
}

/// What an article's layout has besides its lines.
#[derive(Default)]
pub(super) struct Extra {
    /// With the part of the text that shows it.
    pub decor: Vec<(Decor, Option<usize>)>,
    pub clips: Vec<Bounds<Pixels>>,
    /// Table cells and their lines (for hit tests).
    pub zones: Vec<(Bounds<Pixels>, Range<usize>)>,
    /// A click there opens or closes the frame.
    pub toggles: Vec<(Bounds<Pixels>, u16)>,
    /// Markers of list items that start with a frame, beside a line.
    pub marks: Vec<(usize, Marker, f32)>,
    pub scrollers: Vec<Scroller>,
    /// Related articles, by their paragraphs.
    pub cards: Vec<(usize, CardLayout)>,
    pub codes: Vec<super::QuoteBox>,
    pub avatars: Vec<(Arc<MediaView>, Bounds<Pixels>)>,
}

/// The blocks as a tree: a paragraph, or a frame and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Node {
    Text(usize),
    Frame(usize, Vec<Node>),
}

/// The paragraphs (by their starts) in their frames (in the order of their
/// numbers: a frame comes before what it holds).
pub(super) fn tree(starts: &[usize], frames: &[(Range<usize>, Frame)]) -> Vec<Node> {
    fn level(
        starts: &[usize],
        frames: &[(Range<usize>, Frame)],
        (k, f): (&mut usize, &mut usize),
        end: usize,
    ) -> Vec<Node> {
        let mut out = Vec::new();
        while let Some(start) = starts.get(*k).filter(|s| **s <= end) {
            if let Some((range, _)) = frames.get(*f).filter(|(r, _)| r.start <= *start) {
                let at = *f;
                *f += 1;
                let inner = level(starts, frames, (&mut *k, &mut *f), range.end);
                if !inner.is_empty() {
                    out.push(Node::Frame(at, inner));
                }
            } else {
                out.push(Node::Text(*k));
                *k += 1;
            }
        }
        out
    }
    level(starts, frames, (&mut 0, &mut 0), usize::MAX)
}

#[derive(Clone, Copy)]
struct Context {
    /// Not in a frame: pictures take the bubble's whole width.
    top: bool,
    align: Align,
    /// The color of captions.
    caption: Tone,
    /// Lines at least this tall (style pixels).
    line: f32,
}

/// `QuoteFold`: how much of a collapsed quote is still shown.
struct Fold {
    left: usize,
    collapsed: bool,
    ended: bool,
    refused: bool,
    exceeded: bool,
}

struct Flow<'a> {
    m: &'a Measured,
    view: &'a View,
    flush_top: bool,
    lines: Vec<Line>,
    extra: Extra,
    y: f32,
    clip: Option<usize>,
    fold: Option<Fold>,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

fn quote_paddings() -> (f32, f32, f32, f32) {
    let [l, t, r, b] = BLOCKQUOTE_PADDING;
    let skip = scale::lg(QUOTE_VERTICAL_SKIP);
    (
        scale::lg(l),
        scale::lg(t) + skip,
        scale::lg(r),
        scale::lg(b) + skip,
    )
}

fn pull_reserve() -> f32 {
    scale::lg(PULL_ICON.0) + scale::lg(PULL_ICON_POSITION.0)
}

/// Where an item's text starts.
pub(super) fn indent(depth: u8, marker_width: f32) -> f32 {
    if depth == 0 {
        return 0.;
    }
    f32::from(depth - 1) * scale::lg(MARKER_WIDTH + MARKER_SKIP)
        + marker_width.ceil().max(scale::lg(MARKER_WIDTH))
        + scale::lg(MARKER_SKIP)
}

impl Measured {
    /// What a list's marker leaves for the text: it stands at the left, or at
    /// the right of an article read from right to left.
    fn beside_marker(&self, x: f32, width: f32, indent: f32) -> (f32, f32) {
        let x = if self.rtl { x } else { x + indent };
        (x, (width - indent).max(1.))
    }

    fn is_new_block(&self, node: &Node) -> bool {
        match node {
            Node::Text(k) => (self.rich.paragraphs[*k].block.as_ref()).is_none_or(|b| b.1),
            Node::Frame(..) => true,
        }
    }

    /// The first blocks of a frame: how many nodes they take.
    fn blocks_end(&self, nodes: &[Node], blocks: usize) -> usize {
        let mut seen = 0;
        for (at, node) in nodes.iter().enumerate() {
            if self.is_new_block(node) {
                if seen == blocks {
                    return at;
                }
                seen += 1;
            }
        }
        nodes.len()
    }

    /// The width the blocks ask for.
    pub(super) fn natural_nodes(&self, nodes: &[Node]) -> f32 {
        let widths = nodes.iter().map(|node| match node {
            Node::Text(k) => {
                let quote = self.rich.paragraphs[*k].quote;
                self.natural[*k] + self.indents[*k] + quote.map_or(0., |q| self.quote_min[q])
            }
            Node::Frame(f, inner) => {
                let own = match &self.rich.frames[*f].1.kind {
                    FrameKind::Quote { .. } => {
                        let (l, _, r, _) = quote_paddings();
                        self.natural_nodes(inner) + l + r
                    }
                    FrameKind::Pull => {
                        self.natural_nodes(inner).min(scale::lg(PULL_MAX_WIDTH))
                            + 2. * pull_reserve()
                    }
                    FrameKind::Details { .. } => {
                        let icon = scale::lg(DETAILS_ICON) + scale::lg(DETAILS_ICON_SKIP);
                        self.natural_nodes(inner) + icon
                    }
                    FrameKind::Table(table) => {
                        let grid = Grid::new(self, table, inner);
                        let title = &inner[..grid.first_cell];
                        grid.preferred_width().max(self.natural_nodes(title))
                    }
                    FrameKind::Cell(_) => self.natural_nodes(inner),
                    FrameKind::Post { .. } => {
                        self.natural_nodes(inner)
                            + scale::lg(POST_ACCENT)
                            + scale::lg(POST_ACCENT_SKIP)
                            + 2. * scale::lg(POST_PADDING)
                    }
                };
                own + self.frame_indents[*f]
            }
        });
        widths.fold(0., f32::max)
    }

    /// The article at `width`, the skip block (the time's place) at its end.
    pub(super) fn layout_article(
        self: &std::rc::Rc<Self>,
        width: f32,
        (skip_w, skip_h): (f32, f32),
        flush_top: bool,
        view: &View,
    ) -> Layout {
        let mut flow = Flow {
            m: self,
            view,
            flush_top,
            lines: Vec::new(),
            extra: Extra::default(),
            y: 0.,
            clip: None,
            fold: None,
        };
        let context = Context {
            top: true,
            align: Align::Start,
            caption: Tone::Supplementary,
            line: 0.,
        };
        flow.nodes(&self.nodes, 0., width, context);
        let last_text = match self.nodes.last() {
            Some(Node::Text(k)) => {
                let p = &self.rich.paragraphs[*k];
                if p.object().is_some_and(|o| crate::ui::article::is_media(o)) {
                    flow.y += scale::lg(MEDIA_IN_BUBBLE_SKIP);
                }
                p.object().is_none() && p.quote.is_none()
            }
            _ => false,
        };
        let rtl = self.paragraphs.last().is_some_and(|p| p.rtl);
        let inline = last_text
            && !rtl
            && (flow.lines.last()).is_some_and(|l| l.x + l.width + skip_w <= width);
        if !inline {
            flow.y += skip_h;
        }
        Layout {
            measured: self.clone(),
            width,
            real_width: width,
            height: flow.y,
            lines: flow.lines,
            boxes: std::mem::take(&mut flow.extra.codes),
            extra: flow.extra,
        }
    }
}

impl Flow<'_> {
    /// Whether the frame is open: the message's own choice, or the click's.
    fn toggled(&self, id: u16, start: bool) -> bool {
        start != self.view.toggled.contains(&id)
    }

    fn decorate(&mut self, decor: Decor) {
        self.extra.decor.push((decor, self.clip));
    }

    /// A place for what is known after the content: painted under it.
    fn reserve(&mut self) -> usize {
        self.decorate(Decor::Bar(Bounds::default()));
        self.extra.decor.len() - 1
    }

    fn nodes(&mut self, nodes: &[Node], x: f32, width: f32, context: Context) {
        let mut at = 0;
        while at < nodes.len() {
            match &nodes[at] {
                Node::Text(k) => {
                    let code = self.m.rich.paragraphs[*k].quote;
                    if let Some(q) = code {
                        // Lines of one code block share its box.
                        let mut till = at + 1;
                        while matches!(nodes.get(till), Some(Node::Text(k))
                            if self.m.rich.paragraphs[*k].quote == Some(q))
                        {
                            till += 1;
                        }
                        self.code(q, &nodes[at..till], x, width);
                        at = till;
                        continue;
                    }
                    self.paragraph(*k, x, width, context);
                }
                Node::Frame(f, inner) => self.frame(*f, inner, x, width, context),
            }
            at += 1;
        }
    }

    /// What isn't text ends the lines of a collapsed quote, or keeps the quote
    /// whole when it comes first. `true`: hidden.
    fn fold_barrier(&mut self) -> bool {
        let Some(fold) = &mut self.fold else {
            return false;
        };
        if !fold.ended && !fold.refused {
            if fold.left < QUOTE_COLLAPSED_LINES {
                fold.ended = true;
            } else {
                fold.refused = true;
            }
        }
        if !fold.ended {
            return false;
        }
        fold.exceeded = true;
        fold.collapsed
    }

    fn block_skip(&mut self, k: usize) {
        if let Some((block, true)) = &self.m.rich.paragraphs[k].block {
            self.y += scale::lg(f32::from(block.skip));
        }
    }

    fn push_line(&mut self, line: Line) {
        self.lines.push(Line {
            clip: self.clip,
            ..line
        });
    }

    /// A code block (`pre`) in its box; its long lines wrap.
    fn code(&mut self, q: usize, nodes: &[Node], x: f32, width: f32) {
        if self.fold_barrier() {
            return;
        }
        let [l, t, r, b] = super::quote_padding(&self.m.rich.quotes[q]);
        if let Some(Node::Text(k)) = nodes.first() {
            self.block_skip(*k);
        }
        let top = self.y;
        self.y += t;
        for node in nodes {
            let Node::Text(k) = node else { continue };
            let (x, width) = self.m.beside_marker(x, width, self.m.indents[*k]);
            self.text_lines(
                *k,
                x + l,
                (width - l - r).max(1.),
                Align::Start,
                Tone::Text,
                0.,
            );
        }
        self.y += b;
        let indent = nodes.first().map_or(0., |n| match n {
            Node::Text(k) => self.m.indents[*k],
            Node::Frame(..) => 0.,
        });
        let (x, width) = self.m.beside_marker(x, width, indent);
        self.extra.codes.push(super::QuoteBox {
            quote: q,
            bounds: rect(x, top, width, self.y - top),
            fold: None,
        });
    }

    fn text_lines(&mut self, k: usize, x: f32, width: f32, align: Align, tone: Tone, line: f32) {
        let m = self.m;
        let p = &m.rich.paragraphs[k];
        let (font_size, style_line) = p.font(m.size);
        let font = scale::font(font_size);
        let height = font.height;
        let extra = (scale::lg(style_line.max(line)) - height).max(0.);
        let text = &m.rich.text[p.range.clone()];
        let shaped = &m.paragraphs[k];
        for range in wrap(text, shaped, width) {
            if let Some(fold) = &mut self.fold
                && !fold.refused
            {
                if fold.left == 0 {
                    fold.ended = true;
                    fold.exceeded = true;
                    if fold.collapsed {
                        return;
                    }
                } else {
                    fold.left -= 1;
                }
            }
            let line_width = shaped.x(range.end) - shaped.x(range.start);
            let shift = match align {
                Align::Start if !shaped.rtl => 0.,
                Align::Center => (width - line_width) / 2.,
                Align::Start | Align::End => width - line_width,
            };
            let usual = (font.ascent, height - font.ascent);
            let (over, under) = shaped.formula_room(&range, usual);
            let height = height + over + under;
            self.push_line(Line {
                paragraph: k,
                rise: over,
                range: p.range.start + range.start..p.range.start + range.end,
                x: x + shift.max(0.),
                y: self.y + extra / 2.,
                width: line_width,
                avail: width - shift.max(0.),
                lead: shift.max(0.),
                quote: p.quote,
                height,
                tone,
                clip: None,
            });
            self.y += height + extra;
        }
    }

    fn paragraph(&mut self, k: usize, x: f32, width: f32, context: Context) {
        let m = self.m;
        let p = &m.rich.paragraphs[k];
        let indent = m.indents[k];
        let (x, width) = m.beside_marker(x, width, indent);
        if let Some(object) = p.object() {
            if self.fold_barrier() {
                return;
            }
            self.object(k, object, x, width, context.top && indent == 0.);
            return;
        }
        // The author stays under a collapsed quote.
        let author = context.caption == Tone::Quote
            && matches!(p.style(), Some(BlockStyle::Caption))
            && self.fold.is_some();
        let fold = if author { self.fold.take() } else { None };
        if self.fold.as_ref().is_some_and(|f| f.ended && f.collapsed) {
            return;
        }
        self.block_skip(k);
        let (tone, line) = match p.style() {
            Some(BlockStyle::Caption) if context.caption == Tone::Quote => {
                (Tone::Quote, AUTHOR_LINE)
            }
            Some(BlockStyle::Caption) => (context.caption, 0.),
            // Only its font is smaller (`messageMarkdownFooterStyle`).
            Some(BlockStyle::Footer) => (Tone::Text, 0.),
            _ => (Tone::Text, context.line),
        };
        let top = self.y;
        self.text_lines(k, x, width, context.align, tone, line);
        if matches!(p.marker(), Some(Marker::Task(_))) {
            self.y = self.y.max(top + scale::lg(TASK_SIZE));
        }
        if fold.is_some() {
            self.fold = fold;
        }
    }

    fn object(&mut self, k: usize, object: &Object, x: f32, width: f32, top: bool) {
        use crate::ui::article;
        self.block_skip(k);
        let wide = top && article::is_media(object);
        let pad = if wide {
            article::bubble_padding().0
        } else {
            0.
        };
        let (x, w) = (x - pad, width + 2. * pad);
        if wide && k == 0 {
            self.y = if self.flush_top {
                -article::bubble_padding().1
            } else {
                scale::lg(MEDIA_IN_BUBBLE_SKIP)
            };
        }
        if let Object::Formula(tex) = object {
            self.formula(k, tex, x, w);
            return;
        }
        let height = match self.m.cards.get(&k) {
            Some(card) => {
                let card = card.layout(w);
                let height = card.height;
                self.extra.cards.push((k, card));
                height
            }
            None => article::height(object, w),
        };
        self.push_line(Line {
            paragraph: k,
            range: self.m.rich.paragraphs[k].range.clone(),
            x,
            y: self.y,
            width: w,
            avail: w,
            lead: 0.,
            rise: 0.,
            quote: None,
            height,
            tone: Tone::Text,
            clip: None,
        });
        self.y += height;
    }

    /// `LayoutDisplayMathBlockGeometry`: in the middle, or moved sideways when
    /// it is wider than its place.
    fn formula(&mut self, k: usize, tex: &str, x: f32, width: f32) {
        use crate::ui::article;
        let (full, height) = article::formula_size(tex);
        let (pad_x, pad_y) = article::formula_padding();
        let (x, shown) = (x + pad_x, (width - 2. * pad_x).max(1.));
        let max = (full - shown).max(0.);
        self.y += pad_y;
        let top = self.y;
        self.push_line(Line {
            paragraph: k,
            range: self.m.rich.paragraphs[k].range.clone(),
            x,
            y: top,
            width: shown,
            avail: shown,
            lead: 0.,
            rise: 0.,
            quote: None,
            height,
            tone: Tone::Text,
            clip: None,
        });
        self.y += height;
        if max >= 0.5 {
            // Frames count from the other end.
            self.scroller(FORMULA_SCROLL | k as u16, (x, top), (shown, height), full);
        }
        self.y += pad_y;
    }

    /// The marks at the sides of what is wider than it is shown, and its
    /// scrollbar.
    fn scroller(&mut self, id: u16, (x, top): (f32, f32), (shown, height): (f32, f32), full: f32) {
        let max = full - shown;
        let at = self.scrolled(id, max);
        let edge = scale::lg(TABLE_OVERFLOW);
        if at > 0. {
            self.decorate(Decor::Overflow(rect(x, top, edge, height)));
        }
        if at < max {
            self.decorate(Decor::Overflow(rect(x + shown - edge, top, edge, height)));
        }
        self.y += scale::lg(SCROLLBAR_SKIP);
        let track = rect(x, self.y, shown, scale::lg(SCROLLBAR_HEIGHT));
        let thumb_w = (shown * shown / full).max(scale::lg(SCROLLBAR_MIN_THUMB));
        let thumb_x = x + (shown - thumb_w) * at / max;
        let thumb = rect(thumb_x, self.y, thumb_w, scale::lg(SCROLLBAR_HEIGHT));
        self.y += scale::lg(SCROLLBAR_HEIGHT);
        self.decorate(Decor::Scrollbar(track, thumb));
        self.extra.scrollers.push(Scroller {
            id,
            viewport: rect(x, top, shown, height),
            track,
            thumb,
            at,
            max,
        });
    }

    fn scrolled(&self, id: u16, max: f32) -> f32 {
        let saved = (self.view.scroll.iter()).find(|(k, _)| *k == id);
        saved.map_or(0., |(_, at)| at.clamp(0., max))
    }

    fn frame(&mut self, f: usize, inner: &[Node], x: f32, width: f32, context: Context) {
        let m = self.m;
        let frame = &m.rich.frames[f].1;
        if self.fold_barrier() {
            return;
        }
        // A quote inside of a quote folds on its own.
        let fold = self.fold.take();
        self.y += scale::lg(f32::from(frame.skip));
        let indent = m.frame_indents[f];
        let (x, width) = m.beside_marker(x, width, indent);
        let first_line = self.lines.len();
        let inside = Context {
            top: false,
            align: Align::Start,
            caption: context.caption,
            line: 0.,
        };
        match &frame.kind {
            FrameKind::Quote { collapsed } => self.quote(frame.id, *collapsed, inner, x, width),
            FrameKind::Pull => self.pull(inner, x, width),
            FrameKind::Details { open } => {
                let open = self.toggled(frame.id, *open);
                self.details(frame.id, open, inner, (x, width), context.top, inside);
            }
            FrameKind::Table(table) => self.table(frame.id, table, inner, x, width),
            FrameKind::Cell(_) => self.nodes(inner, x, width, inside),
            FrameKind::Post { avatar, header } => {
                self.post(avatar.as_ref(), usize::from(*header), inner, x, width);
            }
        }
        if let Some(marker) = &frame.marker
            && self.lines.len() > first_line
        {
            let x = if m.rtl { x + width } else { x };
            self.extra.marks.push((first_line, marker.clone(), x));
        }
        self.fold = fold;
    }

    fn quote(&mut self, id: u16, collapsed: bool, inner: &[Node], x: f32, width: f32) {
        let (l, t, r, b) = quote_paddings();
        let box_at = self.reserve();
        let top = self.y;
        self.y += t;
        // A click shows it whole, another cuts it again.
        let open = collapsed && self.view.toggled.contains(&id);
        self.fold = collapsed.then_some(Fold {
            left: QUOTE_COLLAPSED_LINES,
            collapsed: !open,
            ended: false,
            refused: false,
            exceeded: false,
        });
        let context = Context {
            top: false,
            align: Align::Start,
            caption: Tone::Quote,
            line: 0.,
        };
        self.nodes(inner, x + l, (width - l - r).max(1.), context);
        self.y += b;
        let bounds = rect(x, top, width, self.y - top);
        let fold = (self.fold.take()).filter(|f| f.exceeded).map(|_| open);
        if fold.is_some() {
            self.extra.toggles.push((bounds, id));
        }
        self.extra.decor[box_at].0 = Decor::Quote { bounds, fold };
    }

    /// A centered box as wide as its text.
    fn pull(&mut self, inner: &[Node], x: f32, width: f32) {
        let reserve = pull_reserve();
        let box_at = self.reserve();
        let top = self.y;
        self.y += scale::lg(PULL_PADDING);
        let available = (width - 2. * reserve).max(1.);
        let content = available.min(scale::lg(PULL_MAX_WIDTH));
        let left = x + reserve + (available - content) / 2.;
        let first = self.lines.len();
        let context = Context {
            top: false,
            align: Align::Center,
            caption: Tone::Quote,
            line: 0.,
        };
        self.nodes(inner, left, content, context);
        self.y += scale::lg(PULL_PADDING);
        let tight = (self.lines[first..].iter()).fold(1., |w: f32, l| w.max(l.width.ceil()));
        let outer = tight.min(content) + 2. * reserve;
        let bounds = rect(x + (width - outer) / 2., top, outer, self.y - top);
        self.extra.decor[box_at].0 = Decor::Pull(bounds);
    }

    fn details(
        &mut self,
        id: u16,
        open: bool,
        inner: &[Node],
        (x, width): (f32, f32),
        top_level: bool,
        context: Context,
    ) {
        // At the top its line crosses the whole bubble, its text stands with
        // the message's.
        let (outer_x, outer_w, pad) = if top_level {
            let pad = crate::ui::article::bubble_padding().0;
            (x - pad, width + 2. * pad, pad)
        } else {
            (x, width, scale::lg(DETAILS_PADDING_X))
        };
        let (x, width) = (outer_x + pad, (outer_w - 2. * pad).max(1.));
        let title_till = self.m.blocks_end(inner, 1);
        let top = self.y;
        self.y += scale::lg(DETAILS_PADDING_Y);
        let icon = scale::lg(DETAILS_ICON);
        let rtl = self.m.rtl;
        let before = icon + scale::lg(DETAILS_ICON_SKIP);
        let text_x = if rtl { x } else { x + before };
        let icon_x = if rtl { x + width - icon } else { x };
        let text_top = self.y;
        let first = self.lines.len();
        self.nodes(
            &inner[..title_till],
            text_x,
            (width - before).max(1.),
            context,
        );
        let text_h = self.y - text_top;
        if text_h < icon {
            for line in &mut self.lines[first..] {
                line.y += (icon - text_h) / 2.;
            }
            self.y = text_top + icon;
        }
        self.y += scale::lg(DETAILS_PADDING_Y);
        let header = rect(outer_x, top, outer_w, self.y - top);
        self.decorate(Decor::Arrow {
            bounds: rect(icon_x, top + (self.y - top - icon) / 2., icon, icon),
            open,
        });
        self.extra.toggles.push((header, id));
        if open {
            self.y += scale::lg(DETAILS_PADDING_Y);
            self.nodes(&inner[title_till..], x, width, context);
            self.y += scale::lg(DETAILS_PADDING_Y);
        }
        let line = scale::lg(1.);
        self.decorate(Decor::Divider(rect(outer_x, self.y - line, outer_w, line)));
    }

    fn post(
        &mut self,
        avatar: Option<&Arc<MediaView>>,
        header: usize,
        inner: &[Node],
        x: f32,
        width: f32,
    ) {
        let bar_at = self.reserve();
        let top = self.y;
        let bar = scale::lg(POST_ACCENT);
        let left = bar + scale::lg(POST_ACCENT_SKIP) + scale::lg(POST_PADDING);
        let content = (width - left - scale::lg(POST_PADDING)).max(1.);
        let x_text = x + left;
        let context = Context {
            top: false,
            align: Align::Start,
            caption: Tone::Supplementary,
            line: 0.,
        };
        let split = self.m.blocks_end(inner, header);
        if header > 0 || avatar.is_some() {
            let side = scale::lg(POST_AVATAR);
            let beside = avatar.map_or(0., |_| side + scale::lg(POST_HEADER_GAP));
            let first = self.lines.len();
            if header > 0 {
                self.nodes(
                    &inner[..split],
                    x_text + beside,
                    (content - beside).max(1.),
                    context,
                );
            }
            let text_h = self.y - top;
            let height = avatar.map_or(text_h, |_| text_h.max(side));
            for line in &mut self.lines[first..] {
                line.y += (height - text_h) / 2.;
            }
            if let Some(avatar) = avatar {
                let bounds = rect(x_text, top + (height - side) / 2., side, side);
                self.extra.avatars.push((avatar.clone(), bounds));
            }
            self.y = top + height;
        }
        let from = if header > 0 { split } else { 0 };
        self.nodes(&inner[from..], x_text, content, context);
        self.extra.decor[bar_at].0 = Decor::Bar(rect(x, top, bar, self.y - top));
    }

    fn table(&mut self, id: u16, table: &Table, inner: &[Node], x: f32, width: f32) {
        let grid = Grid::new(self.m, table, inner);
        let context = Context {
            top: false,
            align: Align::Start,
            caption: Tone::Supplementary,
            line: 0.,
        };
        if grid.first_cell > 0 {
            self.nodes(&inner[..grid.first_cell], x, width, context);
            self.y += scale::lg(TABLE_CAPTION_SKIP);
        }
        if table.cells.is_empty() {
            return;
        }
        let border = grid.border;
        let columns = grid.widths(width);
        // Where each column starts, and the end.
        let mut xs = vec![border];
        for w in &columns {
            xs.push(xs[xs.len() - 1] + w + border);
        }
        let full = xs[xs.len() - 1];
        let max = (full - width).max(0.);
        let max = if max < 0.5 { 0. } else { max };
        let shown = full.min(width);
        let at = self.scrolled(id, max);
        let origin = x - at;
        let top = self.y;
        let clip_before = self.clip;
        let clip = self.extra.clips.len();
        self.extra.clips.push(Bounds::default());
        self.clip = Some(clip);

        // The texts, each at the top for now, then the rows' heights.
        let (pad_x, pad_y) = grid.padding;
        let mut laid = Vec::with_capacity(table.cells.len());
        for (k, cell) in table.cells.iter().enumerate() {
            let first = self.lines.len();
            self.y = 0.;
            let (from, till) = grid.span(k);
            let left = origin + xs[from] + pad_x;
            let w = (xs[till] - border - xs[from] - 2. * pad_x).max(1.);
            if let Some(nodes) = grid.texts[k] {
                let context = Context {
                    align: cell.align,
                    line: if cell.header { AUTHOR_LINE } else { 0. },
                    ..context
                };
                self.nodes(nodes, left, w, context);
            } else {
                self.y = scale::font(self.m.size).height;
            }
            laid.push((first..self.lines.len(), self.y));
        }
        let mut heights = vec![0_f32; usize::from(table.rows)];
        for spanned in [false, true] {
            for (cell, (_, text_h)) in table.cells.iter().zip(&laid) {
                if (cell.rowspan > 1) != spanned {
                    continue;
                }
                let rows = usize::from(cell.row)..usize::from(cell.row + cell.rowspan);
                let has = heights[rows.clone()].iter().sum::<f32>()
                    + border * f32::from(cell.rowspan - 1);
                let needs = text_h + 2. * pad_y;
                heights[rows.end - 1] += (needs - has).max(0.);
            }
        }
        let mut ys = vec![border];
        for h in &heights {
            ys.push(ys[ys.len() - 1] + h + border);
        }
        let height = ys[ys.len() - 1];
        let radius = px(scale::lg(TABLE_RADIUS));
        let mut inner_lines = Vec::new();
        let last = (columns.len(), heights.len());
        for (k, (cell, (lines, text_h))) in table.cells.iter().zip(&laid).enumerate() {
            let (from, till) = grid.span(k);
            let (row, row_till) = (usize::from(cell.row), usize::from(cell.row + cell.rowspan));
            let (left, right) = (origin + xs[from], origin + xs[till] - border);
            let (cell_top, bottom) = (top + ys[row], top + ys[row_till] - border);
            let free = (bottom - cell_top - 2. * pad_y - text_h).max(0.);
            let shift = match cell.valign {
                Align::Start => 0.,
                Align::Center => free / 2.,
                Align::End => free,
            };
            for line in &mut self.lines[lines.clone()] {
                line.y += cell_top + pad_y + shift;
            }
            let bounds = rect(left, cell_top, right - left, bottom - cell_top);
            if cell.header || (table.striped && cell.row % 2 == 0) {
                let zero = px(0.);
                let corner = |at: bool| if at { radius } else { zero };
                let corners = Corners {
                    top_left: corner(from == 0 && row == 0),
                    top_right: corner(till == last.0 && row == 0),
                    bottom_left: corner(from == 0 && row_till == last.1),
                    bottom_right: corner(till == last.0 && row_till == last.1),
                };
                self.decorate(Decor::Cell(bounds, corners));
            }
            if border > 0. {
                if till < last.0 {
                    let h = bottom - cell_top + border;
                    inner_lines.push(rect(right, cell_top, border, h));
                }
                if row_till < last.1 {
                    let w = right - left + border;
                    inner_lines.push(rect(left, bottom, w, border));
                }
            }
            if !lines.is_empty() {
                let seen = bounds.intersect(&rect(x, top, shown, height));
                self.extra.zones.push((seen, lines.clone()));
            }
        }
        if border > 0. {
            self.decorate(Decor::Grid(rect(origin, top, full, height), inner_lines));
        }
        let viewport = rect(x, top, shown, height);
        self.extra.clips[clip] = viewport;
        self.clip = clip_before;
        self.y = top + height;
        if max <= 0. {
            return;
        }
        self.scroller(id, (x, top), (shown, height), full);
    }
}

/// A table's columns.
struct Grid<'a> {
    table: &'a Table,
    /// The nodes before it are the title.
    first_cell: usize,
    texts: Vec<Option<&'a [Node]>>,
    /// The narrowest and the natural width of each cell, with its padding.
    needs: Vec<(f32, f32)>,
    border: f32,
    padding: (f32, f32),
    empty: f32,
}

impl<'a> Grid<'a> {
    fn new(m: &Measured, table: &'a Table, nodes: &'a [Node]) -> Self {
        let mut texts: Vec<Option<&[Node]>> = vec![None; table.cells.len()];
        let cell_of = |node: &Node| match node {
            Node::Frame(f, _) => match m.rich.frames[*f].1.kind {
                FrameKind::Cell(k) => Some(usize::from(k)),
                _ => None,
            },
            Node::Text(_) => None,
        };
        let first_cell = (nodes.iter().position(|n| cell_of(n).is_some())).unwrap_or(nodes.len());
        for node in nodes {
            if let (Some(k), Node::Frame(_, inner)) = (cell_of(node), node)
                && let Some(slot) = texts.get_mut(k)
            {
                *slot = Some(inner);
            }
        }
        let pad_x = scale::lg(CELL_PADDING.0);
        let pad_y = if table.compact {
            scale::lg(CELL_PADDING.1 / 2.)
        } else {
            scale::lg(CELL_PADDING.1)
        };
        let needs = texts
            .iter()
            .map(|nodes| {
                let Some(nodes) = nodes else { return (0., 0.) };
                let natural = m.natural_nodes(nodes).ceil();
                let word = nodes.iter().fold(0., |w: f32, n| match n {
                    Node::Text(k) => w.max(m.paragraphs[*k].widest_word()),
                    Node::Frame(..) => w,
                });
                (word.ceil().min(natural) + 2. * pad_x, natural + 2. * pad_x)
            })
            .collect();
        Self {
            table,
            first_cell,
            texts,
            needs,
            border: if table.bordered {
                scale::lg(TABLE_BORDER)
            } else {
                0.
            },
            padding: (pad_x, pad_y),
            // Open Sans' space.
            empty: 2. * pad_x + (scale::lg(m.size) * 532. / 2048.).ceil(),
        }
    }

    /// The columns of a cell.
    fn span(&self, cell: usize) -> (usize, usize) {
        let c = &self.table.cells[cell];
        (usize::from(c.column), usize::from(c.column + c.colspan))
    }

    /// Columns wide enough for `need` of every cell.
    fn columns(&self, need: impl Fn((f32, f32)) -> f32) -> Vec<f32> {
        let mut columns = vec![self.empty; usize::from(self.table.columns)];
        for spanned in [false, true] {
            for (k, needs) in self.needs.iter().enumerate() {
                let (from, till) = self.span(k);
                let count = till - from;
                if (count > 1) != spanned {
                    continue;
                }
                let has =
                    columns[from..till].iter().sum::<f32>() + self.border * (count - 1) as f32;
                let missing = (need(*needs) - has).max(0.) / count as f32;
                for w in &mut columns[from..till] {
                    *w += missing;
                }
            }
        }
        columns
    }

    fn borders(&self) -> f32 {
        self.border * f32::from(self.table.columns + 1)
    }

    fn preferred_width(&self) -> f32 {
        self.columns(|(_, natural)| natural).iter().sum::<f32>() + self.borders()
    }

    /// The columns in `width`: what every cell needs, then the natural widths,
    /// then the rest shared evenly; wider than `width` when that is too little.
    fn widths(&self, width: f32) -> Vec<f32> {
        let cap = scale::lg(TABLE_MIN_COLUMN);
        let mut columns = self.columns(|(min, natural)| min.max(natural.min(cap)));
        let mut free = width - self.borders() - columns.iter().sum::<f32>();
        if free <= 0. {
            return columns.iter().map(|w| w.ceil()).collect();
        }
        let wanted = self.columns(|(_, natural)| natural);
        let deficits: Vec<f32> = (wanted.iter().zip(&columns))
            .map(|(w, has)| (w - has).max(0.))
            .collect();
        let total: f32 = deficits.iter().sum();
        if total > 0. {
            let part = (free / total).min(1.);
            for (w, d) in columns.iter_mut().zip(&deficits) {
                *w += d * part;
            }
            free -= total * part;
        }
        let even = free.max(0.) / columns.len().max(1) as f32;
        // On whole device pixels, the last column takes what is left.
        let scale = scale::get();
        let snap = |x: f32| (x * scale).round() / scale;
        let mut at = 0.;
        let mut done = 0.;
        for w in &mut columns {
            at += *w + even;
            let end = snap(at);
            *w = end - done;
            done = end;
        }
        columns
    }
}

/// defaultMarkdownRelatedArticle: font sizes, lines' heights, lines at most.
const CARD_TITLE: (f32, f32, usize) = (16., 22., 2);
const CARD_TEXT: (f32, f32, usize) = (15., 21., 3);
const CARD_FOOTER: (f32, f32, usize) = (12., 18., 1);
const CARD_PADDING: (f32, f32) = (18., 8.);
pub const CARD_THUMB: f32 = 87.;
const CARD_THUMB_SKIP: f32 = 12.;
const CARD_TEXT_SKIP: f32 = 6.;
const CARD_FOOTER_SKIP: f32 = 8.;
pub const CARD_SEPARATOR: f32 = 1.;

/// The texts of a related article's card, measured once.
#[derive(Clone)]
pub(super) struct Card {
    parts: [(String, Option<ShapedParagraph>); 3],
    thumb: bool,
}

/// A related article's card at one width, relative to its top left.
#[derive(Clone, Debug, Default)]
pub struct CardLayout {
    pub height: f32,
    pub text_x: f32,
    pub text_w: f32,
    /// The top, the font size, the line's height and the text; the last line
    /// of a part has the rest of it and is to be cut.
    pub lines: Vec<(f32, f32, f32, String)>,
    /// How many of the lines are the title, and the title with the text.
    pub parts: (usize, usize),
    /// Where the picture is.
    pub thumb: Option<(f32, f32)>,
}

impl Card {
    pub(super) fn new(card: &tdr_data::rich::RelatedArticle, window: &Window) -> Self {
        let footer = match (card.author.as_str(), card.date) {
            ("", None) => String::new(),
            ("", Some(date)) => tdr_data::rich::date_text(date),
            (author, None) => author.to_string(),
            (author, Some(date)) => format!("{author}, {}", tdr_data::rich::date_text(date)),
        };
        let texts = [card.title.clone(), card.description.clone(), footer];
        let sizes = [CARD_TITLE.0, CARD_TEXT.0, CARD_FOOTER.0];
        let mut flags = [super::BOLD, 0, 0].into_iter();
        let mut sizes = sizes.into_iter();
        let parts = texts.map(|text| {
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let size = scale::font(sizes.next().unwrap_or(13.)).size;
            let font = super::run_font(flags.next().unwrap_or(0), &super::FONT_FAMILY.into());
            let shaped = (!text.is_empty()).then(|| {
                let run = gpui::TextRun {
                    len: text.len(),
                    font,
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let mut run = [run];
                ShapedParagraph::new(
                    &text,
                    text.clone(),
                    size,
                    &mut run,
                    false,
                    Vec::new(),
                    window,
                )
            });
            (text, shaped)
        });
        Self {
            parts,
            thumb: card.photo.is_some(),
        }
    }

    pub(super) fn layout(&self, width: f32) -> CardLayout {
        let (pad_x, pad_y) = (scale::lg(CARD_PADDING.0), scale::lg(CARD_PADDING.1));
        let thumb = scale::lg(CARD_THUMB);
        let beside = if self.thumb {
            thumb + scale::lg(CARD_THUMB_SKIP)
        } else {
            0.
        };
        let text_w = (width - 2. * pad_x - beside).max(1.);
        let mut out = CardLayout {
            text_x: pad_x,
            text_w,
            ..Default::default()
        };
        let mut y = pad_y;
        let mut any = false;
        for (k, (text, shaped)) in self.parts.iter().enumerate() {
            let (size, line, most) = [CARD_TITLE, CARD_TEXT, CARD_FOOTER][k];
            let Some(shaped) = shaped else { continue };
            if any {
                let skip = [0., CARD_TEXT_SKIP, CARD_FOOTER_SKIP][k];
                y += scale::lg(skip);
            }
            any = true;
            let ranges = wrap(text, shaped, text_w);
            for (at, range) in ranges.iter().enumerate().take(most) {
                let end = if at + 1 == most {
                    text.len()
                } else {
                    range.end
                };
                let part = text[range.start..end].to_string();
                out.lines.push((y, size, scale::lg(line), part));
                y += scale::lg(line);
            }
            match k {
                0 => out.parts = (out.lines.len(), out.lines.len()),
                1 => out.parts.1 = out.lines.len(),
                _ => {}
            }
        }
        if self.thumb {
            y = y.max(pad_y + thumb);
            out.thumb = Some((width - pad_x - thumb, pad_y));
        }
        out.height = y + pad_y + scale::lg(CARD_SEPARATOR);
        out
    }
}

/// Colors only articles use (`PaintStyle`).
#[derive(Clone, Copy, Debug, Default)]
pub struct ArticleColors {
    pub cell: Hsla,
    pub border: Hsla,
    /// `EffectiveDividerFg`.
    pub divider: Hsla,
    pub accent: Hsla,
    /// `markBg`.
    pub mark: Hsla,
    /// A done task's circle and its check.
    pub done: (Hsla, Hsla),
    /// Buttons in the text: usual, success, danger.
    pub tints: [Hsla; 3],
    /// A primary button and its text.
    pub primary: (Hsla, Hsla),
}

/// What stands under the text.
pub(super) fn paint_decor(
    extra: &Extra,
    origin: gpui::Point<Pixels>,
    colors: &TextColors,
    window: &mut Window,
) {
    for (decor, clip) in &extra.decor {
        let mask = clip.map(|c| gpui::ContentMask {
            bounds: moved(extra.clips[c], origin),
        });
        window.with_content_mask(mask, |window| paint_one(decor, origin, colors, window));
    }
}

pub(super) fn moved(b: Bounds<Pixels>, origin: gpui::Point<Pixels>) -> Bounds<Pixels> {
    Bounds::new(origin + b.origin, b.size)
}

fn paint_one(decor: &Decor, origin: gpui::Point<Pixels>, colors: &TextColors, window: &mut Window) {
    let a = &colors.article;
    let fill = |b: &Bounds<Pixels>, color: Hsla| gpui::fill(moved(*b, origin), color);
    match decor {
        Decor::Quote { bounds, fold } => {
            let r = moved(*bounds, origin);
            super::paint_quote_box(r, colors.quote, true, window);
            if let Some(open) = fold {
                paint_fold_icon(r, colors.quote, *open, window);
            }
        }
        Decor::Pull(bounds) => {
            let radius = Corners::all(px(scale::lg(QUOTE_RADIUS)));
            let bg = fill(bounds, with_alpha(colors.quote, 0.12)).corner_radii(radius);
            window.paint_quad(bg);
            let r = moved(*bounds, origin);
            let (dx, dy) = (
                px(scale::lg(PULL_ICON_POSITION.0)),
                px(scale::lg(PULL_PADDING) + scale::lg(PULL_ICON_POSITION.1)),
            );
            let (w, h) = (px(scale::lg(PULL_ICON.0)), px(scale::lg(PULL_ICON.1)));
            let first = r.origin + point(dx, dy);
            let last = r.bottom_right() - point(dx + w, dy + h);
            for (at, icon) in [(first, Icon::MiniQuote), (last, Icon::MiniQuoteFlipped)] {
                paint_icon(icon, at, colors.quote, window);
            }
        }
        Decor::Divider(bounds) => window.paint_quad(fill(bounds, a.divider)),
        Decor::Bar(bounds) => window.paint_quad(fill(bounds, a.accent)),
        Decor::Cell(bounds, corners) => {
            window.paint_quad(fill(bounds, a.cell).corner_radii(*corners));
        }
        Decor::Grid(bounds, lines) => {
            let mut outline = gpui::outline(moved(*bounds, origin), a.border, Default::default());
            outline.corner_radii = Corners::all(px(scale::lg(TABLE_RADIUS)));
            outline.border_widths = gpui::Edges::all(px(scale::lg(TABLE_BORDER)));
            window.paint_quad(outline);
            for line in lines {
                window.paint_quad(fill(line, a.border));
            }
        }
        Decor::Overflow(bounds) => window.paint_quad(fill(bounds, super::hsla(colors.spoiler))),
        Decor::Scrollbar(track, thumb) => {
            let line = scale::lg(4.);
            for (b, alpha) in [(track, 0.15), (thumb, 0.5)] {
                let y = f32::from(b.origin.y) + (f32::from(b.size.height) - line) / 2.;
                let b = rect(f32::from(b.origin.x), y, f32::from(b.size.width), line);
                let quad = fill(&b, with_alpha(colors.spoiler, alpha));
                window.paint_quad(quad.corner_radii(Corners::all(px(line / 2.))));
            }
        }
        Decor::Arrow { bounds, open } => {
            // `ToggleUpDownArrowPath`.
            let r = moved(*bounds, origin);
            let side = f32::from(r.size.height) / 3.;
            let center = r.center();
            let (x, y) = (f32::from(center.x), f32::from(center.y));
            let half = if *open { side / 2. } else { -side / 2. };
            let line = [(x - side, y + half), (x, y - half), (x + side, y + half)];
            let stroke = crate::vector::Stroke::new(scale::lg(1.5));
            let color = gpui::Rgba::from(super::hsla(colors.spoiler));
            crate::vector::paint_strokes(&[&line], stroke, color, window);
        }
    }
}

fn paint_icon(icon: Icon, at: gpui::Point<Pixels>, color: tdr_theme::Color, window: &mut Window) {
    if let Some((image, w, h, pad)) = crate::icons::tinted_image(icon, color, window.scale_factor())
    {
        let bounds = Bounds::new(
            at - point(px(pad), px(pad)),
            size(px(w + 2. * pad), px(h + 2. * pad)),
        );
        let _ = window.paint_image(bounds, Corners::default(), image, 0, false);
    }
}

/// `expand` / `collapse` at the bottom right of a quote's box.
pub(super) fn paint_fold_icon(
    r: Bounds<Pixels>,
    color: tdr_theme::Color,
    open: bool,
    window: &mut Window,
) {
    let icon = if open {
        Icon::DropdownFlipped
    } else {
        Icon::IntroCountryDropdown
    };
    let (w, h) = crate::icons::style_size(icon);
    let at = r.bottom_right()
        - point(
            px(scale::lg(w) + scale::lg(6.)),
            px(scale::lg(h) + scale::lg(4.)),
        );
    paint_icon(icon, at, color, window);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(range: Range<usize>, id: u16) -> (Range<usize>, Frame) {
        let frame = Frame {
            id,
            kind: FrameKind::Pull,
            skip: 0,
            depth: 0,
            marker: None,
        };
        (range, frame)
    }

    #[test]
    fn frames_hold_their_paragraphs() {
        // "a\nb\nc\nd\ne": a frame over b..d, another over c in it.
        let starts = [0, 2, 4, 6, 8];
        let frames = [frame(2..7, 0), frame(4..5, 1)];
        use Node::{Frame as F, Text as T};
        assert_eq!(
            tree(&starts, &frames),
            [T(0), F(0, vec![T(1), F(1, vec![T(2)]), T(3)]), T(4)]
        );
        // Two that start together: the first number is around.
        let frames = [frame(0..3, 0), frame(0..1, 1)];
        assert_eq!(
            tree(&starts, &frames),
            [F(0, vec![F(1, vec![T(0)]), T(1)]), T(2), T(3), T(4)]
        );
    }
}
