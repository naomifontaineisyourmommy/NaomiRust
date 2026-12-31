//! Short texts of the boxes: broken into lines by words (GPUI measures wrapped text
//! wrong), with bold pieces and links, centered or not, their lines alike in width
//! when asked (`FlatLabel::setTryMakeSimilarLines`).

use std::rc::Rc;

use gpui::{
    App, Div, FontWeight, InteractiveElement, ParentElement, Rgba, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::one_line::one_line;
use crate::scale::{self, lg, px};
use crate::ui::{text_width, text_width_emoji};

type Click = Rc<dyn Fn(&mut Window, &mut App)>;

/// A piece of text of one look.
#[derive(Clone)]
pub(super) struct Run {
    pub text: String,
    pub bold: bool,
    pub color: Option<Rgba>,
    pub click: Option<Click>,
    /// `\u{25c6}` in it is the sign of the gram, in this color.
    pub gem: Option<Rgba>,
}

const GEM: char = '\u{25c6}';
/// The sign's width by the font's size.
const GEM_WIDTH: f32 = 1.15;

impl Run {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            bold: false,
            color: None,
            click: None,
            gem: None,
        }
    }

    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub fn gem(mut self, color: Rgba) -> Self {
        self.gem = Some(color);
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
pub(super) struct Lines {
    pub size: f32,
    pub height: f32,
    pub room: f32,
    pub centered: bool,
    pub similar: bool,
}

/// A word: its pieces (the run's index, the text).
type Word = Vec<(usize, String)>;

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
                if open && let Some(last) = line.last_mut() {
                    last.push((run, piece.to_string()));
                } else {
                    line.push(vec![(run, piece.to_string())]);
                }
                open = true;
            }
        }
    }
    lines
}

/// Fills lines of `room` with words of `widths`: how many go to each.
fn fill(widths: &[f32], space: f32, room: f32) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    let mut used = 0.;
    for own in widths {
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
fn similar_room(widths: &[f32], space: f32, room: f32) -> f32 {
    let count = fill(widths, space, room).len();
    let (mut from, mut till) = (widths.iter().copied().fold(0f32, f32::max), room);
    if count < 2 || from >= till {
        return room;
    }
    while till - from > 0.5 {
        let middle = (from + till) / 2.;
        if fill(widths, space, middle).len() > count {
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
    if run.gem.is_some()
        && let Some(rest) = text.strip_prefix(GEM)
    {
        return lg(size * GEM_WIDTH).round() + text_width(window, rest, size, weight(run));
    }
    if pictured(text) {
        return text_width_emoji(window, text, size, weight(run)).ceil() + 1.;
    }
    text_width(window, text, size, weight(run))
}

/// The text as an element of the width `lines.room`.
pub(super) fn text(id: &'static str, runs: &[Run], lines: Lines, window: &Window) -> Div {
    let size = lines.size;
    let space = text_width(window, "a a", size, FontWeight::NORMAL)
        - text_width(window, "aa", size, FontWeight::NORMAL);
    let texts: Vec<&str> = runs.iter().map(|r| r.text.as_str()).collect();
    let mut rows: Vec<Vec<Word>> = Vec::new();
    for paragraph in words(&texts) {
        let widths: Vec<f32> = (paragraph.iter())
            .map(|word| {
                (word.iter())
                    .map(|(run, t)| piece_width(window, t, size, &runs[*run]))
                    .sum()
            })
            .collect();
        let room = if lines.similar {
            similar_room(&widths, space, lines.room)
        } else {
            lines.room
        };
        let mut left = paragraph.into_iter();
        for count in fill(&widths, space, room) {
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
                .gap(gpui::px(space))
                .children(
                    (row.into_iter())
                        .map(|word| {
                            div().flex().flex_none().whitespace_nowrap().children(
                                (word.into_iter())
                                    .map(|(run, text)| {
                                        at += 1;
                                        let id: SharedString = format!("{id}-{at}").into();
                                        let run = runs[run].clone();
                                        let own = piece_width(window, &text, size, &run);
                                        let sign = run.gem.filter(|_| text.starts_with(GEM));
                                        let text = match sign {
                                            Some(_) => text[GEM.len_utf8()..].to_string(),
                                            None => text,
                                        };
                                        let side = lg(size * GEM_WIDTH).round();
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
                                                Some(color) => d
                                                    .flex()
                                                    .items_center()
                                                    .child(super::pills::gem(side, color))
                                                    .child(text),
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
        assert_eq!(got[0][1], vec![(1, "Alice".into()), (2, ",".into())]);
        assert_eq!(got[1].len(), 2);
    }

    #[test]
    fn lines_get_alike() {
        // Three words of ten in a room of 22: two and one; no narrower room keeps two
        // lines but one of 21.
        let widths = [10., 10., 10.];
        assert_eq!(fill(&widths, 1., 22.), vec![2, 1]);
        let widths = [10.; 5];
        assert_eq!(fill(&widths, 1., 43.), vec![4, 1]);
        let room = similar_room(&widths, 1., 43.);
        assert_eq!(fill(&widths, 1., room), vec![3, 2]);
        assert_eq!(similar_room(&[5., 5.], 1., 40.), 40.);
    }
}
