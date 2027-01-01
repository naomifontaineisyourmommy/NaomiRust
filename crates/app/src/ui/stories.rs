//! Stories over the chat list (`Dialogs::Stories::List`): a few userpics in
//! the search field that open into a strip of everybody with stories, and the
//! rings around userpics in the chat list (`Row::PaintCornerBadgeFrame`).
//! Clicks on the strip's userpics do nothing yet: stories can't be viewed.

use std::sync::Arc;

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Rgba, Styled, Window, canvas, div,
};
use tdr_data::stories::Counts;
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Palette;

use super::archive::{self, TITLE_FONT};
use super::chrome::{FILTER_PADDING, FILTER_SKIP, SEARCH_HEIGHT};
use super::{Area, DIALOG_PHOTO, DIALOG_ROW_HEIGHT, MainView, TOP_BAR_HEIGHT, c, px, text_width};
use crate::anim::{Simple, linear, mix, sine_in_out, value};
use crate::bridge::stories::{StoriesView, StoryEntry};
use crate::one_line::one_line;
use crate::present;
use crate::scale::{self, lg};
use crate::vector::{Cap, Segments, Stroke, paint_ring, paint_strokes};

/// `style::DialogsStories`.
struct Style {
    left: f32,
    photo: f32,
    photo_left: f32,
    photo_top: f32,
    /// Twice the rings' widths.
    line: f32,
    line_read: f32,
}

/// `dialogsStories`.
const SMALL: Style = Style {
    left: 4.,
    photo: 21.,
    photo_left: 4.,
    photo_top: 4.,
    line: 3.,
    line_read: 0.,
};
const SMALL_SHIFT: f32 = 16.;
const SMALL_SHOWN: usize = 3;

/// `dialogsStoriesFull`.
const FULL: Style = Style {
    left: 4.,
    photo: 42.,
    photo_left: 10.,
    photo_top: 9.,
    line: 4.,
    line_read: 2.,
};
const FULL_HEIGHT: f32 = 77.;
const NAME_TOP: f32 = 56.;
const NAME_FONT: f32 = 11.;
const READ_OPACITY: f32 = 0.6;

/// `dialogsStoriesAdd*`.
const ADD_SIZE: f32 = 18.;
const ADD_LINE: f32 = 2.;
const ADD_STROKE: f32 = 2.;
const ADD_HALF: f32 = 4.;

const EXPAND_AFTER: f32 = 0.72;
const COLLAPSE_AFTER: f32 = 0.68;
const FRICTION: f32 = 0.15;
/// `kStoriesExpandDuration`, `slideWrapDuration`, `fadeWrapDuration`.
const HEIGHT_DURATION: f32 = 200.;
const MORPH_DURATION: f32 = 150.;
const HIDE_DURATION: f32 = 200.;

#[derive(Default)]
pub(super) struct StoriesUi {
    view: Arc<StoriesView>,
    /// The archive is open: its strip is the one that opens.
    archive: bool,
    /// `_storiesExplicitExpand` and the strip's height, 0 to 1.
    open: bool,
    height: Option<Simple>,
    /// Where the list was when the strip opened.
    opened_at: f32,
    /// `List::_expanded`, `_expandedAnimation`: 0 to 2 while opening, 1 to 0
    /// while closing.
    expanded: bool,
    morph: Option<Simple>,
    hidden: bool,
    hiding: Option<Simple>,
    scroll: f32,
    /// The mouse was pressed on the strip (not on what was there before it).
    pressed: bool,
}

impl StoriesUi {
    /// Nobody has stories in the main list.
    pub(super) fn empty(&self) -> bool {
        self.view.strip.is_empty()
    }

    fn strip(&self, archive: bool) -> &[StoryEntry] {
        if archive {
            &self.view.hidden
        } else {
            &self.view.strip
        }
    }

    /// `_expandedAnimation`, 0 to 2, of one of the strips.
    fn morphed(&self, archive: bool) -> f32 {
        if archive != self.archive {
            return 0.;
        }
        value(&self.morph, if self.expanded { 2. } else { 0. })
    }

    /// `Widget::updateStoriesTitleShown`: "Archived chats" gives its place to
    /// the collapsed strip.
    pub(super) fn archive_title(&self) -> f32 {
        if self.view.hidden.is_empty() {
            1.
        } else {
            self.morphed(true).min(1.)
        }
    }

