//! Short texts of the boxes: broken into lines by words (GPUI measures wrapped text
//! wrong), with bold pieces and links, centered or not, their lines alike in width
//! when asked (`FlatLabel::setTryMakeSimilarLines`).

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

/// The text as an element of the width `lines.room`.
pub(in crate::ui) fn text(id: &'static str, runs: &[Run], lines: Lines, window: &Window) -> Div {
    let size = lines.size;
    let space = text_width(window, "a a", size, FontWeight::NORMAL)
        - text_width(window, "aa", size, FontWeight::NORMAL);
    let texts: Vec<&str> = runs.iter().map(|r| r.text.as_str()).collect();
    let mut rows: Vec<Vec<Word>> = Vec::new();
    for paragraph in words(&texts) {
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
                .children(
                    (row.into_iter().enumerate())
                        .map(|(i, word)| {
                            let before = if i == 0 || word.glued { 0. } else { space };
                            let line = div().flex().flex_none().whitespace_nowrap();
                            line.ml(gpui::px(before)).children(
                                (word.pieces.into_iter())
                                    .map(|(run, text)| {
                                        at += 1;
                                        let id: SharedString = format!("{id}-{at}").into();
                                        let run = runs[run].clone();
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
                                            .flex_none()
                                            .font_weight(weight(&run))
                                            .when_some(run.color, |d, color| d.text_color(color))
                                            .when_some(run.click, |d, click| {
                                                d.cursor_pointer().on_click(move |_, window, cx| {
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
                        .collect::<Vec<_>>(),
                )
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
