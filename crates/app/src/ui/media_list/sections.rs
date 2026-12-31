//! Where a media list's rows and cells are (`Info::Media::ListSection`): sections
//! by month or day, grids of photos and videos of several sizes, rows of GIFs
//! (`Mosaic::Layout`).

use chrono::{Datelike, NaiveDate};

use super::{GRID_LEFT, GRID_MIN, GRID_SKIP, MediaKind};
use crate::scale::lg;

/// `infoMediaHeaderHeight`, `infoMediaMargin`.
pub(super) const HEADER: f32 = 28.;
const TOP: f32 = 6.;
const BOTTOM: f32 = 2.;
/// `infoMediaGridSizeStep` and how far the zoom goes (`kMinZoomStep`, `kMaxZoomStep`).
const ZOOM_STEP: f32 = 16.;
pub(super) const ZOOM: (i32, i32) = (-2, 3);
/// `minVideoGridSize`: the time in a video's corner fits.
const VIDEO_MIN: f32 = 64.;
/// GIFs: `inlineMediaHeight`, `inlineResultsSkip`, `inlineResultsMinWidth`,
/// `emojiPanWidth - inlineResultsLeft`, `kInlineItemsMaxPerRow`, the paddings.
const GIF_HEIGHT: f32 = 96.;
const GIF_SKIP: f32 = 3.;
const GIF_MIN: f32 = 48.;
const GIF_ROW: f32 = 334.;
const GIF_MOST: usize = 5;
const GIF_LEFT: f32 = 2.;
const GIF_RIGHT_SKIP: f32 = 2.;
const GIF_BOTTOM: f32 = 11.;

/// By what a list is cut into sections (`ListSection::belongsHere`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Split {
    None,
    Month,
    Day,
}