    pub(super) fn of(&self, peer: PeerKey) -> Option<Counts> {
        self.view.counts.get(&peer).copied()
    }

    pub(super) fn archived(&self) -> Option<Counts> {
        Some(self.view.archived).filter(|c| c.total > 0)
    }

    /// `_lastRatio`.
    fn ratio(&self) -> f32 {
        value(&self.height, if self.open { 1. } else { 0. })
    }

    /// How far the list is moved down.
    pub(super) fn height(&self) -> f32 {
        (lg(FULL_HEIGHT) * self.ratio()).round()
    }

    fn toggle(&mut self, open: bool, at: f32) {
        if self.open == open {
            return;
        }
        self.height = Some(Simple::new(
            self.ratio(),
            if open { 1. } else { 0. },
            HEIGHT_DURATION,
            sine_in_out,
        ));
        self.open = open;
        self.opened_at = at;
        if open {
            self.expand(true);
        }
    }

    /// `List::requestExpanded`.
    fn expand(&mut self, expanded: bool) {
        if self.expanded == expanded {
            return;
        }
        self.expanded = expanded;
        self.morph = Some(if expanded {
            Simple::new(0., 2., 2. * MORPH_DURATION, sine_in_out)
        } else {
            Simple::new(1., 0., MORPH_DURATION, sine_in_out)
        });
    }

    /// `Widget::storiesExplicitCollapse`: at once.
    fn collapse(&mut self) {
        self.open = false;
        self.height = None;
        self.expanded = false;
        self.morph = None;
    }

    fn hidden(&self) -> f32 {
        value(&self.hiding, if self.hidden { 1. } else { 0. })
    }

    fn scroll_max(&self, width: f32) -> f32 {
        let n = self.strip(self.archive).len() as f32;
        (lg(FULL.left) + n * single_full() - width).max(0.)
    }
}

fn single_full() -> f32 {
    2. * lg(FULL.photo_left) + lg(FULL.photo)
}

/// `List::Layout`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Layout {
    /// The collapsed (0) and the full strip (1): places and sizes, and what is
    /// drawn.
    ratio: f32,
    expand: f32,
    /// How open the rings' segments are.
    segments: f32,
    left: f32,
    photo_left: f32,
    single: f32,
    small_skip: isize,
    small_from: isize,
    small_till: isize,
    full_from: isize,
    full_till: isize,
}

/// `computeLayout`: `last` is the strip's height, `expanded` 0 to 2.
fn layout(count: usize, mine: bool, width: f32, scroll: f32, last: f32, expanded: f32) -> Layout {
    let segments = expanded / 2.;
    let expanded = expanded.min(1.);
    let ratio = last * mix(FRICTION, 1., expanded);
    let low = EXPAND_AFTER * FRICTION;
    let expand = ((ratio - low) / (COLLAPSE_AFTER - low)).clamp(0., 1.);
    let n = count as f32;
    let single_min = single_full();
    let total = lg(FULL.left) + single_min * n;
    let side = if total < width {
        ((width - total) / (n + 1.)).floor()
    } else {
        0.
    };
    let between = if total < width && count > 1 {
        ((width - total - 2. * side) / (n - 1.)).floor()
    } else {
        side
    };
    let single = single_min + between;
    let small_skip = isize::from(count > 1 && mine);
    let small_count = SMALL_SHOWN.min(count - small_skip as usize) as isize;
    let shift = lg(SMALL_SHIFT);
    let left_small = lg(SMALL.left) - small_skip as f32 * shift;
    let left_full = lg(FULL.left) - scroll + side;
    let full_from = ((-left_full).max(0.) / single).floor() as isize;
    let full_till = (((width - left_full) / single).ceil() as isize).clamp(0, count as isize);
    let small_from = full_from.min(small_skip);
    let photo_left = mix(lg(SMALL.photo_left), lg(FULL.photo_left), ratio);
    let thumb_full = left_full + full_from as f32 * single + lg(FULL.photo_left);
    let thumb_small = left_small + small_from as f32 * shift + lg(SMALL.photo_left);
    Layout {
        ratio,
        expand,
        segments,
        left: mix(thumb_small, thumb_full, ratio) - photo_left,
        photo_left,
        single: mix(shift, single, ratio),
        small_skip,
        small_from,
        small_till: small_skip + small_count,
        full_from,
        full_till,
    }
}

