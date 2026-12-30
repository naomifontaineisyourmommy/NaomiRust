//! Rich messages (`message.rich_message`: articles made of Instant View page
//! blocks). tdesktop lays them out as a page inside the bubble (`iv/markdown`);
//! we turn them into one text whose paragraphs carry their block's style
//! ([`Block`]: heading sizes, gaps, list markers, pictures and buttons in
//! place of an object character), so selection, links and copying are the
//! usual text's. What holds other blocks (quotes, details, tables and their
//! cells, embedded posts) is a [`Frame`] over their text.

use std::sync::Arc;

use tdr_tl::enums;

use crate::describe::{BotButton, ButtonColor, Entity, EntityKind};
use crate::media::{GeoView, MediaView};

/// Stands for a block without text (a picture, a row of buttons, a rule).
pub const OBJECT: char = '\u{fffc}';

/// `messageMarkdownBlockSkips`, style pixels before a block.
const SKIP_TEXT: u8 = 4;
const SKIP_HEADING: u8 = 10;
const SKIP_BLOCK: u8 = 8;
const SKIP_CHANNEL: u8 = 6;
/// `NativeIvTableRenderLimits`.
const TABLE_ROWS: usize = 512;
const TABLE_COLUMNS: u16 = 64;

/// How a paragraph of an article looks (`PreparedBlockKind`).
#[derive(Debug, Clone, PartialEq)]
pub enum BlockStyle {
    Body,
    /// `heading1`..`heading6`.
    Heading(u8),
    Footer,
    /// Under a picture (`supplementary`); in a quote its author.
    Caption,
    Object(Arc<Object>),
}

/// A block that holds others, over all of their text.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// Its number in the article: a frame comes before what it holds.
    pub id: u16,
    pub kind: FrameKind,
    /// As [`Block`]'s.
    pub skip: u8,
    pub depth: u8,
    pub marker: Option<Marker>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FrameKind {
    /// `collapsed`: three lines until it is clicked.
    Quote { collapsed: bool },
    /// `pullquote`: a centered box as wide as its text.
    Pull,
    /// The first block is the title, the rest is shown when open.
    Details { open: bool },
    /// Its title (when `title`), then a [`FrameKind::Cell`] for each cell that
    /// has a text.
    Table(Arc<Table>),
    /// A cell of the table around it, by its index.
    Cell(u16),
    /// `pageBlockEmbedPost`: a bar on the left, the author's picture; the first
    /// `header` blocks stand beside it.
    Post {
        avatar: Option<Arc<MediaView>>,
        header: u8,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub title: bool,
    pub bordered: bool,
    pub striped: bool,
    pub compact: bool,
    pub columns: u16,
    pub rows: u16,
    pub cells: Vec<Cell>,
}

/// A cell and the slots it takes.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub row: u16,
    pub column: u16,
    pub rowspan: u16,
    pub colspan: u16,
    pub header: bool,
    pub align: Align,
    pub valign: Align,
}

/// Left, center, right; or top, middle, bottom.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

/// What an [`OBJECT`] stands for.
#[derive(Debug, Clone, PartialEq)]
pub enum Object {
    /// A photo, a video or a file; more than one is a collage.
    Media(Vec<MediaView>),
    /// Pictures shown one at a time.
    Slideshow(Vec<MediaView>),
    /// A formula on its own lines (`pageBlockMath`): its TeX.
    Formula(String),
    /// An empty paragraph: a line of the text's height.
    Blank,
    Map {
        geo: GeoView,
        w: i32,
        h: i32,
        zoom: i32,
    },
    /// A page that opens on click ("Click to view").
    Embed {
        url: String,
    },
    Channel(ChannelCard),
    Related(Box<RelatedArticle>),
    Buttons {
        align: ButtonsAlign,
        buttons: Vec<BotButton>,
    },
    Rule,
}

/// `pageBlockChannel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelCard {
    pub id: i64,
    pub title: String,
    pub username: Option<String>,
}

/// `pageRelatedArticle`.
#[derive(Debug, Clone, PartialEq)]
pub struct RelatedArticle {
    pub url: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub date: Option<i32>,
    pub photo: Option<MediaView>,
}

/// `pageBlockButtonRow`: stretched over the row unless aligned.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ButtonsAlign {
    #[default]
    Stretch,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Marker {
    Bullet,
    /// "1.", at the marker's right edge.
    Number(String),
    Task(bool),
}

/// A block of an article: over the text of its paragraphs.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub style: BlockStyle,
    /// Style pixels before it.
    pub skip: u8,
    /// How many lists it is in.
    pub depth: u8,
    pub marker: Option<Marker>,
    /// The page is read from right to left (`RichPage::rtl`).
    pub rtl: bool,
}

/// A rich message as a text: the text, its entities (UTF-16 offsets, as the
/// server's) and the first photo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Flat {
    pub text: String,
    pub entities: Vec<Entity>,
    pub photo: Option<enums::Photo>,
    pub photo_spoiler: bool,
}

struct Builder<'a> {
    flat: Flat,
    /// UTF-16 length of `flat.text`.
    units: i32,
    photos: &'a [enums::Photo],
    documents: &'a [enums::Document],
    rtl: bool,
    /// With blocks and objects ([`article`]), or a plain text for previews.
    article: bool,
    /// The gap of the outermost block that starts at the next paragraph.
    skip: u8,
    /// Nothing was added since that block began: the blocks inside start at
    /// the same place.
    fresh: bool,
    depth: u8,
    marker: Option<Marker>,
    /// How many frames there are.
    frames: u16,
    /// The block before is a details block: the next one touches it.
    after_details: bool,
}

