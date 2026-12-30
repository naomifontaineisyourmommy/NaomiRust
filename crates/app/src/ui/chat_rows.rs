//! The chat list's rows of different heights: a forum's row has a line of its
//! recent topics (`forumDialogRow`, `Dialogs::Ui::TopicsView`), and what only some
//! rows have: the "Open" button of a bot with a mini app (`MaybeBotWithApp`), the
//! badge of a chat in a community, the community's own userpic.

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder,
};
use resvg::tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};
use tdr_data::tdr_storage::PeerKey;

use super::{
    DIALOG_PHOTO, DIALOG_ROW_HEIGHT, FONT_SIZE, MainView, c, text_width, text_width_emoji,
};
use crate::bridge::{DialogItem, LastLine, TopicItem};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::scale::{self, lg, px};

/// `forumDialogRow`.
const FORUM_ROW_HEIGHT: f32 = 80.;
pub(super) const FORUM_TEXT_TOP: f32 = 32.;
const TOPICS_HEIGHT: f32 = 21.;
const TOPICS_SKIP: f32 = 8.;
const TOPICS_SKIP_BIG: f32 = 14.;
/// `forumDialogJumpPadding`, `forumDialogJumpRadius`, `forumDialogJumpArrow...`.
const JUMP_PADDING: (f32, f32) = (8., 3.);
const JUMP_RADIUS: f32 = 11.;
const JUMP_ARROW_SKIP: f32 = 8.;
const JUMP_ARROW_AT: (f32, f32) = (3., 3.);
/// A custom emoji in a line of text (`emojiSize`) with `emojiPadding` around.
const TOPIC_ICON: f32 = 18.;
const TOPIC_ICON_SPACE: f32 = 20.;
/// `dialogRowOpenBot`: the button's height, its text's top and the row's top.
const OPEN_HEIGHT: f32 = 20.;
const OPEN_TEXT_TOP: f32 = 1.;
const OPEN_TOP: f32 = 32.;
/// `historyBotMenuButton`, its place and the text's length that shortens it.
const MENU_HEIGHT: f32 = 30.;
const MENU_TEXT_TOP: f32 = 6.;
const MENU_PADDING: f32 = 12.;
const MENU_MAX_WIDTH: f32 = 160.;
const MENU_SMALL_WIDTH: f32 = 36.;
const MENU_SKIP: f32 = 8.;
const MENU_SHORT_AFTER: usize = 10;
/// `dialogsCommunityBadge...`.
const COMMUNITY_BADGE: f32 = 16.;
const COMMUNITY_BADGE_SKIP: f32 = -3.;
const COMMUNITY_BADGE_STROKE: f32 = 2.;

/// `defaultSubsectionTitle`'s font at `searchedBarPosition`.
const SECTION_FONT: f32 = 14.;
const SECTION_AT: (f32, f32) = (14., 5.);
/// `roundRadiusLarge`.
const TOPICS_BAR_RADIUS: f32 = 6.;

/// A row of the chat list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ListRow {
    Archive,
    Chat(usize),
    /// Of an open community: a title over the next rows.
    Title(&'static str, Icon),
    Viewable(usize),
    Requestable(usize),
}

/// How the rows are drawn where it isn't as the list itself: beside the topics that
/// slide in or out.
#[derive(Clone, Copy, Debug)]
pub(super) struct RowsView {
    /// Userpics only.
    pub(super) narrow: bool,
    /// `_narrowRatio`.
    pub(super) ratio: f32,
    /// `_childListShown`.
    pub(super) shown: f32,
}

/// The height of a chat's row (`Row::recountHeight`): narrow (`ratio` is 1), every
/// row is a userpic's; on the way there a forum's one is between.
pub(super) fn row_height(item: &DialogItem, ratio: f32) -> f32 {
    let usual = lg(DIALOG_ROW_HEIGHT);
    if item.extra.topics.is_none() {
        return usual;
    }
    let height = lg(FORUM_ROW_HEIGHT);
    let s = scale::get();
    ((height + (usual - height) * ratio) * s).round() / s
}

/// `narrowRatio` of `Widget::updateControlsGeometry`: the list gets narrow only once
/// the topics leave it less than its smallest width.
pub(super) fn narrow_ratio(width: f32, strip: f32, smallest: f32, shown: f32) -> f32 {
    let width = width + (strip - width) * shown;
    let small = smallest - strip;
    if width < small {
        ((small - width) / (small - strip)).min(1.)
    } else {
        0.
    }
}

