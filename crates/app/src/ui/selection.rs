//! Selecting messages with the mouse (`HistoryInner`): a press beside the
//! bubbles, or a text selection that leaves its bubble, selects whole messages;
//! the selection mode with the round checks and the top bar's "Forward" and
//! "Delete" (`HistoryView::TopBarWidget`).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, Bounds, Context, Div, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Point, StatefulInteractiveElement, Styled, Window, canvas,
    div, point,
};
use tdr_data::describe::PeerKind as ChatKind;
use tdr_data::message_actions::MAX_SELECTED;
use tdr_data::tdr_storage::{PeerKey, PeerKind};

use super::message_text::TextKey;
use super::{Area, Fade, MainView, TOP_BAR_HEIGHT, c, media, text_width};
use crate::anim::ease_out_circ;
use crate::bridge::{DialogItem, MessageItem};
use crate::icons::{Icon, icon};
use crate::rich_text::TextEvent;
use crate::scale::{self, lg, px};

/// `QApplication::startDragDistance`.
const DRAG_DISTANCE: f32 = 10.;
/// `checkDeltaScroll`: every 15 ms, up to `kMaxScrollSpeed` pixels.
const EDGE_SCROLL_EVERY: Duration = Duration::from_millis(15);
const EDGE_SCROLL_MAX: f32 = 37.;

/// `universalDuration`: the checks come and the messages make room for them.
const MODE_FADE: Duration = Duration::from_millis(120);
/// `slideWrapDuration`: the top bar's buttons.
const BAR_FADE: Duration = Duration::from_millis(150);
/// `defaultPeerListCheck.duration`.
const CHECK_FADE: Duration = Duration::from_millis(160);

/// `msgSelectionCheck`: its size, border and the check's place;
/// `msgSelectionOffset`, `msgSelectionBottomSkip`.
const CHECK_SIZE: f32 = 20.;
const CHECK_BORDER: f32 = 2.;
const CHECK_SMALL: f32 = 0.3;
/// `defaultPeerListCheckIcon`: the mark's place in the circle.
const CHECK_MARK_AT: (f32, f32) = (3., 6.);
const SELECTION_OFFSET: f32 = 30.;
const SELECTION_BOTTOM_SKIP: f32 = 5.;
/// `msgPhotoSkip`, `msgMargin` and the scroll's parts of the checks' place
/// (`HistoryInner::paintEvent`).
const CHECK_RIGHT: f32 = 11.;
const CHECK_SCROLL: f32 = 3.;

/// `topBarActionSkip`, `defaultActiveButton` (height, padding, text top,
/// `numbersSkip`) and `topBarClearButton`'s padding.
const BAR_SKIP: f32 = 10.;
const BUTTON_HEIGHT: f32 = 34.;
const BUTTON_PAD: f32 = 34.;
const BUTTON_TEXT_TOP: f32 = 8.;
const NUMBERS_SKIP: f32 = 7.;
const CLEAR_PAD: f32 = 18.;
const BUTTON_FONT: f32 = 13.;

/// Where a message row of the last frame stands in the window.
#[derive(Clone, Debug, Default)]
pub(super) struct Row {
    row: Bounds<Pixels>,
    bubble: Option<Bounds<Pixels>>,
    text: Option<(TextKey, Bounds<Pixels>)>,
    date: Option<Bounds<Pixels>>,
}

type Rows = Rc<RefCell<HashMap<i32, Row>>>;

/// The part of a row a canvas tells the place of.
#[derive(Clone, Copy)]
pub(super) enum Part {
    Row,
    Bubble,
    Text(TextKey),
    Date,
}

/// What a selected message allows (`SelectedState`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Marks {
    pub can_delete: bool,
    pub can_forward: bool,
    /// `canDeleteForEveryone`.
    pub can_revoke: bool,
    pub out: bool,
}

/// A press of the left button over the messages (`_mouseActionItem`).
#[derive(Clone, Debug)]
struct Press {
    /// The row's key: its last message.
    id: i32,
    start: Start,
    at: Point<Pixels>,
    mouse: Point<Pixels>,
    /// Not a click any more (`MouseAction::Selecting`).
    moved: bool,
    /// Over a selected message (`PrepareDrag`): dragging it selects nothing.
    keep: bool,
    date: bool,
    link: bool,
}

/// Where the press was in its row.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Start {
    index: usize,
    /// From the row's top.
    y: f32,
    /// In the bubble.
    inside: bool,
    /// Above or below the bubble (`marginTop()`, `marginBottom()`).
    above: bool,
    below: bool,
}

/// Where the mouse is now.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Over {
    index: usize,
    y: f32,
    bubble_top: f32,
    bubble_bottom: f32,
}

/// Messages under the drag (`_dragSelFrom`, `_dragSelTo`, `_dragSelecting`).
#[derive(Clone, Debug, PartialEq)]
struct Drag {
    ids: BTreeSet<i32>,
    selecting: bool,
}

