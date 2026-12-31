//! The replied message over a message (`HistoryView::Reply`): its size, its
//! lines and its look inside a bubble and beside media without one.

use std::ops::Range;

use gpui::{
    AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, WeakEntity, Window, canvas, div, prelude::FluentBuilder,
};

use super::{
    DATE_FONT_SIZE, FONT_SIZE, MAX_SIGNATURE_SIZE, MainView, REPLY_PREVIEW, c, lg, name_color,
    text_width, text_width_emoji,
};
use crate::bridge::{ReplyLine, ReplyPeerIcon, TypeIcon};
use crate::icons::{Icon, icon, icon_width};
use crate::one_line::one_line;
use crate::scale::{self, px};

/// `historyReplyPadding` (left, top, right, bottom).
const PADDING: [f32; 4] = [11., 2., 6., 2.];
/// `historyReplyTop`, `historyReplyBottom`: around the box.
pub(super) const TOP: f32 = 2.;
pub(super) const BOTTOM: f32 = 2.;
/// `historyReplyPreviewMargin` (left, top, right), `historyQuoteStyle.outline`.
const PREVIEW_MARGIN: (f32, f32, f32) = (7., 4., 4.);
const QUOTE_OUTLINE: f32 = 3.;
/// `kNonExpandedLinesLimit`: a quote's lines in a reply.
const MAX_LINES: usize = 5;
/// The icon before a group's name: the right padding of `historyReplyGroup`.
const PEER_ICON_SKIP: f32 = 4.;
/// The gap after a song's or a file's icon.
const TYPE_ICON_SKIP: f32 = 3.;
/// Stands for the chat's icon inside the name.
const ICON_CHAR: char = '\u{fffc}';

/// Whose colors a reply takes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ReplyLook {
    In,
    Out,
    /// Beside media without a bubble: on the service background.
    Service,
}

/// A reply laid out for its width (`Reply::resizeToWidth`).
pub(super) struct ReplyLayout {
    width: f32,
    name: String,
    name_lines: Vec<Range<usize>>,
    text_lines: Vec<Range<usize>>,
    preview_skip: f32,
    /// How far the first line of the text starts after the picture.
    first_skip: f32,
    /// The box's own height, without `TOP` and `BOTTOM`.
    pub height: f32,
}

/// Breaks `text` into at most `max` lines at spaces, a word longer than a line
/// anywhere; the last line has all the rest (it is cut when drawn).
pub(super) fn wrap(
    text: &str,
    (first, room): (f32, f32),
    max: usize,
    width: impl Fn(&str) -> f32,
) -> Vec<Range<usize>> {
    let mut lines: Vec<Range<usize>> = Vec::new();
    let mut start = 0;
    let mut used = 0.;
    let mut at = 0;
    while at < text.len() {
        if lines.len() + 1 >= max {
            break;
        }
        let rest = &text[at..];
        if rest.starts_with('\n') {
            lines.push(start..at);
            at += 1;
            start = at;
            used = 0.;
            continue;
        }
        let limit = if lines.is_empty() { first } else { room };
        let end = rest
            .find([' ', '\n'])
            .map_or(text.len(), |i| at + if i == 0 { 1 } else { i });
        let word = &text[at..end];
        let w = width(word);
        if word == " " || used + w <= limit {
            used += w;
            at = end;
        } else if used > 0. {
            lines.push(start..at);
            start = at;
            used = 0.;
        } else {
            let mut fits = 0;
            for (i, ch) in word.char_indices() {
                let next = i + ch.len_utf8();
                if fits > 0 && width(&word[..next]) > limit {
                    break;
                }
                fits = next;
            }
            at += fits;
            if fits == word.len() {
                used = limit;
            } else {
                lines.push(start..at);
                start = at;
            }
        }
    }
    lines.push(start..text.len());
    lines
}