/// The jump's two areas joined into one shape (`FillJumpToLastBg`): widths of the
/// topic's and the message's line, both with the padding.
#[derive(Clone, Copy, PartialEq, Debug)]
struct JumpShape {
    top: f32,
    bottom: f32,
    /// Where the second line's area starts, and the whole height.
    middle: f32,
    height: f32,
}

/// The lines' widths as drawn: nearly the same ones become one rectangle.
fn jump_shape(topic: f32, text: f32, line: f32) -> JumpShape {
    let (px, py) = (lg(JUMP_PADDING.0), lg(JUMP_PADDING.1));
    let h1 = lg(TOPICS_HEIGHT);
    let height = h1 + line + 2. * py;
    let (top, bottom) = if (topic - text).abs() <= lg(TOPICS_SKIP) / 2. {
        (topic.max(text), topic.max(text))
    } else {
        (topic, text)
    };
    JumpShape {
        top: top + 2. * px,
        bottom: bottom + 2. * px,
        // The wider area takes the padding between the lines.
        middle: h1 + if top < bottom { 0. } else { 2. * py },
        height,
    }
}

/// The shape as an image, in device pixels.
fn draw_jump(shape: JumpShape, color: gpui::Rgba) -> Option<Pixmap> {
    let s = scale::get();
    let (w1, w2) = ((shape.top * s).round(), (shape.bottom * s).round());
    let (m, h) = ((shape.middle * s).round(), (shape.height * s).round());
    let mut pixmap = Pixmap::new(w1.max(w2) as u32, h as u32)?;
    let r = lg(JUMP_RADIUS) * s;
    let corners: Vec<(f32, f32)> = if (w1 - w2).abs() < 1. {
        vec![(0., 0.), (w1, 0.), (w1, h), (0., h)]
    } else {
        vec![(0., 0.), (w1, 0.), (w1, m), (w2, m), (w2, h), (0., h)]
    };
    let path = rounded_polygon(&corners, r)?;
    let mut paint = Paint::default();
    paint.set_color(resvg::tiny_skia::Color::from_rgba(
        color.r, color.g, color.b, color.a,
    )?);
    paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    Some(pixmap)
}

/// A polygon with rounded corners, a corner's radius at most half of its edges.
fn rounded_polygon(points: &[(f32, f32)], radius: f32) -> Option<resvg::tiny_skia::Path> {
    let n = points.len();
    let dist = |a: (f32, f32), b: (f32, f32)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
    let mut path = PathBuilder::new();
    for i in 0..n {
        let (prev, at, next) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
        let (before, after) = (dist(prev, at), dist(at, next));
        let r = radius.min(before / 2.).min(after / 2.);
        let from = (
            at.0 + (prev.0 - at.0) / before * r,
            at.1 + (prev.1 - at.1) / before * r,
        );
        let to = (
            at.0 + (next.0 - at.0) / after * r,
            at.1 + (next.1 - at.1) / after * r,
        );
        if i == 0 {
            path.move_to(from.0, from.1);
        } else {
            path.line_to(from.0, from.1);
        }
        // A quarter of a circle.
        let k = 0.552_284_8;
        path.cubic_to(
            from.0 + (at.0 - from.0) * k,
            from.1 + (at.1 - from.1) * k,
            to.0 + (at.0 - to.0) * k,
            to.1 + (at.1 - to.1) * k,
            to.0,
            to.1,
        );
    }
    path.close();
    path.finish()
}

/// The width of a chat's last line (`MessageView::countWidth`).
fn last_line_width(last: &LastLine, window: &Window) -> f32 {
    let measure = |t: &str| text_width_emoji(window, t, FONT_SIZE, FontWeight::NORMAL);
    let mut width = 0.;
    if let Some(prefix) = &last.prefix {
        width += measure(&format!("{prefix}:\u{a0}")).ceil();
    }
    if last.forwarded || last.type_icon.is_some() {
        width += lg(16.);
    }
    if last.unread_dot {
        width += lg(12.);
    }
    if !last.images.is_empty() {
        width += last.images.len() as f32 * lg(18.) + lg(4.);
    }
    let text = match &last.accent {
        Some(accent) if last.text.is_empty() => accent.clone(),
        Some(accent) => format!("{accent} {}", last.text),
        None => last.text.clone(),
    };
    width + measure(&text).ceil()
}

