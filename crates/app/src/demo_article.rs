//! The demo's article (`--demo --open=4`): a rich message with every kind of
//! block, read by `tdr_data::rich` as a real one.

use tdr_data::rich::{Flat, article};
use tdr_data::tdr_tl::{Deserializable, enums, types};

use enums::{PageBlock as B, RichText as T};

fn plain(text: &str) -> T {
    if text.is_empty() {
        return T::TextEmpty;
    }
    T::TextPlain(Box::new(types::TextPlain { text: text.into() }))
}

fn concat(texts: Vec<T>) -> T {
    T::TextConcat(Box::new(types::TextConcat { texts }))
}

fn paragraph(text: T) -> B {
    B::Paragraph(Box::new(types::PageBlockParagraph { text }))
}

fn line(text: &str) -> B {
    paragraph(plain(text))
}

fn caption(text: &str) -> enums::PageCaption {
    types::PageCaption {
        text: plain(text),
        credit: T::TextEmpty,
    }
    .into()
}

fn photo(id: i64, w: i32, h: i32) -> enums::Photo {
    let size = types::PhotoSize {
        r#type: "x".into(),
        w,
        h,
        size: w * h / 8,
    };
    types::Photo {
        has_stickers: false,
        id,
        access_hash: 0,
        file_reference: Vec::new().into(),
        date: 0,
        sizes: vec![size.into()],
        video_sizes: None,
        dc_id: 0,
    }
    .into()
}

fn picture(photo_id: i64, text: &str) -> B {
    B::Photo(Box::new(types::PageBlockPhoto {
        spoiler: false,
        photo_id,
        caption: caption(text),
        url: None,
        webpage_id: None,
    }))
}

fn quote(collapsed: bool, blocks: Vec<B>, author: &str) -> B {
    B::BlockquoteBlocks(Box::new(types::PageBlockBlockquoteBlocks {
        collapsed,
        blocks,
        caption: plain(author),
    }))
}

fn item(text: &str, checked: Option<bool>) -> enums::PageListItem {
    enums::PageListItem::Text(Box::new(types::PageListItemText {
        checkbox: checked.is_some(),
        checked: checked == Some(true),
        text: plain(text),
    }))
}

fn list(items: Vec<enums::PageListItem>) -> B {
    B::List(Box::new(types::PageBlockList { items }))
}

fn nested(blocks: Vec<B>) -> enums::PageListItem {
    enums::PageListItem::Blocks(Box::new(types::PageListItemBlocks {
        checkbox: false,
        checked: false,
        blocks,
    }))
}

fn numbered(items: &[&str]) -> B {
    let items = items.iter().map(|text| {
        enums::PageListOrderedItem::Text(Box::new(types::PageListOrderedItemText {
            checkbox: false,
            checked: false,
            num: None,
            text: plain(text),
            value: None,
            r#type: None,
        }))
    });
    B::OrderedList(Box::new(types::PageBlockOrderedList {
        reversed: false,
        items: items.collect(),
        start: None,
        r#type: None,
    }))
}

fn link() -> enums::InlineButtonType {
    enums::InlineButtonType::Url(Box::new(types::InlineButtonTypeUrl {
        url: "https://example.com/article".into(),
    }))
}

fn style(primary: bool, success: bool) -> Option<enums::RichButtonStyle> {
    (primary || success).then(|| {
        types::RichButtonStyle {
            bg_primary: primary,
            bg_danger: false,
            bg_success: success,
            link: false,
        }
        .into()
    })
}

fn buttons(list: &[(&str, bool, bool)]) -> B {
    let buttons = list.iter().map(|(text, primary, success)| {
        types::PageButton {
            text: plain(text),
            r#type: link(),
            style: style(*primary, *success),
        }
        .into()
    });
    B::ButtonRow(Box::new(types::PageBlockButtonRow {
        align_left: false,
        align_center: false,
        align_right: false,
        buttons: buttons.collect(),
    }))
}

/// A table; its first row is the header, numbers stand at the right.
fn table(title: &str, compact: bool, rows: &[&[&str]]) -> B {
    let rows = rows.iter().enumerate().map(|(r, cells)| {
        let cells = cells.iter().enumerate().map(|(c, text)| {
            types::PageTableCell {
                header: r == 0,
                align_center: false,
                align_right: c > 0,
                valign_middle: true,
                valign_bottom: false,
                text: Some(plain(text)),
                colspan: None,
                rowspan: None,
            }
            .into()
        });
        types::PageTableRow {
            cells: cells.collect(),
        }
        .into()
    });
    B::Table(Box::new(types::PageBlockTable {
        bordered: true,
        striped: true,
        compact,
        title: plain(title),
        rows: rows.collect(),
    }))
}