fn peer_icon(kind: ReplyPeerIcon) -> Icon {
    match kind {
        ReplyPeerIcon::User => Icon::ReplyUser,
        ReplyPeerIcon::Group => Icon::ReplyGroup,
        ReplyPeerIcon::Channel => Icon::ReplyChannel,
    }
}

fn type_icon(kind: TypeIcon) -> Icon {
    match kind {
        TypeIcon::Audio => Icon::MiniAudio,
        TypeIcon::File => Icon::MiniFile,
        TypeIcon::Invoice => Icon::MiniInvoice,
        TypeIcon::Poll => Icon::MiniPoll,
        TypeIcon::Gift => Icon::MiniGift,
    }
}

/// `Reply::updateName`: the chat's icon before the sender's name, or after it
/// with the group's name.
fn full_name(r: &ReplyLine) -> String {
    match (&r.group, r.peer_icon) {
        (Some(group), Some(_)) => format!("{} {ICON_CHAR}{group}", r.name),
        (Some(group), None) => format!("{} {group}", r.name),
        (None, Some(_)) => format!("{ICON_CHAR}{}", r.name),
        (None, None) => r.name.clone(),
    }
}

/// The width of a part of [`full_name`].
fn name_width(r: &ReplyLine, part: &str, window: &Window) -> f32 {
    let icon_w = r.peer_icon.map_or(0., |k| {
        icon_width(peer_icon(k), window) + lg(PEER_ICON_SKIP)
    });
    part.split(ICON_CHAR)
        .filter(|t| !t.is_empty())
        .map(|t| text_width_emoji(window, t, FONT_SIZE, FontWeight::SEMIBOLD))
        .sum::<f32>()
        + part.matches(ICON_CHAR).count() as f32 * icon_w
}

/// `Reply::previewSkip`.
fn preview_skip(r: &ReplyLine) -> f32 {
    if r.image.is_none() {
        return 0.;
    }
    lg(QUOTE_OUTLINE) + lg(PREVIEW_MARGIN.0) + lg(REPLY_PREVIEW) + lg(PREVIEW_MARGIN.2)
        - lg(PADDING[0])
}

fn quote_icon_width(r: &ReplyLine, window: &Window) -> f32 {
    if r.quote {
        icon_width(Icon::MiniQuote, window)
    } else {
        0.
    }
}

fn type_icon_width(r: &ReplyLine, window: &Window) -> f32 {
    r.type_icon.map_or(0., |k| {
        icon_width(type_icon(k), window) + lg(TYPE_ICON_SKIP)
    })
}

fn plain_width(window: &Window, text: &str) -> f32 {
    text_width_emoji(window, text, FONT_SIZE, FontWeight::NORMAL)
}

/// `Reply::maxWidth`.
pub(super) fn max_width(r: &ReplyLine, window: &Window) -> f32 {
    let content = if r.missing {
        text_width(window, &r.name, DATE_FONT_SIZE, FontWeight::NORMAL)
    } else {
        let skip = preview_skip(r);
        let name = skip + name_width(r, &full_name(r), window) + quote_icon_width(r, window);
        let icon_w = type_icon_width(r, window);
        let text = if r.multiline {
            r.text
                .split('\n')
                .enumerate()
                .map(|(i, line)| {
                    plain_width(window, line) + if i == 0 { skip + icon_w } else { 0. }
                })
                .fold(0., f32::max)
                + lg(PADDING[2])
        } else {
            skip + (icon_w + plain_width(window, &r.text)).min(lg(MAX_SIGNATURE_SIZE))
        };
        name.max(text)
    };
    lg(PADDING[0]) + content.ceil() + lg(PADDING[2])
}