impl MainView {
    /// The rows of the chat list, from its top.
    pub(super) fn list_rows(&self) -> Vec<ListRow> {
        let mut rows = Vec::with_capacity(self.dialogs.len() + 4);
        if self.archive_row_shown() {
            rows.push(ListRow::Archive);
        }
        if self.community_open.is_some() && !self.dialogs.is_empty() {
            rows.push(ListRow::Title("Chats you are in", Icon::CommunityJoined));
        }
        rows.extend((0..self.dialogs.len()).map(ListRow::Chat));
        if let Some(view) = self.community_open.and_then(|p| self.communities.get(&p)) {
            if !view.viewable.is_empty() {
                rows.push(ListRow::Title(
                    "Chats you can view",
                    Icon::CommunityViewable,
                ));
                rows.extend((0..view.viewable.len()).map(ListRow::Viewable));
            }
            if !view.requestable.is_empty() {
                rows.push(ListRow::Title("Hidden chats", Icon::CommunityHidden));
                rows.extend((0..view.requestable.len()).map(ListRow::Requestable));
            }
        }
        rows
    }

    pub(super) fn list_row_height(&self, row: ListRow, ratio: f32) -> f32 {
        match row {
            ListRow::Chat(i) => self.dialogs.get(i).map_or(0., |d| row_height(d, ratio)),
            ListRow::Title(..) => lg(super::search::HEADER_HEIGHT),
            ListRow::Viewable(i) => self
                .community_open
                .and_then(|p| self.communities.get(&p)?.viewable.get(i))
                .map_or(0., |d| row_height(d, ratio)),
            ListRow::Archive | ListRow::Requestable(_) => lg(DIALOG_ROW_HEIGHT),
        }
    }

    /// The chat's row in the list: its top and height.
    pub(super) fn chat_row_place(&self, peer: PeerKey, narrow: bool) -> Option<(f32, f32)> {
        let mut top = 0.;
        for row in self.list_rows() {
            let height = self.list_row_height(row, f32::from(narrow));
            if let ListRow::Chat(i) = row
                && self.dialogs[i].peer == peer
            {
                return Some((top, height));
            }
            top += height;
        }
        None
    }

    fn render_list_row(&self, row: ListRow, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let view = self.community_open.and_then(|p| self.communities.get(&p));
        match row {
            ListRow::Archive => self.render_archive_row(window, cx),
            ListRow::Chat(i) => match self.dialogs.get(i) {
                Some(item) => self.render_dialog(item, false, window, cx),
                None => div().into_any_element(),
            },
            ListRow::Title(text, glyph) => self.render_section_title(text, glyph, window),
            ListRow::Viewable(i) => match view.and_then(|v| v.viewable.get(i)) {
                Some(item) => self.render_viewable_row(item, false, window, cx),
                None => div().into_any_element(),
            },
            ListRow::Requestable(i) => match view.and_then(|v| v.requestable.get(i)) {
                Some(chat) => self.render_requestable_row(chat, false, window, cx),
                None => div().into_any_element(),
            },
        }
    }