/// `channel#7ad15240`: written as bytes, it has some forty optional fields.
fn channel(id: i64, title: &str) -> Option<enums::Chat> {
    let mut bytes = 0x7ad1_5240_u32.to_le_bytes().to_vec();
    bytes.extend([0; 8]);
    bytes.extend(id.to_le_bytes());
    bytes.push(title.len() as u8);
    bytes.extend(title.as_bytes());
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes.extend(0x37c1_011c_u32.to_le_bytes());
    bytes.extend([0; 4]);
    enums::Chat::from_bytes(&bytes.into()).ok()
}

fn math(source: &str) -> T {
    T::TextMath(Box::new(types::TextMath {
        source: source.into(),
    }))
}

fn formula(source: &str) -> B {
    B::Math(Box::new(types::PageBlockMath {
        source: source.into(),
    }))
}

fn subheader(text: &str) -> B {
    B::Subheader(Box::new(types::PageBlockSubheader { text: plain(text) }))
}

fn of_blocks(rtl: bool, blocks: Vec<B>) -> Flat {
    article(
        &types::RichMessage {
            rtl,
            part: false,
            blocks,
            photos: Vec::new(),
            documents: Vec::new(),
        }
        .into(),
    )
}

/// `--article=math`: formulas in the text and on their own.
pub fn formulas() -> Flat {
    of_blocks(
        false,
        vec![
            subheader("How far is the island"),
            paragraph(concat(vec![
                plain("The mast is "),
                math("h"),
                plain(" high and is seen under the angle "),
                math(r"\alpha"),
                plain(", so the way is "),
                math(r"d = \frac{h}{\tan \alpha}"),
                plain(", or, for a small angle, "),
                math(r"\sqrt{x^2 + y^2} \approx h / \alpha"),
                plain(". A broken one: "),
                math(r"\frac{a}{"),
                plain("."),
            ])),
            formula(r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}"),
            list(vec![item("And what a list looks like", None)]),
            quote(
                false,
                vec![formula(
                    r"A = \begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}, \quad
                      f(x) = \begin{cases} x & \text{when } x > 0 \\ 0 & \text{else} \end{cases}",
                )],
                "",
            ),
            formula(
                r"(a + b)^6 = a^6 + 6 a^5 b + 15 a^4 b^2 + 20 a^3 b^3 + 15 a^2 b^4 + 6 a b^5 + b^6
                  = \sum_{k=0}^{6} \binom{6}{k} a^{6-k} b^k",
            ),
            formula(r"\frac{a}{"),
            line("That is all of it."),
        ],
    )
}

/// `--article=rtl`: a page read from right to left.
pub fn rtl() -> Flat {
    let long = "הרוח באה מצפון והסירה הקטנה נשארה מאחורי האיים. חיכינו, בישלנו וקראנו \
                את הספר Three Men in a Boat בקול, 3 פעמים.";
    of_blocks(
        true,
        vec![
            B::Header(Box::new(types::PageBlockHeader {
                text: plain("מסע אל האגמים"),
            })),
            line("שלושה ימים, 2 סירות ומפה אחת רטובה (map)."),
            paragraph(concat(vec![
                plain("כל זה "),
                T::TextMarked(Box::new(types::TextMarked {
                    text: plain("קצר מאוד"),
                })),
                plain(" ואורך הדרך "),
                math(r"\sqrt{x^2 + y^2}"),
                plain(" ק״מ, "),
                T::TextUnderline(Box::new(types::TextUnderline {
                    text: plain("הכול כאן"),
                })),
                plain("."),
            ])),
            list(vec![
                item("אוהל ושקי שינה", None),
                nested(vec![
                    line("אוכל לארבעה ימים"),
                    list(vec![item("מלח", None)]),
                ]),
                item("מפות", Some(true)),
                item("עוד מפה", Some(false)),
            ]),
            numbered(&["החוף הצפוני", "האיים"]),
            quote(
                false,
                vec![line("האגמים סולחים על הכול חוץ ממהירות.")],
                "המדריך",
            ),
            B::Details(Box::new(types::PageBlockDetails {
                open: true,
                blocks: vec![line(long)],
                title: plain("היום השני"),
            })),
            table("מרחקים", false, &[&["חלק", "km"], &["החוף הצפוני", "12"]]),
            line("חזרנו ביום ראשון."),
        ],
    )
}