impl Builder<'_> {
    fn push(&mut self, text: &str) {
        self.flat.text.push_str(text);
        self.units += text.encode_utf16().count() as i32;
    }

    /// Starts a new paragraph (a line break unless at the start).
    fn paragraph(&mut self) {
        if !self.flat.text.is_empty() && !self.flat.text.ends_with('\n') {
            self.push("\n");
        }
    }

    /// A block starts: `skip` before it.
    fn begin(&mut self, skip: u8) {
        if !self.fresh {
            self.skip = skip;
            self.fresh = true;
        }
    }

    /// Blocks inside of a frame: `fill` adds them, the first one starts at the
    /// frame's top.
    fn frame(&mut self, kind: FrameKind, skip: u8, fill: impl FnOnce(&mut Self)) {
        self.begin(skip);
        self.paragraph();
        let frame = Frame {
            id: self.frames,
            kind,
            skip: self.skip,
            depth: std::mem::take(&mut self.depth),
            marker: self.marker.take(),
        };
        self.frames += 1;
        let from = self.units;
        self.skip = 0;
        self.after_details = false;
        fill(self);
        if self.units == from {
            self.blank();
        }
        self.depth = frame.depth;
        self.fresh = false;
        self.after_details = matches!(frame.kind, FrameKind::Details { .. });
        self.mark(from, EntityKind::Frame(frame));
    }

    /// An empty paragraph.
    fn blank(&mut self) {
        self.put(Object::Blank, SKIP_TEXT);
    }

    /// The paragraphs added since `from` are a block.
    fn end(&mut self, from: i32, style: BlockStyle) {
        if self.article && self.units > from {
            let block = Block {
                style,
                skip: self.skip,
                depth: self.depth,
                marker: self.marker.take(),
                rtl: self.rtl,
            };
            self.mark(from, EntityKind::Block(block));
            self.fresh = false;
            self.after_details = false;
        }
    }

    fn object(&mut self, object: Object) {
        self.put(object, SKIP_BLOCK);
    }

    fn put(&mut self, object: Object, skip: u8) {
        if self.article {
            self.begin(skip);
            self.paragraph();
            let from = self.units;
            self.push(OBJECT.encode_utf8(&mut [0; 4]));
            self.end(from, BlockStyle::Object(Arc::new(object)));
        }
    }

    fn mark(&mut self, from: i32, kind: EntityKind) {
        if self.units > from {
            self.flat.entities.push(Entity {
                offset: from,
                length: self.units - from,
                kind,
            });
        }
    }

    fn rich(&mut self, text: &enums::RichText) {
        use enums::RichText as R;
        let from = self.units;
        match text {
            R::TextEmpty => {}
            R::TextPlain(t) => self.push(&t.text),
            R::TextConcat(t) => {
                for part in &t.texts {
                    self.rich(part);
                }
            }
            R::TextBold(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::Bold);
            }
            R::TextItalic(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::Italic);
            }
            R::TextUnderline(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::Underline);
            }
            R::TextStrike(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::Strike);
            }
            R::TextFixed(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::Code);
            }
            R::TextSpoiler(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::Spoiler);
            }
            R::TextUrl(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::TextUrl(t.url.clone()));
            }
            R::TextEmail(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::TextUrl(format!("mailto:{}", t.email)));
            }
            R::TextPhone(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::Phone);
            }
            R::TextMention(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::Mention);
            }
            R::TextMentionName(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::MentionName(t.user_id));
            }
            R::TextHashtag(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::Hashtag);
            }
            R::TextCashtag(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::Cashtag);
            }
            R::TextBotCommand(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::BotCommand);
            }
            R::TextAutoUrl(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::Url);
            }
            R::TextAutoEmail(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::Email);
            }
            R::TextAutoPhone(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::Phone);
            }
            R::TextBankCard(t) => {
                self.rich(&t.text);
                self.mark(from, EntityKind::BankCard);
            }
            R::TextCustomEmoji(t) => {
                self.push(&t.alt);
                self.mark(from, EntityKind::CustomEmoji(t.document_id));
            }
            R::TextMath(t) if self.article && !t.source.trim().is_empty() => {
                self.push(OBJECT.encode_utf8(&mut [0; 4]));
                self.mark(from, EntityKind::Math(t.source.trim().to_string()));
            }
            R::TextMath(t) => {
                self.push(&t.source);
                self.mark(from, EntityKind::Code);
            }
            R::TextSubscript(t) => self.script(&t.text, false),
            R::TextSuperscript(t) => self.script(&t.text, true),
            R::TextMarked(t) => {
                self.rich(&t.text);
                if self.article {
                    self.mark(from, EntityKind::Marked);
                }
            }
            R::TextAnchor(t) => self.rich(&t.text),
            R::TextDate(t) => {
                self.rich(&t.text);
                self.mark(
                    from,
                    EntityKind::FormattedDate {
                        date: t.date,
                        flags: crate::describe::DateFlags {
                            relative: t.relative,
                            short_time: t.short_time,
                            long_time: t.long_time,
                            short_date: t.short_date,
                            long_date: t.long_date,
                            day_of_week: t.day_of_week,
                        },
                    },
                );
            }
            R::TextDiff(t) => self.rich(&t.text),
            R::TextButton(t) if self.article => {
                let label = self.plain(&t.text);
                let label = label.split_whitespace().collect::<Vec<_>>().join("\u{a0}");
                if label.is_empty() {
                    return;
                }
                let action = crate::describe::inline_action(&t.r#type);
                let link = matches!(
                    &t.style,
                    Some(enums::RichButtonStyle::RichButtonStyle(s)) if s.link
                ) && matches!(
                    action,
                    crate::describe::BotAction::Callback(_) | crate::describe::BotAction::Disabled
                );
                if link {
                    self.push(&label);
                } else {
                    // Room for the pill's padding.
                    self.push(&format!("\u{a0}{label}\u{a0}"));
                }
                self.mark(
                    from,
                    EntityKind::Button {
                        button: Box::new(BotButton {
                            text: label,
                            action,
                            color: button_color(t.style.as_ref()),
                            icon: None,
                        }),
                        link,
                    },
                );
            }
            R::TextButton(t) => self.rich(&t.text),
            R::TextTonAddress(t) => self.rich(&t.text),
            // As tdesktop shows them in messages.
            R::TextImage(_) => self.push("[image]"),
        }
    }

    /// Raised or lowered text: with the characters Unicode has for it, else as
    /// it is.
    fn script(&mut self, text: &enums::RichText, up: bool) {
        let from = self.flat.text.len();
        self.rich(text);
        let units = self.flat.text[from..].encode_utf16().count();
        let changed: Option<String> = (self.flat.text[from..].chars())
            .map(|c| script_char(c, up))
            .collect();
        // The entities inside stay where they are: every character is as long
        // in UTF-16.
        if let Some(changed) = changed
            && changed.encode_utf16().count() == units
        {
            self.flat.text.truncate(from);
            self.flat.text.push_str(&changed);
        }
    }

    /// A block's text on its own line, wrapped in `kind`.
    fn line(
        &mut self,
        text: &enums::RichText,
        kind: Option<EntityKind>,
        style: BlockStyle,
        skip: u8,
    ) {
        self.begin(skip);
        self.paragraph();
        let from = self.units;
        self.rich(text);
        if let Some(kind) = kind {
            self.mark(from, kind);
        }
        self.end(from, style);
    }

    fn body(&mut self, text: &enums::RichText, kind: Option<EntityKind>) {
        self.line(text, kind, BlockStyle::Body, SKIP_TEXT);
    }

    /// `body`, a line of its own even without a text (`allowEmpty`).
    fn body_or_blank(&mut self, text: &enums::RichText, kind: Option<EntityKind>) {
        if self.article && self.plain(text).is_empty() {
            self.blank();
        } else {
            self.body(text, kind);
        }
    }

    fn heading(&mut self, text: &enums::RichText, level: u8) {
        self.line(
            text,
            Some(EntityKind::Bold),
            BlockStyle::Heading(level),
            SKIP_HEADING,
        );
    }

    fn caption(&mut self, caption: &enums::PageCaption) {
        let enums::PageCaption::PageCaption(c) = caption;
        let empty = |text: &enums::RichText| matches!(text, enums::RichText::TextEmpty);
        if self.article {
            if empty(&c.text) && empty(&c.credit) {
                return;
            }
            self.begin(SKIP_BLOCK);
            self.paragraph();
            let from = self.units;
            self.rich(&c.text);
            if !empty(&c.credit) {
                if self.units > from {
                    self.push("\n");
                }
                self.rich(&c.credit);
            }
            self.end(from, BlockStyle::Caption);
            return;
        }
        for text in [&c.text, &c.credit] {
            if !empty(text) {
                self.line(
                    text,
                    Some(EntityKind::Italic),
                    BlockStyle::Caption,
                    SKIP_BLOCK,
                );
            }
        }
    }

    /// The photo or the document of a block.
    fn media_of(&self, block: &enums::PageBlock) -> Option<MediaView> {
        use enums::PageBlock as B;
        let document = |id: i64, spoiler: bool, video: bool| {
            let found = self.documents.iter().find(|d| match d {
                enums::Document::Document(d) => d.id == id,
                enums::Document::Empty(_) => false,
            })?;
            Some(MediaView::Document {
                doc: crate::media::doc_ref(found, false, false, video)?,
                spoiler,
            })
        };
        match block {
            B::Photo(b) => Some(MediaView::Photo {
                photo: crate::media::photo_ref(self.find_photo(b.photo_id)?)?,
                spoiler: b.spoiler,
            }),
            B::Video(b) => document(b.video_id, b.spoiler, true),
            B::Audio(b) => document(b.audio_id, false, false),
            B::Document(b) => document(b.document_id, false, false),
            _ => None,
        }
    }

    fn find_photo(&self, id: i64) -> Option<&enums::Photo> {
        self.photos.iter().find(|p| match p {
            enums::Photo::Photo(p) => p.id == id,
            enums::Photo::Empty(_) => false,
        })
    }

    /// The first photo stands for the message's media in lists.
    fn remember_photo(&mut self, block: &enums::PageBlock) {
        if let enums::PageBlock::Photo(b) = block
            && self.flat.photo.is_none()
            && let Some(photo) = self.find_photo(b.photo_id).cloned()
        {
            self.flat.photo = Some(photo);
            self.flat.photo_spoiler = b.spoiler;
        }
    }

    fn media(
        &mut self,
        blocks: &[enums::PageBlock],
        caption: &enums::PageCaption,
        slideshow: bool,
    ) {
        for block in blocks {
            self.remember_photo(block);
        }
        let views: Vec<MediaView> = blocks.iter().filter_map(|b| self.media_of(b)).collect();
        // A collage shows pictures; other files go one by one.
        if views.len() > 1 && !views.iter().all(MediaView::is_visual) {
            for view in views {
                self.object(Object::Media(vec![view]));
            }
        } else if views.len() > 1 && slideshow {
            self.object(Object::Slideshow(views));
        } else if !views.is_empty() {
            self.object(Object::Media(views));
        }
        self.caption(caption);
    }

    /// The text of a rich text alone.
    fn plain(&self, text: &enums::RichText) -> String {
        let mut inner = Builder::new(self.photos, self.documents, false);
        inner.rich(text);
        inner.flat.text
    }

    fn buttons(&mut self, row: &tdr_tl::types::PageBlockButtonRow) {
        let buttons = row
            .buttons
            .iter()
            .map(|b| {
                let enums::PageButton::PageButton(b) = b;
                BotButton {
                    text: self.plain(&b.text),
                    action: crate::describe::inline_action(&b.r#type),
                    color: button_color(b.style.as_ref()),
                    icon: None,
                }
            })
            .collect();
        let align = if row.align_left {
            ButtonsAlign::Left
        } else if row.align_center {
            ButtonsAlign::Center
        } else if row.align_right {
            ButtonsAlign::Right
        } else {
            ButtonsAlign::Stretch
        };
        self.object(Object::Buttons { align, buttons });
    }

    /// A list item: its marker (a part of the text in previews) and what it
    /// has.
    fn item(
        &mut self,
        marker: Marker,
        text: Option<&enums::RichText>,
        blocks: &[enums::PageBlock],
    ) {
        self.begin(SKIP_TEXT);
        if self.article {
            self.depth += 1;
            self.marker = Some(marker);
        } else {
            self.paragraph();
            match marker {
                Marker::Bullet => self.push("• "),
                Marker::Number(n) => self.push(&format!("{n} ")),
                Marker::Task(done) => self.push(if done { "☑ " } else { "☐ " }),
            }
        }
        if let Some(text) = text {
            if self.article {
                self.body(text, None);
            } else {
                self.rich(text);
            }
        }
        self.blocks(blocks);
        // Nothing took the marker: an empty item.
        if self.article && self.marker.is_some() {
            self.blank();
        }
        if self.article {
            self.depth -= 1;
            self.marker = None;
        }
    }

    /// A quote's blocks (`Blockquote` over all of them).
    fn quote(&mut self, collapsed: bool, fill: impl FnOnce(&mut Self)) {
        if self.article {
            self.frame(FrameKind::Quote { collapsed }, SKIP_BLOCK, fill);
            return;
        }
        self.begin(SKIP_BLOCK);
        self.paragraph();
        let from = self.units;
        fill(self);
        self.mark(from, EntityKind::Blockquote { collapsed });
    }

    fn blocks(&mut self, blocks: &[enums::PageBlock]) {
        for block in blocks {
            self.block(block);
        }
    }

    fn block(&mut self, block: &enums::PageBlock) {
        use enums::PageBlock as B;
        match block {
            B::Title(b) => self.heading(&b.text, 1),
            B::Subtitle(b) => self.heading(&b.text, 2),
            B::Header(b) => self.heading(&b.text, 3),
            B::Subheader(b) => self.heading(&b.text, 4),
            B::Kicker(b) => self.heading(&b.text, 5),
            B::Heading1(b) => self.heading(&b.text, 1),
            B::Heading2(b) => self.heading(&b.text, 2),
            B::Heading3(b) => self.heading(&b.text, 3),
            B::Heading4(b) => self.heading(&b.text, 4),
            B::Heading5(b) => self.heading(&b.text, 5),
            B::Heading6(b) => self.heading(&b.text, 6),
            B::Paragraph(b) => self.body_or_blank(&b.text, None),
            B::Footer(b) => {
                let kind = (!self.article).then_some(EntityKind::Italic);
                self.line(&b.text, kind, BlockStyle::Footer, SKIP_TEXT);
            }
            B::Thinking(b) => self.body(&b.text, Some(EntityKind::Italic)),
            B::AuthorDate(b) => {
                self.begin(SKIP_TEXT);
                self.paragraph();
                let from = self.units;
                self.rich(&b.author);
                if self.article && b.published_date != 0 {
                    if self.units > from {
                        self.push(" \u{2022} ");
                    }
                    self.push(&date_text(b.published_date));
                }
                self.end(from, BlockStyle::Caption);
            }
            B::Preformatted(b) => self.line(
                &b.text,
                Some(EntityKind::Pre {
                    language: b.language.clone(),
                }),
                BlockStyle::Body,
                SKIP_BLOCK,
            ),
            B::Math(b) if self.article => {
                self.object(Object::Formula(b.source.trim().to_string()));
            }
            B::Math(b) => {
                self.begin(SKIP_BLOCK);
                self.paragraph();
                let from = self.units;
                self.push(&b.source);
                self.mark(
                    from,
                    EntityKind::Pre {
                        language: String::new(),
                    },
                );
                self.end(from, BlockStyle::Body);
            }
            B::Blockquote(b) => self.quote(b.collapsed, |this| {
                if !matches!(b.text, enums::RichText::TextEmpty) {
                    this.body(&b.text, None);
                }
                this.author(&b.caption);
            }),
            B::BlockquoteBlocks(b) => self.quote(b.collapsed, |this| {
                this.blocks(&b.blocks);
                this.author(&b.caption);
            }),
            B::Pullquote(b) if self.article => {
                self.frame(FrameKind::Pull, SKIP_BLOCK, |this| {
                    if !matches!(b.text, enums::RichText::TextEmpty) {
                        this.body(&b.text, Some(EntityKind::Italic));
                    }
                    this.author(&b.caption);
                });
            }
            B::Pullquote(b) => self.quote(false, |this| this.body(&b.text, None)),
            B::List(b) => {
                self.begin(SKIP_TEXT);
                for item in &b.items {
                    let task = |checkbox, checked| {
                        if checkbox {
                            Marker::Task(checked)
                        } else {
                            Marker::Bullet
                        }
                    };
                    match item {
                        enums::PageListItem::Text(t) => {
                            self.item(task(t.checkbox, t.checked), Some(&t.text), &[]);
                        }
                        enums::PageListItem::Blocks(t) => {
                            self.item(task(t.checkbox, t.checked), None, &t.blocks);
                        }
                    }
                }
            }
            B::OrderedList(b) => {
                self.begin(SKIP_TEXT);
                let count = b.items.len() as i32;
                let mut next = b.start.unwrap_or(if b.reversed { count } else { 1 });
                for item in &b.items {
                    let (num, value, text, blocks) = match item {
                        enums::PageListOrderedItem::Text(t) => {
                            (&t.num, t.value, Some(&t.text), &[][..])
                        }
                        enums::PageListOrderedItem::Blocks(t) => {
                            (&t.num, t.value, None, t.blocks.as_slice())
                        }
                    };
                    next = value.unwrap_or(next);
                    let number = match num {
                        Some(n) => n.trim_end_matches('.').to_string(),
                        None => next.to_string(),
                    };
                    next += if b.reversed { -1 } else { 1 };
                    self.item(Marker::Number(format!("{number}.")), text, blocks);
                }
            }
            B::Details(b) if self.article => {
                let skip = if self.after_details { 0 } else { SKIP_TEXT };
                self.frame(FrameKind::Details { open: b.open }, skip, |this| {
                    this.body_or_blank(&b.title, None);
                    this.fresh = false;
                    // Its body has a gap of its own.
                    this.begin(0);
                    this.blocks(&b.blocks);
                });
            }
            B::Details(b) => {
                self.body(&b.title, Some(EntityKind::Bold));
                self.blocks(&b.blocks);
            }
            B::Cover(b) => self.block(&b.cover),
            B::Photo(b) => self.media(std::slice::from_ref(block), &b.caption, false),
            B::Video(b) => self.media(std::slice::from_ref(block), &b.caption, false),
            B::Audio(b) => self.media(std::slice::from_ref(block), &b.caption, false),
            B::Document(b) => self.media(std::slice::from_ref(block), &b.caption, false),
            B::Collage(b) => self.media(&b.items, &b.caption, false),
            B::Slideshow(b) => self.media(&b.items, &b.caption, true),
            B::Divider => self.object(Object::Rule),
            B::ButtonRow(b) => self.buttons(b),
            B::Table(b) if self.article => self.grid(b),
            B::Table(b) => self.table(b),
            B::Map(b) => {
                if let enums::GeoPoint::GeoPoint(geo) = &b.geo
                    && b.zoom > 0
                    && geo.access_hash != 0
                {
                    self.object(Object::Map {
                        geo: GeoView {
                            lat: geo.lat,
                            long: geo.long,
                            access_hash: geo.access_hash,
                            title: String::new(),
                            address: String::new(),
                            live_period: None,
                        },
                        w: if b.w > 0 { b.w } else { 400 },
                        h: if b.h > 0 { b.h } else { 200 },
                        zoom: b.zoom,
                    });
                    self.caption(&b.caption);
                }
            }
            B::Embed(b) => {
                let url = b.url.clone().unwrap_or_default();
                self.object(Object::Embed { url });
                self.caption(&b.caption);
            }
            B::EmbedPost(b) => self.post(b),
            B::Channel(b) => {
                if let Some(card) = channel_card(&b.channel) {
                    self.put(Object::Channel(card), SKIP_CHANNEL);
                }
            }
            B::RelatedArticles(b) => self.related(b),
            B::Unsupported | B::Anchor(_) | B::InputPageBlockMap(_) => {}
        }
    }

    /// A quote's author under it (`quoteAuthor`).
    fn author(&mut self, text: &enums::RichText) {
        if !matches!(text, enums::RichText::TextEmpty) {
            self.line(text, Some(EntityKind::Bold), BlockStyle::Caption, SKIP_TEXT);
        }
    }

    fn post(&mut self, post: &tdr_tl::types::PageBlockEmbedPost) {
        let author = post.author.trim();
        if !self.article {
            if !author.is_empty() {
                self.paragraph();
                self.push(author);
            }
            self.blocks(&post.blocks);
            self.caption(&post.caption);
            return;
        }
        let photo = self
            .find_photo(post.author_photo_id)
            .and_then(crate::media::photo_ref);
        let avatar = photo.map(|photo| {
            Arc::new(MediaView::Photo {
                photo,
                spoiler: false,
            })
        });
        let header = !author.is_empty() as u8 + (post.date != 0) as u8;
        self.frame(FrameKind::Post { avatar, header }, SKIP_BLOCK, |this| {
            if !author.is_empty() {
                this.paragraph();
                let from = this.units;
                this.push(author);
                this.mark(from, EntityKind::Bold);
                this.end(from, BlockStyle::Heading(4));
            }
            if post.date != 0 {
                this.begin(0);
                this.paragraph();
                let from = this.units;
                this.push(&date_text(post.date));
                this.end(from, BlockStyle::Footer);
            }
            if header > 0 {
                this.begin(10);
            }
            if post.blocks.is_empty() {
                this.paragraph();
                let from = this.units;
                this.push(post.url.trim());
                this.mark(from, EntityKind::Url);
                this.end(from, BlockStyle::Body);
            } else {
                this.blocks(&post.blocks);
            }
        });
        self.caption(&post.caption);
    }

    fn related(&mut self, related: &tdr_tl::types::PageBlockRelatedArticles) {
        if related.articles.is_empty() {
            return;
        }
        if !matches!(related.title, enums::RichText::TextEmpty) {
            self.heading(&related.title, 4);
        }
        for article in &related.articles {
            let enums::PageRelatedArticle::PageRelatedArticle(a) = article;
            let text = |s: &Option<String>| s.as_deref().unwrap_or("").trim().to_string();
            let photo = (a.photo_id.and_then(|id| self.find_photo(id)))
                .and_then(crate::media::photo_ref)
                .map(|photo| MediaView::Photo {
                    photo,
                    spoiler: false,
                });
            let mut card = RelatedArticle {
                url: a.url.clone(),
                title: text(&a.title),
                description: text(&a.description),
                author: text(&a.author),
                date: a.published_date,
                photo,
            };
            if card.title.is_empty()
                && card.description.is_empty()
                && card.author.is_empty()
                && card.date.is_none()
            {
                card.title = a.url.trim().to_string();
            }
            if self.article {
                self.put(Object::Related(Box::new(card)), 0);
            } else {
                self.paragraph();
                self.push(&card.title);
            }
        }
    }

    /// `PrepareCanonicalNativeIvTableBlock`: the cells at their slots.
    fn grid(&mut self, source: &tdr_tl::types::PageBlockTable) {
        let rows = source.rows.len().min(TABLE_ROWS);
        let mut taken: Vec<Vec<bool>> = vec![Vec::new(); rows];
        let mut table = Table {
            title: !matches!(source.title, enums::RichText::TextEmpty),
            bordered: source.bordered,
            striped: source.striped,
            compact: source.compact,
            rows: rows as u16,
            ..Default::default()
        };
        let mut texts: Vec<Option<&enums::RichText>> = Vec::new();
        for (r, row) in source.rows.iter().take(rows).enumerate() {
            let enums::PageTableRow::PageTableRow(row) = row;
            for cell in &row.cells {
                let enums::PageTableCell::PageTableCell(cell) = cell;
                let rowspan = (cell.rowspan.unwrap_or(1).max(1) as usize).min(rows - r);
                let wanted = cell.colspan.unwrap_or(1).clamp(1, i32::from(TABLE_COLUMNS)) as usize;
                let limit = usize::from(TABLE_COLUMNS);
                let free = |column: usize, span: usize| {
                    (r..r + rowspan).all(|y| {
                        (column..column + span).all(|x| !taken[y].get(x).copied().unwrap_or(false))
                    })
                };
                let Some(column) = (0..limit).find(|c| free(*c, wanted.min(limit - c))) else {
                    continue;
                };
                let colspan = wanted.min(limit - column);
                for slots in &mut taken[r..r + rowspan] {
                    if slots.len() < column + colspan {
                        slots.resize(column + colspan, false);
                    }
                    slots[column..column + colspan].fill(true);
                }
                let align = |center: bool, end: bool| match (center, end) {
                    (_, true) => Align::End,
                    (true, _) => Align::Center,
                    _ => Align::Start,
                };
                table.cells.push(Cell {
                    row: r as u16,
                    column: column as u16,
                    rowspan: rowspan as u16,
                    colspan: colspan as u16,
                    header: cell.header,
                    align: align(cell.align_center, cell.align_right),
                    valign: align(cell.valign_middle, cell.valign_bottom),
                });
                texts.push(
                    (cell.text.as_ref()).filter(|t| !matches!(t, enums::RichText::TextEmpty)),
                );
            }
        }
        table.columns = taken.iter().map(Vec::len).max().unwrap_or(0) as u16;
        if table.cells.is_empty() && !table.title {
            return;
        }
        let headers: Vec<bool> = table.cells.iter().map(|c| c.header).collect();
        let kind = FrameKind::Table(Arc::new(table));
        self.frame(kind, SKIP_BLOCK, |this| {
            if !matches!(source.title, enums::RichText::TextEmpty) {
                this.body(&source.title, None);
            }
            for (k, text) in texts.iter().enumerate() {
                let Some(text) = text else { continue };
                this.fresh = false;
                this.frame(FrameKind::Cell(k as u16), 0, |this| {
                    this.fresh = true;
                    this.body(text, headers[k].then_some(EntityKind::Bold));
                });
            }
        });
    }

    /// A table as lines, the cells of a row divided by bars.
    fn table(&mut self, table: &tdr_tl::types::PageBlockTable) {
        if !matches!(table.title, enums::RichText::TextEmpty) {
            self.body(&table.title, Some(EntityKind::Bold));
        }
        for row in &table.rows {
            let enums::PageTableRow::PageTableRow(row) = row;
            self.begin(SKIP_TEXT);
            self.paragraph();
            let from = self.units;
            for (k, cell) in row.cells.iter().enumerate() {
                let enums::PageTableCell::PageTableCell(cell) = cell;
                if k > 0 {
                    self.push(" | ");
                }
                let start = self.units;
                if let Some(text) = &cell.text {
                    self.rich(text);
                }
                if cell.header {
                    self.mark(start, EntityKind::Bold);
                }
            }
            self.end(from, BlockStyle::Body);
        }
    }
}