/// `Reply::resizeToWidth`.
pub(super) fn layout(r: &ReplyLine, width: f32, window: &Window) -> ReplyLayout {
    let font = scale::font(FONT_SIZE);
    let inner = (width - lg(PADDING[0]) - lg(PADDING[2])).max(lg(20.));
    let skip = preview_skip(r);
    // `_previewHidden`: no picture where the text would get too little room
    // (`_text(st::maxSignatureSize / 2)`).
    let skip = if width < max_width(r, window) && inner - skip < lg(MAX_SIGNATURE_SIZE / 2.) {
        0.
    } else {
        skip
    };
    let name = full_name(r);
    // A fraction of a pixel never breaks a line that fits.
    let name_room = inner - skip - quote_icon_width(r, window) + 0.5;
    let name_lines = if r.multiline {
        wrap(&name, (name_room, name_room), 2, |t| {
            name_width(r, t, window)
        })
    } else {
        std::iter::once(0..name.len()).collect()
    };
    let first_skip = if name_lines.len() > 1 { 0. } else { skip };
    let text_lines = if r.multiline {
        let room = inner + 0.5;
        let first = room - first_skip - type_icon_width(r, window);
        wrap(&r.text, (first, room), MAX_LINES, |t| {
            plain_width(window, t)
        })
    } else {
        std::iter::once(0..r.text.len()).collect()
    };
    ReplyLayout {
        width,
        height: lg(PADDING[1])
            + (name_lines.len() + text_lines.len()) as f32 * font.height
            + lg(PADDING[3]),
        name,
        name_lines,
        text_lines,
        preview_skip: skip,
        first_skip,
    }
}

