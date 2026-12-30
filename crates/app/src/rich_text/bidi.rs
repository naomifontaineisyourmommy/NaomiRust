//! Text read from right to left: which way a paragraph goes, and where the
//! parts of its lines stand (tdesktop leaves this to Qt's bidirectional text).

use super::{Layout, Line, ShapedParagraph};

/// `QTextCodec`-free `QString::isRightToLeft` works by letters: the blocks of
/// the scripts written from right to left.
fn is_rtl_letter(c: char) -> bool {
    matches!(u32::from(c),
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF
        | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
        && !c.is_ascii_digit()
        // Arabic-Indic digits don't say the direction.
        && !matches!(u32::from(c), 0x0660..=0x0669 | 0x06F0..=0x06F9)
}

pub fn has_rtl(text: &str) -> bool {
    !text.is_ascii() && text.chars().any(is_rtl_letter)
}

/// `Qt::LayoutDirectionAuto`: the first letter decides.
pub fn is_rtl(text: &str) -> bool {
    has_rtl(text)
        && (text.chars())
            .find(|c| c.is_alphabetic())
            .is_some_and(is_rtl_letter)
}

/// Before a right to left text for GPUI (its patch 10).
pub const MARK: &str = "\u{200f}";

impl Layout {
    fn shaped(&self, line: &Line) -> (&ShapedParagraph, usize) {
        let start = self.rich().paragraphs[line.paragraph].range.start;
        (&self.measured.paragraphs[line.paragraph], start)
    }

    /// The characters of a line on screen: their bytes in the text, left
    /// edge and width, and whether they are read from right to left.
    pub(super) fn line_parts(&self, line: &Line) -> Vec<(std::ops::Range<usize>, f32, f32, bool)> {
        let (shaped, start) = self.shaped(line);
        let to = |i: usize| i - start + shaped.lead;
        (shaped
            .layout
            .parts(to(line.range.start)..to(line.range.end)))
        .into_iter()
        .map(|p| {
            let from = |i: usize| i + start - shaped.lead;
            (
                from(p.range.start)..from(p.range.end),
                f32::from(p.x),
                f32::from(p.width),
                p.rtl,
            )
        })
        .collect()
    }

    pub(super) fn is_bidi(&self, line: &Line) -> bool {
        self.shaped(line).0.bidi
    }

    /// Where the text `from..till` stands on its line, relative to the line's
    /// start: one piece, or several when the directions mix.
    pub(super) fn spans(&self, line: &Line, from: usize, till: usize) -> Vec<(f32, f32)> {
        if from >= till {
            return Vec::new();
        }
        if !self.is_bidi(line) {
            return vec![(self.line_x(line, from), self.line_x(line, till))];
        }
        let mut out: Vec<(f32, f32)> = Vec::new();
        for (range, x, width, _) in self.line_parts(line) {
            if range.start < from || range.start >= till {
                continue;
            }
            match out.last_mut() {
                Some(last) if (last.1 - x).abs() < 0.05 => last.1 = x + width,
                _ => out.push((x, x + width)),
            }
        }
        out
    }

    /// Where the caret before `index` stands on the line.
    pub(super) fn caret(&self, line: &Line, index: usize) -> f32 {
        if !self.is_bidi(line) {
            return self.line_x(line, index);
        }
        let parts = self.line_parts(line);
        let next = (parts.iter().filter(|p| p.0.start >= index)).min_by_key(|p| p.0.start);
        let last = parts.iter().max_by_key(|p| p.0.start);
        match (next, last) {
            (Some((_, x, w, rtl)), _) => x + if *rtl { *w } else { 0. },
            (None, Some((_, x, w, rtl))) => x + if *rtl { 0. } else { *w },
            (None, None) => 0.,
        }
    }

    /// The character at `x` of the line and the nearest position between two.
    pub(super) fn character_at(&self, line: &Line, x: f32) -> Option<(usize, usize)> {
        let parts = self.line_parts(line);
        let (range, left, width, rtl) = parts.iter().rfind(|p| p.1 <= x).or(parts.first())?;
        let nearest = if (x < left + width / 2.) != *rtl {
            range.start
        } else {
            range.end
        };
        Some((range.start, nearest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_letter_decides() {
        assert!(is_rtl("שלום world"));
        assert!(is_rtl("12. שלום"));
        assert!(!is_rtl("world שלום"));
        assert!(has_rtl("world שלום"));
        assert!(!has_rtl("Привет, 123"));
        assert!(!is_rtl(""));
    }
}