pub fn flat() -> Flat {
    let long = "The wind came from the north and the smaller boat had to stay behind the \
                islands. We waited, cooked, read the only book we had aloud and learned how \
                the locals tell the weather by the gulls. By the evening the water was flat \
                again, and we crossed in an hour what had looked like half a day of rowing.";
    let mut blocks = vec![
        B::Header(Box::new(types::PageBlockHeader {
            text: plain("A trip to the northern lakes"),
        })),
        line("Three days, two boats and one very wet map."),
        line(""),
        quote(
            false,
            vec![line("The lakes forgive everything but hurry.")],
            "",
        ),
        line(""),
        picture(640, "The first lake at dawn"),
        B::Subheader(Box::new(types::PageBlockSubheader {
            text: plain("What we took"),
        })),
        paragraph(concat(vec![
            plain("Everything had to fit into two boats, so "),
            T::TextMarked(Box::new(types::TextMarked {
                text: plain("the list is short"),
            })),
            plain(". Or "),
            T::TextButton(Box::new(types::TextButton {
                text: plain("see all of it"),
                r#type: link(),
                style: style(true, false),
            })),
            plain(" and H"),
            T::TextSubscript(Box::new(types::TextSubscript { text: plain("2") })),
            plain("O for the rest."),
        ])),
        list(vec![
            item("A tent and sleeping bags", None),
            nested(vec![
                line("Food for four days, mostly rice, dried fruit and more rice"),
                list(vec![item("Salt", None)]),
            ]),
            item("Maps", Some(true)),
            item("A second map", Some(false)),
        ]),
        quote(
            false,
            vec![
                line("The route:"),
                numbered(&["North shore", "The islands"]),
                quote(false, vec![line("Ask at the pier first.")], ""),
            ],
            "The guide",
        ),
        quote(true, vec![line(long), line("So we stayed.")], ""),
        B::Pullquote(Box::new(types::PageBlockPullquote {
            text: plain("Take a dry map."),
            caption: plain("Everybody we met"),
        })),
        B::Details(Box::new(types::PageBlockDetails {
            open: false,
            blocks: vec![line(long), line("That was the whole second day.")],
            title: plain("The second day"),
        })),
        table(
            "Distances",
            false,
            &[
                &["Part", "km", "Hours"],
                &["North shore", "12", "4"],
                &["The islands", "7", "2"],
            ],
        ),
        table(
            "",
            true,
            &[
                &[
                    "Day",
                    "Morning",
                    "Afternoon",
                    "Evening",
                    "Night",
                    "Water",
                    "Wind",
                ],
                &[
                    "Friday",
                    "12 degrees",
                    "17 degrees",
                    "14 degrees",
                    "8 degrees",
                    "11",
                    "north",
                ],
                &[
                    "Saturday",
                    "10 degrees",
                    "15 degrees",
                    "13 degrees",
                    "7 degrees",
                    "11",
                    "west",
                ],
            ],
        ),
        B::Slideshow(Box::new(types::PageBlockSlideshow {
            items: vec![picture(642, ""), picture(644, ""), picture(646, "")],
            caption: caption("Three evenings"),
        })),
        B::Map(Box::new(types::PageBlockMap {
            geo: types::GeoPoint {
                long: 30.9,
                lat: 61.4,
                access_hash: 1,
                accuracy_radius: None,
            }
            .into(),
            zoom: 12,
            w: 600,
            h: 300,
            caption: caption("Where we started"),
        })),
        B::EmbedPost(Box::new(types::PageBlockEmbedPost {
            url: "https://example.com/post".into(),
            webpage_id: 0,
            author_photo_id: 648,
            author: "The Pier".into(),
            date: 1_790_000_000,
            blocks: vec![line("Boats are back, all of them, and dry.")],
            caption: caption(""),
        })),
        B::Embed(Box::new(types::PageBlockEmbed {
            full_width: false,
            allow_scrolling: false,
            url: Some("https://example.com/video".into()),
            html: None,
            poster_photo_id: None,
            w: None,
            h: None,
            caption: caption(""),
        })),
        B::Divider,
        line("We came back on Sunday evening."),
        buttons(&[("Read the diary", true, false)]),
        buttons(&[("Map", false, false), ("All the photos", false, true)]),
    ];
    if let Some(channel) = channel(99, "Lakes and Boats") {
        blocks.push(B::Channel(Box::new(types::PageBlockChannel { channel })));
    }
    let related = |title: &str, description: &str, photo_id| {
        types::PageRelatedArticle {
            url: "https://example.com/related".into(),
            webpage_id: 0,
            title: Some(title.into()),
            description: Some(description.into()),
            photo_id,
            author: Some("The Pier".into()),
            published_date: Some(1_790_000_000),
        }
        .into()
    };
    blocks.push(B::RelatedArticles(Box::new(
        types::PageBlockRelatedArticles {
            title: plain("More to read"),
            articles: vec![
                related(
                    "How to dry a map",
                    "Slowly, flat, under two heavy books and far from the stove.",
                    Some(648),
                ),
                related(
                    "Rice for four days",
                    "Fourteen ways, none of them new.",
                    None,
                ),
            ],
        },
    )));
    blocks.push(B::Footer(Box::new(types::PageBlockFooter {
        text: plain("Written in the train"),
    })));
    let photos = vec![
        photo(640, 1280, 512),
        photo(642, 900, 700),
        photo(644, 1000, 600),
        photo(646, 700, 900),
        photo(648, 400, 400),
    ];
    article(
        &types::RichMessage {
            rtl: false,
            part: false,
            blocks,
            photos,
            documents: Vec::new(),
        }
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_article_reads_whole() {
        let flat = flat();
        assert!(flat.text.contains("Take a dry map."));
        assert_eq!(tdr_data::rich::media(&flat).len(), 6);
        assert!(!rtl().text.is_empty() && !formulas().text.is_empty());
    }
}