/// A userpic's size and top on the way from the small to the full strip.
fn photo_place(l: &Layout, last: f32) -> (f32, f32) {
    (
        mix(lg(SMALL.photo), lg(FULL.photo), l.ratio),
        mix(lg(SMALL.photo_top), lg(FULL.photo_top), last),
    )
}

/// The top of the small userpic `index` (`ySmall`): the first ones go down
/// faster.
fn small_top(l: &Layout, index: isize, photo_top: f32) -> f32 {
    let top = lg(SMALL.photo_top);
    let place = SMALL_SHOWN as isize - (l.small_from + index) + l.small_skip;
    top + (photo_top - top) * place as f32 / 0.5
}

/// The collapsed strip's width.
fn small_width(count: usize, mine: bool) -> f32 {
    let shown = SMALL_SHOWN.min(count - usize::from(count > 1 && mine));
    2. * (lg(SMALL.left) + lg(SMALL.photo_left))
        + lg(SMALL.photo)
        + shown.saturating_sub(1) as f32 * lg(SMALL_SHIFT)
}

/// `UnreadStoryOutlineGradient`.
pub(super) fn unread_colors(p: &Palette) -> [Rgba; 2] {
    [c(p.group_call_live1), c(p.group_call_muted1)]
}

/// A ring of `side` with its corner at (`x`, `y`).
fn ring(x: f32, y: f32, side: f32, count: u32, kinds: Vec<Segments>, shown: f32) -> Div {
    div()
        .absolute()
        .left(gpui::px(x))
        .top(gpui::px(y))
        .size(gpui::px(side))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_ring(bounds, count, &kinds, shown, window),
            )
            .size_full(),
        )
}

fn circle(x: f32, y: f32, side: f32, color: Rgba) -> Div {
    div()
        .absolute()
        .left(gpui::px(x))
        .top(gpui::px(y))
        .size(gpui::px(side))
        .rounded_full()
        .bg(color)
}

fn blend(a: Rgba, b: Rgba, t: f32) -> Rgba {
    Rgba {
        r: mix(a.r, b.r, t),
        g: mix(a.g, b.g, t),
        b: mix(a.b, b.b, t),
        a: mix(a.a, b.a, t),
    }
}

