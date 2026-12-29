//! Rich messages (`message.rich_message`: articles made of Instant View page
//! blocks). tdesktop lays them out as a page inside the bubble (`iv/markdown`);
//! we turn them into one text whose paragraphs carry their block's style
//! ([`Block`]: heading sizes, gaps, list markers, pictures and buttons in
//! place of an object character), so selection, links and copying are the
//! usual text's. Tables become lines, embeds and maps are left out
//! (`docs/BACKLOG.md`).

use std::sync::Arc;

use tdr_tl::enums;

use crate::describe::{BotButton, ButtonColor, Entity, EntityKind};
use crate::media::MediaView;

/// Stands for a block without text (a picture, a row of buttons, a rule).
pub const OBJECT: char = '\u{fffc}';

/// `messageMarkdownBlockSkips`, style pixels before a block.
const SKIP_TEXT: u8 = 4;
const SKIP_HEADING: u8 = 10;
const SKIP_BLOCK: u8 = 8;

/// How a paragraph of an article looks (`PreparedBlockKind`).
#[derive(Debug, Clone, PartialEq)]
pub enum BlockStyle {
    Body,
    /// `heading1`..`heading6`.
    Heading(u8),
    Footer,
    /// Under a picture (`supplementary`).
    Caption,
    /// `pullquote`: centered.
    Pull,
    Object(Arc<Object>),
}

/// What an [`OBJECT`] stands for.
#[derive(Debug, Clone, PartialEq)]
pub enum Object {
    /// A photo, a video or a file; more than one is a collage.
    Media(Vec<MediaView>),
    Buttons {
        align: ButtonsAlign,
        buttons: Vec<BotButton>,
    },
    Rule,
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
    /// With blocks and objects ([`article`]), or a plain text for previews.
    article: bool,
    /// The gap of the outermost block that starts at the next paragraph.
    skip: u8,
    /// Nothing was added since that block began: the blocks inside start at
    /// the same place.
    fresh: bool,
    depth: u8,
    marker: Option<Marker>,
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

    /// The paragraphs added since `from` are a block.
    fn end(&mut self, from: i32, style: BlockStyle) {
        if self.article && self.units > from {
            let block = Block {
                style,
                skip: self.skip,
                depth: self.depth,
                marker: self.marker.take(),
            };
            self.mark(from, EntityKind::Block(block));
            self.fresh = false;
        }
    }