impl<'a> Builder<'a> {
    fn new(
        photos: &'a [enums::Photo],
        documents: &'a [enums::Document],
        article: bool,
    ) -> Builder<'a> {
        Builder {
            flat: Flat::default(),
            units: 0,
            photos,
            documents,
            article,
            rtl: false,
            skip: 0,
            fresh: true,
            depth: 0,
            marker: None,
            frames: 0,
            after_details: false,
        }
    }
}

fn button_color(style: Option<&enums::RichButtonStyle>) -> ButtonColor {
    match style {
        Some(enums::RichButtonStyle::RichButtonStyle(s)) if s.bg_danger => ButtonColor::Danger,
        Some(enums::RichButtonStyle::RichButtonStyle(s)) if s.bg_primary => ButtonColor::Primary,
        Some(enums::RichButtonStyle::RichButtonStyle(s)) if s.bg_success => ButtonColor::Success,
        _ => ButtonColor::Normal,
    }
}

/// The character's raised or lowered form.
fn script_char(c: char, up: bool) -> Option<char> {
    const PLAIN: &str = "0123456789+-=()";
    const UP: &str = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾";
    const DOWN: &str = "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎";
    match (c, up) {
        ('n', true) => Some('ⁿ'),
        ('i', true) => Some('ⁱ'),
        _ => {
            let at = PLAIN.chars().position(|p| p == c)?;
            (if up { UP } else { DOWN }).chars().nth(at)
        }
    }
}

