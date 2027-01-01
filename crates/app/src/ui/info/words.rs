//! Short texts of the boxes: broken into lines by words (GPUI measures wrapped text
//! wrong), with bold pieces and links, centered or not, their lines alike in width
//! when asked (`FlatLabel::setTryMakeSimilarLines`).

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    App, Div, FontWeight, InteractiveElement, ParentElement, Rgba, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use tdr_theme::Color;

use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::scale::{self, lg, px};
use crate::ui::{text_width, text_width_emoji};

type Click = Rc<dyn Fn(&mut Window, &mut App)>;

/// A piece of text of one look.
#[derive(Clone)]
pub(in crate::ui) struct Run {
    pub text: String,
    pub bold: bool,
    pub color: Option<Rgba>,
    pub click: Option<Click>,
    /// `\u{25c6}` in it is the sign of the Gram, in this color (`tonIconEmoji`).
    pub gem: Option<Color>,
    /// Or this custom emoji.
    pub emoji: Option<i64>,
}

const GEM: char = '\u{25c6}';
/// The sign's width with its margins.
const GEM_WIDTH: f32 = 18.;

impl Run {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            bold: false,
            color: None,
            click: None,
            gem: None,
            emoji: None,
        }
    }

    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub fn gem(mut self, color: Color) -> Self {
        self.gem = Some(color);
        self
    }

    pub fn emoji(mut self, id: i64) -> Self {
        self.emoji = Some(id);
        self
    }

    pub fn link(mut self, color: Rgba, click: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.color = Some(color);
        self.click = Some(Rc::new(click));
        self
    }
}

/// How the lines stand.
#[derive(Clone, Copy)]
pub(in crate::ui) struct Lines {
    pub size: f32,
    pub height: f32,
    pub room: f32,
    pub centered: bool,
    pub similar: bool,
}

/// A word: its pieces (the run's index, the text).
#[derive(Debug, Default, PartialEq)]
struct Word {
    pieces: Vec<(usize, String)>,
    /// No space before it: an emoji, or what stands right after one.
    glued: bool,
}

/// A word as the text parser sees it: lines break round every emoji, but not after
/// an opening quote and not before what closes a phrase.
fn split_emoji(text: &str) -> Vec<&str> {
    if !pictured(text) {
        return vec![text];
    }
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    let mut after_emoji = false;
    for (range, emoji) in tdr_emoji::split(text) {
        let part = &text[range.clone()];
        let stays = match out.last() {
            None => false,
            Some(last) if emoji.is_some() => text[last.clone()].ends_with(['"', '(', '\u{ab}']),
            Some(_) => after_emoji && !part.starts_with(char::is_alphanumeric),
        };
        match out.last_mut() {
            Some(last) if stays => last.end = range.end,
            _ => out.push(range),
        }
        after_emoji = emoji.is_some();
    }
    out.into_iter().map(|range| &text[range]).collect()
}

/// The words of the runs; a run that begins without a space goes on with the word
/// before it, `\n` begins a line.
fn words(texts: &[&str]) -> Vec<Vec<Word>> {
    let mut lines: Vec<Vec<Word>> = vec![Vec::new()];
    let mut open = false;
    for (run, text) in texts.iter().enumerate() {
        for (row, part) in text.split('\n').enumerate() {
            if row > 0 {
                lines.push(Vec::new());
                open = false;
            }
            for (i, piece) in part.split(' ').enumerate() {
                if i > 0 {
                    open = false;
                }
                if piece.is_empty() {
                    continue;
                }
                let line = lines.last_mut().expect("a line");
                // Words from right to left are shaped together, for their order.
                if !open
                    && crate::rich_text::bidi::has_rtl(piece)
                    && let Some((last, before)) = line.last_mut().and_then(|w| w.pieces.last_mut())
                    && *last == run
                    && crate::rich_text::bidi::has_rtl(before)
                {
                    before.push(' ');
                    before.push_str(piece);
                    open = true;
                    continue;
                }
                for (i, part) in split_emoji(piece).into_iter().enumerate() {
                    if i == 0
                        && open
                        && let Some(last) = line.last_mut()
                    {
                        last.pieces.push((run, part.to_string()));
                    } else {
                        line.push(Word {
                            pieces: vec![(run, part.to_string())],
                            glued: i > 0,
                        });
                    }
                }
                open = true;
            }
        }
    }
    lines
}