    /// A section of an open community (`paintSection`): blue on the list's own
    /// background, an icon in the narrow list.
    fn render_section_title(&self, text: &'static str, glyph: Icon, window: &Window) -> AnyElement {
        let p = self.palette();
        let title = div().relative().size_full().bg(c(self.list_bg()));
        if self.narrow(window) {
            return title
                .flex()
                .items_center()
                .justify_center()
                .child(icon(glyph, p.window_active_text_fg, window))
                .into_any_element();
        }
        let font = scale::font(SECTION_FONT);
        title
            .child(
                div()
                    .absolute()
                    .left(px(SECTION_AT.0))
                    .right(px(SECTION_AT.0))
                    .top(px(SECTION_AT.1))
                    .h(font.line_height())
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_active_text_fg))
                    .child(one_line(text)),
            )
            .into_any_element()
    }

    /// The list's background: beside an open forum the narrow one is lighter
    /// (`InnerWidget::currentBg`).
    pub(super) fn list_bg(&self) -> tdr_theme::Color {
        let p = self.palette();
        // While the topics slide only the strip beside them changes.
        let shown = match self.rows_view.get() {
            Some(view) => view.shown,
            None => self.forum_shown_now().floor(),
        };
        super::record_bar::mix_color(p.dialogs_bg, p.dialogs_bg_over, shown)
    }

    /// `_narrowRatio` of the rows being drawn.
    pub(super) fn rows_ratio(&self, window: &Window) -> f32 {
        match self.rows_view.get() {
            Some(view) => view.ratio,
            None => f32::from(self.narrow(window)),
        }
    }

    /// The list beside the topics that slide in or out: its userpics' strip changes
    /// at once, the rows' heights follow the slide (the rest of the list, under the
    /// topics, stays as it was, `openChildList` and `closeChildList`).
    pub(super) fn render_strip_rows(
        &self,
        view: RowsView,
        strip: f32,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        self.rows_view.set(Some(view));
        let rows = self.render_list_rows(1., window, cx);
        let bg = self.list_bg();
        let total: f32 = (self.list_rows().into_iter())
            .map(|row| self.list_row_height(row, view.ratio))
            .sum();
        self.rows_view.set(None);
        let (viewport, _, offset) = self.scroll_metrics(super::Area::Dialogs);
        let offset = offset.min((total - viewport).max(0.));
        div()
            .id("strip-rows")
            .absolute()
            .left_0()
            .bottom_0()
            .w(gpui::px(strip))
            .overflow_hidden()
            .block_mouse_except_scroll()
            .bg(c(bg))
            .child(
                rows.absolute()
                    .left_0()
                    .top(gpui::px(-offset))
                    .w(gpui::px(width)),
            )
    }

    /// The bar at the open forum's row (`PaintExpandedTopicsBar`): it comes from
    /// the left with the topics.
    pub(super) fn render_topics_bar(&self, peer: PeerKey) -> Option<Div> {
        let shown = (self.forum_peer_shown() == Some(peer)).then(|| self.forum_shown_now())?;
        if shown <= 0. {
            return None;
        }
        let (width, radius) = (lg(super::DIALOG_PADDING_X / 2.), lg(TOPICS_BAR_RADIUS));
        Some(
            div()
                .absolute()
                .left_0()
                .top(px(super::DIALOG_PADDING_Y))
                .w(gpui::px(width))
                .h(px(DIALOG_PHOTO))
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(gpui::px(-3. * radius - width * (1. - shown)))
                        .w(gpui::px(3. * radius + width))
                        .h_full()
                        .rounded(gpui::px(radius))
                        .bg(c(self.palette().dialogs_bg_active)),
                ),
        )
    }

    /// The rows in view, over their whole height.
    pub(super) fn render_list_rows(
        &self,
        appear: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let ratio = self.rows_ratio(window);
        let (viewport, _, offset) = self.scroll_metrics(super::Area::Dialogs);
        // Nothing measured yet: the window's height.
        let viewport = viewport.max(f32::from(window.viewport_size().height));
        let spare = lg(FORUM_ROW_HEIGHT);
        let (mut top, mut rows) = (0., Vec::new());
        for row in self.list_rows() {
            let height = self.list_row_height(row, ratio);
            if top + height >= offset - spare && top <= offset + viewport + spare {
                rows.push(
                    div()
                        .absolute()
                        .left_0()
                        .top(gpui::px(top))
                        .w_full()
                        .h(gpui::px(height))
                        .opacity(appear)
                        .child(self.render_list_row(row, window, cx)),
                );
            }
            top += height;
        }
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(gpui::px(top))
            .children(rows)
    }

    /// Rows of a list that was shown before, as they stood (slides).
    pub(super) fn render_old_rows(
        &self,
        old: &[DialogItem],
        archive_row: bool,
        offset: f32,
        floating: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let ratio = self.rows_ratio(window);
        let height = f32::from(window.viewport_size().height);
        let mut rows = Vec::new();
        let mut top = -offset;
        let archive = archive_row.then_some(None);
        for item in archive.into_iter().chain(old.iter().map(Some)) {
            let h = item.map_or(lg(DIALOG_ROW_HEIGHT), |d| row_height(d, ratio));
            if top >= height {
                break;
            }
            if top + h > 0. {
                let element = match item {
                    None => self.render_archive_row(window, cx),
                    Some(item) => self.render_dialog(item, floating, window, cx),
                };
                rows.push(
                    div()
                        .absolute()
                        .left_0()
                        .top(gpui::px(top))
                        .w_full()
                        .h(gpui::px(h))
                        .child(element),
                );
            }
            top += h;
        }
        rows
    }

    /// A forum's topics and its last message under them, `room` wide
    /// (`MessageView::paint` with topics).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_forum_lines(
        &self,
        item: &DialogItem,
        topics: &[TopicItem],
        (last_line, text_width_known): (Div, bool),
        active: bool,
        room: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        let font = scale::font(FONT_SIZE);
        let line = f32::from(font.line_height());
        let (text_fg, unread_fg) = if active {
            (p.dialogs_text_fg_active, p.dialogs_text_fg_active)
        } else {
            (p.dialogs_text_fg, p.dialogs_archive_fg)
        };
        let title_width = |t: &TopicItem| {
            let weight = if t.unread > 0 {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            };
            let text = text_width_emoji(window, &t.title, FONT_SIZE, weight).ceil();
            lg(TOPIC_ICON_SPACE) + text_width(window, " ", FONT_SIZE, weight) + text + 1.
        };
        let jump = item.extra.jump && !active && text_width_known;
        let mut root = div().relative().size_full();
        let mut arrow = None;
        let mut text_room = room;
        // `_lastTopicJumpGeometry.rightCut`: the topic's name ends before the padding.
        let mut topics_room = room;
        if jump && let Some(front) = topics.first() {
            let (width1, width2) = (
                title_width(front),
                last_line_width(&item.last, window) + lg(JUMP_ARROW_SKIP),
            );
            let want = width1.min(room);
            let use1 = want.min(room - lg(JUMP_PADDING.0));
            topics_room -= want - use1;
            let use2 = width2.min(room);
            text_room -= lg(JUMP_ARROW_SKIP);
            let shape = jump_shape(use1, use2, line);
            let (peer, topic) = (item.peer, front.clone());
            let (bg, over, on_jump) = (p.dialogs_bg_over, p.dialogs_ripple_bg, p.dialogs_text_fg);
            let (left, top) = (lg(JUMP_PADDING.0), lg(JUMP_PADDING.1));
            let area = div()
                .id(gpui::SharedString::from(format!("jump-{}", peer.id)))
                .absolute()
                .left(gpui::px(-left))
                .top(gpui::px(-top))
                .w(gpui::px(shape.top.max(shape.bottom)))
                .h(gpui::px(shape.height))
                // Watched, so that a hover repaints it.
                .hover(|s| s.opacity(1.))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let mouse = window.mouse_position();
                            let at = (
                                f32::from(mouse.x - bounds.origin.x),
                                f32::from(mouse.y - bounds.origin.y),
                            );
                            let in_jump = at.0 >= 0.
                                && at.1 >= 0.
                                && if at.1 < shape.middle {
                                    at.0 < shape.top
                                } else {
                                    at.1 < shape.height && at.0 < shape.bottom
                                };
                            // The row under it: as wide as the list.
                            let row = window.is_window_hovered()
                                && bounds.origin.y - gpui::px(lg(FORUM_TEXT_TOP) - top) <= mouse.y
                                && mouse.y
                                    < bounds.origin.y
                                        + gpui::px(lg(FORUM_ROW_HEIGHT) - lg(FORUM_TEXT_TOP) + top)
                                && at.0 > -lg(super::DIALOG_NAME_LEFT)
                                && at.0 < room + lg(30.);
                            paint_jump(bounds, shape, if row { over } else { bg }, 1., window);
                            if in_jump {
                                paint_jump(bounds, shape, on_jump, 0.1, window);
                            }
                        },
                    )
                    .size_full(),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.jump_to_topic(peer, &topic, window, cx);
                }));
            root = root.child(area);
            arrow = Some(
                div()
                    .absolute()
                    .left(gpui::px(use2 - lg(JUMP_ARROW_SKIP) + lg(JUMP_ARROW_AT.0)))
                    .top(gpui::px(lg(TOPICS_HEIGHT) + lg(JUMP_ARROW_AT.1)))
                    .child(icon(Icon::MoreArrow, p.dialogs_text_fg, window)),
            );
        }
        // The topics' line.
        if topics.is_empty() {
            root = root.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .text_color(c(text_fg))
                    .child("Loading..."),
            );
        }
        let mut left = 0.;
        let min_width = text_width(window, "...", FONT_SIZE, FontWeight::NORMAL);
        for (i, topic) in topics.iter().enumerate() {
            let rest = topics_room - left;
            if rest < min_width {
                break;
            }
            let width = title_width(topic);
            let unread = topic.unread > 0;
            let fg = if unread { unread_fg } else { text_fg };
            let icon_box = div()
                .flex_none()
                .w(px(TOPIC_ICON_SPACE))
                .h(font.line_height())
                .flex()
                .items_center()
                .justify_center()
                .child(self.topic_picture(topic, TOPIC_ICON, fg, window));
            let space = text_width(window, " ", FONT_SIZE, FontWeight::NORMAL);
            root = root.child(
                div()
                    .absolute()
                    .left(gpui::px(left))
                    .top_0()
                    .w(gpui::px(width.min(rest)))
                    .h(font.line_height())
                    .overflow_hidden()
                    .flex()
                    .text_color(c(fg))
                    .when(unread, |d| d.font_weight(FontWeight::BOLD))
                    .child(icon_box)
                    .child(
                        div()
                            .ml(gpui::px(space))
                            .flex_1()
                            .min_w(gpui::px(0.))
                            .child(one_line(topic.title.clone())),
                    ),
            );
            left += width
                + lg(if i == 0 && jump {
                    TOPICS_SKIP_BIG
                } else {
                    TOPICS_SKIP
                });
        }
        root.child(
            div()
                .absolute()
                .left_0()
                .top(px(TOPICS_HEIGHT))
                .w(gpui::px(text_room.max(0.)))
                .h(font.line_height())
                .child(last_line),
        )
        .children(arrow)
    }

    /// The topic of a forum's last message, at once (`Widget::chosenRow` with a
    /// `topicJump`): the topics open beside the list, the topic in the chat area.
    fn jump_to_topic(
        &mut self,
        peer: PeerKey,
        topic: &TopicItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::take(&mut self.suppress_open) {
            return;
        }
        if self.forum.as_ref().is_some_and(|f| f.peer == peer) {
            self.close_forum(cx);
            return;
        }
        self.open_forum(peer, cx);
        self.open_topic(peer, topic, window, cx);
    }

    /// "Open" in the row of a bot with a mini app (`PaintRightButton`): the button
    /// and the room it takes.
    pub(super) fn render_open_app(
        &self,
        active: bool,
        id: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (gpui::Stateful<Div>, f32) {
        let p = self.palette();
        let font = scale::font(FONT_SIZE);
        let text = text_width(window, "Open", FONT_SIZE, FontWeight::SEMIBOLD).ceil();
        // The text with half of the height at its sides.
        let width = text + lg(OPEN_HEIGHT);
        let (bg, over, fg) = if active {
            (p.active_button_fg, p.active_button_fg, p.active_button_bg)
        } else {
            (
                p.active_button_bg,
                p.active_button_bg_over,
                p.active_button_fg,
            )
        };
        let button = div()
            .id(gpui::SharedString::from(id))
            .w(gpui::px(width))
            .h(px(OPEN_HEIGHT))
            .rounded(px(OPEN_HEIGHT / 2.))
            .bg(c(bg))
            .hover(move |s| s.bg(c(over)))
            .text_color(c(fg))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(font.size)
            .line_height(font.line_height())
            .pt(px(OPEN_TEXT_TOP))
            .flex()
            .justify_center()
            .cursor_pointer()
            .child("Open")
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.open_mini_app();
                cx.notify();
            }));
        (button, width)
    }

    /// The bot's mini app button before the attach button (`historyBotMenuButton`):
    /// only its icon once the text gets long.
    pub(super) fn render_bot_menu_button(
        &self,
        chat: &DialogItem,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = chat.extra.bot_menu.as_ref()?;
        let app = !menu.url.is_empty();
        let p = self.palette();
        let text = if menu.text.is_empty() {
            "Menu"
        } else {
            &menu.text
        };
        let font = scale::font(FONT_SIZE);
        let text_w = text_width_emoji(window, text, FONT_SIZE, FontWeight::SEMIBOLD).ceil() + 1.;
        let full = (text_w + 2. * lg(MENU_PADDING)).min(lg(MENU_MAX_WIDTH));
        let small = self.input.read(cx).text().chars().count() > MENU_SHORT_AFTER;
        let width = if small { lg(MENU_SMALL_WIDTH) } else { full };
        let button = div()
            .id("bot-menu")
            .w(gpui::px(width))
            .h(px(MENU_HEIGHT))
            .rounded(px(MENU_HEIGHT / 2.))
            .bg(c(p.active_button_bg))
            .hover(|s| s.bg(c(p.active_button_bg_over)))
            .text_color(c(p.active_button_fg))
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .flex()
            .justify_center()
            .map(|d| {
                if small {
                    d.items_center()
                        .child(icon(Icon::BotKbWebview, p.active_button_fg, window))
                } else {
                    d.px(px(MENU_PADDING)).pt(px(MENU_TEXT_TOP)).child(
                        div()
                            .w(gpui::px(full - 2. * lg(MENU_PADDING)))
                            .child(one_line(text.to_string())),
                    )
                }
            })
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if app {
                    this.open_mini_app();
                } else {
                    this.toggle_bot_commands(window, cx);
                }
                cx.notify();
            }));
        Some(
            div()
                .flex_none()
                .pl(px(MENU_SKIP))
                .h(px(46.))
                .flex()
                .items_center()
                .child(button)
                .into_any_element(),
        )
    }

    /// The bottom of a closed topic we can't reopen (`Data::RestrictionError`,
    /// `lng_forum_topic_closed`).
    pub(super) fn render_topic_closed(&self) -> Option<AnyElement> {
        let thread = self.thread.as_ref()?;
        let root = thread.root?;
        let topic = (self.forum.as_ref())
            .filter(|f| self.selected == Some(f.peer))
            .and_then(|f| f.topics.as_ref())
            .or_else(|| self.chat_item(self.selected?)?.extra.topics.as_ref())?
            .iter()
            .find(|t| t.id == root)?;
        if topic.can_write || !matches!(thread.kind, super::threads::ThreadKind::Topic { .. }) {
            return None;
        }
        let p = self.palette();
        let font = scale::font(FONT_SIZE);
        Some(
            div()
                .flex_none()
                .w_full()
                .h(px(46.))
                .flex()
                .items_center()
                .justify_center()
                .bg(c(p.history_compose_area_bg))
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(p.window_sub_text_fg))
                .child("This topic is closed.")
                .into_any_element(),
        )
    }

    /// The button's top in a row.
    pub(super) const OPEN_APP_TOP: f32 = OPEN_TOP;

    /// Mini apps come later.
    pub(super) fn open_mini_app(&mut self) {
        self.show_toast("Mini apps are not supported yet.", None);
    }

    /// The badge of a chat in a community (`PaintCornerBadgeFrame`): a white circle
    /// with an arrow down, cut out of the userpic's corner; a click opens the
    /// community.
    pub(super) fn render_community_badge(&self, ring: tdr_theme::Color, left: f32) -> Div {
        let p = self.palette();
        let (size, stroke) = (lg(COMMUNITY_BADGE), lg(COMMUNITY_BADGE_STROKE));
        let at = lg(DIALOG_PHOTO) - lg(COMMUNITY_BADGE_SKIP) - size;
        let arrow = p.window_bg;
        div()
            .absolute()
            .left(gpui::px(left + at - stroke / 2.))
            .top(gpui::px(lg(super::DIALOG_PADDING_Y) + at - stroke / 2.))
            .size(gpui::px(size + stroke))
            .rounded_full()
            .bg(c(ring))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(gpui::px(size - stroke))
                    .rounded_full()
                    .bg(c(p.window_fg))
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let center = bounds.center();
                                let (x, y) = (f32::from(center.x), f32::from(center.y));
                                let arm = lg(COMMUNITY_BADGE) / 4.;
                                crate::vector::paint_strokes(
                                    &[&[
                                        (x - arm, y - arm / 2.),
                                        (x, y + arm / 2.),
                                        (x + arm, y - arm / 2.),
                                    ]],
                                    crate::vector::Stroke::new(lg(1.)),
                                    c(arrow),
                                    window,
                                );
                            },
                        )
                        .size_full(),
                    ),
            )
    }

    /// A community's userpic of `size`: a rounded square with two cards peeking out
    /// at its left (`PaintCommunityUserpicEffect`).
    pub(super) fn community_userpic(&self, size: f32, item: &DialogItem) -> AnyElement {
        let color = c(self.palette().window_sub_text_fg);
        self.community_userpic_of(size, color, self.chat_userpic(size, item))
    }

    /// The same in a service message: without a photo it is an icon
    /// (`CommunityServiceUserpic`).
    pub(super) fn service_community_userpic(
        &self,
        size: f32,
        item: &DialogItem,
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let userpic = if item.photo.is_some() {
            self.chat_userpic(size, item).into_any_element()
        } else {
            div()
                .size(px(size))
                .rounded(px(size * FORUM_RADIUS))
                .bg(c(p.msg_service_bg))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(Icon::MenuCommunity, p.msg_service_fg, window))
                .into_any_element()
        };
        self.community_userpic_of(size, c(p.msg_service_bg), userpic)
    }

    fn community_userpic_of(
        &self,
        size: f32,
        color: gpui::Rgba,
        userpic: impl IntoElement,
    ) -> AnyElement {
        let side = lg(size);
        let peek = side * COMMUNITY_PEEK;
        div()
            .relative()
            .size(gpui::px(side))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let s = scale::get();
                        let device = (side * s).round() as u32;
                        let key = ("community", device, rgba_key(color));
                        let image = crate::vector::cached_drawing(&key, || {
                            community_cards(device as f32, color)
                        });
                        if let Some(image) = image {
                            let _ = window.paint_image(bounds, Default::default(), image, 0, false);
                        }
                    },
                )
                .absolute()
                .left(gpui::px(-peek))
                .top_0()
                .w(gpui::px(
                    (((side * scale::get()).round() * (COMMUNITY_PEEK + 0.5)).ceil())
                        / scale::get(),
                ))
                .h_full(),
            )
            .child(userpic)
            .into_any_element()
    }
}