/// `NativeIvDateText`: "5 March 2026".
pub fn date_text(date: i32) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = i64::from(date).div_euclid(86400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{day} {} {year}", MONTHS[(month - 1) as usize])
}

fn channel_card(chat: &enums::Chat) -> Option<ChannelCard> {
    match chat {
        enums::Chat::Channel(c) if !c.title.is_empty() => Some(ChannelCard {
            id: c.id,
            title: c.title.clone(),
            username: c.username.clone(),
        }),
        _ => None,
    }
}

fn build(rich: &enums::RichMessage, article: bool) -> Flat {
    let enums::RichMessage::RichMessage(rich) = rich;
    let mut builder = Builder::new(&rich.photos, &rich.documents, article);
    builder.rtl = rich.rtl;
    builder.blocks(&rich.blocks);
    builder.flat
}

/// The rich message as a plain text (previews, search, notifications).
pub fn flatten(rich: &enums::RichMessage) -> Flat {
    build(rich, false)
}

/// The rich message as its bubble shows it: every paragraph has its
/// [`EntityKind::Block`].
pub fn article(rich: &enums::RichMessage) -> Flat {
    build(rich, true)
}

/// [`article`] of a cached message.
pub fn article_of(raw: &Option<(i32, Vec<u8>)>) -> Option<Flat> {
    match crate::describe::parse::<enums::Message>(raw)? {
        enums::Message::Message(m) => m.rich_message.as_ref().map(article),
        _ => None,
    }
}