/// `HistoryInner::mouseActionUpdate`: the rows a drag from `start` to `over`
/// covers, first the one it started from. `None`: not one yet.
fn drag_range(start: Start, over: Over, count: usize) -> Option<(usize, usize)> {
    let same = start.index == over.index;
    let down = start.index < over.index || (same && start.y < over.y);
    let next = |i: usize| (i + 1 < count).then_some(i + 1);
    let prev = |i: usize| i.checked_sub(1);
    let (mut from, mut to) = (Some(start.index), Some(over.index));
    if !start.inside {
        // Beside the pressed message: it counts once the mouse passed it.
        let near = lg(DRAG_DISTANCE);
        if down {
            if start.below || (same && (over.y < start.y + near || over.y < over.bubble_top)) {
                from = if same { None } else { next(start.index) };
            }
        } else if start.above
            || (same && (over.y >= start.y - near || over.y >= over.bubble_bottom))
        {
            from = if same { None } else { prev(start.index) };
        }
    }
    if !same {
        if down && over.y < over.bubble_top {
            to = if from == to { None } else { prev(over.index) };
        } else if !down && over.y >= over.bubble_bottom {
            to = if from == to { None } else { next(over.index) };
        }
    }
    from.zip(to)
}

/// `checkDeltaScroll`'s step for a mouse `past` pixels beyond the edge
/// (negative: above the top).
fn edge_step(past: f32) -> f32 {
    if past > 0. {
        (past * 3. / 20. + 1.).min(EDGE_SCROLL_MAX)
    } else if past < 0. {
        (past * 3. / 20. - 1.).max(-EDGE_SCROLL_MAX)
    } else {
        0.
    }
}

/// Adds or takes away whole rows (albums go together), at most
/// `MaxSelectedItems` in all.
fn apply(items: &mut BTreeMap<i32, Marks>, rows: &[Vec<(i32, Marks)>], select: bool) {
    for row in rows {
        if !select {
            for (id, _) in row {
                items.remove(id);
            }
            continue;
        }
        let new = row.iter().filter(|(id, _)| !items.contains_key(id)).count();
        if items.len() + new <= MAX_SELECTED {
            items.extend(row.iter().copied());
        }
    }
}

/// `TopBarWidget::SelectedState`: `_canDelete`, `_canForward` when every
/// message allows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct BarState {
    count: usize,
    delete: bool,
    forward: bool,
}

pub(super) struct Selection {
    /// The chat (and the thread's root) the messages are of.
    chat: Option<(PeerKey, Option<i32>)>,
    items: BTreeMap<i32, Marks>,
    press: Option<Press>,
    drag: Option<Drag>,
    rows: Rows,
    mode: Fade,
    bar: Fade,
    /// What the buttons show: they keep it while they go away.
    bar_state: BarState,
    checks: RefCell<HashMap<i32, Fade>>,
    /// A selected message is being drawn: `MainView::palette` is its.
    painting: Cell<bool>,
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            chat: None,
            items: BTreeMap::new(),
            press: None,
            drag: None,
            rows: Rows::default(),
            mode: Fade::new(0., MODE_FADE),
            bar: Fade::new(0., BAR_FADE),
            bar_state: BarState::default(),
            checks: RefCell::default(),
            painting: Cell::new(false),
        }
    }
}

impl Selection {
    pub(super) fn painting(&self) -> bool {
        self.painting.get()
    }

    /// Some messages are selected.
    pub(super) fn any(&self) -> bool {
        !self.items.is_empty()
    }

    /// `HistoryInner::inSelectionMode`: selected, or being selected now.
    pub(super) fn active(&self) -> bool {
        self.any() || self.drag.is_some()
    }

    /// Whether a message is drawn selected.
    pub(super) fn shows(&self, id: i32) -> bool {
        match &self.drag {
            Some(d) if d.ids.contains(&id) => d.selecting,
            _ => self.items.contains_key(&id),
        }
    }

    pub(super) fn contains(&self, id: i32) -> bool {
        self.items.contains_key(&id)
    }

    /// The selected messages, the oldest first.
    pub(super) fn ids(&self) -> Vec<i32> {
        self.items.keys().copied().collect()
    }

    /// Messages with their rights, the oldest first.
    pub(super) fn marks(&self) -> &BTreeMap<i32, Marks> {
        &self.items
    }

    pub(super) fn can_forward(&self) -> bool {
        self.any() && self.items.values().all(|m| m.can_forward)
    }

    pub(super) fn can_delete(&self) -> bool {
        self.any() && self.items.values().all(|m| m.can_delete)
    }