impl MainView {
    /// The replied message (`Reply::paint`): a tinted box in the sender's color
    /// with its outline, the sender's name and the text; a click shows the
    /// message.
    pub(super) fn render_reply_box(
        &self,
        r: &ReplyLine,
        layout: &ReplyLayout,
        look: ReplyLook,
        live: bool,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(FONT_SIZE);
        // `FromNameFg` for a colored sender in incoming messages, the message's
        // reply colors otherwise.
        let (bar, name_fg, text_fg) = match (look, r.color) {
            (ReplyLook::Service, _) => (
                p.msg_img_reply_bar_color,
                p.msg_img_reply_bar_color,
                p.msg_img_reply_bar_color,
            ),
            (ReplyLook::Out, _) => (
                p.msg_out_reply_bar_color,
                p.msg_out_service_fg,
                p.history_text_out_fg,
            ),
            (ReplyLook::In, Some(color)) => {
                let c = name_color(p, color);
                (c, c, p.history_text_in_fg)
            }
            (ReplyLook::In, None) => (
                p.msg_in_reply_bar_color,
                p.msg_in_service_fg,
                p.history_text_in_fg,
            ),
        };
        let quote = r.quote;
        let filled = look != ReplyLook::Service;
        let (peer, msg_id) = (r.peer, r.msg_id);
        let view = view.clone();
        let line = || div().flex().w_full().h(font.line_height());
        let content = if r.missing {
            // "Deleted message": a line of the date's font in the middle.
            let small = scale::font(DATE_FONT_SIZE);
            div()
                .h(gpui::px(2. * font.height))
                .pt(gpui::px((small.height / 2.).floor()))
                .text_size(small.size)
                .line_height(small.line_height())
                .text_color(c(bar))
                .child(one_line(r.name.clone()))
        } else {
            let names = layout.name_lines.iter().map(|range| {
                let part = layout.name[range.clone()].trim_matches(' ');
                let pieces: Vec<&str> = part.split(ICON_CHAR).collect();
                let last = pieces.len() - 1;
                let mut row = line()
                    .pl(gpui::px(layout.preview_skip))
                    .pr(gpui::px(quote_icon_width(r, window)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(name_fg));
                for (i, piece) in pieces.into_iter().enumerate() {
                    if i > 0
                        && let Some(kind) = r.peer_icon
                    {
                        row = row.child(
                            div()
                                .flex_none()
                                .pt(px(if kind == ReplyPeerIcon::Channel {
                                    5.
                                } else {
                                    4.
                                }))
                                .mr(px(PEER_ICON_SKIP))
                                .child(icon(peer_icon(kind), name_fg, window)),
                        );
                    }
                    let text = one_line(piece.trim_end().to_string());
                    row = row.child(if i == last {
                        div().flex_1().min_w(px(0.)).child(text)
                    } else {
                        // A pixel more for the line: it is never cut here.
                        let w = name_width(r, piece, window);
                        div()
                            .flex_none()
                            .w(gpui::px(w))
                            .child(div().w(gpui::px(w + 1.)).child(text))
                    });
                }
                row
            });
            let texts = layout.text_lines.iter().enumerate().map(|(i, range)| {
                let part = r.text[range.clone()].trim_end();
                let accent = r.accent.clamp(range.start, range.end) - range.start;
                let accent = accent.min(part.len());
                let end = range.start + part.len();
                let custom = (r.custom.iter())
                    .filter(|(at, _)| at.start >= range.start && at.end <= end)
                    .map(|(at, id)| (at.start - range.start..at.end - range.start, *id))
                    .collect();
                line()
                    .when(i == 0, |d| {
                        d.pl(gpui::px(layout.first_skip))
                            .children(r.type_icon.map(|kind| {
                                div()
                                    .flex_none()
                                    .pt(px(1.))
                                    .mr(px(TYPE_ICON_SKIP))
                                    .child(icon(type_icon(kind), bar, window))
                            }))
                    })
                    .text_color(c(text_fg))
                    .child(
                        div().flex_1().min_w(px(0.)).child(
                            one_line(part.to_string())
                                .custom_emoji(custom)
                                .colored_start(accent, bar),
                        ),
                    )
            });
            div().children(names).children(texts)
        };
        div()
            .id(SharedString::from(format!("reply-{}-{}", peer.id, msg_id)))
            .relative()
            .flex_none()
            .w(gpui::px(layout.width))
            .h(gpui::px(layout.height))
            .pl(px(PADDING[0]))
            .pr(px(PADDING[2]))
            .pt(px(PADDING[1]))
            .cursor_pointer()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        crate::rich_text::paint_quote(bounds, bar, quote, filled, window);
                    },
                )
                .absolute()
                .left_0()
                .top_0()
                .size_full(),
            )
            .children(
                (r.image.as_ref())
                    .filter(|_| layout.preview_skip > 0. && !r.missing)
                    .map(|image| {
                        div()
                            .absolute()
                            .left(px(PREVIEW_MARGIN.0))
                            .top(px(PREVIEW_MARGIN.1))
                            .size(px(REPLY_PREVIEW))
                            .child(self.reply_preview(image, window))
                    }),
            )
            .child(content)
            .on_click(move |_, window, cx| {
                if live {
                    let _ = view.update(cx, |this, cx| {
                        this.go_to_original(peer, Some(msg_id), window, cx);
                    });
                }
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping() {
        let lines = |text: &str, first: f32, room: f32, max: usize| -> Vec<String> {
            wrap(text, (first, room), max, |t| t.chars().count() as f32)
                .into_iter()
                .map(|r| text[r].to_string())
                .collect()
        };
        assert_eq!(lines("one two three", 20., 20., 5), ["one two three"]);
        assert_eq!(lines("one two three", 7., 7., 5), ["one two ", "three"]);
        // The first line is shorter after a picture.
        assert_eq!(lines("one two three", 3., 9., 5), ["one ", "two three"]);
        // The last line keeps the rest.
        assert_eq!(
            lines("one two three four", 3., 3., 2),
            ["one ", "two three four"]
        );
        assert_eq!(
            lines("длинноеслово да", 5., 5., 5),
            ["длинн", "оесло", "во да"]
        );
        assert_eq!(lines("a\nb", 5., 5., 5), ["a", "b"]);
        assert_eq!(lines("", 5., 5., 5), [""]);
    }
}