pub(super) fn split_of(kind: MediaKind) -> Split {
    match kind {
        MediaKind::Link => Split::Day,
        MediaKind::Music => Split::None,
        _ => Split::Month,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Section {
    pub title: String,
    pub top: f32,
    pub bottom: f32,
    /// Its first row.
    pub first: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Layout {
    pub sections: Vec<Section>,
    pub cells: Vec<Rect>,
    pub height: f32,
}

impl Layout {
    /// The section's first rows have no line over them (`skipBorder`).
    pub fn is_first(&self, row: usize) -> bool {
        self.sections
            .binary_search_by_key(&row, |s| s.first)
            .is_ok()
    }

    /// The row at `y`, or the closest one.
    pub fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let away = |c: &Rect| {
            let far = |v: f32, from: f32, size: f32| (from - v).max(v - from - size).max(0.);
            (far(y, c.y, c.h), far(x, c.x, c.w))
        };
        (0..self.cells.len()).min_by(|a, b| {
            let (a, b) = (away(&self.cells[*a]), away(&self.cells[*b]));
            a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
        })
    }
}

/// `langDateMaybeWithYear`: whether a date is said with its year.
pub(in crate::ui) fn with_year(day: NaiveDate, today: NaiveDate) -> bool {
    let months = |d: NaiveDate| d.year() * 12 + d.month() as i32;
    day.year() != today.year() && (months(day) - months(today)).abs() > 3
}

/// `langMonthFull`, `langDayOfMonthFull`.
fn section_title(split: Split, day: NaiveDate, today: NaiveDate) -> String {
    let year = with_year(day, today);
    let format = match (split, year) {
        (Split::None, _) => return String::new(),
        (Split::Month, false) => "%B",
        (Split::Month, true) => "%B %Y",
        (Split::Day, false) => "%B %-d",
        (Split::Day, true) => "%B %-d, %Y",
    };
    day.format(format).to_string()
}

/// How the zoom changes the least side of a cell (`minGridSize`).
fn min_side(kind: MediaKind, step: i32) -> f32 {
    let side = GRID_MIN + step.clamp(ZOOM.0, ZOOM.1) as f32 * ZOOM_STEP;
    if kind == MediaKind::Photo {
        side
    } else {
        side.max(VIDEO_MIN)
    }
}

/// Where a grid's cells go: columns, a cell's side, the left edge.
pub(in crate::ui) fn grid(width: f32, kind: MediaKind, step: i32) -> (usize, f32, f32) {
    let (skip, left, min) = (lg(GRID_SKIP), lg(GRID_LEFT), lg(min_side(kind, step)));
    let columns = (((width - 2. * left + skip) / (min + skip)).floor() as usize).max(1);
    let side = ((width - 2. * left + skip) / columns as f32).floor() - skip;
    let left = ((width - (side + skip) * columns as f32 + skip) / 2.).floor();
    (columns, side, left)
}

/// The next step that changes the number of columns (`gridZoomStepAfter`).
pub(in crate::ui) fn zoomed(width: f32, kind: MediaKind, step: i32, closer: bool) -> Option<i32> {
    let now = grid(width, kind, step).0;
    let mut next = step;
    loop {
        next += if closer { 1 } else { -1 };
        if !(ZOOM.0..=ZOOM.1).contains(&next) {
            return None;
        }
        if grid(width, kind, next).0 != now {
            return Some(next);
        }
    }
}

/// `AbstractMosaicLayout`: the widths of GIFs as wide as `wanted` in `width`, row by
/// row; a row that is not full isn't stretched.
pub(super) fn mosaic(wanted: &[f32], width: f32) -> Vec<Vec<f32>> {
    let skip = lg(GIF_RIGHT_SKIP);
    let mut rows = Vec::new();
    let mut from = 0;
    let mut sum = 0.;
    let mut finish = |range: std::ops::Range<usize>, sum: f32, last: bool| {
        let full = range.len() >= GIF_MOST || sum >= lg(GIF_ROW);
        let list = &wanted[range];
        let mut widths = vec![0.; list.len()];
        // The narrow ones first: what they take over their share is taken from
        // the wide ones.
        let mut order: Vec<usize> = (0..list.len()).collect();
        order.sort_by(|a, b| list[*a].total_cmp(&list[*b]));
        let mut desired = if full || !last { sum } else { 0. };
        let mut room = width - 2. * lg(GIF_LEFT);
        for i in order {
            let own = if desired > 0. {
                (list[i] * room / desired).floor()
            } else {
                list[i]
            };
            let own = own.max(lg(GIF_MIN));
            widths[i] = own;
            if desired > 0. {
                room -= own;
                desired -= list[i];
                if i > 0 {
                    room -= skip;
                    desired -= skip;
                }
            }
        }
        rows.push(widths);
    };
    for (i, w) in wanted.iter().enumerate() {
        let count = i - from;
        if count >= GIF_MOST || (count > 0 && sum >= lg(GIF_ROW)) {
            finish(from..i, sum, false);
            (from, sum) = (i, 0.);
        }
        sum += w + if i > from { skip } else { 0. };
    }
    if from < wanted.len() {
        finish(from..wanted.len(), sum, true);
    }
    rows
}

/// How wide a GIF of `w` x `h` is in a row (`Gif::initDimensions`).
pub(super) fn gif_width(w: i32, h: i32) -> f32 {
    let height = lg(GIF_HEIGHT);
    if w <= 0 || h <= 0 {
        return height;
    }
    (w as f32 * height / h as f32).floor().max(lg(GIF_MIN))
}

/// What the places depend on besides the rows.
pub(super) struct Place<'a> {
    pub kind: MediaKind,
    pub split: Split,
    pub width: f32,
    pub zoom: i32,
    /// The height of a row in a list of rows; how wide a GIF wants to be.
    pub row: &'a dyn Fn(usize) -> f32,
    pub gif: &'a dyn Fn(usize) -> f32,
    /// The left edge and the width of a list's rows.
    pub rows_at: (f32, f32),
}

pub(super) fn layout(days: &[Option<NaiveDate>], today: NaiveDate, at: Place) -> Layout {
    let mut out = Layout::default();
    let mut y = lg(TOP);
    let part = |day: &Option<NaiveDate>| match (at.split, day) {
        (Split::None, _) | (_, None) => (0, 0, 0),
        (Split::Month, Some(d)) => (d.year(), d.month(), 0),
        (Split::Day, Some(d)) => (d.year(), d.month(), d.day()),
    };
    let mut first = 0;
    while first < days.len() {
        let mut last = first + 1;
        while last < days.len() && part(&days[last]) == part(&days[first]) {
            last += 1;
        }
        let title = days[first]
            .map(|d| section_title(at.split, d, today))
            .unwrap_or_default();
        let top = y;
        if !title.is_empty() {
            y += lg(HEADER);
        }
        match at.kind {
            MediaKind::Photo | MediaKind::Video => {
                let (columns, side, left) = grid(at.width, at.kind, at.zoom);
                let step = side + lg(GRID_SKIP);
                y += lg(GRID_SKIP);
                for i in 0..last - first {
                    out.cells.push(Rect {
                        x: left + (i % columns) as f32 * step,
                        y: y + (i / columns) as f32 * step,
                        w: side,
                        h: side,
                    });
                }
                y += (last - first).div_ceil(columns) as f32 * step;
            }
            MediaKind::Gif => {
                let wanted: Vec<f32> = (first..last).map(at.gif).collect();
                for row in mosaic(&wanted, at.width - lg(GIF_RIGHT_SKIP)) {
                    let mut x = lg(GIF_LEFT);
                    for w in row {
                        out.cells.push(Rect {
                            x,
                            y,
                            w,
                            h: lg(GIF_HEIGHT),
                        });
                        x += w + lg(GIF_RIGHT_SKIP);
                    }
                    y += lg(GIF_HEIGHT) + lg(GIF_SKIP);
                }
                y += lg(GIF_BOTTOM);
            }
            _ => {
                for i in first..last {
                    let h = (at.row)(i);
                    out.cells.push(Rect {
                        x: at.rows_at.0,
                        y,
                        w: at.rows_at.1,
                        h,
                    });
                    y += h;
                }
            }
        }
        out.sections.push(Section {
            title,
            top,
            bottom: y,
            first,
        });
        first = last;
    }
    out.height = y + lg(BOTTOM);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn grids_fill_the_width() {
        let (columns, side, left) = grid(400., MediaKind::Photo, 0);
        assert_eq!(columns, 4);
        assert!(left >= 0. && (side + 2.) * 4. <= 402.);
        // Steps that change nothing are passed over.
        let closer = zoomed(400., MediaKind::Photo, 0, true).unwrap();
        assert_eq!(grid(400., MediaKind::Photo, closer).0, 3);
        assert_eq!(zoomed(400., MediaKind::Photo, ZOOM.1, true), None);
        assert!(zoomed(400., MediaKind::Photo, 0, false).unwrap() < 0);
    }

    #[test]
    fn titles_have_a_year_when_far() {
        let today = day(2026, 1, 20);
        let of = |split, d| section_title(split, d, today);
        assert_eq!(of(Split::Month, day(2025, 12, 1)), "December");
        assert_eq!(of(Split::Month, day(2025, 9, 1)), "September 2025");
        assert_eq!(of(Split::Day, day(2025, 12, 30)), "December 30");
        assert_eq!(of(Split::Day, day(2024, 12, 3)), "December 3, 2024");
    }

    #[test]
    fn rows_of_gifs_are_full() {
        let rows = mosaic(&[170., 170., 96., 60., 200., 50.], 400.);
        assert_eq!(
            rows.iter().map(Vec::len).collect::<Vec<_>>(),
            [2, 3, 1],
            "{rows:?}"
        );
        for row in &rows[..2] {
            let all: f32 = row.iter().sum::<f32>() + 2. * (row.len() - 1) as f32;
            assert!((394. ..=396.).contains(&all), "{all}");
        }
        // The last one is as wide as it wants to be.
        assert_eq!(rows[2], [50.]);
    }

    #[test]
    fn a_section_for_a_month() {
        let days = [
            Some(day(2026, 5, 9)),
            Some(day(2026, 5, 2)),
            Some(day(2026, 4, 30)),
        ];
        let at = Place {
            kind: MediaKind::File,
            split: Split::Month,
            width: 300.,
            zoom: 0,
            row: &|_| 50.,
            gif: &|_| 0.,
            rows_at: (14., 272.),
        };
        let list = layout(&days, day(2026, 5, 10), at);
        assert_eq!(list.sections.len(), 2);
        assert_eq!(list.sections[1].title, "April");
        assert!(list.is_first(0) && !list.is_first(1) && list.is_first(2));
        assert_eq!(list.cells[2].y, 6. + 28. + 100. + 28.);
        assert_eq!(list.row_at(20., 90.), Some(1));
        assert_eq!(list.row_at(20., 900.), Some(2));
    }
}