/// Every picture, map and file of an article.
pub fn media(flat: &Flat) -> Vec<MediaView> {
    let mut out = Vec::new();
    for e in &flat.entities {
        match &e.kind {
            EntityKind::Block(Block {
                style: BlockStyle::Object(object),
                ..
            }) => out.extend(object.media()),
            EntityKind::Frame(Frame {
                kind:
                    FrameKind::Post {
                        avatar: Some(avatar),
                        ..
                    },
                ..
            }) => out.push(MediaView::clone(avatar)),
            _ => {}
        }
    }
    out
}

/// The pictures of an article's maps.
pub fn maps(flat: &Flat) -> Vec<crate::media::FileLoc> {
    (flat.entities.iter())
        .filter_map(|e| match &e.kind {
            EntityKind::Block(Block {
                style: BlockStyle::Object(object),
                ..
            }) => object.map(),
            _ => None,
        })
        .collect()
}

impl Object {
    /// Its pictures and files.
    pub fn media(&self) -> Vec<MediaView> {
        match self {
            Object::Media(views) | Object::Slideshow(views) => views.clone(),
            Object::Related(card) => card.photo.iter().cloned().collect(),
            _ => Vec::new(),
        }
    }

    /// The map's picture.
    pub fn map(&self) -> Option<crate::media::FileLoc> {
        match self {
            Object::Map { geo, w, h, zoom } => Some(geo.map_sized((*w, *h), *zoom)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tdr_tl::types;

    fn plain(s: &str) -> enums::RichText {
        enums::RichText::TextPlain(Box::new(types::TextPlain { text: s.into() }))
    }

    #[test]
    fn blocks_become_lines_with_entities() {
        let rich: enums::RichMessage = types::RichMessage {
            rtl: false,
            part: false,
            blocks: vec![
                enums::PageBlock::Title(Box::new(types::PageBlockTitle {
                    text: plain("Заголовок"),
                })),
                enums::PageBlock::Paragraph(Box::new(types::PageBlockParagraph {
                    text: enums::RichText::TextConcat(Box::new(types::TextConcat {
                        texts: vec![
                            plain("a "),
                            enums::RichText::TextItalic(Box::new(types::TextItalic {
                                text: plain("b"),
                            })),
                        ],
                    })),
                })),
            ],
            photos: Vec::new(),
            documents: Vec::new(),
        }
        .into();
        let flat = flatten(&rich);
        assert_eq!(flat.text, "Заголовок\na b");
        assert_eq!(
            flat.entities,
            vec![
                Entity {
                    offset: 0,
                    length: 9,
                    kind: EntityKind::Bold
                },
                Entity {
                    offset: 12,
                    length: 1,
                    kind: EntityKind::Italic
                },
            ]
        );
    }

    #[test]
    fn articles_keep_their_blocks() {
        let item = |s: &str| {
            enums::PageListItem::Text(Box::new(types::PageListItemText {
                checkbox: false,
                checked: false,
                text: plain(s),
            }))
        };
        let paragraph = |s: &str| {
            enums::PageBlock::Paragraph(Box::new(types::PageBlockParagraph { text: plain(s) }))
        };
        let rich: enums::RichMessage = types::RichMessage {
            rtl: false,
            part: false,
            blocks: vec![
                enums::PageBlock::Header(Box::new(types::PageBlockHeader { text: plain("H") })),
                enums::PageBlock::BlockquoteBlocks(Box::new(types::PageBlockBlockquoteBlocks {
                    collapsed: false,
                    blocks: vec![paragraph("q"), paragraph("r")],
                    caption: enums::RichText::TextEmpty,
                })),
                enums::PageBlock::List(Box::new(types::PageBlockList {
                    items: vec![item("a"), item("b")],
                })),
                enums::PageBlock::Divider,
            ],
            photos: Vec::new(),
            documents: Vec::new(),
        }
        .into();
        assert_eq!(flatten(&rich).text, "H\nq\nr\n• a\n• b");
        let flat = article(&rich);
        assert_eq!(flat.text, "H\nq\nr\na\nb\n\u{fffc}");
        let blocks: Vec<(u8, u8, bool)> = flat
            .entities
            .iter()
            .filter_map(|e| match &e.kind {
                EntityKind::Block(b) => Some((b.skip, b.depth, b.marker.is_some())),
                _ => None,
            })
            .collect();
        assert_eq!(
            blocks,
            vec![
                (0, 0, false),
                // The gap over the quote is its frame's.
                (0, 0, false),
                (SKIP_TEXT, 0, false),
                (SKIP_TEXT, 1, true),
                (SKIP_TEXT, 1, true),
                (SKIP_BLOCK, 0, false),
            ]
        );
        let frames: Vec<_> = (flat.entities.iter())
            .filter_map(|e| match &e.kind {
                EntityKind::Frame(f) => Some((e.offset, e.length, f.skip)),
                _ => None,
            })
            .collect();
        assert_eq!(frames, vec![(2, 3, SKIP_BLOCK)]);
    }

    fn article_of_blocks(blocks: Vec<enums::PageBlock>) -> Flat {
        article(
            &types::RichMessage {
                rtl: false,
                part: false,
                blocks,
                photos: Vec::new(),
                documents: Vec::new(),
            }
            .into(),
        )
    }

    fn paragraph(s: &str) -> enums::PageBlock {
        let text = if s.is_empty() {
            enums::RichText::TextEmpty
        } else {
            plain(s)
        };
        enums::PageBlock::Paragraph(Box::new(types::PageBlockParagraph { text }))
    }

    #[test]
    fn empty_paragraphs_are_lines() {
        let flat = article_of_blocks(vec![paragraph("a"), paragraph(""), paragraph("b")]);
        assert_eq!(flat.text, "a\n\u{fffc}\nb");
        assert!(flat.entities.iter().any(|e| matches!(
            &e.kind,
            EntityKind::Block(Block { style: BlockStyle::Object(o), skip: SKIP_TEXT, .. })
                if **o == Object::Blank
        )));
    }

    #[test]
    fn tables_place_their_cells() {
        let cell = |s: &str, colspan, rowspan| -> enums::PageTableCell {
            types::PageTableCell {
                header: false,
                align_center: false,
                align_right: true,
                valign_middle: false,
                valign_bottom: false,
                text: Some(plain(s)),
                colspan,
                rowspan,
            }
            .into()
        };
        let row = |cells| -> enums::PageTableRow { types::PageTableRow { cells }.into() };
        let flat = article_of_blocks(vec![enums::PageBlock::Table(Box::new(
            types::PageBlockTable {
                bordered: true,
                striped: false,
                compact: false,
                title: enums::RichText::TextEmpty,
                rows: vec![
                    row(vec![cell("a", None, Some(2)), cell("b", Some(2), None)]),
                    row(vec![cell("c", None, None), cell("d", None, Some(9))]),
                ],
            },
        ))]);
        assert_eq!(flat.text, "a\nb\nc\nd");
        let table = (flat.entities.iter())
            .find_map(|e| match &e.kind {
                EntityKind::Frame(Frame {
                    kind: FrameKind::Table(t),
                    ..
                }) => Some(t.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!((table.columns, table.rows), (3, 2));
        let slots: Vec<_> = (table.cells.iter())
            .map(|c| (c.row, c.column, c.rowspan, c.colspan))
            .collect();
        // "c" goes beside the cell that reaches down, "d" ends with the table.
        assert_eq!(
            slots,
            [(0, 0, 2, 1), (0, 1, 1, 2), (1, 1, 1, 1), (1, 2, 1, 1)]
        );
        assert_eq!(table.cells[0].align, Align::End);
    }

    #[test]
    fn dates_are_written_out() {
        assert_eq!(date_text(0), "1 January 1970");
        assert_eq!(date_text(951_782_400), "29 February 2000");
        assert_eq!(date_text(1_772_668_800), "5 March 2026");
    }

    #[test]
    fn small_digits() {
        let text = enums::RichText::TextSuperscript(Box::new(types::TextSuperscript {
            text: plain("12"),
        }));
        let flat = article_of_blocks(vec![enums::PageBlock::Paragraph(Box::new(
            types::PageBlockParagraph { text },
        ))]);
        assert_eq!(flat.text, "¹²");
    }
}