/// `ForumUserpicRadiusMultiplier`.
const FORUM_RADIUS: f32 = 0.3;

/// `kPeek`: how far the cards reach to the left.
const COMMUNITY_PEEK: f32 = 0.3;

pub(super) fn rgba_key(color: gpui::Rgba) -> u32 {
    u32::from(color)
}

fn paint_jump(
    bounds: gpui::Bounds<gpui::Pixels>,
    shape: JumpShape,
    color: tdr_theme::Color,
    opacity: f32,
    window: &mut Window,
) {
    let mut color = c(color);
    color.a *= opacity;
    let key = (
        "jump",
        [shape.top, shape.bottom, shape.middle, shape.height].map(f32::to_bits),
        rgba_key(color),
    );
    if let Some(image) = crate::vector::cached_drawing(&key, || draw_jump(shape, color)) {
        let s = scale::get();
        let size = image.size(0);
        let origin = gpui::point(
            gpui::px((f32::from(bounds.origin.x) * s).round() / s),
            gpui::px((f32::from(bounds.origin.y) * s).round() / s),
        );
        let bounds = gpui::Bounds::new(
            origin,
            gpui::size(
                gpui::px(size.width.0 as f32 / s),
                gpui::px(size.height.0 as f32 / s),
            ),
        );
        let _ = window.paint_image(bounds, Default::default(), image, 0, false);
    }
}