/// A word wider than a line goes on over the next ones, broken at a space if it has one.
fn broken(word: Word, room: f32, measure: &dyn Fn(usize, &str) -> f32) -> Vec<Word> {
    let own: f32 = word.pieces.iter().map(|(run, t)| measure(*run, t)).sum();
    if own <= room {
        return vec![word];
    }
    let mut out = vec![Word {
        pieces: Vec::new(),
        glued: word.glued,
    }];
    let mut used = 0.;
    for (run, text) in word.pieces {
        let mut rest = text.as_str();
        while !rest.is_empty() {
            let ends = rest.char_indices().map(|(i, ch)| i + ch.len_utf8());
            let fits = ends
                .take_while(|end| used + measure(run, &rest[..*end]) <= room)
                .last();
            let end = match fits {
                Some(end) if end == rest.len() => end,
                Some(end) => rest[..end].rfind(' ').map_or(end, |i| i + 1),
                // Not even a letter: it goes to a new line, and stays there anyway.
                None if used > 0. => 0,
                None => rest.chars().next().map_or(0, char::len_utf8),
            };
            let (part, left) = rest.split_at(end);
            if !part.is_empty() {
                used += measure(run, part);
                let last = out.last_mut().expect("a word");
                last.pieces.push((run, part.trim_end().to_string()));
            }
            rest = left;
            if !rest.is_empty() {
                used = 0.;
                out.push(Word {
                    pieces: Vec::new(),
                    glued: true,
                });
            }
        }
    }
    out
}

thread_local! {
    /// The link under the mouse: its text and its run.
    static OVER: RefCell<Option<(SharedString, usize)>> = const { RefCell::new(None) };
}

/// Fills lines of `room` with words, each its width and the space before it: how
/// many go to each.
fn fill(widths: &[(f32, f32)], room: f32) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    let mut used = 0.;
    for (own, space) in widths {
        match out.last_mut() {
            Some(count) if used + space + own <= room => {
                used += space + own;
                *count += 1;
            }
            _ => {
                used = *own;
                out.push(1);
            }
        }
    }
    out
}

/// The least room that still takes as many lines as `room` does.
fn similar_room(widths: &[(f32, f32)], room: f32) -> f32 {
    let count = fill(widths, room).len();
    let (mut from, mut till) = (widths.iter().fold(0f32, |a, w| a.max(w.0)), room);
    if count < 2 || from >= till {
        return room;
    }
    while till - from > 0.5 {
        let middle = (from + till) / 2.;
        if fill(widths, middle).len() > count {
            from = middle;
        } else {
            till = middle;
        }
    }
    till
}

fn weight(run: &Run) -> FontWeight {
    if run.bold {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::NORMAL
    }
}

/// It has emoji, drawn as images.
fn pictured(text: &str) -> bool {
    text.chars().any(|ch| ch >= '\u{2190}')
}

fn piece_width(window: &Window, text: &str, size: f32, run: &Run) -> f32 {
    if (run.gem.is_some() || run.emoji.is_some())
        && let Some(rest) = text.strip_prefix(GEM)
    {
        return lg(GEM_WIDTH) + text_width(window, rest, size, weight(run));
    }
    if pictured(text) {
        return text_width_emoji(window, text, size, weight(run)).ceil() + 1.;
    }
    text_width(window, text, size, weight(run))
}

/// A custom emoji among the words.
fn custom(id: i64, width: f32) -> Div {
    let side = crate::custom_emoji::size_normal();
    div()
        .flex_none()
        .w(gpui::px(width))
        .flex()
        .items_center()
        .justify_center()
        .child(
            gpui::canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let none = gpui::Hsla::default();
                    crate::custom_emoji::paint(id, bounds.origin, side, none, window);
                },
            )
            .size(gpui::px(side as f32 / scale::get())),
        )
}

fn space_width(size: f32, window: &Window) -> f32 {
    text_width(window, "a a", size, FontWeight::NORMAL)
        - text_width(window, "aa", size, FontWeight::NORMAL)
}