    /// Tells where a part of a message's row is, each frame.
    pub(super) fn track(&self, id: i32, part: Part) -> impl IntoElement + use<> {
        let rows = self.rows.clone();
        canvas(
            move |bounds, _, _| {
                let mut rows = rows.borrow_mut();
                let row = rows.entry(id).or_default();
                match part {
                    Part::Row => row.row = bounds,
                    Part::Bubble => row.bubble = Some(bounds),
                    Part::Text(key) => row.text = Some((key, bounds)),
                    Part::Date => row.date = Some(bounds),
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The row at this height: the nearest one between rows (over a date
    /// divider the message under it).
    fn row_at(&self, y: Pixels) -> Option<(i32, Row)> {
        let rows = self.rows.borrow();
        let below = rows
            .iter()
            .filter(|(_, r)| r.row.bottom() > y)
            .min_by(|a, b| a.1.row.top().total_cmp(&b.1.row.top()));
        below
            .or_else(|| {
                rows.iter()
                    .max_by(|a, b| a.1.row.bottom().total_cmp(&b.1.row.bottom()))
            })
            .map(|(id, r)| (*id, r.clone()))
    }
}

/// `Ord::cmp` for pixels in the finders above.
trait TotalCmp {
    fn total_cmp(&self, other: &Self) -> std::cmp::Ordering;
}

impl TotalCmp for Pixels {
    fn total_cmp(&self, other: &Self) -> std::cmp::Ordering {
        f32::from(*self).total_cmp(&f32::from(*other))
    }
}

impl MainView {
    /// The messages' rows: each album is one (`Data::Groups`).
    fn selection_rows(&self) -> Vec<Range<usize>> {
        let mut start = 0;
        let mut out = Vec::new();
        for i in 0..self.messages.len() {
            if media::album_of(&self.messages, i).is_some() {
                out.push(start..i + 1);
                start = i + 1;
            }
        }
        out
    }

    /// `HistoryView::Element::data()->allowsForward()` and the like.
    pub(super) fn marks_of(&self, chat: &DialogItem, item: &MessageItem) -> Marks {
        let regular = item.id > 0;
        let channel = chat.peer.kind == PeerKind::Channel;
        let private = matches!(chat.kind, ChatKind::User);
        Marks {
            can_forward: regular
                && item.service.is_none()
                && item.call.is_none()
                && !item.perms.noforwards
                && !chat.rights.noforwards,
            can_delete: regular
                && (!channel
                    || (item.id != 1
                        && (chat.rights.delete_messages
                            || (item.perms.mine
                                && (chat.kind != ChatKind::Channel || chat.rights.can_post))))),
            can_revoke: regular
                && !channel
                && !chat.is_saved
                && (private
                    || (chat.kind == ChatKind::Group
                        && (item.perms.mine
                            || chat.rights.creator
                            || chat.rights.delete_messages))),
            out: item.out,
        }
    }

    /// `hasSelectRestriction`: a chat with protected content.
    fn select_restricted(&self) -> bool {
        self.selected
            .and_then(|p| self.chat_item(p))
            .is_none_or(|c| c.rights.noforwards && !c.rights.delete_messages)
    }

    /// `canBeSelected`: messages of the server, not service lines.
    pub(super) fn can_be_selected(&self, item: &MessageItem) -> bool {
        item.id > 0 && item.service.is_none() && !self.select_restricted()
    }

    /// The messages of a row that can be selected, with their rights.
    fn selectable(&self, row: &Range<usize>) -> Vec<(i32, Marks)> {
        let Some(chat) = self.selected.and_then(|p| self.chat_item(p)) else {
            return Vec::new();
        };
        self.messages[row.clone()]
            .iter()
            .filter(|m| self.can_be_selected(m))
            .map(|m| (m.id, self.marks_of(chat, m)))
            .collect()
    }

    fn row_index(&self, rows: &[Range<usize>], id: i32) -> Option<usize> {
        rows.iter()
            .position(|r| self.messages[r.clone()].iter().any(|m| m.id == id))
    }

    /// `mouseActionStart`: a left press over the messages (after the text's own
    /// handler, which starts selecting text on it).
    fn selection_press(
        &mut self,
        e: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, row)) = self.select.row_at(e.position.y) else {
            return;
        };
        let rows = self.selection_rows();
        let Some(index) = self.row_index(&rows, id) else {
            return;
        };
        let bubble = row.bubble.unwrap_or(row.row);
        let inside = bubble.contains(&e.position);
        let link = self.text_ui.press.is_some();
        if inside && !link && !self.select.any() && !self.text_selecting() {
            self.press_beside_text(&row, e, window, cx);
        }
        self.select.press = Some(Press {
            id,
            start: Start {
                index,
                y: f32::from(e.position.y - row.row.top()),
                inside,
                above: e.position.y < bubble.top(),
                below: e.position.y >= bubble.bottom(),
            },
            at: e.position,
            mouse: e.position,
            moved: false,
            keep: self.select.any() && inside && self.select.contains(id),
            date: row.date.is_some_and(|d| d.contains(&e.position)),
            link,
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(EDGE_SCROLL_EVERY).await;
                if !this
                    .update(cx, |this, cx| this.selection_tick(cx))
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// In the bubble but not on its text: the nearest symbol starts the text
    /// selection (`StateRequest::Flag::LookupSymbol`).
    fn press_beside_text(
        &mut self,
        row: &Row,
        e: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((key, bounds)) = row.text else {
            return;
        };
        let Some(layout) = self.text_layout(key) else {
            return;
        };
        let local = e.position - bounds.origin;
        let index = layout
            .hit(point(f32::from(local.x), f32::from(local.y)))
            .index;
        let event = TextEvent::Down {
            hit: crate::rich_text::Hit {
                index,
                ..Default::default()
            },
            click_count: e.click_count,
            shift: e.modifiers.shift,
            position: local,
        };
        self.on_text_event(key, &layout, event, window, cx);
    }

    fn selection_moved(
        &mut self,
        e: &gpui::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(press) = &mut self.select.press else {
            return;
        };
        if e.pressed_button != Some(MouseButton::Left) {
            // Released outside the window.
            self.selection_released(window, cx);
            return;
        }
        press.mouse = e.position;
        self.selection_update(cx);
    }

    /// `mouseActionUpdate` while the button is down.
    fn selection_update(&mut self, cx: &mut Context<Self>) {
        let Some(press) = &self.select.press else {
            return;
        };
        let viewport = self.messages_state.viewport_bounds();
        let y = press
            .mouse
            .y
            .min(viewport.bottom() - gpui::px(1.))
            .max(viewport.top());
        let Some((over_id, row)) = self.select.row_at(y) else {
            return;
        };
        let (at, mouse) = (press.at, press.mouse);
        let far = f32::from((mouse.x - at.x).abs() + (mouse.y - at.y).abs()) >= lg(DRAG_DISTANCE);
        let moved = press.moved || over_id != press.id || far;
        let bubble = row.bubble.unwrap_or(row.row);
        let in_text = press.start.inside
            && !self.select.any()
            && over_id == press.id
            && bubble.contains(&mouse);
        let (keep, pressed, start) = (press.keep, press.id, press.start);
        let drag = if !moved || keep || in_text {
            None
        } else {
            let rows = self.selection_rows();
            match (
                self.row_index(&rows, pressed),
                self.row_index(&rows, over_id),
            ) {
                (Some(index), Some(over)) => drag_range(
                    Start { index, ..start },
                    Over {
                        index: over,
                        y: f32::from(y - row.row.top()),
                        bubble_top: f32::from(bubble.top() - row.row.top()),
                        bubble_bottom: f32::from(bubble.bottom() - row.row.top()),
                    },
                    rows.len(),
                )
                .and_then(|(from, to)| {
                    // `getSelectionState`: the first one says whether the drag
                    // selects or takes away.
                    let mut ids: Vec<i32> = rows[from.min(to)..=from.max(to)]
                        .iter()
                        .flat_map(|r| self.selectable(r))
                        .map(|(id, _)| id)
                        .collect();
                    if from > to {
                        ids.reverse();
                    }
                    let first = *ids.first()?;
                    Some(Drag {
                        selecting: !self.select.contains(first),
                        ids: ids.into_iter().collect(),
                    })
                }),
                _ => None,
            }
        };
        if let Some(press) = &mut self.select.press {
            press.moved = moved;
        }
        if self.select.drag != drag {
            self.select.drag = drag;
            cx.notify();
        }
    }

    /// The edge scrolling and what the wheel moved under a still mouse. False
    /// when the button is up.
    fn selection_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(press) = &self.select.press else {
            return false;
        };
        if !press.moved || press.keep {
            return true;
        }
        let viewport = self.messages_state.viewport_bounds();
        let y = press.mouse.y;
        let past = if y < viewport.top() {
            f32::from(y - viewport.top())
        } else if y >= viewport.bottom() {
            f32::from(y - viewport.bottom()) + 1.
        } else {
            0.
        };
        let step = edge_step(past);
        let (_, max, offset) = self.scroll_metrics(Area::History);
        if (step < 0. && offset > 0.) || (step > 0. && offset < max - 0.5) {
            self.stop_scroll_anim(Area::History);
            // Not `scroll_by`: a list stuck to its end counts it from below the
            // last message and never leaves the end.
            self.set_scroll(Area::History, (offset + step).clamp(0., max));
            self.stick_to_bottom = step > 0. && offset + step >= max && !self.newer_available;
            self.scrolled(Area::History, cx);
            if step < 0. && offset < f32::from(viewport.size.height) {
                self.load_older();
            } else if step > 0. && max - offset < f32::from(viewport.size.height) {
                self.load_newer();
            }
            cx.notify();
        }
        self.selection_update(cx);
        true
    }

    /// `mouseActionFinish`.
    fn selection_released(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(press) = self.select.press.take() else {
            return;
        };
        let drag = self.select.drag.take();
        let rows = self.selection_rows();
        if let Some(drag) = drag {
            self.clear_text_selection();
            let picked: Vec<Vec<(i32, Marks)>> = rows
                .iter()
                .map(|r| self.selectable(r))
                .filter(|r| r.iter().any(|(id, _)| drag.ids.contains(id)))
                .collect();
            apply(&mut self.select.items, &picked, drag.selecting);
            self.selection_changed(window, cx);
        } else if !press.moved && (self.select.any() || (press.date && !press.link)) {
            let row = self
                .row_index(&rows, press.id)
                .map(|i| self.selectable(&rows[i]))
                .unwrap_or_default();
            if row.is_empty() {
                self.select.items.clear();
            } else {
                self.clear_text_selection();
                let select = !row.iter().all(|(id, _)| self.select.contains(*id));
                apply(&mut self.select.items, &[row], select);
            }
            self.selection_changed(window, cx);
        }
        cx.notify();
    }

    /// The keys go to the messages while some are selected, back to the field
    /// after (`HistoryWidget::setInnerFocus`).
    fn selection_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select.chat = self
            .selected
            .map(|p| (p, self.thread.as_ref().and_then(|t| t.root)));
        self.focus_chat(window, cx);
        cx.notify();
    }

    /// "Select" in a message's menu (with its album).
    pub(super) fn select_message(&mut self, id: i32, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.selection_rows();
        if let Some(i) = self.row_index(&rows, id) {
            let row = self.selectable(&rows[i]);
            self.clear_text_selection();
            apply(&mut self.select.items, &[row], true);
            self.selection_changed(window, cx);
        }
    }

    /// "Select up to this message": everything between it and the nearest
    /// selected one.
    pub(super) fn select_up_to(&mut self, id: i32, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.selection_rows();
        let Some(target) = self.row_index(&rows, id) else {
            return;
        };
        let nearest = self
            .select
            .ids()
            .into_iter()
            .filter_map(|id| self.row_index(&rows, id))
            .min_by_key(|i| i.abs_diff(target));
        let Some(from) = nearest else {
            return;
        };
        // From the selected one, so that the limit cuts the far end.
        let mut picked: Vec<_> = rows[from.min(target)..=from.max(target)]
            .iter()
            .map(|r| self.selectable(r))
            .collect();
        if from > target {
            picked.reverse();
        }
        apply(&mut self.select.items, &picked, true);
        self.selection_changed(window, cx);
    }

    /// Esc, "Cancel", a done action: false when nothing was selected.
    pub(super) fn clear_messages_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.select.active() {
            return false;
        }
        self.select.press = None;
        self.select.drag = None;
        self.select.items.clear();
        self.selection_changed(window, cx);
        true
    }

    /// Selected messages that were deleted leave the selection; those merely
    /// out of the loaded history stay in it.
    pub(super) fn forget_deleted_selected(&mut self) {
        let (Some(first), Some(last)) = (
            self.messages.iter().find(|m| m.id > 0).map(|m| m.id),
            self.messages.iter().rev().find(|m| m.id > 0).map(|m| m.id),
        ) else {
            return;
        };
        if self.select.items.is_empty() {
            return;
        }
        let there: BTreeSet<i32> = self.messages.iter().map(|m| m.id).collect();
        self.select
            .items
            .retain(|id, _| *id < first || *id > last || there.contains(id));
    }

    /// Ctrl+C and "Copy Selected as Text"
    /// (`HistorySelectedItemsTextParts`): several messages each with their
    /// time and author.
    pub(super) fn copy_selected_messages(&mut self, cx: &mut App) -> bool {
        let Some(peer) = self.selected.filter(|_| self.select.any()) else {
            return false;
        };
        let rows: Vec<Range<usize>> = self
            .selection_rows()
            .into_iter()
            .filter(|r| {
                self.messages[r.clone()]
                    .iter()
                    .any(|m| self.select.contains(m.id))
            })
            .collect();
        let several = rows.len() > 1;
        let mut out = crate::clipboard::Tagged::default();
        for row in &rows {
            let items = &self.messages[row.clone()];
            let first = &items[0];
            if several {
                if !out.text.is_empty() {
                    out.text.push('\n');
                }
                out.text.push_str(&format!(
                    "[{}] {}: ",
                    crate::present::full_date_time(first.date),
                    self.message_author_name(peer, first, cx)
                ));
            }
            let item = items.iter().find(|m| !m.text.is_empty()).unwrap_or(first);
            let media = item.media.as_ref().filter(|_| item.text.is_empty());
            match (media, self.message_text((peer, item.id))) {
                // Like tdesktop's `[ Photo ]`.
                (Some(media), _) => out.text.push_str(&format!("[ {media} ]")),
                (None, Some(text)) => {
                    let at = out.text.len();
                    out.text.push_str(&text.text);
                    out.tags.extend(
                        text.tags
                            .into_iter()
                            .map(|(r, t)| (r.start + at..r.end + at, t)),
                    );
                }
                (None, None) => out.text.push_str(&item.text),
            }
        }
        if out.text.is_empty() {
            return false;
        }
        crate::clipboard::copy(out, cx);
        true
    }

    /// Before the open chat is drawn: another chat has no selection, the
    /// animations follow it.
    pub(super) fn step_selection(&mut self, window: &Window) {
        self.select.rows.borrow_mut().clear();
        let chat = self
            .selected
            .map(|p| (p, self.thread.as_ref().and_then(|t| t.root)));
        if self.select.any() && self.select.chat != chat {
            self.select.items.clear();
            self.select.drag = None;
            self.select.press = None;
        }
        let active = self.select.active();
        if active {
            self.corner_clear();
        }
        self.select.mode.set(if active { 1. } else { 0. });
        self.select.bar.set(if self.select.any() { 1. } else { 0. });
        if self.select.any() {
            self.select.bar_state = BarState {
                count: self.select.items.len(),
                delete: self.select.can_delete(),
                forward: self.select.can_forward(),
            };
        }
        if !active && !self.select.mode.animating() {
            self.select.checks.borrow_mut().clear();
        }
        if self.select.mode.animating() || self.select.bar.animating() {
            window.request_animation_frame();
        }
    }

    /// Everything of a message drawn inside `draw` has the selected colors.
    pub(super) fn with_selected_colors<R>(&self, selected: bool, draw: impl FnOnce() -> R) -> R {
        self.select.painting.set(selected);
        let out = draw();
        self.select.painting.set(false);
        out
    }

    /// A selected (or not) message's round check at the chat's right, by the
    /// bubble's bottom (`Message::draw`'s `paintSelectionCheck`).
    /// `under`: what is under the bubble in its row.
    pub(super) fn render_selection_check(
        &self,
        item: &MessageItem,
        chat_width: f32,
        under: f32,
        window: &Window,
    ) -> Option<AnyElement> {
        let progress = self.select.mode.value();
        if progress <= 0. || !self.can_be_selected(item) {
            return None;
        }
        let selected = self.select.shows(item.id);
        let on = {
            let mut checks = self.select.checks.borrow_mut();
            let fade = checks
                .entry(item.id)
                .or_insert_with(|| Fade::new(0., CHECK_FADE));
            fade.set(if selected { 1. } else { 0. });
            if fade.animating() {
                window.request_animation_frame();
            }
            fade.value()
        };
        let p = self.palette();
        let right = if chat_width >= super::CHAT_WIDE_WIDTH {
            chat_width.min(lg(super::MSG_MAX_WIDTH) + lg(40. + 30. + 11. + 20.))
        } else {
            chat_width
        };
        let left = right
            - (lg(SELECTION_OFFSET) * progress - lg(CHECK_SIZE)) / 2.
            - lg(CHECK_RIGHT) / 2.
            - lg(CHECK_SIZE)
            - lg(CHECK_SCROLL);
        // Whole device pixels, as Qt draws it: the ring (its pen is centered on
        // the circle's edge), the fill inside it and the mark share one place,
        // so rounding never moves them apart.
        let (size, border) = (scale::device(CHECK_SIZE), scale::device(CHECK_BORDER));
        let left = (left * scale::get()).round();
        let full = size - border;
        let fill = full * (CHECK_SMALL + (1. - CHECK_SMALL) * on);
        let shift = (size - fill) / 2.;
        let circle = |at: f32, size: f32| {
            div()
                .absolute()
                .left(scale::dpx(at))
                .top(scale::dpx(at))
                .size(scale::dpx(size))
                .rounded_full()
        };
        Some(
            div()
                .absolute()
                .left(scale::dpx(left))
                .bottom(gpui::px(lg(SELECTION_BOTTOM_SKIP) + under))
                .size(scale::dpx(size))
                .opacity(progress)
                .child(
                    circle(-border / 2., size + border)
                        .border(scale::dpx(border))
                        .border_color(c(p.window_bg))
                        .bg(c(p.msg_service_bg)),
                )
                .child(circle(shift, fill).bg(c(p.box_text_fg_good)).opacity(on))
                .child(
                    div()
                        .absolute()
                        .left(px(CHECK_MARK_AT.0))
                        .top(px(CHECK_MARK_AT.1))
                        .opacity(on)
                        .child(icon(
                            Icon::CheckboxCheck,
                            p.overview_check_fg_active,
                            window,
                        )),
                )
                .into_any_element(),
        )
    }

    /// How far our messages of a narrow chat go left for the checks
    /// (`Message::resolveSelectionOffset`).
    pub(super) fn selection_shift(&self, item: &MessageItem) -> f32 {
        let progress = self.select.mode.value();
        if progress <= 0. || !self.can_be_selected(item) {
            return 0.;
        }
        let lack = lg(CHECK_RIGHT) + lg(SELECTION_OFFSET) - lg(super::MSG_SIDE);
        lack.min(lg(SELECTION_OFFSET)) * progress
    }

    /// Over the messages while some are selected: every click there selects,
    /// links and media don't answer; the wheel still scrolls.
    pub(super) fn render_selection_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.select.any().then(|| {
            div()
                .id("selection-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .block_mouse_except_scroll()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                        this.selection_press(e, window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if let (Some(peer), Some((id, _))) =
                            (this.selected, this.select.row_at(e.position.y))
                        {
                            this.open_message_menu((peer, id), None, None, e.position);
                            cx.notify();
                        }
                    }),
                )
                .into_any_element()
        })
    }