    fn object(&mut self, object: Object) {
        if self.article {
            self.begin(SKIP_BLOCK);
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
            R::TextMath(t) => {
                self.push(&t.source);
                self.mark(from, EntityKind::Code);
            }
            R::TextSubscript(t) => self.rich(&t.text),
            R::TextSuperscript(t) => self.rich(&t.text),
            R::TextMarked(t) => self.rich(&t.text),
            R::TextAnchor(t) => self.rich(&t.text),
            R::TextDate(t) => self.rich(&t.text),
            R::TextDiff(t) => self.rich(&t.text),
            R::TextButton(t) => self.rich(&t.text),
            R::TextTonAddress(t) => self.rich(&t.text),
            R::TextImage(_) => {}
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
        let kind = (!self.article).then_some(EntityKind::Italic);
        for text in [&c.text, &c.credit] {
            if !matches!(text, enums::RichText::TextEmpty) {
                self.line(text, kind.clone(), BlockStyle::Caption, SKIP_BLOCK);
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

    fn media(&mut self, blocks: &[enums::PageBlock], caption: &enums::PageCaption) {
        for block in blocks {
            self.remember_photo(block);
        }
        let views: Vec<MediaView> = blocks.iter().filter_map(|b| self.media_of(b)).collect();
        // A collage shows pictures; other files go one by one.
        if views.len() > 1 && !views.iter().all(MediaView::is_visual) {
            for view in views {
                self.object(Object::Media(vec![view]));
            }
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
                let color = match b.style.as_ref() {
                    Some(enums::RichButtonStyle::RichButtonStyle(s)) if s.bg_danger => {
                        ButtonColor::Danger
                    }
                    Some(enums::RichButtonStyle::RichButtonStyle(s)) if s.bg_primary => {
                        ButtonColor::Primary
                    }
                    Some(enums::RichButtonStyle::RichButtonStyle(s)) if s.bg_success => {
                        ButtonColor::Success
                    }
                    _ => ButtonColor::Normal,
                };
                BotButton {
                    text: self.plain(&b.text),
                    action: crate::describe::inline_action(&b.r#type),
                    color,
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
        if self.article {
            self.depth -= 1;
            self.marker = None;
        }
    }

    /// A quote's blocks (`Blockquote` over all of them).
    fn quote(&mut self, collapsed: bool, fill: impl FnOnce(&mut Self)) {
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
            B::Paragraph(b) => self.body(&b.text, None),
            B::Footer(b) => {
                let kind = (!self.article).then_some(EntityKind::Italic);
                self.line(&b.text, kind, BlockStyle::Footer, SKIP_TEXT);
            }
            B::Thinking(b) => self.body(&b.text, Some(EntityKind::Italic)),
            B::AuthorDate(b) => self.line(&b.author, None, BlockStyle::Caption, SKIP_TEXT),
            B::Preformatted(b) => self.line(
                &b.text,
                Some(EntityKind::Pre {
                    language: b.language.clone(),
                }),
                BlockStyle::Body,
                SKIP_BLOCK,
            ),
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
                this.body(&b.text, None);
                if !matches!(b.caption, enums::RichText::TextEmpty) {
                    // `quoteAuthor`.
                    this.body(&b.caption, Some(EntityKind::Bold));
                }
            }),
            B::BlockquoteBlocks(b) => self.quote(b.collapsed, |this| {
                this.blocks(&b.blocks);
                if !matches!(b.caption, enums::RichText::TextEmpty) {
                    this.body(&b.caption, Some(EntityKind::Bold));
                }
            }),
            B::Pullquote(b) if self.article => {
                self.line(&b.text, None, BlockStyle::Pull, SKIP_BLOCK);
                if !matches!(b.caption, enums::RichText::TextEmpty) {
                    self.line(
                        &b.caption,
                        Some(EntityKind::Bold),
                        BlockStyle::Pull,
                        SKIP_TEXT,
                    );
                }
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
            B::Details(b) => {
                self.body(&b.title, Some(EntityKind::Bold));
                self.blocks(&b.blocks);
            }
            B::Cover(b) => self.block(&b.cover),
            B::Photo(b) => self.media(std::slice::from_ref(block), &b.caption),
            B::Video(b) => self.media(std::slice::from_ref(block), &b.caption),
            B::Audio(b) => self.media(std::slice::from_ref(block), &b.caption),
            B::Document(b) => self.media(std::slice::from_ref(block), &b.caption),
            B::Collage(b) => self.media(&b.items, &b.caption),
            B::Slideshow(b) => self.media(&b.items, &b.caption),
            B::Divider => self.object(Object::Rule),
            B::ButtonRow(b) => self.buttons(b),
            B::Table(b) => self.table(b),
            B::Unsupported
            | B::Anchor(_)
            | B::Embed(_)
            | B::EmbedPost(_)
            | B::Channel(_)
            | B::RelatedArticles(_)
            | B::Map(_)
            | B::InputPageBlockMap(_) => {}
        }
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
            skip: 0,
            fresh: true,
            depth: 0,
            marker: None,
        }
    }
}

fn build(rich: &enums::RichMessage, article: bool) -> Flat {
    let enums::RichMessage::RichMessage(rich) = rich;
    let mut builder = Builder::new(&rich.photos, &rich.documents, article);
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

/// Every picture and file of an article.
pub fn media(flat: &Flat) -> impl Iterator<Item = &MediaView> {
    flat.entities
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Block(Block {
                style: BlockStyle::Object(object),
                ..
            }) => match object.as_ref() {
                Object::Media(views) => Some(views.iter()),
                _ => None,
            },
            _ => None,
        })
        .flatten()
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
                (SKIP_BLOCK, 0, false),
                (SKIP_TEXT, 0, false),
                (SKIP_TEXT, 1, true),
                (SKIP_TEXT, 1, true),
                (SKIP_BLOCK, 0, false),
            ]
        );
    }
}