/// How wide the text is when nothing breaks its lines.
pub(in crate::ui) fn natural_width(runs: &[Run], size: f32, window: &Window) -> f32 {
    let space = space_width(size, window);
    let texts: Vec<&str> = runs.iter().map(|r| r.text.as_str()).collect();
    let own = |word: &Word| -> f32 {
        let pieces = word.pieces.iter();
        pieces
            .map(|(run, t)| piece_width(window, t, size, &runs[*run]))
            .sum()
    };
    (words(&texts).iter())
        .map(|line| {
            let each = line.iter().enumerate();
            each.map(|(i, w)| own(w) + if i == 0 || w.glued { 0. } else { space })
                .sum()
        })
        .fold(0., f32::max)
}

/// The text's words, line by line.
fn rows_of(runs: &[Run], lines: Lines, window: &Window) -> Vec<Vec<Word>> {
    let size = lines.size;
    let space = space_width(size, window);
    let texts: Vec<&str> = runs.iter().map(|r| r.text.as_str()).collect();
    let mut rows: Vec<Vec<Word>> = Vec::new();
    let measure = |run: usize, t: &str| piece_width(window, t, size, &runs[run]);
    for paragraph in words(&texts) {
        let paragraph: Vec<Word> = (paragraph.into_iter())
            .flat_map(|word| broken(word, lines.room, &measure))
            .collect();
        let widths: Vec<(f32, f32)> = (paragraph.iter())
            .map(|word| {
                let own = (word.pieces.iter())
                    .map(|(run, t)| piece_width(window, t, size, &runs[*run]))
                    .sum();
                (own, if word.glued { 0. } else { space })
            })
            .collect();
        let room = if lines.similar {
            similar_room(&widths, lines.room)
        } else {
            lines.room
        };
        let mut left = paragraph.into_iter();
        for count in fill(&widths, room) {
            rows.push(left.by_ref().take(count).collect());
        }
    }
    rows
}

/// How many lines the text takes.
pub(in crate::ui) fn count(runs: &[Run], lines: Lines, window: &Window) -> usize {
    rows_of(runs, lines, window).len()
}