    /// The messages' own mouse handling, around their list.
    pub(super) fn with_selection_mouse(
        &self,
        d: gpui::Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let view = cx.entity().downgrade();
        d.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                this.selection_press(e, window, cx);
            }),
        )
        // Beside and between the bubbles too: the message whose row it is
        // (`HistoryInner::mouseActionUpdate`; the rows have no gaps).
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                if let (Some(peer), Some((id, _))) =
                    (this.selected, this.select.row_at(e.position.y))
                {
                    this.open_message_menu((peer, id), None, None, e.position);
                    cx.notify();
                }
            }),
        )
        // Like Qt's mouse grab: the drag goes on outside the messages.
        .child(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let moved = view.clone();
                    window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, window, cx| {
                        if phase == gpui::DispatchPhase::Capture {
                            let _ = moved.update(cx, |this, cx| {
                                this.selection_moved(e, window, cx);
                            });
                        }
                    });
                    let released = view.clone();
                    window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, window, cx| {
                        if phase == gpui::DispatchPhase::Capture && e.button == MouseButton::Left {
                            let _ = released.update(cx, |this, cx| {
                                this.selection_released(window, cx);
                            });
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_0(),
        )
    }

    /// 0 to 1: the top bar's buttons are over its usual contents
    /// (`_selectedShown`).
    pub(super) fn selection_bar_shown(&self) -> f32 {
        let v = self.select.bar.value();
        if self.select.any() {
            ease_out_circ(v)
        } else {
            1. - ease_out_circ(1. - v)
        }
    }

    /// "Forward N", "Delete N" and "Cancel" (`TopBarWidget::updateControlsGeometry`).
    pub(super) fn render_selection_bar(
        &self,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let shown = self.selection_bar_shown();
        if shown <= 0. {
            return None;
        }
        let p = self.palette();
        let state = self.select.bar_state;
        let count = state.count.to_string();
        let clear_w =
            text_width(window, "CANCEL", BUTTON_FONT, FontWeight::SEMIBOLD).ceil() + lg(CLEAR_PAD);
        let labels: Vec<(&'static str, &'static str)> = [
            ("selection-forward", "FORWARD", state.forward),
            ("selection-delete", "DELETE", state.delete),
        ]
        .into_iter()
        .filter(|(_, _, on)| *on)
        .map(|(id, text, _)| (id, text))
        .collect();
        let widths: Vec<f32> = labels
            .iter()
            .map(|(_, text)| {
                text_width(window, text, BUTTON_FONT, FontWeight::SEMIBOLD).ceil()
                    + lg(NUMBERS_SKIP)
                    + text_width(window, &count, BUTTON_FONT, FontWeight::SEMIBOLD).ceil()
                    + lg(BUTTON_PAD)
            })
            .collect();
        // They get narrower to fit beside "Cancel".
        let skips = lg(BAR_SKIP) * (labels.len() as f32 + 2.);
        let room = (width - clear_w - skips).max(0.);
        let full: f32 = widths.iter().sum();
        let squeeze = if full > room { room / full } else { 1. };
        let last = labels.len().saturating_sub(1);
        let mut buttons = div().flex().gap(px(BAR_SKIP));
        for (i, ((id, text), w)) in labels.into_iter().zip(widths).enumerate() {
            let w = (w * squeeze).floor();
            // The outer corners are rounder.
            let (first_r, last_r) = (
                px(if i == 0 { 8. } else { 4. }),
                px(if i == last { 8. } else { 4. }),
            );
            let over = self.button_over(id);
            let h = lg(BUTTON_HEIGHT);
            buttons = buttons.child(
                self.bar_button(id, w, cx, move |this, window, cx| match id {
                    "selection-forward" => this.forward_selected(window, cx),
                    _ => this.ask_delete_selected(window, cx),
                })
                .rounded_tl(first_r)
                .rounded_bl(first_r)
                .rounded_tr(last_r)
                .rounded_br(last_r)
                .bg(c(if over {
                    p.active_button_bg_over
                } else {
                    p.active_button_bg
                }))
                .text_color(c(if over {
                    p.active_button_fg_over
                } else {
                    p.active_button_fg
                }))
                .children(self.ripple_layer(id, w, h, p.active_button_bg_ripple, false))
                .child(
                    div()
                        .absolute()
                        .top(px(BUTTON_TEXT_TOP))
                        .left_0()
                        .w(gpui::px(w))
                        .flex()
                        .justify_center()
                        .gap(px(NUMBERS_SKIP))
                        .child(text)
                        .child(
                            div()
                                .text_color(c(if over {
                                    p.active_button_secondary_fg_over
                                } else {
                                    p.active_button_secondary_fg
                                }))
                                .child(count.clone()),
                        ),
                ),
            );
        }
        let over = self.button_over("selection-clear");
        let clear = self
            .bar_button("selection-clear", clear_w, cx, |this, window, cx| {
                this.clear_messages_selection(window, cx);
            })
            .rounded(px(4.))
            .bg(c(if over {
                p.light_button_bg_over
            } else {
                p.light_button_bg
            }))
            .text_color(c(if over {
                p.light_button_fg_over
            } else {
                p.light_button_fg
            }))
            .children(self.ripple_layer(
                "selection-clear",
                clear_w,
                lg(BUTTON_HEIGHT),
                p.light_button_bg_ripple,
                false,
            ))
            .child(
                div()
                    .absolute()
                    .top(px(BUTTON_TEXT_TOP))
                    .left_0()
                    .w(gpui::px(clear_w))
                    .flex()
                    .justify_center()
                    .child("CANCEL"),
            );
        let top = (lg(TOP_BAR_HEIGHT) - lg(BUTTON_HEIGHT)) / 2. - (1. - shown) * lg(TOP_BAR_HEIGHT);
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(gpui::px(top))
                .px(px(BAR_SKIP))
                .flex()
                .justify_between()
                .child(buttons)
                .child(clear)
                .into_any_element(),
        )
    }

    fn button_over(&self, id: &'static str) -> bool {
        self.button_hovered
            .as_ref()
            .is_some_and(|h| h.as_ref() == id)
    }

    /// A button of the top bar without its colors.
    fn bar_button(
        &self,
        id: &'static str,
        w: f32,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        let font = scale::font(BUTTON_FONT);
        div()
            .id(id)
            .relative()
            .flex_none()
            .w(gpui::px(w))
            .h(px(BUTTON_HEIGHT))
            .overflow_hidden()
            .cursor_pointer()
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.button_hovered = Some(id.into());
                } else if this.button_over(id) {
                    this.button_hovered = None;
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.press_button(id.into(), (w / 2., lg(BUTTON_HEIGHT) / 2.));
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.release_buttons();
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.release_buttons();
                if this.select.any() {
                    on_click(this, window, cx);
                }
                cx.notify();
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A press in row `index`; bubbles are from 10 to 90 of rows of 100.
    fn start(index: usize, y: f32, inside: bool) -> Start {
        Start {
            index,
            y,
            inside,
            above: y < 10.,
            below: y >= 90.,
        }
    }

    fn over(index: usize, y: f32) -> Over {
        Over {
            index,
            y,
            bubble_top: 10.,
            bubble_bottom: 90.,
        }
    }

    #[test]
    fn a_text_selection_leaving_its_bubble_takes_its_message() {
        // Sideways, then to the neighbours.
        assert_eq!(
            drag_range(start(3, 50., true), over(3, 50.), 9),
            Some((3, 3))
        );
        assert_eq!(
            drag_range(start(3, 50., true), over(5, 50.), 9),
            Some((3, 5))
        );
        assert_eq!(
            drag_range(start(3, 50., true), over(1, 50.), 9),
            Some((3, 1))
        );
        // Not reached yet: only the margin above the next bubble.
        assert_eq!(
            drag_range(start(3, 50., true), over(4, 5.), 9),
            Some((3, 3))
        );
        assert_eq!(
            drag_range(start(3, 50., true), over(2, 95.), 9),
            Some((3, 3))
        );
    }

    #[test]
    fn a_press_beside_a_bubble_waits_for_ten_pixels() {
        let near = lg(DRAG_DISTANCE);
        let from = start(3, 40., false);
        assert_eq!(drag_range(from, over(3, 40. + near - 1.), 9), None);
        assert_eq!(drag_range(from, over(3, 40. + near), 9), Some((3, 3)));
        assert_eq!(drag_range(from, over(3, 40. - near), 9), None);
        assert_eq!(drag_range(from, over(3, 39. - near), 9), Some((3, 3)));
    }

    #[test]
    fn a_press_between_bubbles_leaves_the_passed_one_out() {
        // Under the bubble, going down: from the next message.
        assert_eq!(
            drag_range(start(3, 95., false), over(5, 50.), 9),
            Some((4, 5))
        );
        // The next one's margin: nothing yet.
        assert_eq!(drag_range(start(3, 95., false), over(4, 5.), 9), None);
        // Above the bubble, going up.
        assert_eq!(
            drag_range(start(3, 5., false), over(1, 50.), 9),
            Some((2, 1))
        );
        assert_eq!(drag_range(start(3, 5., false), over(2, 95.), 9), None);
        // Past the last and the first message.
        assert_eq!(drag_range(start(8, 95., false), over(8, 99.), 9), None);
        assert_eq!(drag_range(start(0, 5., false), over(0, 0.), 9), None);
    }

    #[test]
    fn the_edge_scroll_speeds_up_to_its_limit() {
        assert_eq!(edge_step(0.), 0.);
        assert_eq!(edge_step(20.), 4.);
        assert_eq!(edge_step(-20.), -4.);
        assert_eq!(edge_step(5000.), EDGE_SCROLL_MAX);
        assert_eq!(edge_step(-5000.), -EDGE_SCROLL_MAX);
    }

    #[test]
    fn at_most_a_hundred_and_albums_whole() {
        let row = |ids: Range<i32>| ids.map(|id| (id, Marks::default())).collect::<Vec<_>>();
        let mut items = BTreeMap::new();
        let singles: Vec<_> = (0..98).map(|i| row(i..i + 1)).collect();
        apply(&mut items, &singles, true);
        // An album of three does not fit, two single ones do.
        apply(
            &mut items,
            &[row(200..203), row(300..301), row(301..302)],
            true,
        );
        assert_eq!(items.len(), MAX_SELECTED);
        assert!(!items.contains_key(&200) && items.contains_key(&301));
        apply(&mut items, &[row(300..302)], false);
        assert_eq!(items.len(), 98);
    }
}