/// `PaintLiveBadge` at the bottom of a userpic of `side`.
fn live_badge(p: &Palette, x: f32, y: f32, side: f32) -> Div {
    let font = scale::font(8.);
    let stroke = lg(SMALL.line) / 2.;
    let h = lg(11.) + 2. * stroke;
    div()
        .absolute()
        .left(gpui::px(x))
        .top(gpui::px(y + side - h + stroke))
        .w(gpui::px(side))
        .flex()
        .justify_center()
        .child(
            div()
                .h(gpui::px(h))
                .px(px(3.))
                .rounded(gpui::px(h / 2.))
                .border(gpui::px(stroke))
                .border_color(c(p.window_bg))
                .bg(c(p.attention_button_fg))
                .text_color(c(p.active_button_fg))
                .text_size(font.size)
                .line_height(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .child("LIVE"),
        )
}

impl MainView {
    pub(super) fn stories_changed(&mut self, view: Arc<StoriesView>) {
        let ui = &mut self.stories_ui;
        ui.view = view;
        if ui.strip(ui.archive).is_empty() {
            ui.collapse();
        }
    }

    /// Once per frame.
    pub(super) fn step_stories(&mut self, window: &mut Window) {
        // `searchHidesTopBarContent`.
        let hidden = self.search_ui.shows();
        let offset = self.scroll_metrics(Area::Dialogs).2;
        let ui = &mut self.stories_ui;
        if ui.hidden != hidden {
            let from = ui.hidden();
            let till = if hidden { 1. } else { 0. };
            ui.hiding = Some(Simple::new(from, till, HIDE_DURATION, linear));
            ui.hidden = hidden;
        }
        if hidden || ui.archive != self.archive_open || self.forum.is_some() {
            ui.collapse();
        }
        if ui.archive != self.archive_open {
            ui.archive = self.archive_open;
            ui.scroll = 0.;
        }
        if ui.open && offset > ui.opened_at + lg(DIALOG_ROW_HEIGHT) {
            ui.toggle(false, offset);
        }
        if ui.expanded && !ui.open && ui.ratio() < COLLAPSE_AFTER {
            ui.expand(false);
        }
        for anim in [&mut ui.height, &mut ui.morph, &mut ui.hiding] {
            if anim.as_ref().is_some_and(|a| !a.animating()) {
                *anim = None;
            } else if anim.is_some() {
                window.request_animation_frame();
            }
        }
    }

    /// The strip over the search field and under it, for the whole chat list
    /// `width` wide; the archive's stands in its title's place, with their
    /// number after it. While the archive slides the leaving list has its own,
    /// closed.
    pub(super) fn render_stories(
        &self,
        archive: bool,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ui = &self.stories_ui;
        let current = archive == ui.archive;
        let hidden = if current { ui.hidden() } else { 0. };
        let items = ui.strip(archive);
        if items.is_empty() || hidden >= 1. {
            return None;
        }
        let p = self.palette();
        let mine = items[0].mine;
        let (last, scroll) = if current {
            (ui.ratio(), ui.scroll.clamp(0., ui.scroll_max(width)))
        } else {
            (0., 0.)
        };
        let expanded = ui.morphed(archive);
        let l = layout(items.len(), mine, width, scroll, last, expanded);

        // `setLayoutConstraints`, `countSmallGeometry`: in the field, at its
        // right.
        let title = archive.then(|| {
            // `lng_stories_row_count`.
            let text = present::count_text(items.len() as i32, "Story", "Stories");
            let w = text_width(window, &text, TITLE_FONT, FontWeight::SEMIBOLD);
            (text, w.ceil())
        });
        let small_w =
            small_width(items.len(), mine) + title.as_ref().map_or(0., |(_, w)| w + lg(SMALL.left));
        let small_h = 2. * lg(SMALL.photo_top) + lg(SMALL.photo);
        let small_x = if archive {
            archive::title_left(window) - lg(SMALL.left) - lg(SMALL.photo_left)
        } else {
            width - lg(FILTER_SKIP) - lg(FILTER_PADDING) - small_w
        };
        let small_y =
            lg((TOP_BAR_HEIGHT - SEARCH_HEIGHT) / 2.) + ((lg(SEARCH_HEIGHT) - small_h) / 2.);
        let full_y = lg(TOP_BAR_HEIGHT);
        let (x, y) = (mix(small_x, 0., l.ratio), mix(small_y, full_y, l.ratio));

        let mut root = div()
            .absolute()
            .left(gpui::px(x))
            .top(gpui::px(y))
            .w(gpui::px(width))
            .h(gpui::px(mix(small_h, lg(FULL_HEIGHT), l.ratio)));
        // What the circles around userpics cut out of those under them.
        let small_bg = if archive {
            p.window_bg
        } else {
            p.filter_input_inactive_bg
        };
        let under = blend(c(small_bg), c(p.dialogs_bg), l.ratio);
        for part in self.story_parts(items, &l, last, under, window) {
            root = root.child(part);
        }
        let title_shown = 1. - expanded.min(1.);
        if let Some((text, w)) = title.filter(|_| title_shown > 0.) {
            // After the last of the small userpics.
            let (photo, top) = photo_place(&l, last);
            let index = l.small_till - 1 - l.small_from;
            let font = scale::font(TITLE_FONT);
            root = root.child(
                div()
                    .absolute()
                    .left(gpui::px(
                        l.left
                            + l.single * index as f32
                            + l.photo_left
                            + photo
                            + lg(SMALL.photo_left)
                            + lg(SMALL.left),
                    ))
                    .top(gpui::px(
                        mix(small_top(&l, index, top), top, l.expand)
                            + (photo - f32::from(font.line_height())) / 2.,
                    ))
                    .w(gpui::px(w + 1.))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.dialogs_name_fg))
                    .opacity(title_shown)
                    .child(one_line(text)),
            );
        }
        let area = if last > 0. {
            div()
                .id("stories-full")
                .left_0()
                .top(gpui::px(full_y))
                .w(gpui::px(width))
                .h(gpui::px(ui.height()))
                .on_scroll_wheel(cx.listener(move |this, e: &gpui::ScrollWheelEvent, _, cx| {
                    let max = this.stories_ui.scroll_max(width);
                    if max <= 0. {
                        return;
                    }
                    // `angleDelta`: 120 for a notch of three lines.
                    let delta = e.delta.pixel_delta(gpui::px(40.));
                    let delta = if delta.x.abs() < delta.y.abs() {
                        delta.y
                    } else {
                        delta.x
                    };
                    let ui = &mut this.stories_ui;
                    ui.scroll = (ui.scroll.clamp(0., max) - f32::from(delta)).clamp(0., max);
                    cx.stop_propagation();
                    cx.notify();
                }))
        } else {
            div()
                .id("stories-small")
                .left(gpui::px(small_x))
                .top(gpui::px(small_y))
                .w(gpui::px(small_w))
                .h(gpui::px(small_h))
        };
        let area = area
            .absolute()
            .occlude()
            .cursor_pointer()
            // The search field keeps its focus (and gets none).
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.stories_ui.pressed = true;
                    window.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.stories_ui.pressed = false),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if std::mem::take(&mut this.stories_ui.pressed) && !this.stories_ui.open {
                        let at = this.scroll_metrics(Area::Dialogs).2;
                        this.stories_ui.toggle(true, at);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            );
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(gpui::px(width))
                .h(gpui::px(full_y + lg(FULL_HEIGHT)))
                .overflow_hidden()
                .opacity(1. - hidden)
                .child(root)
                .children(current.then_some(area))
                .into_any_element(),
        )
    }

    /// `List::paint`: what is drawn, in its order.
    fn story_parts(
        &self,
        items: &[StoryEntry],
        l: &Layout,
        last: f32,
        under: Rgba,
        window: &Window,
    ) -> Vec<AnyElement> {
        let p = self.palette();
        let line = mix(lg(SMALL.line), lg(FULL.line), l.expand) / 2.;
        let line_read = mix(lg(SMALL.line_read), lg(FULL.line_read), l.expand) / 2.;
        let (photo, photo_top) = photo_place(l, last);

        struct Single<'a> {
            x: f32,
            y: f32,
            small: Option<&'a StoryEntry>,
            full: Option<&'a StoryEntry>,
        }
        let lookup = |index: isize| {
            let small_at = l.small_from + index;
            let full_at = l.full_from + index;
            let y_small = small_top(l, index, photo_top);
            let small = (l.expand < 1. && small_at < l.small_till && small_at >= l.small_skip)
                .then(|| items.get(small_at as usize))
                .flatten();
            let full = (l.expand > 0. && full_at < l.full_till)
                .then(|| items.get(full_at as usize))
                .flatten();
            (index >= 0 && (small.is_some() || full.is_some())).then(|| Single {
                x: l.left + l.single * index as f32 + l.photo_left,
                y: mix(y_small, photo_top, l.expand),
                small,
                full,
            })
        };
        let unread =
            |e: Option<&StoryEntry>| e.is_some_and(|e| e.counts.unread > 0 || e.counts.live);

        let mut parts: Vec<AnyElement> = Vec::new();
        // The name and the ring of unseen stories.
        let gradient = |s: &Single, parts: &mut Vec<AnyElement>| {
            if let Some(full) = s.full {
                let font = scale::font((NAME_FONT * last).max(1.));
                let space = text_width(window, " ", NAME_FONT, FontWeight::NORMAL);
                let w = last * (single_full() - 2. * space.round());
                let top = lg(NAME_TOP) + photo_top + photo - lg(FULL.photo_top) - lg(FULL.photo);
                let fg = if full.counts.unread > 0 || full.mine {
                    p.dialogs_name_fg
                } else {
                    p.window_sub_text_fg
                };
                parts.push(
                    div()
                        .absolute()
                        .left(gpui::px(s.x + (photo - w) / 2.))
                        .top(gpui::px(top))
                        .w(gpui::px(w))
                        .h(font.line_height())
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .text_color(c(fg))
                        .opacity(l.expand)
                        .child(one_line(full.name.clone()).centered())
                        .into_any_element(),
                );
            }
            let opacity = match (unread(s.small), unread(s.full)) {
                (true, true) => 1.,
                (true, false) => 1. - l.expand,
                (false, true) => l.expand,
                (false, false) => return,
            };
            let entry = s.full.filter(|_| unread(s.full));
            let live = entry.or(s.small).is_some_and(|e| e.counts.live);
            let (count, new) = match entry {
                Some(e) if !live => (e.counts.total.max(1), e.counts.unread),
                _ => (1, 1),
            };
            let colors = if live {
                [c(p.attention_button_fg); 2]
            } else {
                unread_colors(p)
            };
            let add = 1.5 * line;
            let kinds = vec![Segments {
                from: 0,
                till: new,
                width: line,
                colors,
            }];
            let (x, y, side) = (s.x - add, s.y - add, photo + 2. * add);
            parts.push(
                ring(x, y, side, count, kinds, l.segments)
                    .opacity(opacity)
                    .into_any_element(),
            );
        };
        // The gap around the userpic, the ring of seen stories, the userpic.
        let other = |s: &Single, parts: &mut Vec<AnyElement>| {
            let new = s.full.map_or(0, |e| {
                if e.counts.live {
                    e.counts.total
                } else {
                    e.counts.unread
                }
            });
            let seen = s.full.filter(|e| new < e.counts.total);
            let opacity = match (s.small, s.full) {
                (Some(_), Some(_)) => 1.,
                (Some(_), None) => 1. - l.expand,
                _ => l.expand,
            };
            let add = line + if seen.is_some() { line_read / 2. } else { 0. };
            let (x, y, side) = (s.x - add, s.y - add, photo + 2. * add);
            parts.push(
                circle(x, y, side, under)
                    .opacity(opacity)
                    .into_any_element(),
            );
            if let Some(e) = seen {
                let opacity = if s.small.is_some() && !unread(s.small) {
                    l.expand
                } else {
                    opacity
                };
                let kinds = vec![Segments {
                    from: new,
                    till: e.counts.total,
                    width: line_read,
                    colors: [c(p.dialogs_unread_bg_muted); 2],
                }];
                parts.push(
                    ring(x, y, side, e.counts.total, kinds, l.segments)
                        .opacity(opacity)
                        .into_any_element(),
                );
            }
            let mut userpic = |e: &StoryEntry, opacity: f32| {
                let element =
                    self.userpic(photo, Some(e.peer), e.photo, &e.initials, e.color, false);
                parts.push(
                    div()
                        .absolute()
                        .left(gpui::px(s.x))
                        .top(gpui::px(s.y))
                        .size(gpui::px(photo))
                        .opacity(opacity)
                        .child(element)
                        .into_any_element(),
                );
            };
            match (s.small, s.full) {
                (Some(small), Some(full)) if small.peer == full.peer => {
                    let read = mix(READ_OPACITY, 1., l.expand);
                    userpic(small, if unread(s.small) { 1. } else { read });
                }
                (small, full) => {
                    if let Some(small) = small {
                        let opacity = match (unread(s.small), full.is_some()) {
                            (true, true) => 1.,
                            (true, false) => 1. - l.expand,
                            (false, true) => READ_OPACITY,
                            (false, false) => mix(READ_OPACITY, 0., l.expand),
                        };
                        userpic(small, opacity);
                    }
                    if let Some(full) = full {
                        userpic(full, l.expand);
                    }
                }
            }
            if let Some(full) = s.full {
                if full.counts.live {
                    let skip = (line + line_read).ceil();
                    let badge = live_badge(p, s.x - skip, s.y - skip, photo + 2. * skip);
                    parts.push(badge.opacity(l.expand).into_any_element());
                } else if full.mine {
                    parts.push(self.story_add_badge(s.x, s.y, photo, l.expand));
                }
            }
        };

        // `enumerate`: from the last; a userpic with unseen stories stands
        // over the ring of the one before it.
        let count = (l.full_till - l.full_from).max(l.small_till - l.small_from);
        let first = l.small_skip - l.small_from;
        let mut next_painted = false;
        let mut skipped_painted = false;
        for i in (first..count).rev() {
            let next = lookup(i - 1);
            let painted = std::mem::take(&mut next_painted);
            let Some(current) = lookup(i) else {
                continue;
            };
            if i == first
                && !skipped_painted
                && let Some(next) = &next
            {
                skipped_painted = true;
                gradient(next, &mut parts);
                other(next, &mut parts);
            }
            if !painted {
                gradient(&current, &mut parts);
            }
            if i > first
                && (unread(current.small) || unread(current.full))
                && let Some(next) = &next
                && (current.small.is_some() || next.small.is_none())
            {
                if i - 1 == first
                    && first > 0
                    && !skipped_painted
                    && let Some(skipped) = lookup(i - 2)
                {
                    skipped_painted = true;
                    gradient(&skipped, &mut parts);
                    other(&skipped, &mut parts);
                }
                next_painted = true;
                gradient(next, &mut parts);
            }
            other(&current, &mut parts);
        }
        parts
    }

    /// `List::paintAddBadge`: the plus on our userpic.
    fn story_add_badge(&self, x: f32, y: f32, photo: f32, opacity: f32) -> AnyElement {
        let p = self.palette();
        let center = photo / 2. + photo / 3.;
        let (cx, cy) = (x + center, y + center);
        let (size, around) = (lg(ADD_SIZE), lg(ADD_SIZE) + 2. * lg(ADD_LINE));
        let fg = c(p.window_fg_active);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .opacity(opacity)
            .child(circle(
                cx - around / 2.,
                cy - around / 2.,
                around,
                c(p.dialogs_bg),
            ))
            .child(
                circle(cx - size / 2., cy - size / 2., size, c(p.window_bg_active)).child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let at = bounds.center();
                            let (x, y) = (f32::from(at.x), f32::from(at.y));
                            let half = lg(ADD_HALF);
                            paint_strokes(
                                &[
                                    &[(x - half, y), (x + half, y)],
                                    &[(x, y - half), (x, y + half)],
                                ],
                                Stroke::new(lg(ADD_STROKE)).cap(Cap::Round),
                                fg,
                                window,
                            );
                        },
                    )
                    .size_full(),
                ),
            )
            .into_any_element()
    }

    /// A chat row's userpic, with stories smaller inside their ring.
    pub(super) fn with_story_ring(
        &self,
        counts: Option<Counts>,
        active: bool,
        userpic: impl FnOnce(f32) -> AnyElement,
    ) -> AnyElement {
        let Some(counts) = counts.filter(|c| c.total > 0 || c.live) else {
            return userpic(DIALOG_PHOTO);
        };
        let p = self.palette();
        let (line, line_read) = (FULL.line / 2., FULL.line_read / 2.);
        let skip = line * 1.5;
        let total = counts.total.max(1);
        let muted = [c(p.dialogs_unread_bg_muted_active); 2];
        let kinds = if counts.live {
            vec![Segments {
                from: 0,
                till: 1,
                width: lg(line),
                colors: [c(p.attention_button_fg); 2],
            }]
        } else {
            vec![
                Segments {
                    from: counts.unread,
                    till: total,
                    width: lg(line_read),
                    colors: if active {
                        muted
                    } else {
                        [c(p.dialogs_unread_bg_muted); 2]
                    },
                },
                Segments {
                    from: 0,
                    till: counts.unread,
                    width: lg(line),
                    colors: if active { muted } else { unread_colors(p) },
                },
            ]
        };
        let count = if counts.live { 1 } else { total };
        let side = lg(DIALOG_PHOTO);
        div()
            .relative()
            .size(px(DIALOG_PHOTO))
            .child(
                div()
                    .absolute()
                    .left(px(skip))
                    .top(px(skip))
                    .child(userpic(DIALOG_PHOTO - 2. * skip)),
            )
            .child(ring(0., 0., side, count, kinds, 1.))
            .children(counts.live.then(|| live_badge(p, 0., 0., side)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapsed_in_the_field() {
        // Ours is skipped when there are others; three of them are shown.
        let l = layout(8, true, 300., 0., 0., 0.);
        assert_eq!((l.small_skip, l.small_from, l.small_till), (1, 0, 4));
        assert_eq!((l.ratio, l.expand), (0., 0.));
        // The first shown stands at the strip's left.
        assert_eq!(l.left + l.single, lg(SMALL.left));
        let l = layout(1, true, 300., 0., 0., 0.);
        assert_eq!((l.small_skip, l.small_till), (0, 1));
    }

    #[test]
    fn full_strip() {
        // They all fit: spread over the width, the same space at both sides.
        let l = layout(3, false, 400., 0., 1., 2.);
        assert_eq!((l.ratio, l.expand, l.segments), (1., 1., 1.));
        assert_eq!((l.full_from, l.full_till), (0, 3));
        let side = l.left - lg(FULL.left);
        let end = 400. - (l.left + 2. * l.single + single_full());
        assert!((side - end).abs() <= 4., "{side} {end}");
        // Scrolled: only what is in view.
        let l = layout(20, false, 300., 3. * single_full(), 1., 2.);
        assert_eq!(l.full_from, 2);
        assert!(l.full_till <= 9);
    }

    #[test]
    fn opens_and_closes() {
        let view = StoriesView {
            strip: Vec::new(),
            ..Default::default()
        };
        let mut ui = StoriesUi {
            view: Arc::new(view),
            ..Default::default()
        };
        ui.toggle(true, 10.);
        assert!(ui.open && ui.expanded && ui.height.is_some());
        ui.collapse();
        assert_eq!(ui.height(), 0.);
        assert!(!ui.open && !ui.expanded);
    }
}