/// The text as an element of the width `lines.room`. A link is underlined while the
/// mouse is over any of its words.
pub(in crate::ui) fn text(
    id: impl Into<SharedString>,
    runs: &[Run],
    lines: Lines,
    window: &Window,
) -> Div {
    let id: SharedString = id.into();
    let size = lines.size;
    let space = space_width(size, window);
    let over = OVER.with_borrow(|o| o.as_ref().filter(|o| o.0 == id).map(|o| o.1));
    // Where GPUI puts an underline.
    let under = ((lines.height - 1.362 * size) / 2. + 1.25 * size).round();
    let rows = rows_of(runs, lines, window);
    let mut at = 0usize;
    div()
        .w(gpui::px(lines.room))
        .flex()
        .flex_col()
        .text_size(scale::font(size).size)
        .line_height(px(lines.height))
        .children(rows.into_iter().map(|row| {
            div()
                .w_full()
                .flex()
                .when(lines.centered, |d| d.justify_center())
                .children({
                    // A link's line goes on under the spaces between its words.
                    let mut last = None;
                    (row.into_iter().enumerate())
                        .map(|(i, word)| {
                            let before = if i == 0 || word.glued { 0. } else { space };
                            let first = word.pieces.first().map(|p| p.0);
                            let joined = if first == last { before } else { 0. };
                            last = word.pieces.last().map(|p| p.0);
                            let line = div().flex().flex_none().whitespace_nowrap();
                            line.ml(gpui::px(before)).children(
                                (word.pieces.into_iter().enumerate())
                                    .map(|(piece, (number, text))| {
                                        at += 1;
                                        let whole = id.clone();
                                        let id: SharedString = format!("{id}-{at}").into();
                                        let run = runs[number].clone();
                                        let line = (over == Some(number) && run.click.is_some())
                                            .then(|| {
                                                let left = if piece == 0 { joined } else { 0. };
                                                div()
                                                    .absolute()
                                                    .left(gpui::px(-left))
                                                    .right_0()
                                                    .top(px(under))
                                                    .h(px(1.))
                                                    .when_some(run.color, |d, color| d.bg(color))
                                            });
                                        let own = piece_width(window, &text, size, &run);
                                        let sign = run.gem.filter(|_| text.starts_with(GEM));
                                        if let Some(emoji) =
                                            run.emoji.filter(|_| text.starts_with(GEM))
                                        {
                                            return custom(emoji, own).id(id);
                                        }
                                        let text = match sign.is_some() {
                                            true => text[GEM.len_utf8()..].to_string(),
                                            false => text,
                                        };
                                        div()
                                            .id(id)
                                            .relative()
                                            .flex_none()
                                            .children(line)
                                            .font_weight(weight(&run))
                                            .when_some(run.color, |d, color| d.text_color(color))
                                            .when_some(run.click, |d, click| {
                                                d.cursor_pointer()
                                                    .on_hover(move |on, window, _| {
                                                        let link = (whole.clone(), number);
                                                        OVER.with_borrow_mut(|over| {
                                                            if *on {
                                                                *over = Some(link);
                                                            } else if over.as_ref() == Some(&link) {
                                                                *over = None;
                                                            }
                                                        });
                                                        window.refresh();
                                                    })
                                                    .on_click(move |_, window, cx| {
                                                        click(window, cx)
                                                    })
                                            })
                                            .map(|d| match sign {
                                                Some(color) => {
                                                    d.flex()
                                                        .items_center()
                                                        .child(div().px(px(1.)).pt(px(2.)).child(
                                                            icon(Icon::PriceGram, color, window),
                                                        ))
                                                        .child(text)
                                                }
                                                None if pictured(&text) => {
                                                    d.w(gpui::px(own)).child(one_line(text))
                                                }
                                                None => d.child(text),
                                            })
                                    })
                                    .collect::<Vec<_>>(),
                            )
                        })
                        .collect::<Vec<_>>()
                })
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_go_on_across_runs() {
        let got = words(&["by ", "Alice", ", on\nMay 1"]);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].len(), 3);
        assert_eq!(got[0][1].pieces, vec![(1, "Alice".into()), (2, ",".into())]);
        assert_eq!(got[1].len(), 2);
    }

    #[test]
    fn long_words_break() {
        let letters = |_: usize, t: &str| t.chars().count() as f32;
        let word = |text: &str| Word {
            pieces: vec![(0, text.into())],
            glued: false,
        };
        let texts = |got: Vec<Word>| -> Vec<String> {
            (got.into_iter().flat_map(|w| w.pieces))
                .map(|p| p.1)
                .collect()
        };
        assert_eq!(texts(broken(word("abc"), 4., &letters)), ["abc"]);
        assert_eq!(
            texts(broken(word("abcdefghij"), 4., &letters)),
            ["abcd", "efgh", "ij"]
        );
        // Words from right to left stay one piece until there is no room.
        let got = words(&["by \u{5d0}\u{5d1} \u{5d2}\u{5d3}"]);
        assert_eq!(got[0].len(), 2);
        let pair = got[0][1].pieces[0].1.clone();
        assert_eq!(
            texts(broken(word(&pair), 4., &letters)),
            ["\u{5d0}\u{5d1}", "\u{5d2}\u{5d3}"]
        );
    }

    #[test]
    fn lines_get_alike() {
        // Three words of ten in a room of 22: two and one; no narrower room keeps two
        // lines but one of 21.
        let widths = [(10., 1.); 3];
        assert_eq!(fill(&widths, 22.), vec![2, 1]);
        let widths = [(10., 1.); 5];
        assert_eq!(fill(&widths, 43.), vec![4, 1]);
        let room = similar_room(&widths, 43.);
        assert_eq!(fill(&widths, room), vec![3, 2]);
        assert_eq!(similar_room(&[(5., 1.); 2], 40.), 40.);
    }

    #[test]
    fn lines_break_round_emoji() {
        tdr_emoji::init();
        assert_eq!(split_emoji("plain"), ["plain"]);
        let got = split_emoji("\"\u{1f914}\u{1f914}so\u{1f602}\".");
        assert_eq!(got, ["\"\u{1f914}", "\u{1f914}", "so", "\u{1f602}\"."]);
    }
}