/// The cards beside a userpic of `size` device pixels.
fn community_cards(size: f32, color: gpui::Rgba) -> Option<Pixmap> {
    let peek = size * COMMUNITY_PEEK;
    let mut pixmap = Pixmap::new((peek + size * 0.5).ceil() as u32, size.ceil() as u32)?;
    let gap = size * 0.02;
    let pivot = (peek, size * 0.75);
    let square = |left: f32, top: f32, side: f32, radius: f32| {
        rounded_polygon(
            &[
                (left, top),
                (left + side, top),
                (left + side, top + side),
                (left, top + side),
            ],
            radius,
        )
    };
    let mut card = |scale: f32, round: f32, angle: f32, grow: f32, alpha: Option<f32>| {
        let side = size * scale;
        let radius = side * round;
        let top = pivot.1 - (side - radius);
        let path = square(peek - grow, top - grow, side + 2. * grow, radius + grow)?;
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        match alpha {
            Some(a) => paint.set_color(resvg::tiny_skia::Color::from_rgba(
                color.r,
                color.g,
                color.b,
                color.a * a,
            )?),
            None => paint.blend_mode = resvg::tiny_skia::BlendMode::Clear,
        }
        let turn = Transform::from_rotate_at(angle, pivot.0, pivot.1);
        pixmap.fill_path(&path, &paint, FillRule::Winding, turn, None);
        Some(())
    };
    card(0.7, 0.16, -16., 0., Some(0.3))?;
    card(0.82, 0.22, -9., gap, None)?;
    card(0.82, 0.22, -9., 0., Some(0.5))?;
    // The hole of the userpic itself.
    let hole = square(peek - gap, -gap, size + 2. * gap, size * 0.3 + gap)?;
    let paint = Paint {
        anti_alias: true,
        blend_mode: resvg::tiny_skia::BlendMode::Clear,
        ..Default::default()
    };
    pixmap.fill_path(
        &hole,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    Some(pixmap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_get_low_late_in_the_slide() {
        let ratio = |shown| narrow_ratio(330., 66., 260., shown);
        assert_eq!(ratio(0.), 0.);
        // 198 px are left: still wide enough.
        assert_eq!(ratio(0.5), 0.);
        assert!((ratio(0.75) - 0.484).abs() < 0.01);
        assert_eq!(ratio(1.), 1.);
    }

    #[test]
    fn jump_areas_join() {
        let same = jump_shape(100., 102., 17.);
        assert_eq!(same.top, same.bottom);
        let wide_text = jump_shape(60., 200., 17.);
        assert!(wide_text.top < wide_text.bottom);
        assert!(wide_text.middle < jump_shape(200., 60., 17.).middle);
        let image = draw_jump(wide_text, gpui::rgba(0xffffffff)).unwrap();
        // The corner over the wider line stays empty, the line itself is filled.
        let (w, h) = (image.width(), image.height());
        assert_eq!(image.pixel(w - 2, 2).unwrap().alpha(), 0);
        assert_eq!(image.pixel(w / 2, h - 5).unwrap().alpha(), 255);
    }

    #[test]
    fn community_cards_peek_out() {
        let image = community_cards(100., gpui::rgba(0x808080ff)).unwrap();
        // Something at the left, nothing under the userpic.
        assert!((0..30).any(|x| image.pixel(x, 40).unwrap().alpha() > 0));
        assert_eq!(image.pixel(60, 50).unwrap().alpha(), 0);
    }
}
