//! Rich messages (`message.rich_message`: articles made of Instant View page
//! blocks). tdesktop lays them out as a page inside the bubble; we flatten
//! them into one text with entities our text element draws (headings bold,
//! quotes, lists, code, links, custom emoji), and the first photo becomes the
//! message's media. Tables, embeds, videos and the other photos are left out
//! (`docs/BACKLOG.md`).

use tdr_tl::enums;

use crate::describe::{Entity, EntityKind};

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
    fn line(&mut self, text: &enums::RichText, kind: Option<EntityKind>) {
        self.paragraph();
        let from = self.units;
        self.rich(text);
        if let Some(kind) = kind {
            self.mark(from, kind);
        }
    }

    fn caption(&mut self, caption: &enums::PageCaption) {
        let enums::PageCaption::PageCaption(c) = caption;
        if !matches!(c.text, enums::RichText::TextEmpty) {
            self.line(&c.text, Some(EntityKind::Italic));
        }
    }

    fn photo(&mut self, id: i64, spoiler: bool) -> bool {
        if self.flat.photo.is_some() {
            return false;
        }
        let found = self.photos.iter().find(|p| match p {
            enums::Photo::Photo(p) => p.id == id,
            enums::Photo::Empty(_) => false,
        });
        match found {
            Some(photo) => {
                self.flat.photo = Some(photo.clone());
                self.flat.photo_spoiler = spoiler;
                true
            }
            None => false,
        }
    }

    fn blocks(&mut self, blocks: &[enums::PageBlock]) {
        for block in blocks {
            self.block(block);
        }
    }

    fn block(&mut self, block: &enums::PageBlock) {
        use enums::PageBlock as B;
        match block {
            B::Title(b) => self.line(&b.text, Some(EntityKind::Bold)),
            B::Subtitle(b) => self.line(&b.text, Some(EntityKind::Bold)),
            B::Header(b) => self.line(&b.text, Some(EntityKind::Bold)),
            B::Subheader(b) => self.line(&b.text, Some(EntityKind::Bold)),
            B::Heading1(b) => self.line(&b.text, Some(EntityKind::Bold)),
            B::Heading2(b) => self.line(&b.text, Some(EntityKind::Bold)),
            B::Heading3(b) => self.line(&b.text, Some(EntityKind::Bold)),
            B::Heading4(b) => self.line(&b.text, Some(EntityKind::Bold)),
            B::Heading5(b) => self.line(&b.text, Some(EntityKind::Bold)),
            B::Heading6(b) => self.line(&b.text, Some(EntityKind::Bold)),
            B::Kicker(b) => self.line(&b.text, Some(EntityKind::Bold)),
            B::Paragraph(b) => self.line(&b.text, None),
            B::Footer(b) => self.line(&b.text, Some(EntityKind::Italic)),
            B::Thinking(b) => self.line(&b.text, Some(EntityKind::Italic)),
            B::AuthorDate(b) => self.line(&b.author, Some(EntityKind::Italic)),
            B::Preformatted(b) => self.line(
                &b.text,
                Some(EntityKind::Pre {
                    language: b.language.clone(),
                }),
            ),
            B::Math(b) => {
                self.paragraph();
                let from = self.units;
                self.push(&b.source);
                self.mark(
                    from,
                    EntityKind::Pre {
                        language: String::new(),
                    },
                );
            }
            B::Blockquote(b) => {
                self.paragraph();
                let from = self.units;
                self.rich(&b.text);
                if !matches!(b.caption, enums::RichText::TextEmpty) {
                    self.push("\n");
                    let caption = self.units;
                    self.rich(&b.caption);
                    self.mark(caption, EntityKind::Italic);
                }
                self.mark(
                    from,
                    EntityKind::Blockquote {
                        collapsed: b.collapsed,
                    },
                );
            }
            B::Pullquote(b) => {
                self.paragraph();
                let from = self.units;
                self.rich(&b.text);
                self.mark(from, EntityKind::Blockquote { collapsed: false });
            }
            B::BlockquoteBlocks(b) => {
                self.paragraph();
                let from = self.units;
                self.blocks(&b.blocks);
                self.mark(from, EntityKind::Blockquote { collapsed: false });
            }
            B::List(b) => {
                for item in &b.items {
                    self.paragraph();
                    self.push("• ");
                    match item {
                        enums::PageListItem::Text(t) => self.rich(&t.text),
                        enums::PageListItem::Blocks(t) => self.blocks(&t.blocks),
                    }
                }
            }
            B::OrderedList(b) => {
                let start = b.start.unwrap_or(1);
                for (k, item) in b.items.iter().enumerate() {
                    self.paragraph();
                    let (num, text, blocks) = match item {
                        enums::PageListOrderedItem::Text(t) => (t.num.clone(), Some(&t.text), None),
                        enums::PageListOrderedItem::Blocks(t) => {
                            (t.num.clone(), None, Some(&t.blocks))
                        }
                    };
                    let num = num.unwrap_or_else(|| (start + k as i32).to_string());
                    self.push(&format!("{num}. "));
                    if let Some(text) = text {
                        self.rich(text);
                    }
                    if let Some(blocks) = blocks {
                        self.blocks(blocks);
                    }
                }
            }
            B::Details(b) => {
                self.line(&b.title, Some(EntityKind::Bold));
                self.blocks(&b.blocks);
            }
            B::Cover(b) => self.block(&b.cover),
            B::Photo(b) => {
                if !self.photo(b.photo_id, b.spoiler) {
                    self.caption(&b.caption);
                }
            }
            B::Divider
            | B::Unsupported
            | B::Anchor(_)
            | B::Video(_)
            | B::Embed(_)
            | B::EmbedPost(_)
            | B::Collage(_)
            | B::Slideshow(_)
            | B::Channel(_)
            | B::Audio(_)
            | B::Table(_)
            | B::RelatedArticles(_)
            | B::Map(_)
            | B::InputPageBlockMap(_)
            | B::ButtonRow(_)
            | B::Document(_) => {}
        }
    }
}

/// The rich message flattened.
pub fn flatten(rich: &enums::RichMessage) -> Flat {
    let enums::RichMessage::RichMessage(rich) = rich;
    let mut builder = Builder {
        flat: Flat::default(),
        units: 0,
        photos: &rich.photos,
    };
    builder.blocks(&rich.blocks);
    builder.flat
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
}
